//! Data locations. Nothing here assumes a home LAN or a particular Windows user.
//!
//! Resolution order for the data root:
//! 1. `--data-dir`
//! 2. `DOOGLE_PRO_HOME`
//! 3. `<directory of DooglePro.exe>/data` when a `portable` marker sits beside the exe
//! 4. `%APPDATA%\DooglePro` (`dirs::config_dir()/DooglePro` elsewhere)

use std::fs;
use std::path::{Path, PathBuf};

pub const APP_DIR_NAME: &str = "DooglePro";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn engine_root(&self) -> PathBuf {
        self.root.join("engine")
    }
    pub fn profile_root(&self) -> PathBuf {
        self.root.join("profile")
    }
    pub fn profile_dir(&self, name: &str) -> PathBuf {
        self.profile_root().join(name)
    }
    pub fn themes_root(&self) -> PathBuf {
        self.root.join("themes")
    }
    pub fn extensions_root(&self) -> PathBuf {
        self.root.join("extensions")
    }
    pub fn diagnostics_root(&self) -> PathBuf {
        self.root.join("diagnostics")
    }
    pub fn updates_root(&self) -> PathBuf {
        self.root.join("updates")
    }
    pub fn logs_root(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn log_path(&self) -> PathBuf {
        self.logs_root().join("launcher.log")
    }
    pub fn policy_path(&self) -> PathBuf {
        self.root.join("policies").join("doogle-pro-policy.json")
    }
    pub fn runtime_path(&self) -> PathBuf {
        self.root.join("runtime.json")
    }
    pub fn version_path(&self) -> PathBuf {
        self.root.join("app-version.json")
    }
    pub fn app_update_path(&self) -> PathBuf {
        self.root.join("app-update.json")
    }
    pub fn welcomed_path(&self) -> PathBuf {
        self.root.join("welcomed")
    }

    pub fn ensure(&self) -> Result<(), String> {
        for dir in [
            self.root.clone(),
            self.engine_root(),
            self.profile_root(),
            self.themes_root(),
            self.extensions_root(),
            self.diagnostics_root(),
            self.updates_root(),
            self.logs_root(),
            self.root.join("policies"),
        ] {
            fs::create_dir_all(dir).map_err(|err| err.to_string())?;
        }
        Ok(())
    }
}

pub fn resolve_data_root(
    explicit: Option<&Path>,
    exe_dir: &Path,
    env_home: Option<&Path>,
) -> PathBuf {
    if let Some(path) = explicit {
        if !path.as_os_str().is_empty() {
            return path.to_path_buf();
        }
    }
    if let Some(path) = env_home {
        if !path.as_os_str().is_empty() {
            return path.to_path_buf();
        }
    }
    if exe_dir.join("portable").is_file() {
        return exe_dir.join("data");
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR_NAME)
}

pub fn resolve_download_dir(
    configured: &str,
    known_downloads: Option<PathBuf>,
    data_root: &Path,
) -> PathBuf {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_dir() {
            return path;
        }
    }
    if let Some(downloads) = known_downloads {
        if downloads.is_dir() {
            return downloads;
        }
    }
    data_root.join("Downloads")
}

pub fn exe_directory() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_root_prefers_explicit_then_env_then_portable() {
        let dir = crate::util::test_dir("paths");
        let exe = dir.join("app");
        fs::create_dir_all(&exe).unwrap();
        fs::write(exe.join("portable"), b"").unwrap();
        let explicit = dir.join("explicit");
        let env = dir.join("env");
        assert_eq!(
            resolve_data_root(Some(&explicit), &exe, Some(&env)),
            explicit
        );
        assert_eq!(resolve_data_root(None, &exe, Some(&env)), env);
        assert_eq!(resolve_data_root(None, &exe, None), exe.join("data"));
        let plain = dir.join("installed");
        fs::create_dir_all(&plain).unwrap();
        let resolved = resolve_data_root(None, &plain, None);
        assert!(resolved.ends_with(APP_DIR_NAME));
        assert!(!resolved.to_string_lossy().contains("192.168."));
    }

    #[test]
    fn missing_custom_download_folder_falls_back() {
        let dir = crate::util::test_dir("downloads");
        let missing = dir.join("gone");
        let fallback = dir.join("Downloads");
        fs::create_dir_all(&fallback).unwrap();
        let resolved =
            resolve_download_dir(missing.to_str().unwrap(), Some(fallback.clone()), &dir);
        assert_eq!(resolved, fallback);
        let empty = resolve_download_dir("  ", None, &dir);
        assert_eq!(empty, dir.join("Downloads"));
    }
}
