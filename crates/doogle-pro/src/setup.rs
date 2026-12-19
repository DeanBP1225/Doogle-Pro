#![cfg_attr(windows, windows_subsystem = "windows")]

mod wizard_ui;

#[cfg(windows)]
mod wizard;

#[cfg(windows)]
static CLOSE_PIDS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

// Per-user Doogle Pro installer. It copies the browser into
// `%LocalAppData%\DooglePro`, creates Start Menu and Desktop shortcuts, and
// registers an uninstaller. It does not ask for an administrator password.

fn main() {
    let code = real_main();
    if code != 0 {
        std::process::exit(code);
    }
}

fn real_main() -> i32 {
    #[cfg(windows)]
    {
        windows_main()
    }
    #[cfg(not(windows))]
    {
        eprintln!("DoogleProSetup.exe is a Windows installer. Build it with the Windows target.");
        1
    }
}

#[cfg(windows)]
fn windows_main() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let command = doogle_core::install::parse_setup_command(&args);
    if command.uninstall {
        return if command.silent {
            match uninstall() {
                Ok(()) => 0,
                Err(_) => 1,
            }
        } else {
            uninstall_main()
        };
    }
    if command.silent {
        let request = default_request();
        return match perform_install(&request, |_, _| {}) {
            Ok(_) => 0,
            Err(_) => 1,
        };
    }
    wizard::run(command.upgrade)
}

#[cfg(windows)]
pub(crate) fn default_request() -> doogle_core::install::InstallRequest {
    let local = dirs_local().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let roaming = dirs_roaming().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let data = roaming.join("DooglePro");
    let install = doogle_core::install::install_root(&local);
    let upgrading = doogle_core::install::remembered_version(&data, &install).is_some();
    if let Some(saved) = doogle_core::install::InstallerFile::load(&data.join("installer.ini")) {
        return saved.into_request(true);
    }
    if data.join("settings.json").is_file() {
        let settings = doogle_core::settings::Settings::load(&data.join("settings.json")).unwrap_or_default();
        return doogle_core::install::InstallerFile::from_settings(&settings, &install).into_request(true);
    }
    doogle_core::install::InstallRequest {
        root: install,
        desktop_shortcut: true,
        start_menu_shortcut: true,
        register_programs: true,
        browsers: if upgrading {
            Vec::new()
        } else {
            doogle_core::migrate::detect_installed(&local, &roaming)
                .into_iter()
                .map(|browser| browser.id)
                .collect()
        },
        close_browsers: upgrading,
        reset_wizard: false,
        search_engine: "duckduckgo".into(),
        searxng_url: String::new(),
        searxng_fallback: "duckduckgo".into(),
        vaultwarden_url: String::new(),
        github_repo: doogle_core::settings::DEFAULT_GITHUB_REPO.into(),
        password_builtin: true,
        password_bitwarden: false,
        password_proton: false,
        password_default: "builtin".into(),
        clear_feed: false,
    }
}

#[cfg(windows)]
pub(crate) struct InstallSummary {
    pub exe: std::path::PathBuf,
    pub text: String,
}

#[cfg(windows)]
fn uninstall_main() -> i32 {
    if !ask(
        "Remove Doogle Pro from this Windows account?\n\nShortcuts and the program files are removed. Bookmarks and the browser profile in AppData\\Roaming\\DooglePro are kept.",
        "Remove Doogle Pro",
    ) {
        return 0;
    }
    match uninstall() {
        Ok(()) => {
            tell("Doogle Pro was removed.", "Remove Doogle Pro");
            0
        }
        Err(err) => {
            tell(
                &format!("Doogle Pro could not be removed.\n\n{err}"),
                "Remove Doogle Pro",
            );
            1
        }
    }
}

#[cfg(windows)]
pub(crate) fn perform_install(
    request: &doogle_core::install::InstallRequest,
    mut progress: impl FnMut(u8, &str),
) -> Result<InstallSummary, String> {
    progress(4, "Closing Doogle Pro if it is open");
    close_images(&["dooglepro.exe".into()]);
    if request.close_browsers {
        let running = running_image_names();
        let names = doogle_core::migrate::processes_to_close(&request.browsers, &running)
            .into_iter()
            .filter(|name| name != "dooglepro.exe")
            .collect::<Vec<_>>();
        if names.is_empty() {
            progress(8, "No selected browsers were still open");
        } else {
            progress(8, &format!("Closing {}", names.join(", ")));
            close_images(&names);
        }
    }
    let roaming = dirs_roaming()?;
    let desktop = dirs_desktop()?;
    let layout = doogle_core::install::layout_at(&request.root);
    let profile = roaming.join("DooglePro");
    let desktop_lnk = desktop.join("Doogle Pro.lnk");
    let start_lnk = doogle_core::install::start_menu_shortcut(&roaming, &layout).lnk;
    let already_installed = layout.exe.is_file()
        || layout.setup.is_file()
        || profile.join("installer.ini").is_file()
        || profile.join("settings.json").is_file()
        || desktop_lnk.is_file()
        || start_lnk.is_file();
    progress(18, "Copying Doogle Pro");
    std::fs::create_dir_all(layout.root.join("assets")).map_err(|err| err.to_string())?;
    std::fs::create_dir_all(layout.root.join("scripts")).map_err(|err| err.to_string())?;
    let payload = browser_payload().ok_or_else(|| {
        "This installer does not contain DooglePro.exe. Rebuild DoogleProSetup with DOOGLE_PRO_PAYLOAD set.".to_string()
    })?;
    std::fs::write(&layout.exe, payload).map_err(|err| err.to_string())?;
    let current = std::env::current_exe().map_err(|err| err.to_string())?;
    if current != layout.setup {
        std::fs::copy(&current, &layout.setup).map_err(|err| err.to_string())?;
    }
    std::fs::write(&layout.readme, include_bytes!("../../../README.md"))
        .map_err(|err| err.to_string())?;
    std::fs::write(&layout.license, include_bytes!("../../../LICENSE"))
        .map_err(|err| err.to_string())?;
    std::fs::write(&layout.logo, include_bytes!("../../../assets/doogle.svg"))
        .map_err(|err| err.to_string())?;
    let icon = icon_bytes();
    let versioned_name = doogle_core::install::versioned_icon_name(doogle_core::VERSION);
    let versioned_icon = layout.root.join(&versioned_name);
    if let Ok(entries) = std::fs::read_dir(&layout.root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if doogle_core::install::is_stale_versioned_icon(&name, &versioned_name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    std::fs::write(&versioned_icon, icon).map_err(|err| err.to_string())?;
    std::fs::write(&layout.icon, icon).map_err(|err| err.to_string())?;
    std::fs::write(layout.root.join("doogle.ico"), icon).map_err(|err| err.to_string())?;
    std::fs::write(
        &layout.policies_script,
        include_bytes!("../../../scripts/install-policies.ps1"),
    )
    .map_err(|err| err.to_string())?;
    progress(48, "Doogle Pro icon is embedded in the program");
    let mut notes = Vec::new();
    let refresh = doogle_core::install::shortcut_refresh_plan(
        already_installed,
        request.desktop_shortcut,
        request.start_menu_shortcut,
        desktop_lnk.is_file(),
        start_lnk.is_file(),
    );
    let mut refreshed = Vec::new();
    if refresh.start_menu {
        progress(58, "Refreshing the Start Menu shortcut");
        let mut spec = doogle_core::install::start_menu_shortcut(&roaming, &layout);
        spec.icon = versioned_icon.clone();
        write_shortcut(&spec)?;
        refreshed.push(spec.lnk);
        notes.push("Start Menu shortcut".to_string());
    }
    if refresh.desktop {
        progress(66, "Refreshing the Desktop shortcut");
        let mut spec = doogle_core::install::desktop_shortcut(&desktop, &layout);
        spec.icon = versioned_icon.clone();
        write_shortcut(&spec)?;
        refreshed.push(spec.lnk);
        notes.push("Desktop shortcut".to_string());
    }
    notify_shell_icons(&refreshed);
    if request.register_programs {
        progress(74, "Registering Default Apps and Add/Remove Programs");
        write_uninstall_key(&doogle_core::install::uninstall_entry(&layout))?;
        write_default_apps(&layout.exe)?;
        notes.push("Apps list and Default Apps registration".to_string());
    }
    let data = roaming.join("DooglePro");
    std::fs::create_dir_all(&data).map_err(|err| err.to_string())?;
    if !request.browsers.is_empty() {
        progress(84, "Importing bookmarks, extensions, and extension settings");
        let local = dirs_local()?;
        let report = doogle_core::migrate::migrate_browsers(
            &request.browsers,
            &local,
            &roaming,
            &data.join("extensions"),
            &data.join("profile").join("Default"),
        );
        notes.extend(report.lines);
    }
    progress(90, "Turning on the Home button");
    doogle_core::privacy::ensure_show_home_button()?;
    progress(94, "Saving preferences");
    let settings_path = data.join("settings.json");
    let mut settings = doogle_core::settings::Settings::load(&settings_path).unwrap_or_default();
    doogle_core::install::apply_quick_settings(&mut settings, request);
    settings.save(&settings_path)?;
    let record = doogle_core::install::InstallerFile::from_request(request, doogle_core::VERSION);
    record.save(&data.join("installer.ini"))?;
    progress(100, "Finished");
    let text = format!(
        "Installed to {}\n{}",
        layout.root.display(),
        notes.join("\n")
    );
    Ok(InstallSummary {
        exe: layout.exe,
        text,
    })
}

#[cfg(windows)]
fn uninstall() -> Result<(), String> {
    let local = dirs_local()?;
    let roaming = dirs_roaming()?;
    let desktop = dirs_desktop()?;
    let layout = doogle_core::install::layout_under(&local);
    let _ = std::fs::remove_file(doogle_core::install::start_menu_shortcut(&roaming, &layout).lnk);
    let _ = std::fs::remove_file(doogle_core::install::desktop_shortcut(&desktop, &layout).lnk);
    let _ = reg(&[
        "delete",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\DooglePro",
        "/f",
    ]);
    let _ = reg(&[
        "delete",
        r"HKCU\Software\RegisteredApplications",
        "/v",
        "Doogle Pro",
        "/f",
    ]);
    let _ = reg(&[
        "delete",
        r"HKCU\Software\Clients\StartMenuInternet\DooglePro",
        "/f",
    ]);
    let _ = reg(&[
        "delete",
        r"HKCU\Software\Classes\DoogleHTML",
        "/f",
    ]);
    for root in uninstall_roots(&local) {
        remove_install_tree(&root)?;
    }
    Ok(())
}

#[cfg(windows)]
fn uninstall_roots(local: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    if let Ok(current) = std::env::current_exe() {
        if let Some(parent) = current.parent() {
            if parent.join("DooglePro.exe").is_file() {
                roots.push(parent.to_path_buf());
            }
        }
    }
    if roots.is_empty() {
        let fallback = doogle_core::install::install_root(local);
        if fallback.join("DooglePro.exe").is_file() {
            roots.push(fallback);
        }
    }
    roots
}

#[cfg(windows)]
fn remove_install_tree(root: &std::path::Path) -> Result<(), String> {
    let setup = root.join("DoogleProSetup.exe");
    if root.is_dir() {
        for entry in std::fs::read_dir(root)
            .map_err(|err| err.to_string())?
            .flatten()
        {
            let path = entry.path();
            if path == setup {
                continue;
            }
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
        schedule_self_delete(root, &setup)?;
    }
    Ok(())
}

#[cfg(windows)]
fn write_default_apps(exe: &std::path::Path) -> Result<(), String> {
    for item in doogle_core::install::default_app_values(exe) {
        let key = format!(r"HKCU\{}", item.key);
        if item.value.is_empty() {
            reg(&["add", &key, "/ve", "/d", &item.data, "/f"])?;
        } else {
            reg(&["add", &key, "/v", &item.value, "/t", "REG_SZ", "/d", &item.data, "/f"])?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn schedule_self_delete(root: &std::path::Path, setup: &std::path::Path) -> Result<(), String> {
    let script = format!(
        "ping 127.0.0.1 -n 3 >nul & del /f /q \"{}\" & rmdir /s /q \"{}\"",
        setup.display(),
        root.display()
    );
    let mut command = std::process::Command::new("cmd");
    command.args(["/c", &script]);
    doogle_core::process::hide_console_window(&mut command);
    command.spawn().map(|_| ()).map_err(|err| err.to_string())
}

#[cfg(windows)]
fn write_shortcut(spec: &doogle_core::install::ShortcutSpec) -> Result<(), String> {
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    if let Some(parent) = spec.lnk.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let target = to_wide(&spec.target);
    let workdir = to_wide(&spec.working_dir);
    let icon = to_wide(&spec.icon);
    let description = to_wide_str(&spec.description);
    let lnk = to_wide(&spec.lnk);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|err| err.to_string())?;
        link.SetPath(PCWSTR(target.as_ptr()))
            .map_err(|err| err.to_string())?;
        link.SetWorkingDirectory(PCWSTR(workdir.as_ptr()))
            .map_err(|err| err.to_string())?;
        link.SetIconLocation(PCWSTR(icon.as_ptr()), 0)
            .map_err(|err| err.to_string())?;
        link.SetDescription(PCWSTR(description.as_ptr()))
            .map_err(|err| err.to_string())?;
        let file: IPersistFile = link.cast().map_err(|err| err.to_string())?;
        // Save before the property store. A failed stamp used to return
        // without writing the .lnk, so Quick Upgrade left the old D icon.
        file.Save(PCWSTR(lnk.as_ptr()), true)
            .map_err(|err| err.to_string())?;
        if let Ok(store) = link.cast::<windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore>() {
            if doogle_core::winicon::stamp_store(
                &store,
                &spec.target.display().to_string(),
                &spec.icon.display().to_string(),
            )
            .is_ok()
            {
                let _ = file.Save(PCWSTR(lnk.as_ptr()), true);
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn notify_shell_icons(links: &[std::path::PathBuf]) {
    use windows::Win32::UI::Shell::{
        SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_FLUSH, SHCNF_IDLIST, SHCNF_PATHW,
    };
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        for path in links {
            let wide = to_wide(path);
            SHChangeNotify(
                SHCNE_UPDATEITEM,
                SHCNF_PATHW | SHCNF_FLUSH,
                Some(wide.as_ptr() as *const _),
                None,
            );
        }
    }
}

#[cfg(windows)]
fn to_wide(path: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide
}

#[cfg(windows)]
fn write_uninstall_key(entry: &doogle_core::install::UninstallEntry) -> Result<(), String> {
    let key = format!(r"HKCU\{}", entry.key);
    reg(&["add", &key, "/f"])?;
    reg(&[
        "add",
        &key,
        "/v",
        "DisplayName",
        "/t",
        "REG_SZ",
        "/d",
        &entry.display_name,
        "/f",
    ])?;
    reg(&[
        "add",
        &key,
        "/v",
        "DisplayVersion",
        "/t",
        "REG_SZ",
        "/d",
        &entry.display_version,
        "/f",
    ])?;
    reg(&[
        "add",
        &key,
        "/v",
        "Publisher",
        "/t",
        "REG_SZ",
        "/d",
        &entry.publisher,
        "/f",
    ])?;
    reg(&[
        "add",
        &key,
        "/v",
        "InstallLocation",
        "/t",
        "REG_SZ",
        "/d",
        &entry.install_location,
        "/f",
    ])?;
    reg(&[
        "add",
        &key,
        "/v",
        "DisplayIcon",
        "/t",
        "REG_SZ",
        "/d",
        &entry.display_icon,
        "/f",
    ])?;
    reg(&[
        "add",
        &key,
        "/v",
        "UninstallString",
        "/t",
        "REG_SZ",
        "/d",
        &entry.uninstall_string,
        "/f",
    ])?;
    reg(&[
        "add",
        &key,
        "/v",
        "NoModify",
        "/t",
        "REG_DWORD",
        "/d",
        "1",
        "/f",
    ])?;
    reg(&[
        "add",
        &key,
        "/v",
        "NoRepair",
        "/t",
        "REG_DWORD",
        "/d",
        "1",
        "/f",
    ])?;
    Ok(())
}

#[cfg(windows)]
fn reg(args: &[&str]) -> Result<(), String> {
    let mut command = std::process::Command::new("reg");
    command.args(args);
    doogle_core::process::hide_console_window(&mut command);
    let output = command.output().map_err(|err| err.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "registry update failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

#[cfg(windows)]
pub(crate) fn running_image_names() -> Vec<String> {
    let mut command = std::process::Command::new("tasklist");
    command.args(["/FO", "CSV", "/NH"]);
    doogle_core::process::hide_console_window(&mut command);
    let Ok(output) = command.output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    doogle_core::migrate::parse_tasklist_csv(&text)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

#[cfg(windows)]
fn close_images(names: &[String]) {
    if names.is_empty() {
        return;
    }
    let mut command = std::process::Command::new("tasklist");
    command.args(["/FO", "CSV", "/NH"]);
    doogle_core::process::hide_console_window(&mut command);
    let rows = command
        .output()
        .ok()
        .map(|output| doogle_core::migrate::parse_tasklist_csv(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default();
    let wanted: Vec<u32> = rows
        .iter()
        .filter(|(name, _)| names.iter().any(|wanted| wanted.eq_ignore_ascii_case(name)))
        .map(|(_, pid)| *pid)
        .collect();
    if !wanted.is_empty() {
        if let Ok(mut pids) = CLOSE_PIDS.lock() {
            *pids = wanted;
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::EnumWindows(
                Some(close_window),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));
    }
    for name in names {
        let mut command = std::process::Command::new("taskkill");
        command.args(["/F", "/IM", name]);
        doogle_core::process::hide_console_window(&mut command);
        let _ = command.output();
    }
}

#[cfg(windows)]
unsafe extern "system" fn close_window(
    hwnd: windows::Win32::Foundation::HWND,
    _lparam: windows::Win32::Foundation::LPARAM,
) -> windows::core::BOOL {
    let mut pid = 0u32;
    let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let matches = CLOSE_PIDS.lock().ok().map(|pids| pids.contains(&pid)).unwrap_or(false);
    if matches {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(hwnd),
            windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
            windows::Win32::Foundation::WPARAM(0),
            windows::Win32::Foundation::LPARAM(0),
        );
    }
    windows::core::BOOL(1)
}

#[cfg(windows)]
fn dirs_local() -> Result<std::path::PathBuf, String> {
    std::env::var("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .map_err(|_| "LOCALAPPDATA is not set".into())
}

#[cfg(windows)]
fn dirs_roaming() -> Result<std::path::PathBuf, String> {
    std::env::var("APPDATA")
        .map(std::path::PathBuf::from)
        .map_err(|_| "APPDATA is not set".into())
}

#[cfg(windows)]
fn dirs_desktop() -> Result<std::path::PathBuf, String> {
    let profile = std::env::var("USERPROFILE").map_err(|_| "USERPROFILE is not set".to_string())?;
    Ok(std::path::PathBuf::from(profile).join("Desktop"))
}

#[cfg(windows)]
fn ask(text: &str, title: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_YESNO};
    let body = to_wide_str(text);
    let caption = to_wide_str(title);
    unsafe {
        let answer = MessageBoxW(
            None,
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(caption.as_ptr()),
            MB_YESNO | MB_ICONINFORMATION,
        );
        answer.0 == 6
    }
}

#[cfg(windows)]
fn tell(text: &str, title: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    let body = to_wide_str(text);
    let caption = to_wide_str(title);
    unsafe {
        let _ = MessageBoxW(
            None,
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(caption.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

#[cfg(windows)]
fn to_wide_str(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = std::ffi::OsStr::new(text).encode_wide().collect();
    wide.push(0);
    wide
}

#[cfg(all(windows, embedded_payload))]
fn browser_payload() -> Option<&'static [u8]> {
    Some(include_bytes!(concat!(env!("OUT_DIR"), "/payload.exe")))
}

#[cfg(all(windows, not(embedded_payload)))]
fn browser_payload() -> Option<&'static [u8]> {
    None
}

#[cfg(windows)]
fn icon_bytes() -> &'static [u8] {
    include_bytes!(concat!(env!("OUT_DIR"), "/doogle.ico"))
}
