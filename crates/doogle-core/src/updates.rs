//! Engine staging and Doogle Pro beta-channel update plumbing.
//! A newer engine is downloaded and verified, then left staged until the next
//! launch so an open browsing session is not interrupted.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::checksum::verify_file;
use crate::engine::{self, ApplyOutcome, EngineState};
use crate::fetch::Fetcher;
use crate::paths::Layout;
use crate::releases::{parse_app_manifest, select_engine_asset, AppManifest, ENGINE_RELEASE_API};
use crate::settings::Settings;
use crate::util::write_json;
use crate::version::is_newer;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineCheck {
    UpToDate { version: String },
    Staged { version: String },
    Failed { detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCheck {
    NotConfigured,
    UpToDate,
    Available {
        version: String,
        staged: bool,
        notes: String,
    },
    ChannelMismatch {
        manifest_channel: String,
    },
    Failed {
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReport {
    pub engine: EngineCheck,
    pub app: AppCheck,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppUpdateState {
    pub current_version: String,
    pub channel: String,
    pub pending_version: Option<String>,
    pub pending_sha256: Option<String>,
    pub pending_file: Option<String>,
    pub notes: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunningVersion {
    pub version: String,
    pub channel: String,
    pub previous_version: Option<String>,
}

pub fn record_app_version(
    path: &Path,
    version: &str,
    channel: &str,
) -> Result<RunningVersion, String> {
    let previous = if path.exists() {
        let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
        serde_json::from_str::<RunningVersion>(&text)
            .ok()
            .filter(|recorded| recorded.version != version)
            .map(|recorded| recorded.version)
    } else {
        None
    };
    let recorded = RunningVersion {
        version: version.to_string(),
        channel: channel.to_string(),
        previous_version: previous,
    };
    write_json(path, &recorded)?;
    Ok(recorded)
}

pub fn check_for_updates(
    layout: &Layout,
    settings: &Settings,
    fetcher: &dyn Fetcher,
) -> UpdateReport {
    UpdateReport {
        engine: check_engine(layout, fetcher),
        app: check_app(layout, settings, fetcher),
    }
}

fn check_engine(layout: &Layout, fetcher: &dyn Fetcher) -> EngineCheck {
    let state = engine::load_state(&layout.engine_root()).unwrap_or_default();
    let release = match fetcher.get_text(ENGINE_RELEASE_API) {
        Ok(body) => body,
        Err(err) => return EngineCheck::Failed { detail: err },
    };
    let asset = match select_engine_asset(&release) {
        Ok(asset) => asset,
        Err(err) => return EngineCheck::Failed { detail: err },
    };
    let have_binary = engine::current_chrome(&layout.engine_root()).is_some();
    if let Some(current) = &state.current_version {
        if have_binary && !is_newer(&asset.version, current) {
            return EngineCheck::UpToDate {
                version: current.clone(),
            };
        }
    }
    match download_and_stage(layout, &asset.version, &asset.url, &asset.sha256, fetcher) {
        Ok(()) => EngineCheck::Staged {
            version: asset.version,
        },
        Err(err) => EngineCheck::Failed { detail: err },
    }
}

pub fn download_and_stage(
    layout: &Layout,
    version: &str,
    url: &str,
    sha256: &str,
    fetcher: &dyn Fetcher,
) -> Result<(), String> {
    let safe = engine::safe_version_dir(version)?;
    let dest = layout.updates_root().join(format!("engine-{safe}.zip"));
    fetcher.get_to(url, &dest)?;
    if let Err(err) = verify_file(&dest, sha256) {
        let _ = fs::remove_file(&dest);
        return Err(err);
    }
    engine::stage_zip(&layout.engine_root(), &safe, sha256, &dest)
}

fn check_app(layout: &Layout, settings: &Settings, fetcher: &dyn Fetcher) -> AppCheck {
    let url = settings.app_update_manifest_url.trim();
    if url.is_empty() {
        return AppCheck::NotConfigured;
    }
    let body = match fetcher.get_text(url) {
        Ok(body) => body,
        Err(err) => return AppCheck::Failed { detail: err },
    };
    let manifest = match parse_app_manifest(&body) {
        Ok(manifest) => manifest,
        Err(err) => return AppCheck::Failed { detail: err },
    };
    if !manifest
        .channel
        .eq_ignore_ascii_case(&settings.update_channel)
    {
        return AppCheck::ChannelMismatch {
            manifest_channel: manifest.channel,
        };
    }
    if !is_newer(&manifest.version, env!("CARGO_PKG_VERSION")) {
        return AppCheck::UpToDate;
    }
    match stage_app_update(layout, &manifest, fetcher) {
        Ok(staged) => AppCheck::Available {
            version: manifest.version,
            staged,
            notes: manifest.notes,
        },
        Err(err) => AppCheck::Failed { detail: err },
    }
}

fn stage_app_update(
    layout: &Layout,
    manifest: &AppManifest,
    fetcher: &dyn Fetcher,
) -> Result<bool, String> {
    let Some(url) = &manifest.download_url else {
        let state = AppUpdateState {
            current_version: env!("CARGO_PKG_VERSION").into(),
            channel: manifest.channel.clone(),
            pending_version: Some(manifest.version.clone()),
            pending_sha256: None,
            pending_file: None,
            notes: Some(manifest.notes.clone()),
            last_error: None,
        };
        write_json(&layout.app_update_path(), &state)?;
        return Ok(false);
    };
    let sha = manifest
        .sha256
        .clone()
        .ok_or_else(|| "app update URL requires a sha256".to_string())?;
    let file_name = format!("DooglePro-{}.zip", manifest.version);
    let dest = layout.updates_root().join(&file_name);
    fetcher.get_to(url, &dest)?;
    if let Err(err) = verify_file(&dest, &sha) {
        let _ = fs::remove_file(&dest);
        return Err(err);
    }
    let state = AppUpdateState {
        current_version: env!("CARGO_PKG_VERSION").into(),
        channel: manifest.channel.clone(),
        pending_version: Some(manifest.version.clone()),
        pending_sha256: Some(sha),
        pending_file: Some(file_name),
        notes: Some(manifest.notes.clone()),
        last_error: None,
    };
    write_json(&layout.app_update_path(), &state)?;
    Ok(true)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateJob {
    pub phase: String,
    pub received: u64,
    pub total: u64,
    pub message: String,
}

impl UpdateJob {
    pub fn idle() -> Self {
        Self {
            phase: "idle".into(),
            received: 0,
            total: 0,
            message: String::new(),
        }
    }
}

pub fn cache_github_release(
    layout: &Layout,
    repo: &str,
    fetcher: &dyn Fetcher,
) -> Result<(), String> {
    let release = load_setup_release(repo, env!("CARGO_PKG_VERSION"), fetcher)?;
    let view = github_release_view(env!("CARGO_PKG_VERSION"), &release);
    write_json(&layout.updates_root().join("github-latest.json"), &view)
}

pub fn load_setup_release(repo: &str, current: &str, fetcher: &dyn Fetcher) -> Result<crate::releases::SetupRelease, String> {
    if let Ok(url) = crate::releases::github_releases_api(repo) {
        if let Ok(body) = fetcher.get_text(&url) {
            if let Ok(release) = crate::releases::select_best_setup_release(&body, current) {
                return Ok(release);
            }
        }
    }
    let url = crate::releases::github_latest_api(repo)?;
    let body = fetcher.get_text(&url)?;
    crate::releases::parse_setup_release(&body)
}

pub fn github_release_view(current: &str, release: &crate::releases::SetupRelease) -> Value {
    json!({
        "current_version": current,
        "latest_version": release.version,
        "update_available": crate::version::is_newer(&release.version, current),
        "release_notes": release.notes,
        "asset_name": release.asset_name,
        "asset_size": release.asset_size,
        "download_url": release.download_url,
        "html_url": release.html_url
    })
}

pub fn install_setup_release(
    updates_root: &Path,
    release: &crate::releases::SetupRelease,
    checksum_text: Option<&str>,
    asset_bytes_ready: &Path,
) -> Result<PathBuf, String> {
    if let Some(text) = checksum_text {
        let expected = crate::releases::sha256_from_sums(text, &release.asset_name)
            .ok_or_else(|| "checksum file does not list the setup asset".to_string())?;
        if let Err(err) = verify_file(asset_bytes_ready, &expected) {
            let _ = fs::remove_file(asset_bytes_ready);
            return Err(err);
        }
    }
    if release.asset_name.to_ascii_lowercase().ends_with(".exe") {
        return Ok(asset_bytes_ready.to_path_buf());
    }
    let unpacked = updates_root.join("setup-unpacked");
    let _ = fs::remove_dir_all(&unpacked);
    engine::extract_zip(asset_bytes_ready, &unpacked)?;
    find_setup_exe(&unpacked).ok_or_else(|| "the update zip did not contain DoogleProSetup.exe".into())
}

fn find_setup_exe(root: &Path) -> Option<PathBuf> {
    let mut found = None;
    fn walk(dir: &Path, found: &mut Option<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| {
                    let lower = name.to_ascii_lowercase();
                    lower.starts_with("doogleprosetup") && lower.ends_with(".exe")
                })
                .unwrap_or(false)
            {
                *found = Some(path);
            }
        }
    }
    walk(root, &mut found);
    found
}

pub fn launch_setup(exe: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new(exe);
    command.arg("--upgrade");
    crate::process::hide_console_window(&mut command);
    command.spawn().map(|_| ()).map_err(|err| err.to_string())
}

pub fn render_windows_apply_script(install_dir: &Path, staged_zip: &Path) -> String {
    let install = install_dir.display();
    let staged = staged_zip.display();
    format!(
        "@echo off\r\n\
         rem Doogle Pro beta self-update. The launcher has already verified the SHA-256.\r\n\
         timeout /t 2 /nobreak >nul\r\n\
         tar -xf \"{staged}\" -C \"{install}\"\r\n\
         if errorlevel 1 exit /b 1\r\n\
         start \"\" \"{install}\\DooglePro.exe\"\r\n"
    )
}

pub fn prepare_engine(
    layout: &Layout,
    fetcher: &dyn Fetcher,
    in_use: bool,
    probe: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<EngineState, String> {
    let outcome = engine::apply_pending(&layout.engine_root(), in_use, probe)?;
    if let Some(chrome) = engine::current_chrome(&layout.engine_root()) {
        if !in_use {
            let _ = crate::peicon::repair_shrunk_resources(&chrome);
        }
        let _ = outcome;
        return engine::load_state(&layout.engine_root());
    }
    if matches!(outcome, ApplyOutcome::Busy) {
        return Err("the browser is still using the engine, so the update stayed staged".into());
    }
    let report = check_for_updates(layout, &Settings::default(), fetcher);
    match report.engine {
        EngineCheck::Staged { .. } => {
            let applied = engine::apply_pending(&layout.engine_root(), false, probe)?;
            match applied {
                ApplyOutcome::Applied { .. } => engine::load_state(&layout.engine_root()),
                ApplyOutcome::NoPending => Err("the engine download did not stay staged".into()),
                ApplyOutcome::RolledBack { failed_version, .. } => Err(format!(
                    "engine {failed_version} failed to start and was rolled back"
                )),
                ApplyOutcome::Busy => Err("engine files are in use".into()),
                ApplyOutcome::Failed { detail } => Err(detail),
            }
        }
        EngineCheck::UpToDate { version } => Err(format!(
            "Ungoogled Chromium {version} is recorded but chrome.exe is missing"
        )),
        EngineCheck::Failed { detail } => Err(detail),
    }
}

pub fn format_update_report(report: &UpdateReport) -> String {
    let engine = match &report.engine {
        EngineCheck::UpToDate { version } => format!("Ungoogled Chromium {version} is up to date."),
        EngineCheck::Staged { version } => format!(
            "Ungoogled Chromium {version} is staged. It replaces the current engine the next time Doogle Pro starts, and rolls back if that build does not start."
        ),
        EngineCheck::Failed { detail } => format!("Chromium update check failed: {detail}"),
    };
    let app = match &report.app {
        AppCheck::NotConfigured => {
            "Doogle Pro beta updates are not configured. Set a manifest URL in Settings when Dean publishes one."
                .into()
        }
        AppCheck::UpToDate => "Doogle Pro is up to date on the beta channel.".into(),
        AppCheck::Available {
            version,
            staged,
            notes,
        } => {
            let staged = if *staged {
                "The zip was downloaded and the SHA-256 matched. Run the generated apply script after closing Doogle Pro."
            } else {
                "No download URL was included."
            };
            format!("Doogle Pro {version} is available. {staged} {notes}")
        }
        AppCheck::ChannelMismatch { manifest_channel } => {
            format!("The manifest is for the {manifest_channel} channel, so it was left alone.")
        }
        AppCheck::Failed { detail } => format!("Doogle Pro update check failed: {detail}"),
    };
    format!("{engine}\n{app}")
}

pub fn update_report_json(report: &UpdateReport) -> Value {
    json!({
        "engine": match &report.engine {
            EngineCheck::UpToDate { version } => json!({"state": "up_to_date", "version": version}),
            EngineCheck::Staged { version } => json!({"state": "staged", "version": version}),
            EngineCheck::Failed { detail } => json!({"state": "failed", "detail": detail}),
        },
        "app": match &report.app {
            AppCheck::NotConfigured => json!({"state": "not_configured"}),
            AppCheck::UpToDate => json!({"state": "up_to_date"}),
            AppCheck::Available { version, staged, notes } => json!({"state": "available", "version": version, "staged": staged, "notes": notes}),
            AppCheck::ChannelMismatch { manifest_channel } => json!({"state": "channel_mismatch", "channel": manifest_channel}),
            AppCheck::Failed { detail } => json!({"state": "failed", "detail": detail}),
        }
    })
}

pub fn load_app_update(path: &Path) -> Option<AppUpdateState> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn staged_app_zip(layout: &Layout) -> Option<PathBuf> {
    let state = load_app_update(&layout.app_update_path())?;
    let name = state.pending_file?;
    let path = layout.updates_root().join(name);
    path.is_file().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::ScriptedFetcher;
    use std::io::Write;
    use zip::write::FileOptions;
    use zip::CompressionMethod;
    use zip::ZipWriter;

    fn engine_zip(dir: &Path) -> (Vec<u8>, String) {
        let zip_path = dir.join("make.zip");
        let file = fs::File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = FileOptions::default().compression_method(CompressionMethod::Stored);
        writer.start_file("chrome.exe", options).unwrap();
        writer.write_all(b"engine").unwrap();
        writer.finish().unwrap();
        let bytes = fs::read(&zip_path).unwrap();
        let sha = crate::checksum::sha256_hex(&bytes);
        (bytes, sha)
    }

    #[test]
    fn stages_a_newer_verified_engine_and_leaves_an_older_one_alone() {
        let dir = crate::util::test_dir("updates");
        let layout = Layout::new(&dir);
        layout.ensure().unwrap();
        let (bytes, sha) = engine_zip(&dir);
        let url = "https://example.invalid/ungoogled-chromium_2.0.0_windows_x64.zip";
        let release = format!(
            r#"{{"tag_name":"2.0.0","assets":[{{"name":"ungoogled-chromium_2.0.0_windows_x64.zip","browser_download_url":"{url}","digest":"sha256:{sha}"}}]}}"#
        );
        let mut fetcher = ScriptedFetcher::default();
        fetcher
            .texts
            .insert(ENGINE_RELEASE_API.into(), release.clone());
        fetcher.files.insert(url.into(), bytes.clone());
        let mut settings = Settings::default();
        let report = check_for_updates(&layout, &settings, &fetcher);
        assert_eq!(
            report.engine,
            EngineCheck::Staged {
                version: "2.0.0".into()
            }
        );
        assert_eq!(report.app, AppCheck::NotConfigured);
        assert!(engine::load_state(&layout.engine_root())
            .unwrap()
            .pending
            .is_some());
        let hits = fetcher.hits.lock().unwrap().clone();
        assert!(hits.iter().any(|hit| hit == url));

        fs::create_dir_all(layout.engine_root().join("current")).unwrap();
        fs::write(
            layout.engine_root().join("current").join("chrome.exe"),
            b"installed",
        )
        .unwrap();
        engine::save_state(
            &layout.engine_root(),
            &EngineState {
                current_version: Some("9.0.0".into()),
                ..engine::load_state(&layout.engine_root()).unwrap()
            },
        )
        .unwrap();
        fetcher.hits.lock().unwrap().clear();
        fetcher.texts.insert(ENGINE_RELEASE_API.into(), release);
        let report = check_for_updates(&layout, &settings, &fetcher);
        assert_eq!(
            report.engine,
            EngineCheck::UpToDate {
                version: "9.0.0".into()
            }
        );
        assert!(!fetcher.hits.lock().unwrap().iter().any(|hit| hit == url));

        settings.app_update_manifest_url = "https://example.invalid/manifest.json".into();
        settings.update_channel = "beta".into();
        fetcher.texts.insert(
            settings.app_update_manifest_url.clone(),
            r#"{"channel":"stable","version":"9.0.0","notes":"no"}"#.into(),
        );
        let mismatch = check_for_updates(&layout, &settings, &fetcher);
        assert!(matches!(mismatch.app, AppCheck::ChannelMismatch { .. }));

        let app_bytes = b"doogle-zip";
        let app_sha = crate::checksum::sha256_hex(app_bytes);
        fetcher.texts.insert(
            settings.app_update_manifest_url.clone(),
            format!(
                r#"{{"channel":"beta","version":"1.1.0","notes":"Beta fix","windows_x64":{{"url":"https://example.invalid/app.zip","sha256":"{app_sha}"}}}}"#
            ),
        );
        fetcher
            .files
            .insert("https://example.invalid/app.zip".into(), app_bytes.to_vec());
        let available = check_for_updates(&layout, &settings, &fetcher);
        match available.app {
            AppCheck::Available {
                ref version,
                staged,
                ..
            } => {
                assert_eq!(version, "1.1.0");
                assert!(staged);
            }
            other => panic!("unexpected {other:?}"),
        }
        let script = render_windows_apply_script(
            Path::new("C:\\DooglePro"),
            Path::new("C:\\DooglePro\\updates\\DooglePro-1.1.0.zip"),
        );
        assert!(script.contains("timeout /t 2"));
        assert!(script.contains("DooglePro-1.1.0.zip"));
        assert!(script.contains("DooglePro.exe"));
        let text = format_update_report(&available);
        assert!(text.contains("staged") || text.contains("1.1.0"));
    }

    #[test]
    fn version_file_remembers_the_previous_build() {
        let dir = crate::util::test_dir("app-version");
        let path = dir.join("app-version.json");
        fs::write(
            &path,
            r#"{"version":"0.9.0","channel":"beta","previous_version":null}"#,
        )
        .unwrap();
        let recorded = record_app_version(&path, "1.0.0", "beta").unwrap();
        assert_eq!(recorded.previous_version.as_deref(), Some("0.9.0"));
        assert_eq!(recorded.version, "1.0.0");
    }

    #[test]
    fn bad_checksum_does_not_stage() {
        let dir = crate::util::test_dir("bad-engine");
        let layout = Layout::new(&dir);
        layout.ensure().unwrap();
        let mut fetcher = ScriptedFetcher::default();
        fetcher
            .files
            .insert("https://example.invalid/e.zip".into(), b"nope".to_vec());
        let err = download_and_stage(
            &layout,
            "1.0.0",
            "https://example.invalid/e.zip",
            &crate::checksum::sha256_hex(b"other"),
            &fetcher,
        )
        .unwrap_err();
        assert!(err.contains("SHA-256"));
        assert!(engine::load_state(&layout.engine_root())
            .unwrap()
            .pending
            .is_none());
    }
}
