//! Beta feedback bundles. Personal paths, private URLs, and email addresses
//! are removed. History, bookmarks, and downloads are not included.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use zip::write::FileOptions;
use zip::CompressionMethod;
use zip::ZipWriter;

use crate::privacy::hardened_switches;

#[derive(Debug, Clone)]
pub struct DiagnosticInput {
    pub app_version: String,
    pub channel: String,
    pub engine_version: Option<String>,
    pub pending_engine: Option<String>,
    pub previous_engine: Option<String>,
    pub theme: String,
    pub searxng_configured: bool,
    pub searxng_reachable: Option<bool>,
    pub effective_search: String,
    pub ublock_enabled: bool,
    pub ublock_installed: bool,
    pub hardware_acceleration: bool,
    pub bookmark_bar: bool,
    pub profile: String,
    pub app_update_configured: bool,
    pub app_update_version: Option<String>,
    pub last_engine_failure: Option<String>,
    pub brave_extensions_listed: Option<usize>,
    pub note: String,
}

pub fn redact_personal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut boundary = true;
    while !rest.is_empty() {
        if boundary {
            if let Some((consumed, replacement)) = take_sensitive(rest) {
                out.push_str(replacement);
                rest = &rest[consumed..];
                boundary = rest.starts_with(char::is_whitespace);
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
        boundary = ch.is_whitespace();
    }
    out
}

fn take_sensitive(text: &str) -> Option<(usize, &'static str)> {
    if starts_with_drive_path(text) || starts_with_unc(text) || starts_with_home(text) {
        return Some((consume_token(text), "[path]"));
    }
    if let Some(len) = url_len_if_private(text) {
        return Some((len, "[url]"));
    }
    if let Some(len) = email_len(text) {
        return Some((len, "[email]"));
    }
    None
}

fn consume_token(text: &str) -> usize {
    text.find(char::is_whitespace).unwrap_or(text.len())
}

fn starts_with_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn starts_with_unc(text: &str) -> bool {
    // Only Windows UNC. A leading "//" also appears inside https:// URLs.
    text.starts_with("\\\\")
}

fn starts_with_home(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("/home/") || lower.starts_with("/users/") || lower.starts_with("~/")
}

fn url_len_if_private(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    let len = consume_token(text);
    let url = &text[..len];
    let host = url
        .split_once("://")?
        .1
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    let host = host.split('@').next_back().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    if is_private_host(host) {
        Some(len)
    } else {
        None
    }
}

fn is_private_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".home")
        || host.ends_with(".home.arpa")
        || host.ends_with(".internal")
    {
        return true;
    }
    let octets: Vec<&str> = host.split('.').collect();
    if octets.len() != 4
        || !octets
            .iter()
            .all(|part| part.chars().all(|ch| ch.is_ascii_digit()))
    {
        return false;
    }
    let nums: Vec<u32> = octets.iter().filter_map(|part| part.parse().ok()).collect();
    if nums.len() != 4 || nums.iter().any(|num| *num > 255) {
        return false;
    }
    nums[0] == 10
        || (nums[0] == 192 && nums[1] == 168)
        || (nums[0] == 172 && (16..=31).contains(&nums[1]))
        || (nums[0] == 169 && nums[1] == 254)
}

fn email_len(text: &str) -> Option<usize> {
    let len = consume_token(text);
    let mut token = &text[..len];
    while token.ends_with(['.', ',', ';', ':']) {
        token = &token[..token.len() - 1];
    }
    if token.is_empty() {
        return None;
    }
    let (local, host) = token.split_once('@')?;
    if local.is_empty() || !host.contains('.') || host.starts_with('.') || host.ends_with('.') {
        return None;
    }
    if !token
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '%' | '+' | '-' | '@'))
    {
        return None;
    }
    Some(token.len())
}

pub fn report_json(input: &DiagnosticInput) -> Value {
    json!({
        "product": "Doogle Pro",
        "app_version": input.app_version,
        "channel": input.channel,
        "engine_version": input.engine_version,
        "pending_engine": input.pending_engine,
        "previous_engine": input.previous_engine,
        "theme": input.theme,
        "searxng_configured": input.searxng_configured,
        "searxng_reachable": input.searxng_reachable,
        "effective_search": input.effective_search,
        "ublock_enabled": input.ublock_enabled,
        "ublock_installed": input.ublock_installed,
        "hardware_acceleration": input.hardware_acceleration,
        "bookmark_bar": input.bookmark_bar,
        "profile": input.profile,
        "app_update_configured": input.app_update_configured,
        "app_update_version": input.app_update_version,
        "last_engine_failure": input.last_engine_failure.as_deref().map(redact_personal),
        "brave_extensions_listed": input.brave_extensions_listed,
        "launch_switches": hardened_switches(input.hardware_acceleration),
        "note": redact_personal(&input.note),
        "omitted": ["history", "bookmarks", "downloads", "cookies", "profile paths"]
    })
}

pub fn bundle_readme() -> &'static str {
    "Doogle Pro beta diagnostics\r\n\
     \r\n\
     This zip is safe to send back to the person who shared Doogle Pro with you.\r\n\
     Personal paths, private-network URLs, and email addresses are redacted.\r\n\
     History, bookmarks, downloads, and cookies are not included.\r\n\
     report.json has the Doogle Pro version, the Ungoogled Chromium version,\r\n\
     the theme, whether a SearXNG URL is configured (not the URL itself),\r\n\
     and the note from the feedback box.\r\n"
}

pub fn write_bundle(dest_zip: &Path, input: &DiagnosticInput) -> Result<(), String> {
    if let Some(parent) = dest_zip.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let file = File::create(dest_zip).map_err(|err| err.to_string())?;
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default().compression_method(CompressionMethod::Deflated);
    let report =
        serde_json::to_string_pretty(&report_json(input)).map_err(|err| err.to_string())?;
    zip.start_file("report.json", options)
        .map_err(|err| err.to_string())?;
    zip.write_all(report.as_bytes())
        .map_err(|err| err.to_string())?;
    zip.start_file("README.txt", options)
        .map_err(|err| err.to_string())?;
    zip.write_all(bundle_readme().as_bytes())
        .map_err(|err| err.to_string())?;
    zip.finish().map_err(|err| err.to_string())?;
    Ok(())
}

pub fn feedback_file_name(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format!("doogle-pro-feedback-{secs}.zip")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn redacts_paths_emails_and_private_urls_only() {
        let text = redact_personal(
            "Crash at C:\\Users\\Dave\\AppData\\DooglePro and /home/dean/.config/DooglePro. \
             SearXNG http://192.168.1.20:8080/search failed. Mail dave@example.com. \
             Public https://duckduckgo.com/?q=rust still works.",
        );
        assert!(!text.contains("Dave"));
        assert!(!text.contains("/home/dean"));
        assert!(!text.contains("192.168.1.20"));
        assert!(!text.contains("dave@example.com"));
        assert!(text.contains("[path]"));
        assert!(text.contains("[url]"));
        assert!(text.contains("[email]"));
        assert!(
            text.contains("https://duckduckgo.com/?q=rust"),
            "redacted text was: {text}"
        );
    }

    #[test]
    fn bundle_has_versions_and_no_personal_paths() {
        let dir = crate::util::test_dir("diagnostics");
        let dest = dir.join("feedback.zip");
        let input = DiagnosticInput {
            app_version: "1.0.0".into(),
            channel: "beta".into(),
            engine_version: Some("159.0.8154.58-1.1".into()),
            pending_engine: None,
            previous_engine: None,
            theme: "bob-hud-dark".into(),
            searxng_configured: true,
            searxng_reachable: Some(false),
            effective_search: "duckduckgo".into(),
            ublock_enabled: true,
            ublock_installed: false,
            hardware_acceleration: true,
            bookmark_bar: true,
            profile: "Default".into(),
            app_update_configured: false,
            app_update_version: None,
            last_engine_failure: Some("could not start C:\\Users\\Dean\\chrome.exe".into()),
            brave_extensions_listed: Some(2),
            note: "See /Users/dave/Desktop/shot.png".into(),
        };
        write_bundle(&dest, &input).unwrap();
        let mut archive = ZipArchive::new(File::open(&dest).unwrap()).unwrap();
        let mut report = String::new();
        archive
            .by_name("report.json")
            .unwrap()
            .read_to_string(&mut report)
            .unwrap();
        assert!(report.contains("1.0.0"));
        assert!(report.contains("159.0.8154.58-1.1"));
        assert!(report.contains("--disable-sync"));
        assert!(report.contains("searxng_configured"));
        assert!(!report.contains("http://"));
        assert!(!report.contains("C:\\\\Users"));
        assert!(!report.contains("/Users/dave"));
        assert!(report.contains("[path]"));
        let mut readme = String::new();
        archive
            .by_name("README.txt")
            .unwrap()
            .read_to_string(&mut readme)
            .unwrap();
        assert!(readme.to_ascii_lowercase().contains("redact"));
        assert!(readme.to_ascii_lowercase().contains("history"));
    }
}
