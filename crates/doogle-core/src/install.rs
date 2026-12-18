//! Per-user install layout. The program lives in `%LocalAppData%\DooglePro`.
//! Shortcuts and Add/Remove Programs stay in the current user's registry and
//! profile, so setup does not ask for an administrator password.

use std::path::{Path, PathBuf};

use crate::VERSION;

pub const INSTALL_DIR_NAME: &str = "DooglePro";
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\DooglePro";
pub const APP_USER_MODEL_ID: &str = "DooglePro.Browser";
pub const APP_USER_MODEL_FMTID: &str = "{9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}";
pub const PID_RELAUNCH_COMMAND: u32 = 2;
pub const PID_RELAUNCH_ICON: u32 = 3;
pub const PID_RELAUNCH_DISPLAY_NAME: u32 = 4;
pub const PID_APP_USER_MODEL_ID: u32 = 5;

pub fn relaunch_display_name() -> &'static str {
    "Doogle Pro"
}

pub fn relaunch_command(exe: &Path) -> String {
    let text = exe.display().to_string();
    if text.contains(' ') {
        format!("\"{text}\"")
    } else {
        text
    }
}

pub fn relaunch_icon_resource(exe: &Path) -> String {
    format!("{},0", exe.display())
}

/// Fast polls catch the first Chromium window; later polls keep the icon after
/// Chromium repaints the taskbar button.
pub fn taskbar_icon_poll_ms(elapsed_ms: u128) -> u64 {
    if elapsed_ms < 10_000 {
        400
    } else {
        1500
    }
}

pub fn is_browser_window_class(class_name: &str) -> bool {
    class_name.eq_ignore_ascii_case("Chrome_WidgetWin_1")
}

pub fn windows_application_manifest() -> String {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Doogle.DooglePro" version="__VERSION__" processorArchitecture="amd64"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
      <supportedOS Id="{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}"/>
      <supportedOS Id="{35138b9a-5d96-4fbd-8e2d-a2440225f93a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#
    .replace("__VERSION__", &crate::version::windows_file_version(VERSION))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallLayout {
    pub root: PathBuf,
    pub exe: PathBuf,
    pub setup: PathBuf,
    pub readme: PathBuf,
    pub license: PathBuf,
    pub icon: PathBuf,
    pub logo: PathBuf,
    pub policies_script: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutSpec {
    pub lnk: PathBuf,
    pub target: PathBuf,
    pub icon: PathBuf,
    pub working_dir: PathBuf,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallEntry {
    pub key: String,
    pub display_name: String,
    pub display_version: String,
    pub publisher: String,
    pub install_location: String,
    pub display_icon: String,
    pub uninstall_string: String,
    pub no_modify: u32,
    pub no_repair: u32,
}

pub fn install_root(local_app_data: &Path) -> PathBuf {
    local_app_data.join(INSTALL_DIR_NAME)
}

pub fn layout_at(root: &Path) -> InstallLayout {
    InstallLayout {
        exe: root.join("DooglePro.exe"),
        setup: root.join("DoogleProSetup.exe"),
        readme: root.join("README.md"),
        license: root.join("LICENSE"),
        icon: root.join("assets").join("doogle.ico"),
        logo: root.join("assets").join("doogle.svg"),
        policies_script: root.join("scripts").join("install-policies.ps1"),
        root: root.to_path_buf(),
    }
}

pub fn layout_under(local_app_data: &Path) -> InstallLayout {
    layout_at(&install_root(local_app_data))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupCommand {
    pub silent: bool,
    pub uninstall: bool,
    pub upgrade: bool,
}

pub fn parse_setup_command(args: &[String]) -> SetupCommand {
    SetupCommand {
        silent: args.iter().any(|arg| arg == "--silent"),
        uninstall: args.iter().any(|arg| arg == "--uninstall"),
        upgrade: args.iter().any(|arg| arg == "--upgrade"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallRequest {
    pub root: PathBuf,
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub register_programs: bool,
    pub browsers: Vec<String>,
    pub close_browsers: bool,
    pub reset_wizard: bool,
    pub search_engine: String,
    pub searxng_url: String,
    pub searxng_fallback: String,
    pub vaultwarden_url: String,
    pub github_repo: String,
    pub password_builtin: bool,
    pub password_bitwarden: bool,
    pub password_proton: bool,
    pub password_default: String,
    pub clear_feed: bool,
}

pub fn apply_quick_settings(settings: &mut crate::settings::Settings, request: &InstallRequest) {
    settings.search_engine = request.search_engine.trim().to_string();
    settings.searxng_url = request.searxng_url.trim().to_string();
    settings.searxng_fallback = if request.searxng_fallback == "brave" {
        "brave".into()
    } else {
        "duckduckgo".into()
    };
    settings.vaultwarden_url = request.vaultwarden_url.trim().to_string();
    settings.github_repo = request.github_repo.trim().to_string();
    settings.password_builtin = request.password_builtin || request.password_default == "builtin";
    settings.password_bitwarden = request.password_bitwarden || request.password_default == "bitwarden";
    settings.password_proton = request.password_proton || request.password_default == "proton";
    settings.password_default = request.password_default.clone();
    settings.clear_feed = request.clear_feed;
    if request.reset_wizard {
        crate::settings::rerun_wizard_keep_bookmarks(settings);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerFile {
    pub installed_version: String,
    pub install_dir: PathBuf,
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub register_default_apps: bool,
    pub close_open_browsers: bool,
    pub search_engine: String,
    pub searxng_url: String,
    pub searxng_fallback: String,
    pub password_builtin: bool,
    pub password_bitwarden: bool,
    pub password_proton: bool,
    pub password_default: String,
    pub vaultwarden_url: String,
    pub github_repo: String,
    pub clear_feed: bool,
}

impl InstallerFile {
    pub fn from_request(request: &InstallRequest, version: &str) -> Self {
        Self {
            installed_version: version.to_string(),
            install_dir: request.root.clone(),
            desktop_shortcut: request.desktop_shortcut,
            start_menu_shortcut: request.start_menu_shortcut,
            register_default_apps: request.register_programs,
            close_open_browsers: request.close_browsers,
            search_engine: request.search_engine.clone(),
            searxng_url: request.searxng_url.clone(),
            searxng_fallback: request.searxng_fallback.clone(),
            password_builtin: request.password_builtin,
            password_bitwarden: request.password_bitwarden,
            password_proton: request.password_proton,
            password_default: request.password_default.clone(),
            vaultwarden_url: request.vaultwarden_url.clone(),
            github_repo: request.github_repo.clone(),
            clear_feed: request.clear_feed,
        }
    }

    pub fn from_settings(settings: &crate::settings::Settings, install_dir: &Path) -> Self {
        Self {
            installed_version: "1.0.0".into(),
            install_dir: install_dir.to_path_buf(),
            desktop_shortcut: true,
            start_menu_shortcut: true,
            register_default_apps: true,
            close_open_browsers: true,
            search_engine: settings.search_engine.clone(),
            searxng_url: settings.searxng_url.clone(),
            searxng_fallback: settings.searxng_fallback.clone(),
            password_builtin: settings.password_builtin,
            password_bitwarden: settings.password_bitwarden,
            password_proton: settings.password_proton,
            password_default: settings.password_default.clone(),
            vaultwarden_url: settings.vaultwarden_url.clone(),
            github_repo: {
                let repo = settings.github_repo.trim();
                if repo.is_empty() {
                    crate::settings::DEFAULT_GITHUB_REPO.to_string()
                } else {
                    repo.to_string()
                }
            },
            clear_feed: settings.clear_feed,
        }
    }

    pub fn into_request(self, upgrading: bool) -> InstallRequest {
        InstallRequest {
            root: self.install_dir,
            desktop_shortcut: self.desktop_shortcut,
            start_menu_shortcut: self.start_menu_shortcut,
            register_programs: self.register_default_apps,
            browsers: Vec::new(),
            close_browsers: if upgrading { true } else { self.close_open_browsers },
            reset_wizard: false,
            search_engine: self.search_engine,
            searxng_url: self.searxng_url,
            searxng_fallback: self.searxng_fallback,
            vaultwarden_url: self.vaultwarden_url,
            github_repo: self.github_repo,
            password_builtin: self.password_builtin,
            password_bitwarden: self.password_bitwarden,
            password_proton: self.password_proton,
            password_default: self.password_default,
            clear_feed: self.clear_feed,
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = format!(
            "[installer]\ninstalled_version={}\ninstall_dir={}\ndesktop_shortcut={}\nstart_menu_shortcut={}\nregister_default_apps={}\nclose_open_browsers={}\n\n[preferences]\nsearch_engine={}\nsearxng_url={}\nsearxng_fallback={}\npassword_builtin={}\npassword_bitwarden={}\npassword_proton={}\npassword_default={}\nvaultwarden_url={}\ngithub_repo={}\nclear_feed={}\n",
            self.installed_version,
            self.install_dir.display(),
            flag(self.desktop_shortcut),
            flag(self.start_menu_shortcut),
            flag(self.register_default_apps),
            flag(self.close_open_browsers),
            self.search_engine,
            self.searxng_url,
            self.searxng_fallback,
            flag(self.password_builtin),
            flag(self.password_bitwarden),
            flag(self.password_proton),
            self.password_default,
            self.vaultwarden_url,
            self.github_repo,
            flag(self.clear_feed)
        );
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::write(path, text).map_err(|err| err.to_string())
    }

    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut values = std::collections::HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('[') || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            values.insert(key.trim().to_string(), value.trim().to_string());
        }
        Some(Self {
            installed_version: values.get("installed_version").cloned().unwrap_or_default(),
            install_dir: PathBuf::from(values.get("install_dir").cloned().unwrap_or_default()),
            desktop_shortcut: values
                .get("desktop_shortcut")
                .map(|value| truth(Some(value.as_str())))
                .unwrap_or(true),
            start_menu_shortcut: truth(values.get("start_menu_shortcut").map(String::as_str)),
            register_default_apps: truth(values.get("register_default_apps").map(String::as_str)),
            close_open_browsers: truth(values.get("close_open_browsers").map(String::as_str)),
            search_engine: values.get("search_engine").cloned().unwrap_or_else(|| "duckduckgo".into()),
            searxng_url: values.get("searxng_url").cloned().unwrap_or_default(),
            searxng_fallback: values.get("searxng_fallback").cloned().unwrap_or_else(|| "duckduckgo".into()),
            password_builtin: truth(values.get("password_builtin").map(String::as_str)),
            password_bitwarden: truth(values.get("password_bitwarden").map(String::as_str)),
            password_proton: truth(values.get("password_proton").map(String::as_str)),
            password_default: values.get("password_default").cloned().unwrap_or_else(|| "builtin".into()),
            vaultwarden_url: values.get("vaultwarden_url").cloned().unwrap_or_default(),
            github_repo: {
                let repo = values.get("github_repo").cloned().unwrap_or_default();
                if repo.trim().is_empty() {
                    crate::settings::DEFAULT_GITHUB_REPO.to_string()
                } else {
                    repo
                }
            },
            clear_feed: truth(values.get("clear_feed").map(String::as_str)),
        })
    }
}

fn flag(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

fn truth(value: Option<&str>) -> bool {
    matches!(value, Some("true") | Some("1") | Some("yes"))
}

pub fn remembered_version(data_dir: &Path, install_dir: &Path) -> Option<String> {
    if let Some(file) = InstallerFile::load(&data_dir.join("installer.ini")) {
        if !file.installed_version.is_empty() {
            return Some(file.installed_version);
        }
    }
    if install_dir.join("DooglePro.exe").is_file() {
        return Some("1.0.0".into());
    }
    None
}

pub fn upgrade_banner(previous: &str, current: &str) -> String {
    format!("Upgrade: v{previous} → v{current}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryWrite {
    pub key: String,
    pub value: String,
    pub data: String,
}

pub fn default_app_values(exe: &Path) -> Vec<RegistryWrite> {
    let command = format!("\"{}\" \"%1\"", exe.display());
    let icon = format!("{},0", exe.display());
    vec![
        RegistryWrite {
            key: r"Software\RegisteredApplications".into(),
            value: "Doogle Pro".into(),
            data: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities".into(),
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro".into(),
            value: String::new(),
            data: "Doogle Pro".into(),
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities".into(),
            value: "ApplicationName".into(),
            data: "Doogle Pro".into(),
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities".into(),
            value: "ApplicationDescription".into(),
            data: "Privacy-first browser. Zero Google. Zero Microsoft.".into(),
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities".into(),
            value: "ApplicationIcon".into(),
            data: icon,
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities\FileAssociations".into(),
            value: ".html".into(),
            data: "DoogleHTML".into(),
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities\FileAssociations".into(),
            value: ".htm".into(),
            data: "DoogleHTML".into(),
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities\URLAssociations".into(),
            value: "http".into(),
            data: "DoogleHTML".into(),
        },
        RegistryWrite {
            key: r"Software\Clients\StartMenuInternet\DooglePro\Capabilities\URLAssociations".into(),
            value: "https".into(),
            data: "DoogleHTML".into(),
        },
        RegistryWrite {
            key: r"Software\Classes\DoogleHTML".into(),
            value: String::new(),
            data: "Doogle HTML Document".into(),
        },
        RegistryWrite {
            key: r"Software\Classes\DoogleHTML\DefaultIcon".into(),
            value: String::new(),
            data: exe.display().to_string(),
        },
        RegistryWrite {
            key: r"Software\Classes\DoogleHTML\shell\open\command".into(),
            value: String::new(),
            data: command,
        },
    ]
}

pub fn brave_is_installed(local_app_data: &Path) -> bool {
    local_app_data
        .join("BraveSoftware")
        .join("Brave-Browser")
        .join("User Data")
        .join("Default")
        .is_dir()
}

pub fn start_menu_shortcut(roaming_app_data: &Path, layout: &InstallLayout) -> ShortcutSpec {
    shortcut(
        roaming_app_data
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Doogle Pro.lnk"),
        layout,
    )
}

pub fn desktop_shortcut(desktop: &Path, layout: &InstallLayout) -> ShortcutSpec {
    shortcut(desktop.join("Doogle Pro.lnk"), layout)
}

fn shortcut(lnk: PathBuf, layout: &InstallLayout) -> ShortcutSpec {
    shortcut_with_icon(lnk, layout, versioned_icon_path(&layout.root, VERSION))
}

pub fn shortcut_with_icon(lnk: PathBuf, layout: &InstallLayout, icon: PathBuf) -> ShortcutSpec {
    ShortcutSpec {
        lnk,
        target: layout.exe.clone(),
        icon,
        working_dir: layout.root.clone(),
        description: "Doogle Pro".into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutRefresh {
    pub desktop: bool,
    pub start_menu: bool,
    pub icon_index: i32,
    pub notify_assoc_changed: bool,
    pub notify_update_item: bool,
}

/// Quick Upgrade rewrites the Start Menu shortcut, and rewrites the Desktop
/// shortcut when that checkbox is on or the `.lnk` is already there.
/// A fresh install follows the checkboxes.
pub fn shortcut_refresh_plan(
    upgrading: bool,
    desktop_requested: bool,
    start_requested: bool,
    desktop_exists: bool,
    start_exists: bool,
) -> ShortcutRefresh {
    ShortcutRefresh {
        desktop: if upgrading {
            desktop_requested || desktop_exists
        } else {
            desktop_requested
        },
        start_menu: if upgrading {
            true
        } else {
            start_requested || start_exists
        },
        icon_index: 0,
        notify_assoc_changed: true,
        notify_update_item: true,
    }
}

pub fn versioned_icon_name(version: &str) -> String {
    let safe: String = version
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '.' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    format!("doogle-{safe}.ico")
}

pub fn versioned_icon_path(root: &Path, version: &str) -> PathBuf {
    root.join(versioned_icon_name(version))
}

pub fn is_stale_versioned_icon(name: &str, current_name: &str) -> bool {
    name.starts_with("doogle-")
        && name.ends_with(".ico")
        && name != "doogle.ico"
        && name != current_name
}

pub fn installed_icon_paths(root: &Path) -> Vec<PathBuf> {
    vec![
        root.join("doogle.ico"),
        root.join("assets").join("doogle.ico"),
        versioned_icon_path(root, VERSION),
    ]
}

pub fn uninstall_entry(layout: &InstallLayout) -> UninstallEntry {
    UninstallEntry {
        key: UNINSTALL_KEY.into(),
        display_name: "Doogle Pro".into(),
        display_version: VERSION.into(),
        publisher: "Doogle".into(),
        install_location: layout.root.display().to_string(),
        display_icon: layout.exe.display().to_string(),
        uninstall_string: format!("\"{}\" --uninstall", layout.setup.display()),
        no_modify: 1,
        no_repair: 1,
    }
}

pub fn installed_copy_keeps_portable_mode_off(root: &Path) -> bool {
    !root.join("portable").exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_user_install_has_shortcuts_icon_and_uninstall_entry() {
        let local = Path::new(r"C:\Users\Dave\AppData\Local");
        let roaming = Path::new(r"C:\Users\Dave\AppData\Roaming");
        let desktop = Path::new(r"C:\Users\Dave\Desktop");
        let layout = layout_under(local);
        assert!(layout.root.ends_with("DooglePro"));
        assert!(layout.root.to_string_lossy().contains("Local"));
        assert!(layout.exe.ends_with("DooglePro.exe"));
        assert!(layout.setup.ends_with("DoogleProSetup.exe"));
        assert!(layout.icon.ends_with("doogle.ico"));
        assert!(installed_copy_keeps_portable_mode_off(&layout.root));
        let start = start_menu_shortcut(roaming, &layout);
        let desk = desktop_shortcut(desktop, &layout);
        assert!(start.lnk.ends_with("Doogle Pro.lnk"));
        assert_eq!(start.target, layout.exe);
        let icon_name = versioned_icon_name(VERSION);
        assert_eq!(start.icon, layout.root.join(&icon_name));
        assert_eq!(desk.icon, layout.root.join(&icon_name));
        assert!(is_stale_versioned_icon("doogle-1.0.3-rc1.ico", &icon_name));
        assert!(!is_stale_versioned_icon("doogle.ico", &icon_name));
        assert!(!is_stale_versioned_icon(&icon_name, &icon_name));
        let upgrade = shortcut_refresh_plan(true, false, false, true, true);
        assert!(upgrade.desktop && upgrade.start_menu);
        assert!(shortcut_refresh_plan(true, false, false, false, false).start_menu);
        assert!(!shortcut_refresh_plan(true, false, false, false, false).desktop);
        assert_eq!(upgrade.icon_index, 0);
        assert!(upgrade.notify_assoc_changed && upgrade.notify_update_item);
        assert!(!shortcut_refresh_plan(false, false, true, false, false).desktop);
        assert!(shortcut_refresh_plan(false, false, true, false, false).start_menu);
        let icons = installed_icon_paths(&layout.root);
        assert!(icons.iter().any(|path| path.ends_with("doogle.ico")));
        assert_eq!(desk.target, layout.exe);
        let entry = uninstall_entry(&layout);
        assert_eq!(entry.key, UNINSTALL_KEY);
        assert!(entry.uninstall_string.contains("DoogleProSetup.exe"));
        assert!(entry.uninstall_string.contains("--uninstall"));
        assert_eq!(entry.display_version, "1.0.3-rc4");
        assert_eq!(taskbar_icon_poll_ms(0), 400);
        assert_eq!(taskbar_icon_poll_ms(9_000), 400);
        assert_eq!(taskbar_icon_poll_ms(10_000), 1500);
        assert!(is_browser_window_class("Chrome_WidgetWin_1"));
        assert_eq!(APP_USER_MODEL_ID, "DooglePro.Browser");
        assert_eq!(APP_USER_MODEL_FMTID, "{9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}");
        assert_eq!(PID_RELAUNCH_COMMAND, 2);
        assert_eq!(PID_RELAUNCH_ICON, 3);
        assert_eq!(PID_RELAUNCH_DISPLAY_NAME, 4);
        assert_eq!(PID_APP_USER_MODEL_ID, 5);
        assert_eq!(relaunch_display_name(), "Doogle Pro");
        let plain = Path::new(r"C:\Users\Dave\AppData\Local\DooglePro\DooglePro.exe");
        assert_eq!(relaunch_command(plain), plain.display().to_string());
        assert_eq!(relaunch_icon_resource(plain), format!("{},0", plain.display()));
        let spaced = Path::new(r"C:\Program Files\Doogle Pro\DooglePro.exe");
        assert!(relaunch_command(spaced).starts_with('"'));
        assert!(relaunch_command(spaced).ends_with('"'));
        let manifest = windows_application_manifest();
        assert!(manifest.contains("level=\"asInvoker\""));
        assert!(manifest.contains("uiAccess=\"false\""));
        assert!(manifest.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"));
        assert!(manifest.contains("{1f676c76-80e1-4239-95bb-83d0f6d0da78}"));
        assert!(manifest.contains("{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}"));
        assert!(manifest.contains("{35138b9a-5d96-4fbd-8e2d-a2440225f93a}"));
        assert!(manifest.contains("PerMonitorV2"));
        assert!(manifest.contains("1.0.3.0"));
        assert!(!manifest.contains("1.0.3-rc1.0"));
        let command = parse_setup_command(&[
            "DoogleProSetup.exe".into(),
            "--silent".into(),
            "--uninstall".into(),
        ]);
        assert!(command.silent && command.uninstall && !command.upgrade);
        let upgrade = parse_setup_command(&["DoogleProSetup.exe".into(), "--upgrade".into()]);
        assert!(upgrade.upgrade && !upgrade.silent);
        let mut settings = crate::settings::Settings::default();
        settings.onboarding_complete = true;
        settings.setup_wizard_version = 2;
        settings.searxng_url = "https://old.example".into();
        let request = InstallRequest {
            root: PathBuf::from(r"D:\Apps\DooglePro"),
            desktop_shortcut: true,
            start_menu_shortcut: false,
            register_programs: true,
            browsers: vec!["brave".into()],
            close_browsers: true,
            reset_wizard: true,
            search_engine: "mojeek".into(),
            searxng_url: String::new(),
            searxng_fallback: "brave".into(),
            vaultwarden_url: "https://vault.example".into(),
            github_repo: "dean-8gr2w/doogle-browser".into(),
            password_builtin: false,
            password_bitwarden: true,
            password_proton: true,
            password_default: "proton".into(),
            clear_feed: false,
        };
        apply_quick_settings(&mut settings, &request);
        assert!(!settings.onboarding_complete);
        assert_eq!(settings.setup_wizard_version, 0);
        assert!(settings.searxng_url.is_empty());
        assert_eq!(settings.search_engine, "mojeek");
        assert_eq!(settings.searxng_fallback, "brave");
        assert_eq!(settings.vaultwarden_url, "https://vault.example");
        assert_eq!(settings.github_repo, "dean-8gr2w/doogle-browser");
        let dir = crate::util::test_dir("installer-ini");
        let saved = InstallerFile::from_request(&request, "1.0.1");
        saved.save(&dir.join("installer.ini")).unwrap();
        let loaded = InstallerFile::load(&dir.join("installer.ini")).unwrap();
        assert_eq!(loaded, saved);
        assert!(std::fs::read_to_string(dir.join("installer.ini")).unwrap().contains("[preferences]"));
        let mut previous = crate::settings::Settings::default();
        previous.search_engine = "startpage".into();
        previous.password_proton = true;
        previous.password_default = "proton".into();
        previous.github_repo = "dean-8gr2w/doogle-browser".into();
        previous.save(&dir.join("settings.json")).unwrap();
        let seeded = InstallerFile::from_settings(&crate::settings::Settings::load(&dir.join("settings.json")).unwrap(), Path::new(r"C:\Users\Dave\AppData\Local\DooglePro"));
        let upgrade = seeded.into_request(true);
        assert!(upgrade.browsers.is_empty());
        assert!(upgrade.close_browsers);
        assert_eq!(upgrade.search_engine, "startpage");
        assert_eq!(upgrade.password_default, "proton");
        assert_eq!(upgrade.github_repo, "dean-8gr2w/doogle-browser");
        std::fs::write(dir.join("DooglePro.exe"), b"MZ").unwrap();
        assert_eq!(remembered_version(&dir.join("missing"), &dir).as_deref(), Some("1.0.0"));
        assert_eq!(upgrade_banner("1.0.3-rc3", "1.0.3-rc4"), "Upgrade: v1.0.3-rc3 → v1.0.3-rc4");
        let mut older = crate::settings::Settings::default();
        older.github_repo.clear();
        let seeded_blank = InstallerFile::from_settings(&older, Path::new(r"C:\DooglePro"));
        assert_eq!(seeded_blank.github_repo, crate::settings::DEFAULT_GITHUB_REPO);
        assert_eq!(crate::VERSION, "1.0.3-rc4");
        assert!(!settings.clear_feed);
        assert_eq!(settings.password_default, "proton");
        assert!(settings.password_proton);
        assert!(!brave_is_installed(Path::new(r"C:\empty")));
        let apps = default_app_values(&layout.exe);
        assert!(apps.iter().any(|item| item.value == "Doogle Pro" && item.data.contains("Capabilities")));
        assert!(apps.iter().any(|item| item.value == "https" && item.data == "DoogleHTML"));
        assert!(apps.iter().any(|item| item.data.contains("DooglePro.exe") && item.data.contains("%1")));
        assert!(!entry.install_location.contains("portable"));
    }
}
