//! Local control center. It binds to 127.0.0.1 only and answers the Chromium
//! address bar through `/search`, which picks SearXNG or DuckDuckGo per query.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};

use crate::blocking::{install_ublock, installed_ublock_dir};
use crate::brave::{self, BraveImportReport};
use crate::checksum::hex_encode;
use crate::diagnostics::{self, DiagnosticInput};
use crate::engine;
use crate::fetch::Fetcher;
use crate::guide::{extension_guide, shortcuts};
use crate::paths::{resolve_download_dir, Layout};
use crate::migrate;
use crate::search::{self, ProbeCache, SearchEngine};
use crate::settings::{sanitize_profile_name, Settings};
use crate::themes::{self, builtin_themes};
use crate::updates::{self, UpdateReport};
use crate::{CHANNEL, VERSION};

const PAGE: &str = include_str!("../assets/control.html");
const WELCOME: &str = include_str!("../assets/welcome.html");

pub struct ControlCenter {
    pub layout: Layout,
    pub token: String,
    pub settings: Settings,
    pub fetcher: Box<dyn Fetcher>,
    pub probe_cache: Option<ProbeCache>,
    pub brave_root: Option<PathBuf>,
    pub chrome_root: Option<PathBuf>,
    pub brave_listed: Option<usize>,
    pub last_report: Option<UpdateReport>,
    pub toolbar_note: String,
    pub progress: Arc<Mutex<crate::updates::UpdateJob>>,
}

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    pub extra: Vec<(String, String)>,
}

impl Response {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body: serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec()),
            extra: Vec::new(),
        }
    }

    fn html(body: String) -> Self {
        Self {
            status: 200,
            content_type: "text/html; charset=utf-8",
            body: body.into_bytes(),
            extra: Vec::new(),
        }
    }

    fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            content_type: "text/plain; charset=utf-8",
            body: b"redirect".to_vec(),
            extra: vec![("Location".into(), location.into())],
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            302 => "Found",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            _ => "Error",
        };
        let mut head = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n",
            self.status,
            self.content_type,
            self.body.len()
        );
        for (name, value) in &self.extra {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }
}

pub fn new_token() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_err() {
        bytes.copy_from_slice(b"doogle-pro-token!");
    }
    hex_encode(&bytes)
}

pub fn host_is_loopback(host: &str) -> bool {
    let host = host.trim();
    if host.is_empty() {
        return false;
    }
    let name = host.rsplit_once(':').map(|(name, _)| name).unwrap_or(host);
    let name = name.trim_start_matches('[').trim_end_matches(']');
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1"
}

pub fn parse_request(buffer: &[u8]) -> Result<Request, String> {
    let header_end = find_subsequence(buffer, b"\r\n\r\n")
        .ok_or_else(|| "incomplete HTTP request".to_string())?;
    let head = std::str::from_utf8(&buffer[..header_end])
        .map_err(|_| "request headers are not UTF-8".to_string())?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split(' ');
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if method.is_empty() || !path.starts_with('/') {
        return Err("malformed request line".into());
    }
    let mut headers = Vec::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let length = header_value(&headers, "content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if length > 1_000_000 {
        return Err("request body is too large".into());
    }
    let body_start = header_end + 4;
    if buffer.len() < body_start + length {
        return Err("incomplete HTTP body".into());
    }
    Ok(Request {
        method,
        path: path.to_string(),
        query: query.to_string(),
        headers,
        body: buffer[body_start..body_start + length].to_vec(),
    })
}

fn render_page(template: &str, token: &str) -> String {
    template
        .replace("__DOOGLE_TOKEN__", token)
        .replace("__DOOGLE_ICON__", crate::icon::mascot_data_uri())
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

impl ControlCenter {
    pub fn handle(&mut self, request: &Request, host_ok: bool) -> Response {
        if request.path == "/api/health" && request.method == "GET" {
            return Response::json(
                200,
                json!({"ok": true, "name": "doogle-pro", "version": VERSION}),
            );
        }
        if !host_ok {
            return Response::json(
                403,
                json!({"ok": false, "error": "Doogle Pro only answers on localhost"}),
            );
        }
        if request.path == "/search" && request.method == "GET" {
            let query = query_param(&request.query, "q").unwrap_or_default();
            let query = query.chars().take(2000).collect::<String>();
            let location = self.search_location(&query);
            return Response::redirect(&location);
        }
        if request.path == "/favicon.ico" && request.method == "GET" {
            return Response {
                status: 200,
                content_type: "image/x-icon",
                body: crate::icon::build_ico(),
                extra: Vec::new(),
            };
        }
        if request.path == "/" && request.method == "GET" {
            return Response::html(render_page(PAGE, &self.token));
        }
        if request.path == "/welcome" && request.method == "GET" {
            return Response::html(render_page(WELCOME, &self.token));
        }
        if request.path == "/upgrade" && request.method == "GET" {
            return Response::html(render_page(include_str!("../assets/upgrade.html"), &self.token));
        }
        if request.path == "/api/theme/live" && request.method == "GET" {
            return self.theme_live_response();
        }
        if request.path == "/api/theme/engine" && request.method == "POST" {
            return self.post_theme_engine(request);
        }
        if request.path == "/api/privacy/allowlist" && request.method == "GET" {
            return self.allowlist_response();
        }
        if request.path == "/api/pins" && request.method == "GET" {
            return self.pins_response();
        }
        if request.path == "/api/speed-dial" && request.method == "GET" {
            return self.speed_dial_response();
        }
        if request.path == "/api/about" && request.method == "GET" {
            let state = crate::engine::load_state(&self.layout.engine_root()).unwrap_or_default();
            let mut response = Response::json(200, json!({
                "ok": true,
                "app": {"version": VERSION, "channel": CHANNEL},
                "engine": {"current": state.current_version, "label": crate::engine::chromium_label(state.current_version.as_deref())},
                "releases": "https://github.com/DeanBP1225/Doogle-Pro/releases"
            }));
            response.extra.push(("Access-Control-Allow-Origin".into(), "*".into()));
            return response;
        }
        if request.path == "/api/updates/live" && request.method == "GET" {
            return self.update_live();
        }
        if request.path == "/api/updates/check" && request.method == "POST" {
            return self.post_updates();
        }
        if request.path == "/api/updates/install" && request.method == "POST" {
            return self.post_install();
        }
        if request.path == "/api/privacy/welcome-guard" && request.method == "GET" {
            return self.welcome_guard_response();
        }
        if request.path == "/api/search/live" && request.method == "GET" {
            let (choice, _) = self.resolved_search();
            let mut response = Response::json(
                200,
                json!({"ok": true, "engine": search::engine_id(choice), "label": search::engine_label(choice)}),
            );
            response.extra.push(("Access-Control-Allow-Origin".into(), "*".into()));
            return response;
        }
        if request.path == "/api/privacy/allowlist" && request.method == "POST" {
            return self.post_allowlist(request);
        }
        if request.path == "/api/pins" && request.method == "POST" {
            return self.post_pins(request);
        }
        if !request.path.starts_with("/api/") {
            return Response::json(404, json!({"ok": false, "error": "not found"}));
        }
        if header_value(&request.headers, "x-doogle-token") != Some(self.token.as_str()) {
            return Response::json(403, json!({"ok": false, "error": "missing control token"}));
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/api/status") => Response::json(200, self.status_value()),
            ("POST", "/api/settings") => self.post_settings(request),
            ("POST", "/api/theme") => self.post_theme(request),
            ("POST", "/api/onboarding/complete") => self.post_onboarding_complete(),
            ("POST", "/api/import") => self.post_import(request),
            ("GET", "/api/privacy/allowlist") => self.allowlist_response(),
            ("POST", "/api/privacy/allowlist") => self.post_allowlist(request),
            ("GET", "/api/pins") => self.pins_response(),
            ("POST", "/api/pins") => self.post_pins(request),
            ("POST", "/api/webstore") => self.post_webstore(),
            ("POST", "/api/passwords") => self.post_passwords(request),
            ("POST", "/api/passwords/csv") => self.post_password_csv(request),
            ("POST", "/api/memory") => self.post_memory(request),
            ("GET", "/api/speed-dial") => self.speed_dial_response(),
            ("POST", "/api/speed-dial") => self.post_speed_dial(request),
            ("POST", "/api/updates/check") => self.post_updates(),
            ("POST", "/api/updates/install") => self.post_install(),
            ("GET", "/api/updates/status") => self.update_status(),
            ("POST", "/api/blocking") => self.post_blocking(request),
            ("POST", "/api/brave/import") => self.post_brave(request),
            ("POST", "/api/diagnostics") => self.post_diagnostics(request),
            _ => Response::json(404, json!({"ok": false, "error": "not found"})),
        }
    }

    fn resolved_search(&mut self) -> (SearchEngine, bool) {
        let engine = search::resolve_engine(&self.settings.search_engine, &self.settings.searxng_url);
        let configured = search::normalize_searxng(&self.settings.searxng_url);
        let reachable = match (&engine, &configured) {
            (SearchEngine::Searxng, Some(url)) => self.cached_probe(url),
            _ => false,
        };
        let fallback = search::parse_engine(&self.settings.searxng_fallback)
            .unwrap_or(SearchEngine::DuckDuckGo);
        (search::choose_search(engine, fallback, reachable), reachable)
    }

    fn search_location(&mut self, query: &str) -> String {
        let (choice, _) = self.resolved_search();
        let configured = search::normalize_searxng(&self.settings.searxng_url);
        search::search_url(choice, configured.as_deref(), query)
    }

    fn cached_probe(&mut self, url: &str) -> bool {
        if let Some(cache) = &self.probe_cache {
            if cache.url == url && cache.checked.elapsed() < Duration::from_secs(30) {
                return cache.reachable;
            }
        }
        let reachable = self.fetcher.probe_http(url);
        self.probe_cache = Some(ProbeCache {
            url: url.to_string(),
            reachable,
            checked: Instant::now(),
        });
        reachable
    }

    fn status_value(&mut self) -> Value {
        let state = engine::load_state(&self.layout.engine_root()).unwrap_or_default();
        let (choice, reachable_flag) = self.resolved_search();
        let reachable = if matches!(
            search::resolve_engine(&self.settings.search_engine, &self.settings.searxng_url),
            SearchEngine::Searxng
        ) {
            Some(reachable_flag)
        } else {
            None
        };
        let download = resolve_download_dir(
            &self.settings.download_dir,
            dirs::download_dir(),
            &self.layout.root,
        );
        json!({
            "ok": true,
            "app": {"version": VERSION, "channel": CHANNEL},
            "engine": {
                "current": state.current_version.clone(),
                "label": crate::engine::chromium_label(state.current_version.as_deref()),
                "pending": state.pending.as_ref().map(|pending| pending.version.clone()),
                "previous": state.previous_version,
                "last_failure": state.last_failure,
                "last_good": state.last_good_version
            },
            "update_available": self.cached_update_available(),
            "search": {
                "searxng_url": self.settings.searxng_url,
                "engine": self.settings.search_engine,
                "fallback": self.settings.searxng_fallback,
                "effective": search::engine_id(choice),
                "label": search::engine_label(choice),
                "reachable": reachable,
                "public_default": "https://duckduckgo.com/?q={searchTerms}"
            },
            "vaultwarden_url": self.settings.vaultwarden_url,
            "github_repo": self.settings.github_repo(),
            "suppress_extension_welcome": self.settings.suppress_extension_welcome,
            "browsers": detect_browsers_json(),
            "theme": self.settings.theme,
            "onboarding_complete": self.settings.onboarding_complete,
            "keep_signed_in": self.settings.keep_signed_in,
            "password_builtin": self.settings.password_builtin,
            "password_bitwarden": self.settings.password_bitwarden,
            "password_proton": self.settings.password_proton,
            "password_default": self.settings.password_default,
            "memory_saver": self.settings.memory_saver,
            "memory_keep_awake": self.settings.memory_keep_awake,
            "speed_dial": self.settings.speed_dial,
            "setup_wizard_version": self.settings.setup_wizard_version,
            "permanent_pins": crate::shield::permanent_pin_startup_urls(&self.settings.permanent_pins),
            "toolbar_note": self.toolbar_note,
            "toolbar_explanation": themes::toolbar_theme_explanation(),
            "themes": builtin_themes().iter().map(themes::theme_live_json).collect::<Vec<_>>(),
            "downloads": {
                "configured": self.settings.download_dir,
                "effective": download.display().to_string(),
                "ask": self.settings.ask_where_to_save
            },
            "ublock": {
                "enabled": self.settings.ublock_enabled,
                "installed": installed_ublock_dir(&self.layout.extensions_root()).is_some()
            },
            "clear_feed": self.settings.clear_feed,
            "hardware_acceleration": self.settings.hardware_acceleration,
            "bookmark_bar": self.settings.show_bookmark_bar,
            "profile": self.settings.profile_directory,
            "local_port": self.settings.loopback_port(),
            "app_update_manifest_url": self.settings.app_update_manifest_url,
            "updates": self.last_report.as_ref().map(updates::update_report_json).unwrap_or_else(|| json!({
                "engine": {"state": if state.current_version.is_some() {"installed"} else {"missing"}},
                "app": {"state": if self.settings.app_update_manifest_url.trim().is_empty() {"not_configured"} else {"unknown"}}
            })),
            "guide": extension_guide().iter().map(|step| json!({"title": step.title, "body": step.body})).collect::<Vec<_>>(),
            "shortcuts": shortcuts().iter().map(|item| json!({"keys": item.keys, "action": item.action})).collect::<Vec<_>>()
        })
    }

    fn post_settings(&mut self, request: &Request) -> Response {
        let body = match json_body(request) {
            Ok(body) => body,
            Err(err) => return Response::json(400, json!({"ok": false, "error": err})),
        };
        if let Some(url) = body.get("searxng_url").and_then(Value::as_str) {
            if !url.trim().is_empty() && search::normalize_searxng(url).is_none() {
                return Response::json(
                    400,
                    json!({"ok": false, "error": "Your SearXNG URL must be an http or https URL"}),
                );
            }
            self.settings.searxng_url = url.trim().to_string();
            self.probe_cache = None;
        }
        if let Some(engine) = body.get("search_engine").and_then(Value::as_str) {
            if search::parse_engine(engine).is_none() && !engine.trim().is_empty() {
                return Response::json(400, json!({"ok": false, "error": "unknown search engine"}));
            }
            self.settings.search_engine = engine.trim().to_string();
            self.probe_cache = None;
        }
        if let Some(fallback) = body.get("searxng_fallback").and_then(Value::as_str) {
            if matches!(fallback, "duckduckgo" | "brave") {
                self.settings.searxng_fallback = fallback.to_string();
            }
        }
        if let Some(url) = body.get("vaultwarden_url").and_then(Value::as_str) {
            self.settings.vaultwarden_url = url.trim().to_string();
        }
        if let Some(repo) = body.get("github_repo").and_then(Value::as_str) {
            let repo = repo.trim();
            if repo.is_empty() {
                self.settings.github_repo = crate::settings::DEFAULT_GITHUB_REPO.to_string();
            } else if crate::releases::github_latest_api(repo).is_err() {
                return Response::json(
                    400,
                    json!({"ok": false, "error": "GitHub repository must look like owner/name"}),
                );
            } else {
                self.settings.github_repo = repo.to_string();
            }
        }
        if let Some(value) = body.get("suppress_extension_welcome").and_then(Value::as_bool) {
            self.settings.suppress_extension_welcome = value;
        }
        if let Some(value) = body.get("clear_feed").and_then(Value::as_bool) {
            self.settings.clear_feed = value;
        }
        if let Some(dir) = body.get("download_dir").and_then(Value::as_str) {
            self.settings.download_dir = dir.trim().to_string();
        }
        if let Some(value) = body.get("ask_where_to_save").and_then(Value::as_bool) {
            self.settings.ask_where_to_save = value;
        }
        if let Some(value) = body.get("hardware_acceleration").and_then(Value::as_bool) {
            self.settings.hardware_acceleration = value;
        }
        if let Some(value) = body.get("show_bookmark_bar").and_then(Value::as_bool) {
            self.settings.show_bookmark_bar = value;
        }
        if let Some(profile) = body.get("profile_directory").and_then(Value::as_str) {
            match sanitize_profile_name(profile) {
                Ok(name) => self.settings.profile_directory = name,
                Err(err) => return Response::json(400, json!({"ok": false, "error": err})),
            }
        }
        if let Some(url) = body.get("app_update_manifest_url").and_then(Value::as_str) {
            let url = url.trim();
            if !url.is_empty() && search::normalize_searxng(url).is_none() {
                return Response::json(
                    400,
                    json!({"ok": false, "error": "manifest URL must be an http or https URL"}),
                );
            }
            self.settings.app_update_manifest_url = url.to_string();
        }
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        Response::json(200, json!({"ok": true, "restart_required": true}))
    }

    fn post_theme(&mut self, request: &Request) -> Response {
        let body = match json_body(request) {
            Ok(body) => body,
            Err(err) => return Response::json(400, json!({"ok": false, "error": err})),
        };
        let id = body.get("id").and_then(Value::as_str).unwrap_or("");
        if themes::parse_theme_id(id).is_none() {
            return Response::json(400, json!({"ok": false, "error": "unknown theme"}));
        }
        self.settings.theme = id.to_string();
        self.toolbar_note.clear();
        if let Err(err) = themes::install_builtin_themes(&self.layout.themes_root()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        let theme = themes::theme_by_id(themes::parse_theme_id(id).expect("checked"));
        let mut body = themes::theme_live_json(theme);
        body["ok"] = json!(true);
        body["live"] = json!(true);
        body["toolbar_explanation"] = json!(themes::toolbar_theme_explanation());
        Response::json(200, body)
    }

    fn theme_live_response(&self) -> Response {
        let theme = themes::parse_theme_id(&self.settings.theme)
            .map(themes::theme_by_id)
            .unwrap_or_else(|| themes::theme_by_id(themes::ThemeId::BobHudDark));
        let mut body = themes::theme_live_json(theme);
        body["ok"] = json!(true);
        body["toolbar_note"] = json!(self.toolbar_note);
        body["explanation"] = json!(themes::toolbar_theme_explanation());
        let mut response = Response::json(200, body);
        response
            .extra
            .push(("Access-Control-Allow-Origin".into(), "*".into()));
        response
    }

    fn post_theme_engine(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        let applied = body
            .get("applied")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let detail = body
            .get("detail")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(400)
            .collect::<String>();
        self.toolbar_note = if detail.is_empty() {
            if applied {
                "Chromium accepted the toolbar theme.".into()
            } else {
                "Chromium has not confirmed the toolbar theme yet.".into()
            }
        } else {
            detail
        };
        let mut response = Response::json(200, json!({"ok": true, "applied": applied}));
        response
            .extra
            .push(("Access-Control-Allow-Origin".into(), "*".into()));
        response
    }

    fn import_detected(&mut self, body: &Value) -> Response {
        let local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
        let roaming = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        let ids = if body.get("all_detected").and_then(Value::as_bool) == Some(true) {
            migrate::detect_installed(&local, &roaming)
                .into_iter()
                .map(|browser| browser.id)
                .collect::<Vec<_>>()
        } else {
            body.get("browsers")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        let report = migrate::migrate_browsers(
            &ids,
            &local,
            &roaming,
            &self.layout.extensions_root(),
            &self.layout.profile_dir(&self.settings.profile_directory),
        );
        Response::json(
            200,
            json!({
                "ok": true,
                "message": report.lines.join(" "),
                "bookmarks_added": report.bookmarks_added,
                "copied_extensions": report.extensions_copied,
                "settings_files": report.settings_files,
                "locks_skipped": report.locks_skipped,
                "lines": report.lines
            }),
        )
    }

    fn post_password_csv(&self, request: &Request) -> Response {
        if request.body.is_empty() {
            return Response::json(400, json!({"ok": false, "error": "the CSV was empty"}));
        }
        match migrate::store_password_csv(
            &self.layout.profile_dir(&self.settings.profile_directory),
            &request.body,
        ) {
            Ok(path) => Response::json(200, json!({
                "ok": true,
                "path": path.display().to_string(),
                "message": "Saved the password CSV in the Doogle Pro profile. Windows keeps another browser's built-in passwords inside that browser. Bitwarden and Vaultwarden sync on their own once the extension settings were copied. In Doogle Pro, open the password manager and choose Import to load this CSV."
            })),
            Err(err) => Response::json(500, json!({"ok": false, "error": err})),
        }
    }

    fn post_onboarding_complete(&mut self) -> Response {
        self.settings.onboarding_complete = true;
        self.settings.setup_wizard_version = crate::settings::SETUP_WIZARD_VERSION;
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        Response::json(200, json!({"ok": true}))
    }

    fn post_import(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        if body.get("all_detected").and_then(Value::as_bool) == Some(true)
            || body.get("browsers").and_then(Value::as_array).is_some()
        {
            return self.import_detected(&body);
        }
        let source = body
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("brave");
        let profile = body
            .get("profile")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let root = match source {
            "brave" => brave::brave_user_data_dir(self.brave_root.as_deref()),
            "chrome" => brave::chrome_user_data_dir(self.chrome_root.as_deref()),
            _ => {
                return Response::json(
                    400,
                    json!({"ok": false, "error": "source must be brave or chrome"}),
                )
            }
        };
        let chosen = profile.unwrap_or("Default");
        let profile_path = if root.join(chosen).is_dir() {
            root.join(chosen)
        } else {
            root.join("Default")
        };
        let copied = if profile_path.is_dir() {
            brave::copy_user_extensions_named(
                &profile_path,
                &self.layout.extensions_root(),
                source,
            )
        } else {
            brave::CopyReport {
                copied: Vec::new(),
                skipped: Vec::new(),
            }
        };
        let dest_profile = self.layout.profile_dir(&self.settings.profile_directory);
        let mut settings_files = 0;
        let mut locks = 0;
        for extension in &copied.copied {
            let copy = migrate::copy_extension_settings(&profile_path, &extension.id, &dest_profile);
            settings_files += copy.files;
            locks += copy.locks_skipped;
        }
        match brave::import_brave(
            &root,
            profile,
            &self.layout.profile_dir(&self.settings.profile_directory),
        ) {
            Ok(report) => {
                self.brave_listed = Some(report.extensions.listed.len());
                let mut body = brave_response(&report);
                body["copied_extensions"] = json!(copied.copied.len());
                if let Some(message) = body.get_mut("message") {
                    *message = json!(format!(
                        "{} Copied {} extension(s) and {} setting file(s), skipping {} lock file(s). They load on the next start. Bitwarden keeps its Vaultwarden server when its extension settings were copied. Built-in browser passwords stay in the other browser; export a CSV and use Import passwords CSV here.",
                        message.as_str().unwrap_or("Import finished."),
                        copied.copied.len(),
                        settings_files,
                        locks
                    ));
                }
                Response::json(200, body)
            }
            Err(err) => Response::json(400, json!({"ok": false, "error": err})),
        }
    }

    fn post_updates(&mut self) -> Response {
        let report =
            updates::check_for_updates(&self.layout, &self.settings, self.fetcher.as_ref());
        let summary = updates::format_update_report(&report);
        self.last_report = Some(report);
        let mut body = json!({"ok": true, "summary": summary, "current_version": VERSION, "update_available": false});
        let repo = self.settings.github_repo().to_string();
        if !repo.is_empty() {
            match crate::updates::load_setup_release(&repo, VERSION, self.fetcher.as_ref())
            {
                Ok(release) => {
                    let view = updates::github_release_view(VERSION, &release);
                    let _ = crate::util::write_json(
                        &self.layout.updates_root().join("github-latest.json"),
                        &view,
                    );
                    if let Some(object) = body.as_object_mut() {
                        if let Some(extra) = view.as_object() {
                            for (key, value) in extra {
                                object.insert(key.clone(), value.clone());
                            }
                        }
                    }
                }
                Err(err) => {
                    body["github_error"] = json!(err);
                }
            }
        }
        Response::json(200, body)
    }

    fn post_install(&mut self) -> Response {
        let repo = self.settings.github_repo().to_string();
        if repo.is_empty() {
            return Response::json(
                400,
                json!({"ok": false, "error": "Set the GitHub repository first, like owner/name."}),
            );
        }
        let release = match crate::updates::load_setup_release(&repo, VERSION, self.fetcher.as_ref()) {
            Ok(release) => release,
            Err(err) => return Response::json(400, json!({"ok": false, "error": err})),
        };
        if release.download_url.is_empty() {
            return Response::json(400, json!({"ok": false, "error": "the release has no installer download"}));
        }
        {
            let mut job = self.progress.lock().unwrap_or_else(|err| err.into_inner());
            if job.phase == "downloading" || job.phase == "verifying" {
                return Response::json(200, json!({"ok": true, "started": false, "message": "A download is already running."}));
            }
            *job = crate::updates::UpdateJob {
                phase: "downloading".into(),
                received: 0,
                total: 0,
                message: "Contacting GitHub".into(),
            };
        }
        let progress = Arc::clone(&self.progress);
        let updates = self.layout.updates_root();
        thread::spawn(move || install_from_github(progress, updates, release));
        Response::json(200, json!({"ok": true, "started": true}))
    }

    fn update_status(&self) -> Response {
        let job = self.progress.lock().unwrap_or_else(|err| err.into_inner()).clone();
        Response::json(200, json!({
            "ok": true,
            "phase": job.phase,
            "received": job.received,
            "total": job.total,
            "message": job.message
        }))
    }

    fn cached_update_available(&self) -> bool {
        let path = self.layout.updates_root().join("github-latest.json");
        crate::util::read_json_or_empty(&path)
            .ok()
            .and_then(|value| value.get("update_available").and_then(Value::as_bool))
            .unwrap_or(false)
    }

    fn update_live(&self) -> Response {
        let path = self.layout.updates_root().join("github-latest.json");
        let mut value = crate::util::read_json_or_empty(&path).unwrap_or(json!({}));
        if value.get("update_available").is_none() {
            value = json!({"ok": true, "update_available": false, "current_version": VERSION});
        }
        let mut response = Response::json(200, value);
        response.extra.push(("Access-Control-Allow-Origin".into(), "*".into()));
        response
    }

    fn welcome_guard_response(&self) -> Response {
        let mut response = Response::json(
            200,
            json!({"ok": true, "enabled": self.settings.suppress_extension_welcome}),
        );
        response.extra.push(("Access-Control-Allow-Origin".into(), "*".into()));
        response
    }

    fn post_blocking(&mut self, request: &Request) -> Response {
        let body = match json_body(request) {
            Ok(body) => body,
            Err(err) => return Response::json(400, json!({"ok": false, "error": err})),
        };
        let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        self.settings.ublock_enabled = enabled;
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        if !enabled {
            return Response::json(
                200,
                json!({"ok": true, "message": "uBlock Origin will not load on the next start."}),
            );
        }
        match install_ublock(&self.layout, self.fetcher.as_ref()) {
            Ok(version) => Response::json(
                200,
                json!({
                    "ok": true,
                    "message": format!("uBlock Origin {version} is installed. It loads the next time Chromium starts.")
                }),
            ),
            Err(err) => Response::json(502, json!({"ok": false, "error": err})),
        }
    }

    fn allowlist_response(&self) -> Response {
        let mut response = Response::json(
            200,
            json!({"ok": true, "hosts": self.settings.keep_signed_in}),
        );
        response
            .extra
            .push(("Access-Control-Allow-Origin".into(), "*".into()));
        response
    }

    fn pins_response(&self) -> Response {
        let mut response = Response::json(
            200,
            json!({"ok": true, "urls": crate::shield::permanent_pin_startup_urls(&self.settings.permanent_pins)}),
        );
        response
            .extra
            .push(("Access-Control-Allow-Origin".into(), "*".into()));
        response
    }

    fn post_allowlist(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        if let Some(host) = body.get("add").and_then(Value::as_str) {
            let host = crate::shield::registrable_site(host);
            if !host.is_empty()
                && !self
                    .settings
                    .keep_signed_in
                    .iter()
                    .any(|item| item == &host)
            {
                self.settings.keep_signed_in.push(host);
            }
        }
        if let Some(host) = body.get("remove").and_then(Value::as_str) {
            let host = crate::shield::registrable_site(host);
            self.settings.keep_signed_in.retain(|item| item != &host);
        }
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        self.allowlist_response()
    }

    fn post_pins(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        if let Some(url) = body.get("add").and_then(Value::as_str) {
            if let Some(url) = crate::shield::normalize_pin_url(url) {
                if !self.settings.permanent_pins.iter().any(|item| item == &url) {
                    self.settings.permanent_pins.push(url);
                }
            }
        }
        if let Some(url) = body.get("remove").and_then(Value::as_str) {
            if let Some(url) = crate::shield::normalize_pin_url(url) {
                self.settings.permanent_pins.retain(|item| item != &url);
            }
        }
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        self.pins_response()
    }

    fn speed_dial_response(&self) -> Response {
        let mut response = Response::json(
            200,
            json!({"ok": true, "tiles": self.settings.speed_dial}),
        );
        response
            .extra
            .push(("Access-Control-Allow-Origin".into(), "*".into()));
        response
    }

    fn post_passwords(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        if let Some(value) = body.get("builtin").and_then(Value::as_bool) {
            self.settings.password_builtin = value;
        }
        if let Some(value) = body.get("bitwarden").and_then(Value::as_bool) {
            self.settings.password_bitwarden = value;
        }
        if let Some(value) = body.get("proton").and_then(Value::as_bool) {
            self.settings.password_proton = value;
        }
        if let Some(url) = body.get("vaultwarden_url").and_then(Value::as_str) {
            self.settings.vaultwarden_url = url.trim().to_string();
            if !self.settings.vaultwarden_url.is_empty() {
                self.settings.password_bitwarden = true;
            }
        }
        if let Some(value) = body.get("default").and_then(Value::as_str) {
            if matches!(value, "builtin" | "bitwarden" | "proton") {
                self.settings.password_default = value.to_string();
            }
        }
        if self.settings.password_default == "bitwarden" {
            self.settings.password_bitwarden = true;
        }
        if self.settings.password_default == "proton" {
            self.settings.password_proton = true;
        }
        if self.settings.password_default == "builtin" {
            self.settings.password_builtin = true;
        }
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        Response::json(
            200,
            json!({
                "ok": true,
                "builtin_popups": !crate::privacy::password_manager_clash(&self.settings.password_default)
            }),
        )
    }

    fn post_memory(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        if let Some(mode) = body.get("mode").and_then(Value::as_str) {
            if matches!(mode, "off" | "balanced" | "maximum") {
                self.settings.memory_saver = mode.to_string();
            }
        }
        if let Some(host) = body.get("add").and_then(Value::as_str) {
            let host = crate::shield::registrable_site(host);
            if !host.is_empty() && !self.settings.memory_keep_awake.iter().any(|item| item == &host)
            {
                self.settings.memory_keep_awake.push(host);
            }
        }
        if let Some(host) = body.get("remove").and_then(Value::as_str) {
            let host = crate::shield::registrable_site(host);
            self.settings.memory_keep_awake.retain(|item| item != &host);
        }
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        Response::json(200, json!({"ok": true, "mode": self.settings.memory_saver}))
    }

    fn post_speed_dial(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        if let (Some(title), Some(url)) = (
            body.get("title").and_then(Value::as_str),
            body.get("url").and_then(Value::as_str),
        ) {
            if let Some(url) = crate::shield::normalize_pin_url(url) {
                self.settings.speed_dial.push(crate::settings::SpeedDial {
                    title: title.chars().take(40).collect(),
                    url,
                });
            }
        }
        if let Some(url) = body.get("remove").and_then(Value::as_str) {
            self.settings.speed_dial.retain(|tile| tile.url != url);
        }
        if let Err(err) = self.settings.save(&self.layout.settings_path()) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        self.speed_dial_response()
    }

    fn post_webstore(&mut self) -> Response {
        match crate::blocking::install_webstore(&self.layout, self.fetcher.as_ref()) {
            Ok(version) => Response::json(
                200,
                json!({"ok": true, "message": format!("Chromium Web Store helper {version} is installed and will load on the next start.")}),
            ),
            Err(err) => Response::json(502, json!({"ok": false, "error": err})),
        }
    }

    fn post_brave(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        let profile = body
            .get("profile")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let brave_root = brave::brave_user_data_dir(self.brave_root.as_deref());
        match brave::import_brave(
            &brave_root,
            profile,
            &self.layout.profile_dir(&self.settings.profile_directory),
        ) {
            Ok(report) => {
                self.brave_listed = Some(report.extensions.listed.len());
                Response::json(200, brave_response(&report))
            }
            Err(err) => Response::json(400, json!({"ok": false, "error": err})),
        }
    }

    fn post_diagnostics(&mut self, request: &Request) -> Response {
        let body = json_body(request).unwrap_or(json!({}));
        let note = body
            .get("note")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(20_000)
            .collect::<String>();
        let state = engine::load_state(&self.layout.engine_root()).unwrap_or_default();
        let configured = search::normalize_searxng(&self.settings.searxng_url);
        let (choice, reachable_flag) = self.resolved_search();
        let reachable = Some(reachable_flag);
        let app_update = updates::load_app_update(&self.layout.app_update_path());
        let input = DiagnosticInput {
            app_version: VERSION.into(),
            channel: CHANNEL.into(),
            engine_version: state.current_version,
            pending_engine: state
                .pending
                .as_ref()
                .map(|pending| pending.version.clone()),
            previous_engine: state.previous_version,
            theme: self.settings.theme.clone(),
            searxng_configured: configured.is_some(),
            searxng_reachable: reachable,
            effective_search: search::engine_id(choice).into(),
            ublock_enabled: self.settings.ublock_enabled,
            ublock_installed: installed_ublock_dir(&self.layout.extensions_root()).is_some(),
            hardware_acceleration: self.settings.hardware_acceleration,
            bookmark_bar: self.settings.show_bookmark_bar,
            profile: self.settings.profile_directory.clone(),
            app_update_configured: !self.settings.app_update_manifest_url.trim().is_empty(),
            app_update_version: app_update.and_then(|state| state.pending_version),
            last_engine_failure: state.last_failure,
            brave_extensions_listed: self.brave_listed,
            note,
        };
        let dest = self
            .layout
            .diagnostics_root()
            .join(diagnostics::feedback_file_name(SystemTime::now()));
        if let Err(err) = diagnostics::write_bundle(&dest, &input) {
            return Response::json(500, json!({"ok": false, "error": err}));
        }
        let bytes = std::fs::metadata(&dest).map(|meta| meta.len()).unwrap_or(0);
        Response::json(
            200,
            json!({"ok": true, "file": dest.display().to_string(), "bytes": bytes}),
        )
    }
}

fn install_from_github(progress: Arc<Mutex<crate::updates::UpdateJob>>, updates: PathBuf, release: crate::releases::SetupRelease) {
    let set = |phase: &str, message: &str, received: u64, total: u64| {
        if let Ok(mut job) = progress.lock() {
            job.phase = phase.to_string();
            job.message = message.to_string();
            job.received = received;
            job.total = total;
        }
    };
    let fetcher = match crate::fetch::CurlFetcher::detect() {
        Ok(fetcher) => fetcher,
        Err(err) => {
            set("error", &err, 0, 0);
            return;
        }
    };
    if !crate::version::is_newer(&release.version, VERSION) {
        set("done", "Doogle Pro is already current.", 0, 0);
        return;
    }
    let _ = std::fs::create_dir_all(&updates);
    let dest = updates.join(&release.asset_name);
    let total = release.asset_size;
    set("downloading", &format!("Downloading {}", release.asset_name), 0, total);
    let progress_poll = Arc::clone(&progress);
    let dest_poll = dest.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            let received = std::fs::metadata(&dest_poll).map(|meta| meta.len()).unwrap_or(0);
            if let Ok(mut job) = progress_poll.lock() {
                if job.phase == "downloading" {
                    job.received = received;
                    job.total = total;
                }
            }
            thread::sleep(Duration::from_millis(200));
        }
    });
    let downloaded = fetcher.get_to(&release.download_url, &dest);
    stop.store(true, Ordering::Relaxed);
    if let Err(err) = downloaded {
        set("error", &err, 0, total);
        return;
    }
    set("verifying", "Checking the download", total, total);
    let checksum = release
        .checksum_url
        .as_ref()
        .and_then(|url| fetcher.get_text(url).ok());
    match crate::updates::install_setup_release(&updates, &release, checksum.as_deref(), &dest) {
        Ok(exe) => {
            set("launching", "Opening Doogle Pro Setup", total, total);
            match crate::updates::launch_setup(&exe) {
                Ok(()) => set("done", "Doogle Pro Setup is opening.", total, total),
                Err(err) => set("error", &err, 0, 0),
            }
        }
        Err(err) => set("error", &err, 0, 0),
    }
}

fn detect_browsers_json() -> Value {
    let local = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let roaming = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    let browsers = migrate::detect_installed(&local, &roaming)
        .into_iter()
        .map(|browser| {
            json!({
                "id": browser.id,
                "name": browser.name,
                "family": match browser.family {
                    migrate::BrowserFamily::Chromium => "chromium",
                    migrate::BrowserFamily::Gecko => "gecko",
                }
            })
        })
        .collect::<Vec<_>>();
    Value::Array(browsers)
}

fn brave_response(report: &BraveImportReport) -> Value {
    json!({
        "ok": true,
        "message": format!(
            "Imported {} bookmarks from {} ({} already present). Listed {} extensions and skipped {} components.",
            report.bookmarks.added,
            report.profile_name,
            report.bookmarks.skipped,
            report.extensions.listed.len(),
            report.extensions.skipped_components
        ),
        "extensions": report.extensions.listed.iter().map(|item| json!({
            "id": item.id,
            "name": item.name,
            "version": item.version,
            "enabled": item.enabled
        })).collect::<Vec<_>>()
    })
}

fn json_body(request: &Request) -> Result<Value, String> {
    if request.body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&request.body).map_err(|err| format!("body is not JSON: {err}"))
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if name == key {
            return Some(value.into_owned());
        }
    }
    None
}

pub fn bind_loopback(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
}

pub fn health_is_doogle(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(400)) else {
        return false;
    };
    stream
        .set_read_timeout(Some(Duration::from_millis(800)))
        .ok();
    stream
        .set_write_timeout(Some(Duration::from_millis(800)))
        .ok();
    if stream
        .write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut buffer = String::new();
    let _ = stream.read_to_string(&mut buffer);
    buffer.contains("\"name\":\"doogle-pro\"")
}

pub fn serve(listener: TcpListener, center: Arc<Mutex<ControlCenter>>, shutdown: Arc<AtomicBool>) {
    listener.set_nonblocking(true).ok();
    while !shutdown.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                stream.set_nonblocking(false).ok();
                let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
                if let Ok(request) = read_request(&mut stream) {
                    let host = request
                        .headers
                        .iter()
                        .find(|(name, _)| name == "host")
                        .map(|(_, value)| value.clone())
                        .unwrap_or_default();
                    let response = {
                        let mut guard = center.lock().unwrap_or_else(|err| err.into_inner());
                        guard.handle(&request, host_is_loopback(&host))
                    };
                    let _ = stream.write_all(&response.to_bytes());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Result<Request, String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if buffer.len() > 1_100_000 {
            return Err("request too large".into());
        }
        let read = stream.read(&mut chunk).map_err(|err| err.to_string())?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if find_subsequence(&buffer, b"\r\n\r\n").is_some() {
            let header_end = find_subsequence(&buffer, b"\r\n\r\n").unwrap();
            let head = String::from_utf8_lossy(&buffer[..header_end]);
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            if buffer.len() >= header_end + 4 + length {
                break;
            }
        }
    }
    parse_request(&buffer)
}

pub fn launcher_banner(port: u16) -> String {
    format!(
        "Doogle Pro {VERSION} ({CHANNEL}) is running in the background. Control center: http://127.0.0.1:{port}/. Search uses DuckDuckGo, or your own SearXNG while that address answers."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::ScriptedFetcher;

    fn center(dir: &std::path::Path) -> ControlCenter {
        let layout = Layout::new(dir);
        layout.ensure().unwrap();
        ControlCenter {
            layout,
            token: "token-test".into(),
            settings: Settings::default(),
            fetcher: Box::new(ScriptedFetcher::default()),
            probe_cache: None,
            brave_root: None,
            chrome_root: None,
            brave_listed: None,
            last_report: None,
            toolbar_note: String::new(),
            progress: Arc::new(Mutex::new(crate::updates::UpdateJob::idle())),
        }
    }

    fn request(method: &str, target: &str, token: Option<&str>, body: &str) -> Request {
        let mut headers = vec![("host".into(), "127.0.0.1:47331".into())];
        if let Some(token) = token {
            headers.push(("x-doogle-token".into(), token.into()));
        }
        if !body.is_empty() {
            headers.push(("content-length".into(), body.len().to_string()));
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        Request {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            headers,
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn search_fallback_settings_themes_and_page_are_local() {
        let dir = crate::util::test_dir("control");
        let mut center = center(&dir);
        let health = center.handle(&request("GET", "/api/health", None, ""), true);
        assert!(String::from_utf8(health.body)
            .unwrap()
            .contains("\"name\":\"doogle-pro\""));
        let ddg = center.handle(&request("GET", "/search?q=rust+lang", None, ""), true);
        assert_eq!(ddg.status, 302);
        assert!(ddg
            .extra
            .iter()
            .any(|(_, value)| value.starts_with("https://duckduckgo.com/?q=rust%20lang")));
        let favicon = center.handle(&request("GET", "/favicon.ico", None, ""), true);
        assert_eq!(favicon.status, 200);
        assert_eq!(favicon.content_type, "image/x-icon");
        assert_eq!(favicon.body, crate::icon::build_ico());
        assert!(crate::icon::ico_sizes(&favicon.body).unwrap().contains(&16));

        center.settings.searxng_url = "https://search.example".into();
        center.fetcher = Box::new(ScriptedFetcher {
            probes: [("https://search.example".into(), true)]
                .into_iter()
                .collect(),
            ..ScriptedFetcher::default()
        });
        let home = center.handle(&request("GET", "/search?q=maps", None, ""), true);
        assert!(home
            .extra
            .iter()
            .any(|(_, value)| value.starts_with("https://search.example/search?q=maps")));
        center.probe_cache = None;
        center.fetcher = Box::new(ScriptedFetcher::default());
        let away = center.handle(&request("GET", "/search?q=maps", None, ""), true);
        assert!(away
            .extra
            .iter()
            .any(|(_, value)| value.contains("duckduckgo.com")));

        let denied = center.handle(
            &request("POST", "/api/settings", None, "{\"theme\":\"no\"}"),
            true,
        );
        assert_eq!(denied.status, 403);
        let remote = center.handle(
            &request("POST", "/api/settings", Some("token-test"), "{}"),
            false,
        );
        assert_eq!(remote.status, 403);
        let bad = center.handle(
            &request(
                "POST",
                "/api/settings",
                Some("token-test"),
                "{\"searxng_url\":\"not a url\"}",
            ),
            true,
        );
        assert_eq!(bad.status, 400);
        let saved = center.handle(
            &request(
                "POST",
                "/api/settings",
                Some("token-test"),
                "{\"searxng_url\":\"https://search.example/search\",\"hardware_acceleration\":false}",
            ),
            true,
        );
        assert_eq!(saved.status, 200);
        assert!(!center.settings.hardware_acceleration);
        let theme = center.handle(
            &request(
                "POST",
                "/api/theme",
                Some("token-test"),
                "{\"id\":\"clean-light\"}",
            ),
            true,
        );
        assert_eq!(theme.status, 200);
        assert!(dir
            .join("themes")
            .join("clean-light")
            .join("manifest.json")
            .is_file());
        let status = center.handle(&request("GET", "/api/status", Some("token-test"), ""), true);
        let text = String::from_utf8(status.body).unwrap();
        assert!(text.contains("BOB HUD Dark"));
        assert!(text.contains("Doogle Midnight"));
        assert!(text.contains("Clean Light"));
        assert!(text.contains("duckduckgo"));
        let page = center.handle(&request("GET", "/", None, ""), true);
        let html = String::from_utf8(page.body).unwrap();
        assert!(html.contains("token-test"));
        assert!(!html.contains("__DOOGLE_TOKEN__"));
        assert!(!html.contains("__DOOGLE_ICON__"));
        assert!(html.contains("data:image/png;base64,"));
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("No Google services"));
        assert!(html.contains("about-engine-note"));
        assert!(html.contains("Download and install update"));
        assert!(html.contains("It installs the next time Doogle Pro starts."));
        assert!(text.contains("1.0.6"));
        let welcome = center.handle(&request("GET", "/welcome", None, ""), true);
        let welcome_html = String::from_utf8(welcome.body).unwrap();
        assert!(welcome_html.contains("Pick your theme"));
        assert!(welcome_html.contains("Bring your bookmarks"));
        assert!(welcome_html.contains("Choose search"));
        assert!(welcome_html.contains("Finish and start browsing"));
        assert!(welcome_html.contains("DuckDuckGo"));
        assert!(welcome_html.contains("data:image/png;base64,"));
        assert!(!welcome_html.contains("__DOOGLE_ICON__"));
        let live = center.handle(&request("GET", "/api/theme/live", None, ""), true);
        let live_body = String::from_utf8(live.body).unwrap();
        assert!(live_body.contains("bob-hud-dark") || live_body.contains("clean-light"));
        assert!(live_body.contains("immediately"));
        assert!(launcher_banner(47331).contains("DuckDuckGo"));
        assert!(!launcher_banner(47331).contains("Leave this window open"));
        assert!(launcher_banner(47331).contains("background"));
        assert!(launcher_banner(47331).contains("1.0.6"));
        assert!(host_is_loopback("127.0.0.1:47331"));
        assert!(!host_is_loopback("example.com"));
    }

    #[test]
    fn http_parser_reads_the_body() {
        let raw = b"POST /api/theme HTTP/1.1\r\nHost: 127.0.0.1:9\r\nContent-Length: 10\r\n\r\n{\"id\":\"x\"}";
        let request = parse_request(raw).unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/api/theme");
        assert_eq!(request.body, b"{\"id\":\"x\"}");
    }

    #[test]
    fn server_answers_health_on_localhost() {
        let dir = crate::util::test_dir("control-server");
        let center = Arc::new(Mutex::new(center(&dir)));
        let listener = bind_loopback(0).unwrap();
        let port = listener.local_addr().unwrap().port();
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = shutdown.clone();
        let handle = thread::spawn(move || serve(listener, center, flag));
        let mut ok = false;
        for _ in 0..50 {
            if health_is_doogle(port) {
                ok = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(ok);
        shutdown.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }
}
