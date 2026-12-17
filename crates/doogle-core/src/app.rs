//! Process entry. The Windows build downloads Ungoogled Chromium, applies a
//! staged update before the window opens, and keeps the localhost control
//! center running for search fallback.

use crate::blocking::installed_ublock_dir;
use crate::brave;
use crate::cli::{self, Action, Cli};
use crate::control::{self, launcher_banner, ControlCenter};
use crate::diagnostics::{self, DiagnosticInput};
use crate::engine;
use crate::fetch::{CurlFetcher, Fetcher};
use crate::paths::{self, resolve_download_dir, Layout};
use crate::privacy::{self, LaunchInput};
use crate::process::{self, probe_chrome};
use crate::search;
use crate::settings::{sanitize_profile_name, Settings};
use crate::themes;
use crate::updates::{self, AppCheck, EngineCheck};
use crate::{CHANNEL, VERSION};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;

pub fn run() -> i32 {
    match run_inner() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("Doogle Pro: {err}");
            1
        }
    }
}

fn run_inner() -> Result<i32, String> {
    let args: Vec<String> = std::env::args().collect();
    let cli = cli::parse_args(&args)?;
    match cli.action {
        Action::Help => {
            println!("{}", cli::help_text());
            return Ok(0);
        }
        Action::Version => {
            println!("Doogle Pro {VERSION} ({CHANNEL})");
            return Ok(0);
        }
        Action::PrintFlags => {
            println!("{}", privacy::hardened_switches(true).join("\n"));
            return Ok(0);
        }
        _ => {}
    }

    let exe_dir = paths::exe_directory();
    let env_home = std::env::var_os("DOOGLE_PRO_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty());
    let root = paths::resolve_data_root(cli.data_dir.as_deref(), &exe_dir, env_home.as_deref());
    let layout = Layout::new(root);
    layout.ensure()?;
    let _ = updates::record_app_version(&layout.version_path(), VERSION, CHANNEL);
    let settings = Settings::load(&layout.settings_path())?;
    let fetcher = CurlFetcher::detect()?;

    match cli.action {
        Action::ExportDiagnostics => export_diagnostics(&layout, &settings, &cli),
        Action::ImportBrave => import_brave(&layout, &settings, &cli),
        Action::CheckUpdates => {
            let report = updates::check_for_updates(&layout, &settings, &fetcher);
            println!("{}", updates::format_update_report(&report));
            let failed = matches!(report.engine, EngineCheck::Failed { .. })
                || matches!(report.app, AppCheck::Failed { .. });
            Ok(if failed { 1 } else { 0 })
        }
        Action::Launch | Action::Settings => {
            launch(&layout, settings, &cli, &exe_dir, Box::new(fetcher))
        }
        Action::Help | Action::Version | Action::PrintFlags => Ok(0),
    }
}

fn launch(
    layout: &Layout,
    mut settings: Settings,
    cli: &Cli,
    install_dir: &Path,
    fetcher: Box<dyn Fetcher>,
) -> Result<i32, String> {
    if !cfg!(windows) {
        return Err(
            "Doogle Pro launches Ungoogled Chromium for Windows x64. This command is running on another operating system. Use the Windows package on the PC where you want the browser."
                .into(),
        );
    }
    themes::install_builtin_themes(&layout.themes_root())?;
    let preferred = settings.loopback_port();
    let listener = match control::bind_loopback(preferred) {
        Ok(listener) => listener,
        Err(_) => {
            if control::health_is_doogle(preferred) {
                return open_secondary(layout, cli, preferred);
            }
            let listener = control::bind_loopback(0).map_err(|err| err.to_string())?;
            settings.local_port = listener.local_addr().map_err(|err| err.to_string())?.port();
            settings.save(&layout.settings_path())?;
            listener
        }
    };
    let port = listener.local_addr().map_err(|err| err.to_string())?.port();
    println!("Checking the Ungoogled Chromium engine…");
    let _engine = updates::prepare_engine(layout, fetcher.as_ref(), false, &|path| {
        probe_chrome(path).map(|_| ())
    })?;
    let open_settings = cli.action == Action::Settings;
    let urls = startup_urls(layout, &cli.urls, open_settings, port);
    let plan = build_launch_plan(layout, &settings, &urls, cli.private, port)?;
    process::spawn_detached(&plan.chrome, &plan.args)?;
    let _ = fs::write(layout.welcomed_path(), b"1");
    write_runtime(layout, port)?;
    write_apply_script_if_needed(layout, install_dir)?;
    let center = Arc::new(Mutex::new(ControlCenter {
        layout: layout.clone(),
        token: control::new_token(),
        settings,
        fetcher,
        probe_cache: None,
        brave_root: None,
        brave_listed: None,
        last_report: None,
    }));
    let background_layout = layout.clone();
    let background_settings = {
        let guard = center.lock().unwrap_or_else(|err| err.into_inner());
        guard.settings.clone()
    };
    thread::spawn(move || {
        // The background check stages a newer engine. It does not restart Chromium.
        let fetcher = match CurlFetcher::detect() {
            Ok(fetcher) => fetcher,
            Err(err) => {
                eprintln!("Doogle Pro update check skipped: {err}");
                return;
            }
        };
        let report = updates::check_for_updates(&background_layout, &background_settings, &fetcher);
        println!("{}", updates::format_update_report(&report));
    });
    println!("{}", launcher_banner(port));
    let shutdown = Arc::new(AtomicBool::new(false));
    control::serve(listener, center, shutdown);
    Ok(0)
}

fn open_secondary(layout: &Layout, cli: &Cli, port: u16) -> Result<i32, String> {
    let chrome = engine::current_chrome(&layout.engine_root())
        .ok_or_else(|| "Doogle Pro is already running, but chrome.exe is missing".to_string())?;
    let mut args = vec![format!(
        "--user-data-dir={}",
        layout.profile_root().display()
    )];
    if cli.action == Action::Settings || cli.urls.is_empty() {
        args.push(format!("http://127.0.0.1:{port}/"));
    }
    args.extend(cli.urls.iter().cloned());
    process::spawn_detached(&chrome, &args)?;
    println!("Doogle Pro is already running. Opened another window.");
    Ok(0)
}

pub fn startup_urls(
    layout: &Layout,
    requested: &[String],
    open_settings: bool,
    port: u16,
) -> Vec<String> {
    let home = format!("http://127.0.0.1:{port}/");
    if open_settings {
        let mut urls = vec![home];
        urls.extend(requested.iter().cloned());
        return urls;
    }
    if !requested.is_empty() {
        return requested.to_vec();
    }
    if !layout.welcomed_path().exists() {
        return vec![home];
    }
    Vec::new()
}

pub struct LaunchPlan {
    pub chrome: PathBuf,
    pub args: Vec<String>,
    pub port: u16,
}

pub fn extension_dirs(layout: &Layout, settings: &Settings) -> Vec<String> {
    let mut dirs = Vec::new();
    if let Some(id) = themes::parse_theme_id(&settings.theme) {
        let dir = layout.themes_root().join(themes::theme_by_id(id).id);
        if dir.join("manifest.json").is_file() {
            dirs.push(dir.display().to_string());
        }
    }
    if settings.ublock_enabled {
        if let Some(dir) = installed_ublock_dir(&layout.extensions_root()) {
            dirs.push(dir.display().to_string());
        }
    }
    dirs
}

pub fn build_launch_plan(
    layout: &Layout,
    settings: &Settings,
    urls: &[String],
    incognito: bool,
    port: u16,
) -> Result<LaunchPlan, String> {
    layout.ensure()?;
    themes::install_builtin_themes(&layout.themes_root())?;
    let chrome = engine::current_chrome(&layout.engine_root())
        .ok_or_else(|| "Ungoogled Chromium is not installed yet".to_string())?;
    let profile = sanitize_profile_name(&settings.profile_directory)?;
    let download_dir =
        resolve_download_dir(&settings.download_dir, dirs::download_dir(), &layout.root);
    fs::create_dir_all(&download_dir).map_err(|err| err.to_string())?;
    let extensions = extension_dirs(layout, settings);
    let input = LaunchInput {
        user_data_dir: &layout.profile_root(),
        profile_directory: &profile,
        search_port: port,
        download_dir: &download_dir,
        ask_where_to_save: settings.ask_where_to_save,
        hardware_acceleration: settings.hardware_acceleration,
        show_bookmark_bar: settings.show_bookmark_bar,
        restore_on_startup: settings.restore_on_startup,
        extensions: &extensions,
        urls,
        incognito,
    };
    privacy::apply_profile_files(
        &layout.profile_dir(&profile),
        &layout.profile_root().join("Local State"),
        &layout.policy_path(),
        &input,
    )?;
    Ok(LaunchPlan {
        chrome,
        args: privacy::chromium_args(&input),
        port,
    })
}

fn write_runtime(layout: &Layout, port: u16) -> Result<(), String> {
    crate::util::write_json(
        &layout.runtime_path(),
        &serde_json::json!({
            "pid": std::process::id(),
            "port": port,
            "version": VERSION
        }),
    )
}

fn write_apply_script_if_needed(layout: &Layout, install_dir: &Path) -> Result<(), String> {
    let Some(zip) = updates::staged_app_zip(layout) else {
        return Ok(());
    };
    let script = updates::render_windows_apply_script(install_dir, &zip);
    let path = layout.updates_root().join("apply-doogle-pro-update.cmd");
    crate::util::write_atomic(&path, script.as_bytes())
}

fn export_diagnostics(layout: &Layout, settings: &Settings, cli: &Cli) -> Result<i32, String> {
    let dest = cli
        .diagnostics_out
        .clone()
        .unwrap_or_else(|| layout.diagnostics_root().join("doogle-pro-feedback.zip"));
    let state = engine::load_state(&layout.engine_root()).unwrap_or_default();
    let configured = search::normalize_searxng(&settings.searxng_url);
    let input = DiagnosticInput {
        app_version: VERSION.into(),
        channel: CHANNEL.into(),
        engine_version: state.current_version,
        pending_engine: state.pending.map(|pending| pending.version),
        previous_engine: state.previous_version,
        theme: settings.theme.clone(),
        searxng_configured: configured.is_some(),
        searxng_reachable: None,
        effective_search: "duckduckgo".into(),
        ublock_enabled: settings.ublock_enabled,
        ublock_installed: installed_ublock_dir(&layout.extensions_root()).is_some(),
        hardware_acceleration: settings.hardware_acceleration,
        bookmark_bar: settings.show_bookmark_bar,
        profile: settings.profile_directory.clone(),
        app_update_configured: !settings.app_update_manifest_url.trim().is_empty(),
        app_update_version: None,
        last_engine_failure: state.last_failure,
        brave_extensions_listed: None,
        note: cli.note.clone().unwrap_or_default(),
    };
    diagnostics::write_bundle(&dest, &input)?;
    println!("{}", dest.display());
    Ok(0)
}

fn import_brave(layout: &Layout, settings: &Settings, cli: &Cli) -> Result<i32, String> {
    let root = brave::brave_user_data_dir(None);
    let report = brave::import_brave(
        &root,
        cli.brave_profile.as_deref(),
        &layout.profile_dir(&settings.profile_directory),
    )?;
    println!(
        "Imported {} bookmarks from {} ({} already present).",
        report.bookmarks.added, report.profile_name, report.bookmarks.skipped
    );
    println!(
        "Listed {} extensions. Skipped {} component extensions. Brave was not modified.",
        report.extensions.listed.len(),
        report.extensions.skipped_components
    );
    for item in &report.extensions.listed {
        let state = if item.enabled { "enabled" } else { "disabled" };
        println!("- {} {} ({state})", item.name, item.version);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_plan_uses_the_local_search_redirect_and_a_theme() {
        let dir = crate::util::test_dir("launch-plan");
        let layout = Layout::new(&dir);
        layout.ensure().unwrap();
        fs::create_dir_all(layout.engine_root().join("current")).unwrap();
        fs::write(
            layout.engine_root().join("current").join("chrome.exe"),
            b"chrome",
        )
        .unwrap();
        let settings = Settings::default();
        let plan = build_launch_plan(&layout, &settings, &[], false, 47331).unwrap();
        let joined = plan.args.join(" ");
        assert!(joined.contains("--disable-sync"));
        assert!(plan.args.iter().any(|arg| arg.contains("bob-hud-dark")));
        assert!(!joined.contains("--disable-gpu"));
        assert!(!joined.to_ascii_lowercase().contains("webview"));
        let prefs = fs::read_to_string(layout.profile_dir("Default").join("Preferences")).unwrap();
        assert!(prefs.contains("enable_do_not_track"));
        assert!(prefs.contains("https_only_mode_enabled"));
        assert!(prefs.contains("show_on_all_tabs"));
        assert!(prefs.contains("http://127.0.0.1:47331/search?q={searchTerms}"));
        assert!(layout.policy_path().is_file());
        let policy = fs::read_to_string(layout.policy_path()).unwrap();
        assert!(policy.contains("force_balanced_enabled"));
        assert!(!policy.to_ascii_lowercase().contains("google.com"));
        assert!(startup_urls(&layout, &[], true, 9)
            .iter()
            .any(|url| url.contains(":9/")));
    }
}
