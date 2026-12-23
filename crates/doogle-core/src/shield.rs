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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinAction {
    Adopt { tab_id: u32, pin: bool },
    Create { url: String },
}

pub fn pin_origin(url: &str) -> Option<String> {
    let normalized = normalize_pin_url(url)?;
    let parsed = url::Url::parse(&normalized).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    Some(format!(
        "{}://{host}:{}",
        parsed.scheme(),
        parsed.port_or_known_default().unwrap_or(0)
    ))
}

/// Startup binds each permanent pin to one existing tab of the same origin.
/// A reload or redirect does not count as missing.
pub fn startup_pin_actions(configured: &[String], tabs: &[(u32, String, bool)]) -> Vec<PinAction> {
    let mut used = Vec::new();
    let mut actions = Vec::new();
    for url in permanent_pin_startup_urls(configured) {
        let Some(origin) = pin_origin(&url) else {
            continue;
        };
        if let Some((id, _, pinned)) = tabs.iter().find(|(id, tab_url, _)| {
            !used.contains(id) && pin_origin(tab_url).as_deref() == Some(origin.as_str())
        }) {
            used.push(*id);
            actions.push(PinAction::Adopt {
                tab_id: *id,
                pin: !pinned,
            });
        } else {
            actions.push(PinAction::Create { url });
        }
    }
    actions
}

/// Navigation inside a pinned tab never opens another tab.
pub fn updated_pin_action() -> Option<PinAction> {
    None
}

pub fn removed_pin_action(
    removed_id: u32,
    tracked: &[(String, u32)],
    still_configured: bool,
) -> Option<PinAction> {
    if !still_configured {
        return None;
    }
    tracked
        .iter()
        .find(|(_, id)| *id == removed_id)
        .map(|(url, _)| PinAction::Create { url: url.clone() })
}

pub fn welcome_url_is_unsolicited(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.is_empty() || lower.contains("127.0.0.1") || lower.contains("localhost") {
        return false;
    }
    if let Some(rest) = lower.strip_prefix("chrome-extension://") {
        let path = rest.split_once('/').map(|(_, path)| path).unwrap_or("");
        return ["welcome", "install", "onboard", "first-run", "first_run", "changelog", "update", "options"]
            .iter()
            .any(|needle| path.contains(needle));
    }
    let (host, path) = host_and_path(&lower);
    if host.contains("mrfdev.com")
        && (lower.contains("enhancer-for-youtube") || path.contains("how-to-use"))
    {
        return true;
    }
    if host.contains("malwarebytes.com") && lower.contains("browser-guard") {
        return true;
    }
    if host.contains("tampermonkey.net") {
        return true;
    }
    if host.contains("veepn.com") || host.contains("veepn.org") {
        return path.is_empty()
            || path == "/"
            || path.contains("thank")
            || path.contains("install")
            || path.contains("welcome");
    }
    if host.contains("bitwarden.com") && lower.contains("welcome") {
        return true;
    }
    let full_path = format!("/{path}");
    [
        "/thank-you",
        "/thanks-for-installing",
        "/welcome",
        "/installed",
        "/onboarding",
        "/first-run",
        "/how-to-use",
    ]
    .iter()
    .any(|needle| full_path.contains(needle))
}

pub fn welcome_title_is_unsolicited(title: &str) -> bool {
    let title = title.trim().to_ascii_lowercase();
    if title.is_empty() {
        return false;
    }
    title.contains("thank you for installing veepn")
        || title.contains("enhancer for youtube")
        || title.contains("home | tampermonkey")
        || (title.contains("tampermonkey") && (title.contains("install") || title.contains("changelog")))
        || title.contains("browser guard")
}

fn host_and_path(url: &str) -> (&str, &str) {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    (host, path)
}

/// Close an unpinned startup welcome tab, including one restored from the last
/// session or opened before Privacy Shield's service worker woke up.
/// `has_opener` and `already_restored` are kept so older call sites compile;
/// neither exempts a matching welcome tab.
pub fn should_close_startup_welcome(
    url: &str,
    _has_opener: bool,
    within_window: bool,
    enabled: bool,
    pinned: bool,
    _already_restored: bool,
    permanent_pin: bool,
) -> bool {
    should_close_startup_tab(url, "", within_window, enabled, pinned, permanent_pin)
}

pub fn should_close_startup_tab(
    url: &str,
    title: &str,
    within_window: bool,
    enabled: bool,
    pinned: bool,
    permanent_pin: bool,
) -> bool {
    enabled
        && within_window
        && !pinned
        && !permanent_pin
        && (welcome_url_is_unsolicited(url) || welcome_title_is_unsolicited(title))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupTab {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub permanent_pin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeSweep {
    pub close: Vec<u32>,
    pub open_replacement: bool,
}

pub fn sweep_startup_welcome(tabs: &[StartupTab], enabled: bool, within_window: bool) -> WelcomeSweep {
    let close: Vec<u32> = tabs
        .iter()
        .filter(|tab| {
            should_close_startup_tab(&tab.url, &tab.title, within_window, enabled, tab.pinned, tab.permanent_pin)
        })
        .map(|tab| tab.id)
        .collect();
    let survivors = tabs.len().saturating_sub(close.len());
    WelcomeSweep {
        open_replacement: survivors == 0 && !close.is_empty(),
        close,
    }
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

pub fn service_worker_name(version: &str) -> String {
    let version = version.trim().trim_start_matches('v');
    format!("background-{version}.js")
}

pub fn newtab_script_name(version: &str) -> String {
    let version = version.trim().trim_start_matches('v');
    format!("newtab-{version}.js")
}

/// Manifest V3 extension pages use `script-src 'self'`, so inline scripts and
/// inline event attributes never run. Only `<script src="...">` is allowed.
pub fn extension_html_csp_violations(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut violations = Vec::new();
    let mut rest = lower.as_str();
    while let Some(start) = rest.find("<script") {
        let after = &rest[start + 7..];
        let Some(tag_end) = after.find('>') else {
            violations.push("unterminated script tag".into());
            break;
        };
        let attrs = &after[..tag_end];
        if !attrs.contains("src=") {
            violations.push("inline script".into());
        }
        rest = &after[tag_end + 1..];
    }
    for attr in [
        "onclick=",
        "onsubmit=",
        "onload=",
        "onchange=",
        "oninput=",
        "onkeydown=",
        "onkeyup=",
        "onfocus=",
        "onblur=",
        "onerror=",
    ] {
        if lower.contains(attr) {
            violations.push(format!("inline {attr} handler"));
        }
    }
    violations
}

pub fn write_extension(dir: &Path, port: u16) -> Result<PathBuf, String> {
    let version = crate::VERSION;
    let worker = service_worker_name(version);
    let newtab_script = newtab_script_name(version);
    fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let stale_worker =
                name.starts_with("background") && name.ends_with(".js") && name != worker;
            let stale_newtab = name.starts_with("newtab")
                && name.ends_with(".js")
                && name != newtab_script;
            if stale_worker || stale_newtab {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    write_json(
        &dir.join("manifest.json"),
        &json!({
            "manifest_version": 3,
            "name": "Doogle Pro Privacy Shield",
            "version": crate::version::chromium_extension_version(version),
            "version_name": version,
            "description": "Rejects cookie banners, clears leftover site data, and restores permanently pinned tabs.",
            "permissions": ["cookies", "tabs", "storage", "alarms", "browsingData", "scripting"],
            "host_permissions": ["<all_urls>", "http://127.0.0.1/*"],
            "background": {"service_worker": worker.as_str()},
            "action": {"default_popup": "popup.html", "default_title": "Doogle Pro Privacy Shield"},
            "chrome_url_overrides": {"newtab": "newtab.html"},
            "chrome_settings_overrides": {
                "search_provider": {
                    "name": "Doogle Search",
                    "keyword": "doogle",
                    "search_url": crate::search::local_search_template(port),
                    "favicon_url": format!("http://127.0.0.1:{port}/favicon.ico"),
                    "encoding": "UTF-8",
                    "is_default": true
                }
            },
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
            r##"const selectors = [{selectors}];
const phrases = ["reject all","deny all","only necessary","essential only","necessary only","decline all","refuse all","disagree"];
const roots = "#onetrust-banner-sdk,#onetrust-consent-sdk,#CybotCookiebotDialog,#didomi-host,#didomi-popup,.qc-cmp2-container,#axeptio_overlay,[id*='cookie'],[class*='cookie-banner'],[id*='consent'],[class*='consent']";
function label(el) {{
  return ((el.innerText || el.value || el.getAttribute("aria-label") || "") + "").replace(/\s+/g, " ").trim().toLowerCase();
}}
function isReject(text) {{
  return phrases.some((phrase) => text === phrase || text.indexOf(phrase) !== -1);
}}
function dismiss() {{
  const zones = document.querySelectorAll(roots);
  zones.forEach((zone) => {{
    let clicked = false;
    zone.querySelectorAll("button, [role='button'], input[type='button'], input[type='submit']").forEach((el) => {{
      if (!clicked && isReject(label(el))) {{
        el.click();
        clicked = true;
      }}
    }});
    if (!clicked) zone.style.setProperty("display", "none", "important");
  }});
  selectors.forEach((selector) => {{
    document.querySelectorAll(selector).forEach((el) => {{
      if (el.tagName === "BUTTON" && isReject(label(el))) el.click();
    }});
  }});
}}
let runs = 0;
function later() {{
  if (runs > 6) return;
  runs += 1;
  dismiss();
}}
dismiss();
setTimeout(later, 800);
setTimeout(later, 2200);
"##
        ),
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        dir.join(&worker),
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
function originOf(url) {{
  try {{
    const parsed = new URL(url);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return "";
    return parsed.origin;
  }} catch (err) {{ return ""; }}
}}
async function readSlots() {{
  const data = await chrome.storage.session.get("pinSlots");
  return data.pinSlots || {{}};
}}
async function writeSlots(slots) {{
  await chrome.storage.session.set({{pinSlots: slots}});
}}
async function restorePins() {{
  let wanted;
  try {{
    wanted = await pins();
  }} catch (err) {{
    return;
  }}
  const tabs = await chrome.tabs.query({{}});
  const slots = await readSlots();
  const next = {{}};
  const used = new Set();
  for (const url of wanted) {{
    const origin = originOf(url);
    if (!origin || next[origin]) continue;
    let tab = null;
    const remembered = slots[origin] && tabs.find((item) => item.id === slots[origin].tabId);
    if (remembered) tab = remembered;
    if (!tab) tab = tabs.find((item) => !used.has(item.id) && originOf(item.url || item.pendingUrl || "") === origin);
    if (tab) {{
      used.add(tab.id);
      next[origin] = {{url: url, tabId: tab.id}};
      if (!tab.pinned) await chrome.tabs.update(tab.id, {{pinned: true}});
    }} else {{
      const created = await chrome.tabs.create({{url: url, pinned: true}});
      next[origin] = {{url: url, tabId: created.id}};
    }}
  }}
  await writeSlots(next);
}}
const recreate = new Set();
chrome.tabs.onRemoved.addListener(async (tabId) => {{
  const slots = await readSlots();
  let origin = "";
  Object.keys(slots).forEach((key) => {{ if (slots[key].tabId === tabId) origin = key; }});
  if (!origin) return;
  const slot = slots[origin];
  delete slots[origin];
  await writeSlots(slots);
  const host = siteOf(slot.url);
  if (host) {{
    const still = (await chrome.tabs.query({{}})).some((tab) => siteOf(tab.url || "") === host);
    if (!still) pending.set(host, setTimeout(() => wipe(host), grace));
  }}
  if (recreate.has(origin)) return;
  recreate.add(origin);
  setTimeout(async () => {{
    recreate.delete(origin);
    const wanted = await pins();
    if (!wanted.some((url) => originOf(url) === origin)) return;
    const live = await chrome.tabs.query({{}});
    if (live.some((tab) => originOf(tab.url || tab.pendingUrl || "") === origin)) return;
    const created = await chrome.tabs.create({{url: slot.url, pinned: true}});
    const fresh = await readSlots();
    fresh[origin] = {{url: slot.url, tabId: created.id}};
    await writeSlots(fresh);
  }}, 500);
}});
let suppressWelcome = true;
const boot = Date.now();
let pinOrigins = new Set();
function welcomeTitle(title) {{
  const text = (title || "").toLowerCase();
  if (!text) return false;
  return text.indexOf("thank you for installing veepn") !== -1
    || text.indexOf("enhancer for youtube") !== -1
    || text.indexOf("home | tampermonkey") !== -1
    || (text.indexOf("tampermonkey") !== -1 && (text.indexOf("install") !== -1 || text.indexOf("changelog") !== -1))
    || text.indexOf("browser guard") !== -1;
}}
function unsolicited(url) {{
  const lower = (url || "").toLowerCase();
  if (!lower || lower.indexOf("127.0.0.1") !== -1 || lower.indexOf("localhost") !== -1) return false;
  const path = lower.split("://")[1] ? lower.split("://")[1].split("/").slice(1).join("/") : "";
  const host = lower.split("://")[1] ? lower.split("://")[1].split("/")[0] : "";
  if (lower.indexOf("chrome-extension://") === 0) {{
    return ["welcome","install","onboard","first-run","first_run","changelog","update","options"].some((needle) => path.indexOf(needle) !== -1);
  }}
  if (host.indexOf("mrfdev.com") !== -1 && (lower.indexOf("enhancer-for-youtube") !== -1 || path.indexOf("how-to-use") !== -1)) return true;
  if (host.indexOf("malwarebytes.com") !== -1 && lower.indexOf("browser-guard") !== -1) return true;
  if (host.indexOf("tampermonkey.net") !== -1) return true;
  if ((host.indexOf("veepn.com") !== -1 || host.indexOf("veepn.org") !== -1) && (path === "" || path.indexOf("thank") !== -1 || path.indexOf("install") !== -1 || path.indexOf("welcome") !== -1)) return true;
  if (host.indexOf("bitwarden.com") !== -1 && lower.indexOf("welcome") !== -1) return true;
  return ["/thank-you","/thanks-for-installing","/welcome","/installed","/onboarding","/first-run","/how-to-use"].some((needle) => path.indexOf(needle.slice(1)) !== -1);
}}
function maybeCloseWelcome(tabId, url, title, pinned) {{
  if (!suppressWelcome || Date.now() - boot > 21000) return;
  if (pinned || pinOrigins.has(originOf(url))) return;
  if (unsolicited(url) || welcomeTitle(title)) chrome.tabs.remove(tabId).catch(() => {{}});
}}
async function sweepWelcome() {{
  if (!suppressWelcome || Date.now() - boot > 21000) return;
  const tabs = await chrome.tabs.query({{}});
  const victims = tabs.filter((tab) => {{
    const url = tab.pendingUrl || tab.url || "";
    if (tab.pinned || pinOrigins.has(originOf(url))) return false;
    return unsolicited(url) || welcomeTitle(tab.title || "");
  }});
  if (!victims.length) return;
  if (tabs.length - victims.length <= 0) {{
    await chrome.tabs.create({{url: "http://127.0.0.1:" + port + "/"}});
  }}
  for (const tab of victims) chrome.tabs.remove(tab.id).catch(() => {{}});
}}
function scheduleSweeps() {{
  [0, 500, 1500, 3000, 6000, 12000, 20000].forEach((ms) => setTimeout(() => {{ sweepWelcome().catch(() => {{}}); }}, ms));
  try {{
    [0.05, 0.1, 0.2, 0.35].forEach((minutes, index) => {{
      chrome.alarms.create("doogle-welcome-" + index, {{ delayInMinutes: minutes }});
    }});
  }} catch (err) {{}}
}}
if (chrome.alarms && chrome.alarms.onAlarm) {{
  chrome.alarms.onAlarm.addListener((alarm) => {{
    if (alarm && alarm.name && alarm.name.indexOf("doogle-welcome") === 0) sweepWelcome().catch(() => {{}});
  }});
}}
async function armWelcome() {{
  try {{
    pinOrigins = new Set((await pins()).map(originOf).filter(Boolean));
  }} catch (err) {{
    pinOrigins = new Set();
  }}
  try {{
    const response = await fetch("http://127.0.0.1:" + port + "/api/privacy/welcome-guard");
    const data = await response.json();
    suppressWelcome = data.enabled !== false;
  }} catch (err) {{}}
  try {{
    await sweepWelcome();
  }} catch (err) {{}}
}}
chrome.tabs.onCreated.addListener((tab) => {{
  maybeCloseWelcome(tab.id, tab.pendingUrl || tab.url || "", tab.title || "", !!tab.pinned);
}});
chrome.tabs.onUpdated.addListener((tabId, change, tab) => {{
  const host = siteOf(tab.url || change.url || "");
  if (host && pending.has(host)) {{
    clearTimeout(pending.get(host));
    pending.delete(host);
  }}
  if (change.url || change.title) maybeCloseWelcome(tabId, change.url || tab.url || "", tab.title || "", !!tab.pinned);
}});
chrome.runtime.onStartup.addListener(() => {{ restorePins(); armWelcome(); }});
chrome.runtime.onInstalled.addListener(() => {{ restorePins(); armWelcome(); }});
setTimeout(restorePins, 1200);
armWelcome();
scheduleSweeps();
"#
        ),
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        dir.join("popup.html"),
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><style>
body{font:13px/1.4 Segoe UI,sans-serif;background:#0b1220;color:#e7f6ff;margin:0;width:320px}
main{padding:12px}button{width:100%;margin:6px 0;padding:8px;border:0;border-radius:8px;background:#22d3ee;color:#042026;font-weight:700}
.ghost{background:#123;color:#e7f6ff;border:1px solid #1e3a4c}
h1{font-size:14px;margin:0 0 8px}
.about{border:1px solid #1e3a4c;border-radius:12px;padding:10px;margin-bottom:10px}
.about p{margin:4px 0;color:#93a4b8}
</style></head><body><main>
<section class="about">
<h1>About Doogle Pro & Updates</h1>
<p id="about-app">Doogle Pro</p>
<p id="about-engine">Chromium</p>
<button id="about" type="button">Check for updates</button>
<button id="control" class="ghost" type="button">Open Control Center</button>
<button id="install-update" type="button" hidden>Download and install update</button>
</section>
<button id="keep">Keep me signed in on this site</button>
<button id="pin" class="ghost">Permanently pin this tab</button>
<p id="status"></p>
</main><script src="popup.js"></script></body></html>"#,
    )
    .map_err(|err| err.to_string())?;
    let app_version = crate::VERSION;
    fs::write(
        dir.join("popup.js"),
        format!(
            r#"const port = {port};
const appVersion = "{app_version}";
async function post(path, body) {{
  return fetch("http://127.0.0.1:" + port + path, {{method:"POST", headers:{{"Content-Type":"application/json"}}, body: JSON.stringify(body || {{}})}});
}}
async function loadAbout() {{
  try {{
    const status = await (await fetch("http://127.0.0.1:" + port + "/api/status")).json();
    const engine = (status.engine && status.engine.label) || "Chromium";
    document.getElementById("about-app").textContent = "Doogle Pro " + ((status.app && status.app.version) || appVersion);
    document.getElementById("about-engine").textContent = engine;
  }} catch (err) {{
    document.getElementById("about-app").textContent = "Doogle Pro " + appVersion;
  }}
}}
function showInstall(available) {{
  document.getElementById("install-update").hidden = !available;
}}
async function refreshUpdate() {{
  try {{
    const live = await (await fetch("http://127.0.0.1:" + port + "/api/updates/live")).json();
    showInstall(!!(live && live.update_available));
  }} catch (err) {{
    showInstall(false);
  }}
}}
document.getElementById("about").onclick = async () => {{
  document.getElementById("status").textContent = "Checking for updates…";
  try {{
    const data = await (await post("/api/updates/check", {{}})).json();
    const summary = data.summary || (data.update_available ? "Update available." : "Doogle Pro is up to date.");
    document.getElementById("status").textContent = summary;
    showInstall(!!data.update_available);
  }} catch (err) {{
    document.getElementById("status").textContent = "Could not check for updates.";
  }}
  chrome.tabs.create({{url: "http://127.0.0.1:" + port + "/#about"}});
}};
document.getElementById("control").onclick = () => {{
  chrome.tabs.create({{url: "http://127.0.0.1:" + port + "/#about"}});
}};
document.getElementById("install-update").onclick = async () => {{
  document.getElementById("status").textContent = "Downloading the update…";
  try {{
    const data = await (await post("/api/updates/install", {{}})).json();
    document.getElementById("status").textContent = data.message || (data.ok ? "Downloading the update. Setup opens when it is ready." : (data.error || "Could not start the update."));
  }} catch (err) {{
    document.getElementById("status").textContent = "Could not start the update.";
  }}
}};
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
loadAbout();
refreshUpdate();
"#
        ),
    )
    .map_err(|err| err.to_string())?;
    let icon = crate::icon::mascot_data_uri();
    fs::write(
        dir.join("newtab.html"),
        format!(
            r##"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>New Tab</title>
<link rel="icon" type="image/png" href="{icon}">
<style>
:root {{ --bg:#0b1220; --panel:#121a2b; --text:#e7f6ff; --muted:#93a4b8; --accent:#5a8a96; }}
* {{ box-sizing:border-box; }}
body {{ margin:0; min-height:100vh; background:var(--bg); color:var(--text); font:16px/1.4 Segoe UI,sans-serif; }}
main {{ width:min(760px, calc(100% - 32px)); margin:0 auto; padding:64px 0; }}
.hero {{ display:flex; gap:16px; align-items:center; }}
.hero img {{ width:72px; height:72px; flex:none; }}
h1 {{ font-size:40px; margin:0 0 8px; letter-spacing:-0.04em; }}
form {{ display:flex; gap:8px; margin:24px 0; }}
input {{ flex:1; border:1px solid #1e3a4c; background:#0e1726; color:var(--text); border-radius:12px; padding:14px; font:inherit; }}
button {{ border:0; border-radius:12px; background:var(--accent); color:#041016; font-weight:700; padding:0 16px; }}
.tiles {{ display:grid; grid-template-columns:repeat(4,1fr); gap:10px; }}
a.tile {{ display:block; padding:14px; border-radius:12px; background:var(--panel); color:var(--text); text-decoration:none; border:1px solid #1e3a4c; }}
.pills {{ display:flex; gap:8px; margin-top:28px; }}
.pill {{ border:1px solid #1e3a4c; border-radius:999px; padding:6px 10px; color:var(--muted); font-size:13px; text-decoration:none; }}
</style></head><body data-port="{port}"><main>
<div class="hero"><img src="{icon}" width="72" height="72" alt="Doogle Pro, a Blenheim Cavalier King Charles Spaniel"><div>
<h1>Doogle Pro <span style="font-size:14px;color:var(--muted)">{version}</span></h1>
<p id="tag" style="color:var(--muted)">DuckDuckGo</p>
</div></div>
<form id="search" action="http://127.0.0.1:{port}/search" method="get"><input id="q" name="q" placeholder="Search" autocomplete="off"><button type="submit">Search</button></form>
<div class="tiles" id="tiles"></div>
<div class="pills">
<a class="pill" id="shield" href="http://127.0.0.1:{port}/">Privacy Shield</a>
<a class="pill" id="memory" href="http://127.0.0.1:{port}/">Memory Saver</a>
<a class="pill" id="update" href="http://127.0.0.1:{port}/#about">Check for Updates</a>
<a class="pill" href="http://127.0.0.1:{port}/">Control Center</a>
</div>
</main>
<script src="{newtab_script}"></script></body></html>"##
        ),
    )
    .map_err(|err| err.to_string())?;
    fs::write(
        dir.join(&newtab_script),
        r##"const port = Number(document.body.dataset.port);
const root = document.documentElement;
fetch("http://127.0.0.1:" + port + "/api/theme/live").then(r => r.json()).then(theme => {
  if (!theme) return;
  root.style.setProperty("--bg", theme.frame || "#0b1220");
  root.style.setProperty("--panel", theme.toolbar || "#121a2b");
  root.style.setProperty("--text", theme.text || "#e7f6ff");
  root.style.setProperty("--accent", theme.accent || "#5a8a96");
}).catch(() => {});
fetch("http://127.0.0.1:" + port + "/api/speed-dial").then(r => r.json()).then(data => {
  const tiles = document.getElementById("tiles");
  (data.tiles || []).forEach(tile => {
    const a = document.createElement("a");
    a.className = "tile";
    a.href = tile.url;
    a.textContent = tile.title;
    tiles.appendChild(a);
  });
}).catch(() => {});
fetch("http://127.0.0.1:" + port + "/api/updates/live").then(r => r.json()).then(update => {
  if (update && update.update_available) {
    const pill = document.getElementById("update");
    pill.textContent = "Update available";
    pill.style.borderColor = "var(--accent)";
    pill.style.color = "var(--accent)";
  }
}).catch(() => {});
fetch("http://127.0.0.1:" + port + "/api/search/live").then(r => r.json()).then(search => {
  if (search && search.label) document.getElementById("tag").textContent = search.label;
}).catch(() => {});
fetch("http://127.0.0.1:" + port + "/api/status").then(r => r.json()).then(status => {
  document.getElementById("shield").textContent = "Privacy Shield on";
  document.getElementById("memory").textContent = "Memory Saver " + (status.memory_saver || "balanced");
}).catch(() => {});
document.getElementById("search").addEventListener("submit", (event) => {
  event.preventDefault();
  const q = document.getElementById("q").value;
  location.href = "http://127.0.0.1:" + port + "/search?q=" + encodeURIComponent(q);
});
"##,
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
        let open = [(4u32, "https://gmail.com/mail/u/0/#inbox".into(), true)];
        let startup = startup_pin_actions(&["https://gmail.com".into()], &open);
        assert_eq!(
            startup,
            vec![PinAction::Adopt {
                tab_id: 4,
                pin: false
            }]
        );
        assert!(updated_pin_action().is_none());
        assert_eq!(
            removed_pin_action(4, &[("https://gmail.com/".into(), 4)], true),
            Some(PinAction::Create {
                url: "https://gmail.com/".into()
            })
        );
        assert!(removed_pin_action(4, &[("https://gmail.com/".into(), 4)], false).is_none());
        let close = |url| should_close_startup_welcome(url, false, true, true, false, false, false);
        assert!(close("chrome-extension://abc/welcome.html"));
        assert!(close("https://www.mrfdev.com/enhancer-for-youtube"));
        assert!(close("https://www.mrfdev.com/how-to-use/enhancer-for-youtube"));
        assert!(close("https://my.malwarebytes.com/public/browser-guard"));
        assert!(close("https://veepn.com/thank-you-for-installing"));
        assert!(close("https://www.tampermonkey.net/"));
        assert!(close("https://www.tampermonkey.net/changelog.php"));
        assert!(close("https://bitwarden.com/welcome"));
        assert!(close("https://example.com/thanks-for-installing"));
        assert!(!should_close_startup_welcome(
            "https://my.malwarebytes.com/public/browser-guard",
            false,
            true,
            true,
            true,
            false,
            false
        ));
        assert!(should_close_startup_welcome(
            "https://www.tampermonkey.net/",
            false,
            true,
            true,
            false,
            true,
            false
        ));
        let dean = [
            ("https://www.mrfdev.com/enhancer-for-youtube", "Enhancer for YouTube™"),
            ("https://www.mrfdev.com/how-to-use/enhancer-for-youtube", "How to use Enhancer for YouTube™"),
            ("https://veepn.com/thank-you-for-installing", "Thank you for installing VeePN"),
            ("https://www.tampermonkey.net/", "Home | Tampermonkey"),
            ("https://my.malwarebytes.com/public/browser-guard", "Browser Guard | Malwarebytes"),
        ];
        for (url, title) in dean {
            assert!(welcome_url_is_unsolicited(url), "{url}");
            assert!(should_close_startup_tab(url, title, true, true, false, false), "{title}");
            assert!(!should_close_startup_tab(url, title, true, true, true, false), "pinned {title}");
        }
        assert!(welcome_url_is_unsolicited("https://veepn.org/thank-you-for-installing"));
        assert!(welcome_title_is_unsolicited("Thank you for installing VeePN"));
        let tabs = dean
            .iter()
            .enumerate()
            .map(|(index, (url, title))| StartupTab {
                id: index as u32 + 1,
                url: (*url).into(),
                title: (*title).into(),
                pinned: false,
                permanent_pin: false,
            })
            .collect::<Vec<_>>();
        let sweep = sweep_startup_welcome(&tabs, true, true);
        assert_eq!(sweep.close, vec![1, 2, 3, 4, 5]);
        assert!(sweep.open_replacement);
        let mut mixed = tabs.clone();
        mixed.push(StartupTab {
            id: 9,
            url: "https://example.com/inbox".into(),
            title: "Inbox".into(),
            pinned: false,
            permanent_pin: false,
        });
        let sweep = sweep_startup_welcome(&mixed, true, true);
        assert_eq!(sweep.close, vec![1, 2, 3, 4, 5]);
        assert!(!sweep.open_replacement);
        assert!(sweep_startup_welcome(&tabs, true, false).close.is_empty());
        assert!(!should_close_startup_welcome(
            "https://www.mrfdev.com/enhancer-for-youtube",
            false,
            true,
            true,
            false,
            false,
            true
        ));
        assert!(!should_close_startup_welcome("http://127.0.0.1:47331/", false, true, true, false, false, false));
        assert!(should_close_startup_welcome(
            "chrome-extension://abc/welcome.html",
            true,
            true,
            true,
            false,
            false,
            false
        ));
        assert!(!should_close_startup_welcome("https://example.com/", false, true, true, false, false, false));
        assert!(!should_close_startup_welcome(
            "chrome-extension://abc/welcome.html",
            false,
            false,
            true,
            false,
            false,
            false
        ));
        let dir = crate::util::test_dir("shield");
        let written = write_extension(&dir, 47331).unwrap();
        let manifest = fs::read_to_string(written.join("manifest.json")).unwrap();
        assert!(manifest.contains("Doogle Pro Privacy Shield"));
        assert!(manifest.contains("cookies"));
        let content = fs::read_to_string(written.join("content.js")).unwrap();
        assert!(content.contains("onetrust"));
        assert!(content.contains("reject all"));
        assert!(content.contains("runs > 6"));
        assert!(!content.contains("document.documentElement"));
        assert!(manifest.contains("newtab.html"));
        let newtab = fs::read_to_string(written.join("newtab.html")).unwrap();
        let newtab_script = newtab_script_name(crate::VERSION);
        assert!(newtab.contains(&format!(
            r#"<form id="search" action="http://127.0.0.1:47331/search" method="get">"#
        )));
        assert!(newtab.contains(r#"name="q""#));
        assert!(newtab.contains(&format!(r#"<script src="{newtab_script}"></script>"#)));
        assert!(newtab.contains(r#"data-port="47331""#));
        assert!(!newtab.contains("<script>"));
        assert!(newtab.contains("data:image/png;base64,"));
        assert!(newtab.contains(crate::VERSION));
        assert!(newtab.contains(
            r#"<a class="pill" id="update" href="http://127.0.0.1:47331/#about">Check for Updates</a>"#
        ));
        assert!(!newtab.contains(r#"id="update" href="http://127.0.0.1:47331/" style="display:none""#));
        let newtab_js = fs::read_to_string(written.join(&newtab_script)).unwrap();
        assert!(newtab_js.contains("/search?q="));
        assert!(newtab_js.contains("document.body.dataset.port"));
        assert!(newtab_js.contains("/api/speed-dial"));
        assert!(newtab_js.contains("/api/theme/live"));
        assert!(newtab_js.contains("/api/updates/live"));
        assert!(newtab_js.contains("Update available"));
        assert!(newtab_js.contains("var(--accent)"));
        assert!(written.join(&newtab_script).is_file());
        assert!(!written.join("newtab.js").exists());
        let worker_name = service_worker_name(crate::VERSION);
        let background = fs::read_to_string(written.join(&worker_name)).unwrap();
        assert!(background.contains("pinned: true"));
        assert!(background.contains("8000"));
        assert!(background.contains("sweepWelcome"));
        assert!(background.contains("1500"));
        assert!(background.contains("veepn.org"));
        assert!(background.contains("browser-guard"));
        assert!(background.contains("chrome.alarms"));
        assert!(background.contains("catch (err)"));
        let manifest_value: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        let search = &manifest_value["chrome_settings_overrides"]["search_provider"];
        assert_eq!(search["name"], "Doogle Search");
        assert_eq!(search["keyword"], "doogle");
        assert_eq!(
            search["search_url"],
            "http://127.0.0.1:47331/search?q={searchTerms}"
        );
        assert_eq!(search["favicon_url"], "http://127.0.0.1:47331/favicon.ico");
        assert_eq!(search["encoding"], "UTF-8");
        assert_eq!(search["is_default"], true);
        let numeric = manifest_value["version"].as_str().unwrap();
        assert_eq!(numeric, crate::version::chromium_extension_version(crate::VERSION));
        assert_eq!(manifest_value["version_name"].as_str(), Some(crate::VERSION));
        let worker = service_worker_name(crate::VERSION);
        assert_eq!(worker, format!("background-{}.js", crate::VERSION));
        assert_eq!(service_worker_name("1.0.3-rc3"), "background-1.0.3-rc3.js");
        assert_eq!(service_worker_name("1.0.3-rc4"), "background-1.0.3-rc4.js");
        assert_eq!(service_worker_name("1.0.3"), "background-1.0.3.js");
        assert_eq!(
            manifest_value["background"]["service_worker"].as_str(),
            Some(worker.as_str())
        );
        assert!(written.join(&worker).is_file());
        assert!(!written.join("background.js").exists());
        assert!(background.contains("catch (err)"));
        assert!(numeric.split('.').all(|part| part.chars().all(|ch| ch.is_ascii_digit())));
        assert_ne!(numeric, "1.0.0");
        let popup = fs::read_to_string(written.join("popup.html")).unwrap();
        assert!(popup.contains("About Doogle Pro"));
        assert!(popup.contains(r#"<script src="popup.js"></script>"#));
        assert!(popup.contains("Check for updates"));
        assert!(popup.contains("Open Control Center"));
        assert!(popup.contains("Download and install update"));
        let popup_js = fs::read_to_string(written.join("popup.js")).unwrap();
        assert!(popup_js.contains("/api/updates/check"));
        assert!(popup_js.contains("/api/updates/install"));
        assert!(popup_js.contains("/api/updates/live"));
        assert!(popup_js.contains("/#about"));
        assert!(extension_html_csp_violations(&newtab).is_empty());
        assert!(extension_html_csp_violations(&popup).is_empty());
        for entry in fs::read_dir(&written).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".html") {
                let html = fs::read_to_string(entry.path()).unwrap();
                assert!(
                    extension_html_csp_violations(&html).is_empty(),
                    "{name} has Manifest V3 CSP violations: {:?}",
                    extension_html_csp_violations(&html)
                );
            }
        }
        assert_eq!(
            extension_html_csp_violations("<script>alert(1)</script>"),
            vec!["inline script".to_string()]
        );
        assert!(extension_html_csp_violations(r#"<button onclick="go()">"#)
            .iter()
            .any(|item| item.contains("onclick=")));
        assert!(extension_html_csp_violations(r#"<script src="newtab.js"></script>"#).is_empty());
    }
}
