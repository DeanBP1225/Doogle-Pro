//! Per-user Doogle Pro installer. It copies the browser into
//! `%LocalAppData%\DooglePro`, creates Start Menu and Desktop shortcuts, and
//! registers an uninstaller. It does not ask for an administrator password.

#![cfg_attr(windows, windows_subsystem = "windows")]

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
    let uninstall = std::env::args().any(|arg| arg == "--uninstall");
    if uninstall {
        return uninstall_main();
    }
    if !ask("Install Doogle Pro for this Windows account?\n\nIt will be placed in LocalAppData\\DooglePro, with Start Menu and Desktop shortcuts. No administrator password is required.", "Doogle Pro Setup") {
        return 0;
    }
    match install() {
        Ok(exe) => {
            if ask(
                "Doogle Pro is installed.\n\nOpen it now?",
                "Doogle Pro Setup",
            ) {
                let _ = std::process::Command::new(&exe).spawn();
            }
            0
        }
        Err(err) => {
            tell(
                &format!("Doogle Pro could not be installed.\n\n{err}"),
                "Doogle Pro Setup",
            );
            1
        }
    }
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
fn install() -> Result<std::path::PathBuf, String> {
    let local = dirs_local()?;
    let roaming = dirs_roaming()?;
    let desktop = dirs_desktop()?;
    let layout = doogle_core::install::layout_under(&local);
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
    std::fs::write(&layout.icon, icon_bytes()).map_err(|err| err.to_string())?;
    std::fs::write(
        &layout.policies_script,
        include_bytes!("../../../scripts/install-policies.ps1"),
    )
    .map_err(|err| err.to_string())?;
    let start = doogle_core::install::start_menu_shortcut(&roaming, &layout);
    let desk = doogle_core::install::desktop_shortcut(&desktop, &layout);
    write_shortcut(&start)?;
    write_shortcut(&desk)?;
    write_uninstall_key(&doogle_core::install::uninstall_entry(&layout))?;
    Ok(layout.exe)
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
    if layout.root.is_dir() {
        for entry in std::fs::read_dir(&layout.root)
            .map_err(|err| err.to_string())?
            .flatten()
        {
            let path = entry.path();
            if path == layout.setup {
                continue;
            }
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            } else {
                let _ = std::fs::remove_file(&path);
            }
        }
        schedule_self_delete(&layout.root, &layout.setup)?;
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
        file.Save(PCWSTR(lnk.as_ptr()), true)
            .map_err(|err| err.to_string())?;
    }
    Ok(())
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
