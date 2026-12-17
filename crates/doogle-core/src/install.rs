//! Per-user install layout. The program lives in `%LocalAppData%\DooglePro`.
//! Shortcuts and Add/Remove Programs stay in the current user's registry and
//! profile, so setup does not ask for an administrator password.

use std::path::{Path, PathBuf};

use crate::VERSION;

pub const INSTALL_DIR_NAME: &str = "DooglePro";
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\DooglePro";
pub const APP_USER_MODEL_ID: &str = "Doogle.DooglePro";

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

pub fn layout_under(local_app_data: &Path) -> InstallLayout {
    let root = install_root(local_app_data);
    InstallLayout {
        exe: root.join("DooglePro.exe"),
        setup: root.join("DoogleProSetup.exe"),
        readme: root.join("README.md"),
        license: root.join("LICENSE"),
        icon: root.join("assets").join("doogle.ico"),
        logo: root.join("assets").join("doogle.svg"),
        policies_script: root.join("scripts").join("install-policies.ps1"),
        root,
    }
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
    ShortcutSpec {
        lnk,
        target: layout.exe.clone(),
        icon: layout.icon.clone(),
        working_dir: layout.root.clone(),
        description: "Doogle Pro".into(),
    }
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
        assert_eq!(start.icon, layout.icon);
        assert_eq!(desk.target, layout.exe);
        let entry = uninstall_entry(&layout);
        assert_eq!(entry.key, UNINSTALL_KEY);
        assert!(entry.uninstall_string.contains("DoogleProSetup.exe"));
        assert!(entry.uninstall_string.contains("--uninstall"));
        assert_eq!(entry.display_version, "1.0.0");
        assert!(!entry.install_location.contains("portable"));
    }
}
