//! Paint the Doogle Pro icon onto Ungoogled Chromium windows.
//!
//! The Chromium zip is never edited, so its SHA-256 stays valid. While the
//! launcher is alive it finds the browser's top-level windows and sends
//! `WM_SETICON` with the embedded Cavalier King Charles Spaniel icon
//! (`assets/icons/doogle.ico`, resource id 1, big and small). That updates the
//! title bar, the taskbar button, and Alt-Tab, including when the window is unpinned.

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{BOOL, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::{VT_EMPTY, VT_LPWSTR};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetSystemMetrics, GetWindowThreadProcessId, IsWindowVisible,
    LoadImageW, SendMessageW, HICON, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_LOADFROMFILE, SM_CXICON,
    SM_CXSMICON, WM_SETICON,
};

struct Watch {
    browser_pid: u32,
    engine: String,
    icon: String,
    launcher: String,
    big: isize,
    small: isize,
}

static WATCH: OnceLock<Mutex<Option<Watch>>> = OnceLock::new();

const _: () = {
    if cfg!(target_pointer_width = "64") {
        assert!(std::mem::size_of::<PROPVARIANT>() == 24);
    }
};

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

pub fn set_app_user_model_id() {
    let wide = to_wide_str(crate::install::APP_USER_MODEL_ID);
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(wide.as_ptr()));
    }
}

pub fn paint_browser_icons(
    stop: Arc<AtomicBool>,
    browser_pid: u32,
    engine_dir: PathBuf,
    icon_path: PathBuf,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    set_app_user_model_id();
    let wide = to_wide(&icon_path);
    let (embedded_big, embedded_small) = load_embedded_icons();
    let big_size = unsafe { GetSystemMetrics(SM_CXICON).max(32) };
    let small_size = unsafe { GetSystemMetrics(SM_CXSMICON).max(16) };
    let file_big = load_icon(&wide, big_size);
    let file_small = load_icon(&wide, small_size);
    let big = if file_big != 0 { file_big } else { embedded_big };
    let small = if file_small != 0 { file_small } else { embedded_small };
    let slot = WATCH.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(Watch {
            browser_pid,
            engine: engine_dir.display().to_string().to_ascii_lowercase(),
            icon: icon_path.display().to_string(),
            launcher: std::env::current_exe()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            big,
            small,
        });
    }
    let started = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        unsafe {
            let _ = EnumWindows(Some(enum_window), LPARAM(0));
        }
        let wait = crate::install::taskbar_icon_poll_ms(started.elapsed().as_millis());
        thread::sleep(Duration::from_millis(wait));
    }
}

fn load_embedded_icons() -> (isize, isize) {
    unsafe {
        let big_size = GetSystemMetrics(SM_CXICON).max(32);
        let small_size = GetSystemMetrics(SM_CXSMICON).max(16);
        if let Ok(module) = GetModuleHandleW(PCWSTR::null()) {
            let instance = HINSTANCE(module.0);
            // Resource 1 is the Cavalier icon linked by build.rs from assets/icons/doogle.ico.
            let big = LoadImageW(
                Some(instance),
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                big_size,
                big_size,
                Default::default(),
            )
            .map(|handle| handle.0 as isize)
            .unwrap_or(0);
            let small = LoadImageW(
                Some(instance),
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                small_size,
                small_size,
                Default::default(),
            )
            .map(|handle| handle.0 as isize)
            .unwrap_or(0);
            if big != 0 || small != 0 {
                return (big, small);
            }
        }
        let Ok(exe) = std::env::current_exe() else {
            return (0, 0);
        };
        let wide = to_wide(&exe);
        let mut large = HICON(std::ptr::null_mut());
        let mut small = HICON(std::ptr::null_mut());
        let count = ExtractIconExW(
            PCWSTR(wide.as_ptr()),
            0,
            Some(&mut large),
            Some(&mut small),
            1,
        );
        if count == 0 {
            return (0, 0);
        }
        (large.0 as isize, small.0 as isize)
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

fn to_wide_str(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn window_class(hwnd: HWND) -> String {
    unsafe {
        let mut buffer = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buffer);
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buffer[..len as usize])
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
            watch.launcher.clone(),
            watch.big,
            watch.small,
        ))
    });
    let Some((browser_pid, engine, icon, launcher, big, small)) = snapshot else {
        return BOOL(1);
    };
    if !matches_browser(pid, browser_pid, &engine) {
        return BOOL(1);
    }
    let class = window_class(hwnd);
    if !class.is_empty() && !crate::install::is_browser_window_class(&class) {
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
    if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) {
        let _ = stamp_store(&store, &launcher, &icon);
    }
    BOOL(1)
}

pub fn stamp_store(store: &IPropertyStore, launcher: &str, icon: &str) -> Result<(), String> {
    if launcher.is_empty() {
        return Ok(());
    }
    let exe = std::path::Path::new(launcher);
    let icon_path = if icon.is_empty() { launcher } else { icon };
    set_string(store, crate::install::PID_APP_USER_MODEL_ID, crate::install::APP_USER_MODEL_ID)?;
    set_string(store, crate::install::PID_RELAUNCH_COMMAND, &crate::install::relaunch_command(exe))?;
    set_string(store, crate::install::PID_RELAUNCH_DISPLAY_NAME, crate::install::relaunch_display_name())?;
    set_string(
        store,
        crate::install::PID_RELAUNCH_ICON,
        &crate::install::relaunch_icon_resource(std::path::Path::new(icon_path)),
    )?;
    unsafe { store.Commit().map_err(|err| err.to_string()) }
}

fn set_string(store: &IPropertyStore, pid: u32, value: &str) -> Result<(), String> {
    // The UTF-16 buffer lives in a Rust Vec. IPropertyStore::SetValue copies it.
    // PROPVARIANT's Drop calls PropVariantClear, and that CoTaskMemFree's
    // VT_LPWSTR. Freeing a Rust pointer that way is STATUS_HEAP_CORRUPTION
    // (0xC0000374). Detach the pointer before Drop runs.
    let mut wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let key = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3),
        pid,
    };
    let result = unsafe {
        let mut prop = PROPVARIANT::default();
        {
            let inner = std::ops::DerefMut::deref_mut(&mut prop.Anonymous.Anonymous);
            inner.vt = VT_LPWSTR;
            inner.Anonymous.pwszVal = PWSTR(wide.as_mut_ptr());
        }
        let result = store.SetValue(&key, &prop);
        {
            let inner = std::ops::DerefMut::deref_mut(&mut prop.Anonymous.Anonymous);
            inner.vt = VT_EMPTY;
            inner.Anonymous.pwszVal = PWSTR(std::ptr::null_mut());
        }
        result
    };
    result.map_err(|err| err.to_string())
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
