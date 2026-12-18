//! Doogle Pro settings. The public search default is DuckDuckGo.
//! A personal SearXNG URL is empty until someone sets one.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::util::write_json;

pub const DEFAULT_LOCAL_PORT: u16 = 47331;
pub const DEFAULT_THEME: &str = "bob-hud-dark";
pub const DEFAULT_PROFILE: &str = "Default";
pub const DEFAULT_CHANNEL: &str = "beta";
pub const SETUP_WIZARD_VERSION: u32 = 2;
pub const DEFAULT_GITHUB_REPO: &str = "DeanBP1225/Doogle-Pro";

fn default_schema() -> u32 {
    1
}
fn default_theme() -> String {
    DEFAULT_THEME.to_string()
}
fn default_profile() -> String {
    DEFAULT_PROFILE.to_string()
}
fn default_channel() -> String {
    DEFAULT_CHANNEL.to_string()
}
fn default_true() -> bool {
    true
}
fn default_port() -> u16 {
    DEFAULT_LOCAL_PORT
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Settings {
    #[serde(default = "default_schema")]
    pub schema: u32,
    /// Personal self-hosted SearXNG base URL. Empty on a fresh install.
    #[serde(default)]
    pub searxng_url: String,
    /// duckduckgo, brave, startpage, mojeek, or searxng. Empty keeps the older URL rule.
    #[serde(default)]
    pub search_engine: String,
    /// Used when your SearXNG instance does not answer. duckduckgo or brave.
    #[serde(default = "default_fallback")]
    pub searxng_fallback: String,
    /// Optional note for a self-hosted Vaultwarden server.
    #[serde(default)]
    pub vaultwarden_url: String,
    /// GitHub `owner/name` used by the in-browser updater.
    #[serde(default = "default_github_repo")]
    pub github_repo: String,
    /// Close unsolicited extension welcome tabs during the first seconds of startup.
    #[serde(default = "default_true")]
    pub suppress_extension_welcome: bool,
    /// Empty means "this PC's Downloads folder", resolved at launch.
    #[serde(default)]
    pub download_dir: String,
    #[serde(default)]
    pub ask_where_to_save: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_true")]
    pub ublock_enabled: bool,
    #[serde(default = "default_profile")]
    pub profile_directory: String,
    #[serde(default = "default_true")]
    pub hardware_acceleration: bool,
    #[serde(default = "default_true")]
    pub show_bookmark_bar: bool,
    /// Beta manifest URL for Doogle Pro itself. Empty until Dean publishes one.
    #[serde(default)]
    pub app_update_manifest_url: String,
    #[serde(default = "default_channel")]
    pub update_channel: String,
    #[serde(default = "default_true")]
    pub restore_on_startup: bool,
    #[serde(default = "default_port")]
    pub local_port: u16,
    /// First-run wizard. Stays off until the user finishes or skips it.
    #[serde(default)]
    pub onboarding_complete: bool,
    /// Sites that keep cookies when everything else is wiped. Hosts only.
    #[serde(default)]
    pub keep_signed_in: Vec<String>,
    /// Tabs that reopen pinned at the left on every start.
    #[serde(default)]
    pub permanent_pins: Vec<String>,
    /// Welcome / what's-new wizard generation. Older installs are below 2.
    #[serde(default)]
    pub setup_wizard_version: u32,
    #[serde(default = "default_true")]
    pub password_builtin: bool,
    #[serde(default)]
    pub password_bitwarden: bool,
    #[serde(default)]
    pub password_proton: bool,
    #[serde(default = "default_password")]
    pub password_default: String,
    #[serde(default = "default_memory")]
    pub memory_saver: String,
    #[serde(default)]
    pub memory_keep_awake: Vec<String>,
    #[serde(default)]
    pub speed_dial: Vec<SpeedDial>,
    /// Bundled Clear Feed extension. Off until the user opts in.
    #[serde(default)]
    pub clear_feed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpeedDial {
    pub title: String,
    pub url: String,
}

fn default_password() -> String {
    "builtin".into()
}
fn default_fallback() -> String {
    "duckduckgo".into()
}
fn default_github_repo() -> String {
    DEFAULT_GITHUB_REPO.to_string()
}
fn default_memory() -> String {
    "balanced".into()
}

pub fn needs_finish_setup(settings: &Settings) -> bool {
    settings.setup_wizard_version < SETUP_WIZARD_VERSION
}

pub fn rerun_wizard_keep_bookmarks(settings: &mut Settings) {
    settings.onboarding_complete = false;
    settings.setup_wizard_version = 0;
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema: 1,
            searxng_url: String::new(),
            search_engine: String::new(),
            searxng_fallback: default_fallback(),
            vaultwarden_url: String::new(),
            github_repo: default_github_repo(),
            suppress_extension_welcome: true,
            download_dir: String::new(),
            ask_where_to_save: false,
            theme: default_theme(),
            ublock_enabled: true,
            profile_directory: default_profile(),
            hardware_acceleration: true,
            show_bookmark_bar: true,
            app_update_manifest_url: String::new(),
            update_channel: default_channel(),
            restore_on_startup: true,
            local_port: DEFAULT_LOCAL_PORT,
            onboarding_complete: false,
            keep_signed_in: Vec::new(),
            permanent_pins: Vec::new(),
            setup_wizard_version: 0,
            password_builtin: true,
            password_bitwarden: false,
            password_proton: false,
            password_default: default_password(),
            memory_saver: default_memory(),
            memory_keep_awake: Vec::new(),
            speed_dial: Vec::new(),
            clear_feed: false,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let value: serde_json::Value = serde_json::from_str(&text)
            .map_err(|err| format!("settings file is not valid JSON: {err}"))?;
        if !value.is_object() {
            return Err("settings file must be a JSON object".into());
        }
        let mut settings: Self = serde_json::from_value(value)
            .map_err(|err| format!("settings file is not valid: {err}"))?;
        if settings.github_repo.trim().is_empty() {
            settings.github_repo = default_github_repo();
        }
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        write_json(path, self)
    }

    pub fn github_repo(&self) -> &str {
        let repo = self.github_repo.trim();
        if repo.is_empty() {
            DEFAULT_GITHUB_REPO
        } else {
            repo
        }
    }

    pub fn loopback_port(&self) -> u16 {
        if self.local_port == 0 {
            DEFAULT_LOCAL_PORT
        } else {
            self.local_port
        }
    }
}

pub fn sanitize_profile_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 64 {
        return Err("profile name must be 1 to 64 characters".into());
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("profile name cannot contain a path".into());
    }
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == ' ' || ch == '-' || ch == '_')
    {
        return Err(
            "profile name can use letters, numbers, spaces, hyphens, and underscores".into(),
        );
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_settings_are_ready_for_any_pc() {
        let settings = Settings::default();
        assert!(settings.searxng_url.is_empty());
        assert!(settings.download_dir.is_empty());
        assert!(settings.app_update_manifest_url.is_empty());
        assert_eq!(settings.theme, "bob-hud-dark");
        assert!(settings.ublock_enabled);
        assert!(settings.hardware_acceleration);
        assert!(settings.show_bookmark_bar);
        assert_eq!(settings.update_channel, "beta");
        assert_eq!(settings.loopback_port(), DEFAULT_LOCAL_PORT);
        assert!(!settings.onboarding_complete);
        assert!(needs_finish_setup(&settings));
        assert_eq!(settings.password_default, "builtin");
        assert_eq!(settings.github_repo, DEFAULT_GITHUB_REPO);
        assert_eq!(settings.memory_saver, "balanced");
        assert!(!format!("{settings:?}").contains("192.168."));
    }

    #[test]
    fn roundtrip_keeps_unknown_future_fields_out_and_loads_partial_files() {
        let dir = crate::util::test_dir("settings");
        let path = dir.join("settings.json");
        assert!(Settings::load(&path).unwrap().searxng_url.is_empty());
        fs::write(
            &path,
            r#"{"searxng_url":"https://search.example","extra":true}"#,
        )
        .unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.searxng_url, "https://search.example");
        assert!(loaded.hardware_acceleration);
        loaded.save(&path).unwrap();
        let again = Settings::load(&path).unwrap();
        assert_eq!(again.searxng_url, "https://search.example");
        assert_eq!(again.schema, 1);
        assert_eq!(again.github_repo, DEFAULT_GITHUB_REPO);
        fs::write(&path, r#"{"github_repo":""}"#).unwrap();
        assert_eq!(
            Settings::load(&path).unwrap().github_repo,
            DEFAULT_GITHUB_REPO
        );
        fs::write(&path, r#"{"github_repo":"example/fork"}"#).unwrap();
        assert_eq!(Settings::load(&path).unwrap().github_repo, "example/fork");
    }

    #[test]
    fn older_install_reopens_finish_setup_without_clearing_other_settings() {
        let mut settings = Settings::default();
        settings.onboarding_complete = true;
        settings.setup_wizard_version = 1;
        settings.searxng_url = "https://search.example".into();
        assert!(needs_finish_setup(&settings));
        rerun_wizard_keep_bookmarks(&mut settings);
        assert!(!settings.onboarding_complete);
        assert_eq!(settings.setup_wizard_version, 0);
        assert_eq!(settings.searxng_url, "https://search.example");
        settings.setup_wizard_version = SETUP_WIZARD_VERSION;
        settings.onboarding_complete = true;
        assert!(!needs_finish_setup(&settings));
    }

    #[test]
    fn profile_names_reject_paths() {
        assert!(sanitize_profile_name("Default").is_ok());
        assert!(sanitize_profile_name("Profile 2").is_ok());
        assert!(sanitize_profile_name("..\\Windows").is_err());
        assert!(sanitize_profile_name("a/b").is_err());
    }
}
