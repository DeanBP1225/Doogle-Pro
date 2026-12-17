//! Paint the Doogle Pro icon onto Ungoogled Chromium windows.
//!
//! The Chromium zip is never edited, so its SHA-256 stays valid. While the
//! launcher is alive it finds the browser's top-level windows and sends
//! `WM_SETICON`. That updates the title bar and the taskbar button.

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, LoadImageW, SendMessageW, HICON,
    ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_LOADFROMFILE, WM_SETICON,
};

struct Watch {
    browser_pid: u32,
    engine: String,
    icon: String,
    big: isize,
    small: isize,
}

static WATCH: OnceLock<Mutex<Option<Watch>>> = OnceLock::new();

pub fn total_physical_bytes() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    unsafe {
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        GlobalMemoryStatusEx(&mut status).ok()?;
        Some(status.ullTotalPhys)
    }
}

pub fn paint_browser_icons(
    stop: Arc<AtomicBool>,
    browser_pid: u32,
    engine_dir: PathBuf,
    icon_path: PathBuf,
) {
    let wide = to_wide(&icon_path);
    let big = load_icon(&wide, 32);
    let small = load_icon(&wide, 16);
    if big == 0 && small == 0 {
        return;
    }
    let slot = WATCH.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(Watch {
            browser_pid,
            engine: engine_dir.display().to_string().to_ascii_lowercase(),
            icon: icon_path.display().to_string(),
            big,
            small,
        });
    }
    while !stop.load(Ordering::Relaxed) {
        unsafe {
            let _ = EnumWindows(Some(enum_window), LPARAM(0));
        }
        thread::sleep(Duration::from_millis(400));
    }
}

fn load_icon(wide: &[u16], size: i32) -> isize {
    unsafe {
        match LoadImageW(
            None,
            PCWSTR(wide.as_ptr()),
            IMAGE_ICON,
            size,
            size,
            LR_LOADFROMFILE,
        ) {
            Ok(handle) => handle.0 as isize,
            Err(_) => 0,
        }
    }
}

fn to_wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide
}

unsafe extern "system" fn enum_window(hwnd: HWND, _: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let snapshot = WATCH.get().and_then(|slot| {
        let guard = slot.lock().ok()?;
        let watch = guard.as_ref()?;
        Some((
            watch.browser_pid,
            watch.engine.clone(),
            watch.icon.clone(),
            watch.big,
            watch.small,
        ))
    });
    let Some((browser_pid, engine, icon, big, small)) = snapshot else {
        return BOOL(1);
    };
    if !matches_browser(pid, browser_pid, &engine) {
        return BOOL(1);
    }
    if big != 0 {
        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(big)),
        );
    }
    if small != 0 {
        let _ = SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(small)),
        );
    }
    let _ = icon;
    BOOL(1)
}

fn matches_browser(pid: u32, browser_pid: u32, engine: &str) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == browser_pid {
        return true;
    }
    process_path(pid)
        .map(|path| path.to_ascii_lowercase().contains(engine))
        .unwrap_or(false)
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let queried = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        if queried.is_err() {
            return None;
        }
        Some(String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

#[allow(dead_code)]
fn _icon_type(icon: HICON) -> HICON {
    icon
}
