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
use crate::util::append_log;
use crate::{CHANNEL, VERSION};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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
    let log_path = layout.log_path();
    if let Err(err) = themes::install_builtin_themes(&layout.themes_root()) {
        log_err(&log_path, &err);
        return Err(err);
    }
    let preferred = settings.loopback_port();
    if control::health_is_doogle(preferred) {
        return open_secondary(layout, cli, preferred);
    }
    let listener = match control::bind_loopback(preferred) {
        Ok(listener) => listener,
        Err(_) => {
            if wait_until_healthy(preferred) {
                return open_secondary(layout, cli, preferred);
            }
            let listener = control::bind_loopback(0).map_err(|err| {
                log_err(&log_path, &err.to_string());
                err.to_string()
            })?;
            settings.local_port = listener.local_addr().map_err(|err| err.to_string())?.port();
            settings.save(&layout.settings_path())?;
            listener
        }
    };
    let port = listener.local_addr().map_err(|err| err.to_string())?.port();
    write_runtime(layout, port)?;
    let open_settings = cli.action == Action::Settings;
    let background_settings = settings.clone();
    let center = Arc::new(Mutex::new(ControlCenter {
        layout: layout.clone(),
        token: control::new_token(),
        settings,
        fetcher,
        probe_cache: None,
        brave_root: None,
        chrome_root: None,
        brave_listed: None,
        last_report: None,
        toolbar_note: String::new(),
        progress: Arc::new(Mutex::new(crate::updates::UpdateJob::idle())),
    }));
    let shutdown = Arc::new(AtomicBool::new(false));
    let server_shutdown = shutdown.clone();
    let server_center = Arc::clone(&center);
    let server = thread::spawn(move || control::serve(listener, server_center, server_shutdown));
    append_log(&log_path, &launcher_banner(port));

    let background_layout = layout.clone();
    let background_log = log_path.clone();
    thread::spawn(move || {
        let fetcher = match CurlFetcher::detect() {
            Ok(fetcher) => fetcher,
            Err(err) => {
                append_log(&background_log, &format!("update check skipped: {err}"));
                return;
            }
        };
        let report = updates::check_for_updates(&background_layout, &background_settings, &fetcher);
        append_log(&background_log, &updates::format_update_report(&report));
        if let Err(err) = updates::cache_github_release(
            &background_layout,
            background_settings.github_repo(),
            &fetcher,
        ) {
            append_log(&background_log, &format!("GitHub release check skipped: {err}"));
        }
    });

    let engine_fetcher = match CurlFetcher::detect() {
        Ok(fetcher) => fetcher,
        Err(err) => {
            shutdown.store(true, Ordering::Relaxed);
            let _ = server.join();
            let _ = fs::remove_file(layout.runtime_path());
            log_err(&log_path, &err);
            return Err(err);
        }
    };
    let prepared = updates::prepare_engine(layout, &engine_fetcher, false, &|path| {
        probe_chrome(path).map(|_| ())
    });
    if let Err(err) = prepared {
        shutdown.store(true, Ordering::Relaxed);
        let _ = server.join();
        let _ = fs::remove_file(layout.runtime_path());
        log_err(&log_path, &err);
        return Err(err);
    }
    let launch_settings = center_settings(&center);
    let onboarding_complete = launch_settings.onboarding_complete;
    let mut urls = startup_urls(
        layout,
        &cli.urls,
        open_settings,
        onboarding_complete,
        launch_settings.setup_wizard_version,
        port,
    );
    let launch_settings = center_settings(&center);
    let profile_ready = layout
        .profile_dir(&launch_settings.profile_directory)
        .join("Preferences")
        .is_file();
    urls = urls_for_chrome(
        urls,
        &launch_settings.permanent_pins,
        launch_settings.restore_on_startup,
        profile_ready,
    );
    let plan = match build_launch_plan(layout, &center_settings(&center), &urls, cli.private, port)
    {
        Ok(plan) => plan,
        Err(err) => {
            shutdown.store(true, Ordering::Relaxed);
            let _ = server.join();
            let _ = fs::remove_file(layout.runtime_path());
            log_err(&log_path, &err);
            return Err(err);
        }
    };
    #[cfg(windows)]
    register_theme_extensions(layout);
    let mut browser = match process::spawn_hidden(&plan.chrome, &plan.args) {
        Ok(child) => child,
        Err(err) => {
            shutdown.store(true, Ordering::Relaxed);
            let _ = server.join();
            let _ = fs::remove_file(layout.runtime_path());
            log_err(&log_path, &err);
            return Err(err);
        }
    };
    let _ = fs::write(layout.welcomed_path(), b"1");
    write_apply_script_if_needed(layout, install_dir)?;
    append_log(
        &log_path,
        &format!("chrome argv: {}", plan.args.join(" ")),
    );
    append_log(&log_path, "browser process started");
    #[cfg(windows)]
    {
        let stop = shutdown.clone();
        let pid = browser.id();
        let engine = layout.engine_root().join("current");
        let versioned = crate::install::versioned_icon_path(&layout.root, VERSION);
        let icon = if versioned.is_file() {
            versioned
        } else {
            layout.root.join("doogle.ico")
        };
        crate::winicon::set_app_user_model_id();
        thread::spawn(move || crate::winicon::paint_browser_icons(stop, pid, engine, icon));
    }
    match browser.wait() {
        Ok(status) => append_log(&log_path, &format!("browser process exited ({status})")),
        Err(err) => append_log(&log_path, &format!("browser wait failed: {err}")),
    }
    shutdown.store(true, Ordering::Relaxed);
    let _ = server.join();
    let _ = fs::remove_file(layout.runtime_path());
    Ok(0)
}

fn center_settings(center: &Arc<Mutex<ControlCenter>>) -> Settings {
    center
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .settings
        .clone()
}

#[cfg(windows)]
fn register_theme_extensions(layout: &Layout) {
    use std::process::Command;
    for theme in themes::builtin_themes() {
        let dir = layout.themes_root().join(theme.id);
        let entry = crate::extid::external_extension(&dir.display().to_string(), "1.0.0", true);
        for command_line in crate::extid::registry_add_commands(&entry) {
            if command_line.is_empty() {
                continue;
            }
            let mut command = Command::new(&command_line[0]);
            command.args(&command_line[1..]);
            crate::process::hide_console_window(&mut command);
            let _ = command.output();
        }
    }
    append_log(
        &layout.log_path(),
        "registered Doogle theme extensions for the current Windows user",
    );
}

fn log_err(path: &Path, err: &str) {
    append_log(path, &format!("Doogle Pro: {err}"));
}

fn wait_until_healthy(port: u16) -> bool {
    for _ in 0..25 {
        if control::health_is_doogle(port) {
            return true;
        }
        thread::sleep(std::time::Duration::from_millis(40));
    }
    false
}

fn open_secondary(layout: &Layout, cli: &Cli, port: u16) -> Result<i32, String> {
    let log_path = layout.log_path();
    let Some(chrome) = engine::current_chrome(&layout.engine_root()) else {
        append_log(
            &log_path,
            "Doogle Pro is already starting. The browser opens when the engine is ready.",
        );
        return Ok(0);
    };
    let mut args = vec![format!(
        "--user-data-dir={}",
        layout.profile_root().display()
    )];
    if cli.action == Action::Settings || cli.urls.is_empty() {
        args.push(format!("http://127.0.0.1:{port}/"));
    }
    args.extend(cli.urls.iter().cloned());
    process::spawn_detached(&chrome, &args)?;
    append_log(&log_path, "opened another browser window");
    Ok(0)
}

pub fn startup_urls(
    layout: &Layout,
    requested: &[String],
    open_settings: bool,
    onboarding_complete: bool,
    setup_wizard_version: u32,
    port: u16,
) -> Vec<String> {
    let home = format!("http://127.0.0.1:{port}/");
    let welcome = format!("http://127.0.0.1:{port}/welcome");
    let upgrade = format!("http://127.0.0.1:{port}/upgrade");
    if open_settings {
        let mut urls = vec![home];
        urls.extend(requested.iter().cloned());
        return urls;
    }
    if onboarding_complete && setup_wizard_version < crate::settings::SETUP_WIZARD_VERSION {
        let mut urls = vec![upgrade];
        urls.extend(requested.iter().cloned());
        return urls;
    }
    if !onboarding_complete {
        let mut urls = vec![welcome];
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

pub fn urls_for_chrome(
    mut urls: Vec<String>,
    pins: &[String],
    restore_on_startup: bool,
    profile_ready: bool,
) -> Vec<String> {
    if restore_on_startup && profile_ready {
        return urls;
    }
    for pin in crate::shield::permanent_pin_startup_urls(pins) {
        if !urls.iter().any(|url| url == &pin) {
            urls.push(pin);
        }
    }
    urls
}

pub struct LaunchPlan {
    pub chrome: PathBuf,
    pub args: Vec<String>,
    pub port: u16,
}

pub fn extension_dirs(layout: &Layout, settings: &Settings) -> Vec<String> {
    let mut dirs = Vec::new();
    let switcher = layout.themes_root().join("switcher");
    if switcher.join("manifest.json").is_file() {
        dirs.push(switcher.display().to_string());
    }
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
    let shield = layout.extensions_root().join("privacy-shield");
    if shield.join("manifest.json").is_file() {
        dirs.push(shield.display().to_string());
    }
    let webstore = layout.extensions_root().join("chromium-web-store");
    if webstore.join("manifest.json").is_file() {
        dirs.push(webstore.display().to_string());
    }
    let mut imported_clear_feed = Vec::new();
    if let Ok(imported) = fs::read_dir(layout.extensions_root()) {
        for entry in imported.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "clear-feed" {
                continue;
            }
            if (name.contains('-') || name == "imported")
                && entry.path().join("manifest.json").is_file()
                && name != "privacy-shield"
                && name != "chromium-web-store"
            {
                if crate::clearfeed::dir_is_clear_feed(&entry.path()) {
                    imported_clear_feed.push(entry.path());
                }
                dirs.push(entry.path().display().to_string());
            }
            if name == "imported" {
                if let Ok(children) = fs::read_dir(entry.path()) {
                    for child in children.flatten() {
                        if child.path().join("manifest.json").is_file() {
                            if crate::clearfeed::dir_is_clear_feed(&child.path()) {
                                imported_clear_feed.push(child.path());
                            }
                            dirs.push(child.path().display().to_string());
                        }
                    }
                }
            }
        }
    }
    if crate::clearfeed::should_load_bundled(settings.clear_feed, &imported_clear_feed) {
        let bundled = layout.extensions_root().join("clear-feed");
        if bundled.join("manifest.json").is_file() {
            dirs.push(bundled.display().to_string());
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
    themes::write_switcher(&layout.themes_root().join("switcher"), port)?;
    crate::shield::write_extension(&layout.extensions_root().join("privacy-shield"), port)?;
    if settings.clear_feed {
        let _ = crate::clearfeed::install(&layout.extensions_root().join("clear-feed"));
    }
    let icon_bytes = crate::icon::build_ico();
    let versioned_icon = crate::install::versioned_icon_path(&layout.root, VERSION);
    let current_name = versioned_icon
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if let Ok(entries) = fs::read_dir(&layout.root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if crate::install::is_stale_versioned_icon(&name, current_name) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    let _ = fs::write(&versioned_icon, &icon_bytes);
    let _ = fs::write(layout.root.join("doogle.ico"), &icon_bytes);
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
        password_default: &settings.password_default,
        memory_mode: &settings.memory_saver,
        memory_minutes: privacy::memory_discard_minutes(
            &settings.memory_saver,
            detected_ram_bytes(),
        ),
        keep_awake: &settings.memory_keep_awake,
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
        assert!(!prefs.contains("default_search_provider_data"));
        assert!(!prefs.contains("\"homepage\""));
        let manifest = fs::read_to_string(
            layout
                .extensions_root()
                .join("privacy-shield")
                .join("manifest.json"),
        )
        .unwrap();
        assert!(manifest.contains("http://127.0.0.1:47331/search?q={searchTerms}"));
        assert!(manifest.contains("http://127.0.0.1:47331/favicon.ico"));
        assert!(layout.policy_path().is_file());
        let policy = fs::read_to_string(layout.policy_path()).unwrap();
        assert!(policy.contains("force_balanced_enabled"));
        assert!(policy.contains("\"ShowHomeButton\": true"));
        assert!(!policy.to_ascii_lowercase().contains("google.com"));
        assert!(startup_urls(&layout, &[], true, true, 2, 9)
            .iter()
            .any(|url| url.contains(":9/")));
        assert!(startup_urls(&layout, &[], false, false, 0, 9)
            .iter()
            .any(|url| url.ends_with("/welcome")));
        assert!(startup_urls(&layout, &[], false, true, 1, 9)
            .iter()
            .any(|url| url.ends_with("/upgrade")));
        let pins = ["https://www.facebook.com/".to_string()];
        let restored = urls_for_chrome(Vec::new(), &pins, true, true);
        assert!(restored.is_empty());
        let plan = build_launch_plan(&layout, &settings, &restored, false, 47331).unwrap();
        assert!(plan.args.iter().all(|arg| !arg.contains("facebook.com")));
        let first = urls_for_chrome(Vec::new(), &pins, true, false);
        assert!(first.iter().any(|url| url.contains("facebook.com")));
        let explicit = urls_for_chrome(Vec::new(), &pins, false, true);
        assert!(explicit.iter().any(|url| url.contains("facebook.com")));
    }
}

fn detected_ram_bytes() -> u64 {
    #[cfg(windows)]
    if let Some(bytes) = crate::winicon::total_physical_bytes() {
        return bytes;
    }
    16 * 1024 * 1024 * 1024
}
