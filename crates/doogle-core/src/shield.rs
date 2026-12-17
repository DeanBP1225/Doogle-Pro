//! Doogle Pro Privacy Shield: cookie-banner rejection, third-party cookie
//! blocking, and automatic cleanup except for sites the user keeps signed in.
//! Permanently pinned tabs are stored beside that allowlist.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use crate::util::write_json;

pub const COOKIE_GRACE: Duration = Duration::from_secs(8);

pub fn is_reject_label(text: &str) -> bool {
    let folded = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    const PHRASES: &[&str] = &[
        "reject all",
        "deny all",
        "only necessary",
        "essential only",
        "necessary only",
        "decline all",
        "refuse all",
        "disagree",
        "reject",
        "decline",
        "refuse",
        "deny",
    ];
    PHRASES
        .iter()
        .any(|phrase| folded == *phrase || folded.contains(phrase))
}

pub fn cookie_banner_selectors() -> &'static [&'static str] {
    &[
        "#onetrust-reject-all-handler",
        "#onetrust-banner-sdk",
        "#CybotCookiebotDialogBodyButtonDecline",
        "#CybotCookiebotDialog",
        "#didomi-notice-disagree-button",
        "#didomi-host",
        ".qc-cmp2-container",
        "#axeptio_btn_dismiss",
        "#axeptio_overlay",
    ]
}

pub fn registrable_site(host: &str) -> String {
    let host = host.trim().trim_start_matches('.').to_ascii_lowercase();
    let parts: Vec<&str> = host.split('.').filter(|part| !part.is_empty()).collect();
    if parts.len() <= 2 {
        return host;
    }
    let suffix = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    const MULTI: &[&str] = &["co.uk", "org.uk", "ac.uk", "com.au", "co.jp", "com.br"];
    if MULTI.contains(&suffix.as_str()) && parts.len() >= 3 {
        return format!(
            "{}.{}.{}",
            parts[parts.len() - 3],
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        );
    }
    suffix
}

pub fn host_is_allowed(host: &str, allowlist: &[String]) -> bool {
    let site = registrable_site(host);
    allowlist.iter().any(|entry| {
        let allowed = registrable_site(entry);
        site == allowed || host.eq_ignore_ascii_case(entry.trim())
    })
}

pub fn should_wipe_site(host: &str, allowlist: &[String], open_hosts: &[String]) -> bool {
    if host.trim().is_empty() || host_is_allowed(host, allowlist) {
        return false;
    }
    let site = registrable_site(host);
    !open_hosts.iter().any(|open| registrable_site(open) == site)
}

pub fn grace_elapsed(elapsed: Duration) -> bool {
    elapsed >= COOKIE_GRACE
}

pub fn normalize_pin_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.contains(' ') || trimmed.contains("://") {
        return None;
    } else {
        format!("https://{trimmed}")
    };
    let mut url = url::Url::parse(&with_scheme).ok()?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    url.set_fragment(None);
    Some(url.to_string())
}

pub fn permanent_pin_startup_urls(pins: &[String]) -> Vec<String> {
    let mut urls = Vec::new();
    for pin in pins {
        if let Some(url) = normalize_pin_url(pin) {
            if !urls.iter().any(|existing| existing == &url) {
                urls.push(url);
            }
        }
    }
    urls
}

pub fn write_extension(dir: &Path, port: u16) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    write_json(
        &dir.join("manifest.json"),
        &json!({
            "manifest_version": 3,
            "name": "Doogle Pro Privacy Shield",
            "version": "1.0.0",
            "description": "Rejects cookie banners, clears leftover site data, and restores permanently pinned tabs.",
            "permissions": ["cookies", "tabs", "storage", "alarms", "browsingData", "scripting"],
            "host_permissions": ["<all_urls>", "http://127.0.0.1/*"],
            "background": {"service_worker": "background.js"},
            "action": {"default_popup": "popup.html", "default_title": "Doogle Pro Privacy Shield"},
            "content_scripts": [{
                "matches": ["http://*/*", "https://*/*"],
                "js": ["content.js"],
                "run_at": "document_idle",
                "all_frames": false
            }]
        }),
    )?;
    let selectors = cookie_banner_selectors()
        .iter()
        .map(|selector| format!("\"{selector}\""))
        .collect::<Vec<_>>()
        .join(",");
    fs::write(
        dir.join("content.js"),
        format!(
            r#"const selectors = [{selectors}];
const phrases = ["reject all","deny all","only necessary","essential only","necessary only","decline all","refuse all","disagree","reject","decline","refuse","deny"];
function label(el) {{
  return ((el.innerText || el.value || el.getAttribute("aria-label") || "") + "").replace(/\s+/g, " ").trim().toLowerCase();
}}
function isReject(text) {{
  return phrases.some((phrase) => text === phrase || text.indexOf(phrase) !== -1);
}}
function dismiss() {{
  let clicked = false;
  document.querySelectorAll("button, [role='button'], input[type='button'], input[type='submit'], a").forEach((el) => {{
    if (!clicked && isReject(label(el))) {{
      el.click();
      clicked = true;
    }}
  }});
  if (!clicked) {{
    selectors.forEach((selector) => {{
      document.querySelectorAll(selector).forEach((el) => {{
        if (el.tagName === "BUTTON" || el.getAttribute("role") === "button") el.click();
        else el.style.setProperty("display", "none", "important");
      }});
    }});
  }}
}}
dismiss();
new MutationObserver(() => dismiss()).observe(document.documentElement, {{childList: true, subtree: true}});
"#
        ),
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        dir.join("background.js"),
        format!(
            r#"const port = {port};
const grace = 8000;
const pending = new Map();
function siteOf(url) {{
  try {{
    const host = new URL(url).hostname.toLowerCase();
    const parts = host.split(".").filter(Boolean);
    if (parts.length <= 2) return host;
    const tail = parts.slice(-2).join(".");
    const multi = ["co.uk","org.uk","ac.uk","com.au","co.jp","com.br"];
    if (multi.indexOf(tail) !== -1 && parts.length >= 3) return parts.slice(-3).join(".");
    return tail;
  }} catch (err) {{ return ""; }}
}}
async function allowlist() {{
  const response = await fetch("http://127.0.0.1:" + port + "/api/privacy/allowlist");
  const data = await response.json();
  return data.hosts || [];
}}
async function pins() {{
  const response = await fetch("http://127.0.0.1:" + port + "/api/pins");
  const data = await response.json();
  return data.urls || [];
}}
async function openHosts() {{
  const tabs = await chrome.tabs.query({{}});
  return tabs.map((tab) => siteOf(tab.url || "")).filter(Boolean);
}}
async function wipe(host) {{
  const allowed = await allowlist();
  const open = await openHosts();
  const site = siteOf("https://" + host);
  if (allowed.some((item) => siteOf("https://" + item) === site || item === host)) return;
  if (open.some((item) => item === site)) return;
  const cookies = await chrome.cookies.getAll({{domain: host}});
  for (const cookie of cookies) {{
    const proto = cookie.secure ? "https" : "http";
    const domain = cookie.domain.replace(/^\./, "");
    await chrome.cookies.remove({{url: proto + "://" + domain + cookie.path, name: cookie.name}});
  }}
  try {{
    await chrome.browsingData.remove({{origins: ["https://" + host]}}, {{cookies: true, localStorage: true, indexedDB: true, cacheStorage: true, serviceWorkers: true}});
  }} catch (err) {{}}
}}
async function restorePins() {{
  const wanted = await pins();
  const tabs = await chrome.tabs.query({{}});
  for (const url of wanted) {{
    const existing = tabs.find((tab) => (tab.url || "") === url || (tab.pendingUrl || "") === url);
    if (existing) {{
      if (!existing.pinned) await chrome.tabs.update(existing.id, {{pinned: true}});
    }} else {{
      await chrome.tabs.create({{url: url, pinned: true}});
    }}
  }}
}}
chrome.tabs.onRemoved.addListener(async (tabId, info) => {{
  const tabs = await chrome.tabs.query({{}});
  const closed = tabs.find((tab) => tab.id === tabId);
  const url = info && info.url ? info.url : "";
  const host = siteOf(url);
  if (host) {{
    const still = (await chrome.tabs.query({{}})).some((tab) => siteOf(tab.url || "") === host);
    if (!still) {{
      const timer = setTimeout(() => wipe(host), grace);
      pending.set(host, timer);
    }}
  }}
  const wanted = await pins();
  if (url && wanted.indexOf(url) !== -1) {{
    setTimeout(() => chrome.tabs.create({{url: url, pinned: true}}), 400);
  }}
}});
chrome.tabs.onUpdated.addListener(async (tabId, change, tab) => {{
  if (change.pinned === false) {{
    const wanted = await pins();
    if (wanted.indexOf(tab.url || "") !== -1) await chrome.tabs.update(tabId, {{pinned: true}});
  }}
  const host = siteOf(tab.url || "");
  if (host && pending.has(host)) {{
    clearTimeout(pending.get(host));
    pending.delete(host);
  }}
}});
chrome.runtime.onStartup.addListener(() => {{ restorePins(); }});
chrome.runtime.onInstalled.addListener(() => {{ restorePins(); }});
setTimeout(restorePins, 1200);
"#
        ),
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        dir.join("popup.html"),
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><style>
body{font:13px/1.4 Segoe UI,sans-serif;background:#0b1220;color:#e7f6ff;margin:0;width:280px}
main{padding:12px}button{width:100%;margin:6px 0;padding:8px;border:0;border-radius:8px;background:#22d3ee;color:#042026;font-weight:700}
.ghost{background:#123;color:#e7f6ff;border:1px solid #1e3a4c}
h1{font-size:14px;margin:0 0 8px}</style></head><body><main>
<h1>Doogle Pro</h1>
<button id="keep">Keep me signed in on this site</button>
<button id="pin" class="ghost">Permanently pin this tab</button>
<p id="status"></p>
</main><script src="popup.js"></script></body></html>"#,
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        dir.join("popup.js"),
        format!(
            r#"const port = {port};
async function post(path, body) {{
  await fetch("http://127.0.0.1:" + port + path, {{method:"POST", headers:{{"Content-Type":"application/json"}}, body: JSON.stringify(body)}});
}}
document.getElementById("keep").onclick = async () => {{
  const [tab] = await chrome.tabs.query({{active: true, currentWindow: true}});
  const host = new URL(tab.url).hostname;
  await post("/api/privacy/allowlist", {{add: host}});
  document.getElementById("status").textContent = "Keeping you signed in on " + host;
}};
document.getElementById("pin").onclick = async () => {{
  const [tab] = await chrome.tabs.query({{active: true, currentWindow: true}});
  await post("/api/pins", {{add: tab.url}});
  document.getElementById("status").textContent = "Pinned permanently";
}};
"#
        ),
    )
    .map_err(|err| err.to_string())?;
    Ok(dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_cleanup_respects_allowlist_open_tabs_and_grace() {
        assert!(is_reject_label("Reject all"));
        assert!(is_reject_label("Only necessary"));
        assert!(is_reject_label("Deny all cookies"));
        assert!(!is_reject_label("Accept all"));
        assert!(cookie_banner_selectors()
            .iter()
            .any(|item| item.contains("onetrust")));
        assert!(cookie_banner_selectors()
            .iter()
            .any(|item| item.contains("Cookiebot")));
        assert!(cookie_banner_selectors()
            .iter()
            .any(|item| item.contains("didomi")));
        assert!(cookie_banner_selectors()
            .iter()
            .any(|item| item.contains("axeptio")));
        assert_eq!(
            registrable_site("www.smartdnsproxy.com"),
            "smartdnsproxy.com"
        );
        assert_eq!(registrable_site("mail.google.com"), "google.com");
        assert!(host_is_allowed("mail.google.com", &["google.com".into()]));
        assert!(!should_wipe_site(
            "mail.google.com",
            &["google.com".into()],
            &[]
        ));
        assert!(!should_wipe_site(
            "news.example",
            &[],
            &["www.news.example".into()]
        ));
        assert!(should_wipe_site("smartdnsproxy.com", &[], &[]));
        assert!(!grace_elapsed(Duration::from_secs(3)));
        assert!(grace_elapsed(Duration::from_secs(8)));
    }

    #[test]
    fn permanent_pins_are_normalized_urls() {
        assert_eq!(
            normalize_pin_url("https://home.example/").as_deref(),
            Some("https://home.example/")
        );
        assert_eq!(
            normalize_pin_url("home.example").as_deref(),
            Some("https://home.example/")
        );
        assert!(normalize_pin_url("javascript:alert(1)").is_none());
        let urls =
            permanent_pin_startup_urls(&["https://gmail.com".into(), "https://gmail.com".into()]);
        assert_eq!(urls, vec!["https://gmail.com/".to_string()]);
        let dir = crate::util::test_dir("shield");
        let written = write_extension(&dir, 47331).unwrap();
        let manifest = fs::read_to_string(written.join("manifest.json")).unwrap();
        assert!(manifest.contains("Doogle Pro Privacy Shield"));
        assert!(manifest.contains("cookies"));
        let content = fs::read_to_string(written.join("content.js")).unwrap();
        assert!(content.contains("onetrust"));
        assert!(content.contains("reject all"));
        let background = fs::read_to_string(written.join("background.js")).unwrap();
        assert!(background.contains("pinned: true"));
        assert!(background.contains("8000"));
    }
}
