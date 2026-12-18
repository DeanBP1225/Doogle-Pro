//! Four-step native Win32 installer. The window procedure stays on the UI
//! thread. Copying files and writing the registry run on a worker thread
//! that posts progress back to the window.

use std::sync::Mutex;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, RoundRect, SelectObject, SetBkColor, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CENTER, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HBRUSH, HDC, HFONT, HGDIOBJ,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    CheckDlgButton, InitCommonControlsEx, IsDlgButtonChecked, SetWindowTheme, BST_CHECKED,
    DRAWITEMSTRUCT, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, ODS_SELECTED, PBM_SETRANGE32, PBM_SETPOS,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileDialog, IFileOpenDialog, IModalWindow, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, DrawIconEx, GetClientRect, GetDlgCtrlID, GetDlgItem, GetSystemMetrics,
    GetMessageW, GetWindowTextLengthW, GetWindowTextW, LoadImageW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetWindowTextW, ShowWindow, TranslateMessage, BS_AUTOCHECKBOX,
    CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBS_DROPDOWNLIST, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
    DI_NORMAL, HICON, HMENU, ICON_BIG, ICON_SMALL, IMAGE_ICON, LB_ADDSTRING, LB_RESETCONTENT, LR_SHARED, MSG, SM_CXICON, SM_CXSMICON, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_ERASEBKGND, WM_PAINT,
    SetWindowPos, WM_SETFONT, WM_SETICON, WM_SIZE, WNDCLASSEXW, WS_BORDER, WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL, BS_OWNERDRAW,
};

use crate::{default_request, perform_install};

const WM_PROGRESS: u32 = 0x8000 + 20;
const WM_DONE: u32 = 0x8000 + 21;

const ID_BACK: i32 = 1001;
const ID_NEXT: i32 = 1002;
const ID_QUICK: i32 = 1004;
const ID_CANCEL: i32 = 1003;
const ID_PATH: i32 = 1101;
const ID_BROWSE: i32 = 1102;
const ID_DESKTOP: i32 = 1110;
const ID_START: i32 = 1111;
const ID_APPS: i32 = 1112;
const ID_BRAVE: i32 = 1113;
const ID_CHROME: i32 = 1140;
const ID_EDGE: i32 = 1141;
const ID_VIVALDI: i32 = 1142;
const ID_OPERA: i32 = 1143;
const ID_OPERAGX: i32 = 1144;
const ID_FIREFOX: i32 = 1145;
const ID_LIBREWOLF: i32 = 1146;
const ID_CLOSE: i32 = 1115;
const ID_CLEARFEED: i32 = 1116;
const ID_RESET: i32 = 1114;
const ID_SEARCH: i32 = 1120;
const ID_SEARX: i32 = 1121;
const ID_FALLBACK: i32 = 1123;
const ID_VAULT: i32 = 1124;
const ID_BUILTIN: i32 = 1130;
const ID_BITWARDEN: i32 = 1131;
const ID_PROTON: i32 = 1132;
const ID_DEFAULT: i32 = 1133;
const ID_PROGRESS: i32 = 1201;
const ID_STATUS: i32 = 1202;
const ID_LOG: i32 = 1203;
const ID_SUMMARY: i32 = 1301;
const ID_LAUNCH: i32 = 1302;
const ID_BADGE: i32 = 2001;
const ID_TITLE: i32 = 2002;
const ID_TAG: i32 = 2003;

/// `SS_NOPREFIX`: show `&` as a character instead of an accelerator underline.
const SS_NOPREFIX: u32 = 0x0080;

const BROWSER_CHOICES: &[(i32, &str, &str)] = &[
    (ID_BRAVE, "brave", "Brave"),
    (ID_CHROME, "chrome", "Google Chrome"),
    (ID_EDGE, "edge", "Microsoft Edge"),
    (ID_VIVALDI, "vivaldi", "Vivaldi"),
    (ID_OPERA, "opera", "Opera"),
    (ID_OPERAGX, "operagx", "Opera GX"),
    (ID_FIREFOX, "firefox", "Firefox"),
    (ID_LIBREWOLF, "librewolf", "LibreWolf"),
];
const STEP1: &[i32] = &[
    1404, ID_PATH, ID_BROWSE, ID_DESKTOP, ID_START, ID_APPS, ID_BRAVE, ID_CHROME, ID_EDGE, ID_VIVALDI,
    ID_OPERA, ID_OPERAGX, ID_FIREFOX, ID_LIBREWOLF, ID_CLOSE, ID_RESET, ID_CLEARFEED, 1401, ID_SEARCH, 1405,
    ID_SEARX, ID_FALLBACK, 1402, ID_BUILTIN, ID_BITWARDEN, ID_PROTON, 1403, ID_DEFAULT, 1406, 1407, ID_VAULT,
];
const STEP2: &[i32] = &[ID_STATUS, ID_LOG];
const STEP3: &[i32] = &[ID_SUMMARY, ID_LAUNCH];

struct State {
    step: i32,
    busy: bool,
    percent: u8,
    status: String,
    log: Vec<String>,
    summary: String,
    exe: String,
    failed: bool,
    badge: String,
    header: HBRUSH,
    card: HBRUSH,
    accent: HBRUSH,
    font: HFONT,
}

unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static UPGRADE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn run(upgrade: bool) -> i32 {
    UPGRADE.store(upgrade, std::sync::atomic::Ordering::Relaxed);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        let _ = InitCommonControlsEx(&icc);
        let class_name: Vec<u16> = "DoogleProSetupWizard\0".encode_utf16().collect();
        let instance = module_instance();
        let big = load_module_icon(GetSystemMetrics(SM_CXICON).max(32));
        let small = load_module_icon(GetSystemMetrics(SM_CXSMICON).max(16));
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hIcon: HICON(big),
            hIconSm: HICON(small),
            hbrBackground: CreateSolidBrush(COLORREF(0x002A170F)),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return 1;
        }
        let title: Vec<u16> = "Doogle Pro Setup\0".encode_utf16().collect();
        let dpi = GetDpiForSystem().max(96);
        let style = WS_OVERLAPPED | WS_SYSMENU | WS_CLIPCHILDREN | WINDOW_STYLE(0x00C00000);
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: px(dpi, crate::wizard_ui::CLIENT_WIDTH),
            bottom: px(dpi, crate::wizard_ui::CLIENT_HEIGHT),
        };
        let _ = AdjustWindowRectEx(&mut frame, style, false, WINDOW_EX_STYLE::default());
        let width = frame.right - frame.left;
        let height = (frame.bottom - frame.top).min(GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN) - 48);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        );
        let Ok(hwnd) = hwnd else { return 1 };
        let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(big as isize)));
        let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(small as isize)));
        let dark: u32 = 1;
        if DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const u32 as *const _, 4).is_err() {
            let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(19), &dark as *const u32 as *const _, 4);
        }
        let caption = COLORREF(0x002A170F);
        let caption_text = COLORREF(0x00F0E8E2);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const COLORREF as *const _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &caption_text as *const COLORREF as *const _, 4);
        let _ = SetWindowTheme(hwnd, wide_pcwstr("DarkMode_Explorer"), PCWSTR::null());
        let _ = ShowWindow(hwnd, SW_SHOW);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        0
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            build(hwnd);
            place_footer(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            place_footer(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            paint_header(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            erase_background(hwnd, HDC(wparam.0 as *mut _));
            LRESULT(1)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => color_static(wparam, lparam),
        WM_DRAWITEM => {
            draw_button(lparam);
            LRESULT(1)
        }
        WM_COMMAND => {
            on_command(hwnd, (wparam.0 & 0xffff) as i32);
            LRESULT(0)
        }
        WM_PROGRESS => {
            refresh_progress(hwnd);
            LRESULT(0)
        }
        WM_DONE => {
            finish_page(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let busy = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.busy)).unwrap_or(false);
            if !busy {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn build(hwnd: HWND) {
    let instance = module_instance();
    let dpi = GetDpiForWindow(hwnd).max(96);
    let font = CreateFontW(
        -px(dpi, 18),
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        0,
        wide_pcwstr("Segoe UI"),
    );
    let request = default_request();
    let detected = detected_ids();
    let data = std::env::var("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("DooglePro");
    let badge = match doogle_core::install::remembered_version(&data, &request.root) {
        Some(version) if version != doogle_core::VERSION => {
            doogle_core::install::upgrade_banner(&version, doogle_core::VERSION)
        }
        Some(_) => "Upgrade existing install".into(),
        None => "Fresh Install".into(),
    };
    *STATE.lock().unwrap() = Some(State {
        step: 0,
        busy: false,
        percent: 0,
        status: "Ready".into(),
        log: Vec::new(),
        summary: String::new(),
        exe: String::new(),
        failed: false,
        badge: badge.clone(),
        header: CreateSolidBrush(COLORREF(0x002A170F)),
        card: CreateSolidBrush(COLORREF(0x00332016)),
        accent: CreateSolidBrush(COLORREF(0x00F8BD38)),
        font,
    });
    label(hwnd, instance, dpi, ID_TITLE, "Doogle Pro", 78, 18, 420, 28);
    label(
        hwnd,
        instance,
        dpi,
        ID_TAG,
        &format!(
            "Version {}     Zero Google  ·  Zero Microsoft  ·  Local-First",
            doogle_core::VERSION
        ),
        78,
        48,
        600,
        22,
    );
    label(hwnd, instance, dpi, ID_BADGE, &badge, 78, 74, 420, 22);
    label(
        hwnd,
        instance,
        dpi,
        1400,
        "This setup stays on your Windows account. It does not ask for an administrator password and it does not install a Microsoft runtime.",
        28,
        140,
        660,
        52,
    );
    label(hwnd, instance, dpi, 1404, "Install location", 28, 132, 240, 20);
    edit(hwnd, instance, dpi, ID_PATH, &request.root.display().to_string(), 28, 156, 520, 28);
    button(hwnd, instance, dpi, ID_BROWSE, "Browse...", 560, 154, 120, 30);
    check(hwnd, instance, dpi, ID_DESKTOP, "Create Desktop shortcut", 28, 200, 400, 24, true);
    check(hwnd, instance, dpi, ID_START, "Create Start Menu shortcut", 28, 226, 400, 24, true);
    check(
        hwnd,
        instance,
        dpi,
        ID_APPS,
        "Register Doogle Pro in Windows Default Apps and Add/Remove Programs",
        28,
        252,
        660,
        24,
        true,
    );
    label(hwnd, instance, dpi, 1406, "Import from browsers found on this PC", 28, 286, 420, 20);
    for (index, (id, key, name)) in BROWSER_CHOICES.iter().enumerate() {
        let present = detected.iter().any(|item| item == key);
        if !present {
            continue;
        }
        let column = (index % 2) as i32;
        let row = (index / 2) as i32;
        check(
            hwnd,
            instance,
            dpi,
            *id,
            name,
            28 + column * 250,
            308 + row * 22,
            240,
            22,
            request.browsers.iter().any(|item| item == *key),
        );
    }
    let running = crate::running_image_names();
    let close_names = doogle_core::migrate::processes_to_close(&detected, &running);
    let close_label = if close_names.is_empty() {
        "Close open browsers before importing so settings aren't locked".to_string()
    } else {
        format!(
            "Close open browsers before importing so settings aren't locked (detected: {})",
            close_names.join(", ")
        )
    };
    check(
        hwnd,
        instance,
        dpi,
        ID_CLOSE,
        &close_label,
        28,
        400,
        700,
        22,
        request.close_browsers || !close_names.is_empty(),
    );
    check(
        hwnd,
        instance,
        dpi,
        ID_RESET,
        "Reset settings and re-run the Welcome Wizard (keeps bookmarks)",
        28,
        424,
        660,
        22,
        false,
    );
    check(
        hwnd,
        instance,
        dpi,
        ID_CLEARFEED,
        "Install Clear Feed (distraction-free feeds)",
        28,
        450,
        660,
        24,
        request.clear_feed,
    );
    label(hwnd, instance, dpi, 1401, "Search engine", 28, 484, 200, 20);
    combo(hwnd, instance, dpi, ID_SEARCH, 28, 504, 320, 180);
    add_combo(hwnd, ID_SEARCH, "DuckDuckGo (Default)");
    add_combo(hwnd, ID_SEARCH, "Brave Search");
    add_combo(hwnd, ID_SEARCH, "Your own SearXNG");
    add_combo(hwnd, ID_SEARCH, "Startpage");
    add_combo(hwnd, ID_SEARCH, "Mojeek");
    select_combo(hwnd, ID_SEARCH, search_index(&request.search_engine));
    label(hwnd, instance, dpi, 1405, "Your SearXNG address", 360, 484, 220, 20);
    edit(hwnd, instance, dpi, ID_SEARX, &request.searxng_url, 360, 504, 360, 26);
    combo(hwnd, instance, dpi, ID_FALLBACK, 360, 536, 220, 80);
    add_combo(hwnd, ID_FALLBACK, "Fallback: DuckDuckGo");
    add_combo(hwnd, ID_FALLBACK, "Fallback: Brave Search");
    select_combo(hwnd, ID_FALLBACK, if request.searxng_fallback == "brave" { 1 } else { 0 });
    label(hwnd, instance, dpi, 1402, "Password managers", 28, 572, 240, 20);
    check(hwnd, instance, dpi, ID_BUILTIN, "Doogle Built-in (Windows PIN)", 28, 594, 280, 22, request.password_builtin);
    check(hwnd, instance, dpi, ID_BITWARDEN, "Bitwarden / Vaultwarden", 320, 594, 260, 22, request.password_bitwarden);
    check(hwnd, instance, dpi, ID_PROTON, "Proton Pass", 28, 616, 240, 22, request.password_proton);
    label(hwnd, instance, dpi, 1407, "Vaultwarden URL", 28, 644, 200, 18);
    edit(hwnd, instance, dpi, ID_VAULT, &request.vaultwarden_url, 180, 640, 320, 26);
    label(hwnd, instance, dpi, 1403, "Default password manager", 28, 676, 220, 20);
    combo(hwnd, instance, dpi, ID_DEFAULT, 260, 672, 280, 120);
    add_combo(hwnd, ID_DEFAULT, "Doogle Built-in");
    add_combo(hwnd, ID_DEFAULT, "Bitwarden / Vaultwarden");
    add_combo(hwnd, ID_DEFAULT, "Proton Pass");
    select_combo(
        hwnd,
        ID_DEFAULT,
        match request.password_default.as_str() {
            "bitwarden" => 1,
            "proton" => 2,
            _ => 0,
        },
    );
    progress(hwnd, instance, dpi);
    label(hwnd, instance, dpi, ID_STATUS, "Preparing", 28, 236, 660, 24);
    listbox(hwnd, instance, dpi, ID_LOG, 28, 268, 660, 240);
    label(hwnd, instance, dpi, ID_SUMMARY, "", 28, 150, 660, 230);
    check(hwnd, instance, dpi, ID_LAUNCH, "Launch Doogle Pro now", 28, 400, 320, 24, true);
    button(hwnd, instance, dpi, ID_QUICK, "Quick Upgrade (use saved settings)", 28, 210, 360, 36);
    let back = crate::wizard_ui::back_button();
    let next = crate::wizard_ui::next_button();
    let cancel = crate::wizard_ui::cancel_button();
    button(hwnd, instance, dpi, ID_BACK, "Back", back.x, back.y, back.w, back.h);
    button(hwnd, instance, dpi, ID_NEXT, "Next", next.x, next.y, next.w, next.h);
    button(hwnd, instance, dpi, ID_CANCEL, "Cancel", cancel.x, cancel.y, cancel.w, cancel.h);
    apply_font(hwnd);
    for id in [ID_TITLE, ID_TAG, ID_BADGE] {
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = ShowWindow(child, SW_HIDE);
        }
    }
    show_step(hwnd, 0);
    if UPGRADE.load(std::sync::atomic::Ordering::Relaxed) && upgrading_badge() {
        begin_install(hwnd, read_request(hwnd));
    }
}

fn detected_ids() -> Vec<String> {
    let local = std::env::var("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_default();
    let roaming = std::env::var("APPDATA").map(std::path::PathBuf::from).unwrap_or_default();
    doogle_core::migrate::detect_installed(&local, &roaming)
        .into_iter()
        .map(|browser| browser.id)
        .collect()
}

unsafe fn draw_button(lparam: LPARAM) {
    let draw = &*(lparam.0 as *const DRAWITEMSTRUCT);
    let mut buffer = vec![0u16; 160];
    let len = GetWindowTextW(draw.hwndItem, &mut buffer).max(0) as usize;
    let label = String::from_utf16_lossy(&buffer[..len.min(buffer.len())]);
    let primary = draw.CtlID as i32 == ID_NEXT || draw.CtlID as i32 == ID_QUICK;
    let pressed = draw.itemState.0 & ODS_SELECTED.0 != 0;
    let fill = if primary {
        if pressed { COLORREF(0x00EED322) } else { COLORREF(0x00F8BD38) }
    } else {
        COLORREF(0x00332016)
    };
    let brush = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, 1, COLORREF(0x00F8BD38));
    let old_brush = SelectObject(draw.hDC, HGDIOBJ(brush.0));
    let old_pen = SelectObject(draw.hDC, HGDIOBJ(pen.0));
    let _ = RoundRect(draw.hDC, draw.rcItem.left, draw.rcItem.top, draw.rcItem.right, draw.rcItem.bottom, 16, 16);
    let _ = SetBkMode(draw.hDC, TRANSPARENT);
    let _ = SetTextColor(draw.hDC, if primary { COLORREF(0x002A170F) } else { COLORREF(0x00F0E8E2) });
    let mut wide = wide_vec(&label);
    let mut rect = draw.rcItem;
    let pad = ((rect.right - rect.left) / 18).clamp(8, 16);
    rect.left += pad;
    rect.right -= pad;
    let _ = DrawTextW(
        draw.hDC,
        &mut wide,
        &mut rect,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let _ = SelectObject(draw.hDC, old_brush);
    let _ = SelectObject(draw.hDC, old_pen);
    let _ = DeleteObject(HGDIOBJ(brush.0));
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

unsafe fn paint_header(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut paint);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let (brush, accent, step, percent, status) = STATE
        .lock()
        .ok()
        .and_then(|guard| {
            guard.as_ref().map(|state| {
                (state.header, state.accent, state.step, state.percent, state.status.clone())
            })
        })
        .unwrap_or((HBRUSH::default(), HBRUSH::default(), 0, 0, String::new()));
    let rect = RECT { left: 0, top: 0, right: px(dpi, 980), bottom: px(dpi, 118) };
    let _ = FillRect(dc, &rect, brush);
    let line = RECT { left: 0, top: px(dpi, 116), right: px(dpi, 980), bottom: px(dpi, 118) };
    let _ = FillRect(dc, &line, accent);
    let side = px(dpi, crate::wizard_ui::header_icon_px());
    if let Ok(handle) = LoadImageW(
        Some(module_instance()),
        PCWSTR(1 as *const u16),
        IMAGE_ICON,
        side,
        side,
        LR_SHARED,
    ) {
        let _ = DrawIconEx(
            dc,
            px(dpi, 16),
            px(dpi, 18),
            HICON(handle.0),
            side,
            side,
            0,
            None,
            DI_NORMAL,
        );
    }
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, COLORREF(0x00F0E8E2));
    text_at(dc, dpi, 78, 16, 360, 28, "Doogle Pro");
    let _ = SetTextColor(dc, COLORREF(0x00B8A394));
    let version_line = format!(
        "Version {}    Zero Google  ·  Zero Microsoft  ·  Local-First",
        doogle_core::VERSION
    );
    text_at(dc, dpi, 78, 44, 640, 20, &version_line);
    let badge = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.badge.clone())).unwrap_or_default();
    let _ = SetTextColor(dc, COLORREF(0x00EED322));
    text_at(dc, dpi, 78, 66, 560, 20, &badge);
    for (index, label) in crate::wizard_ui::STEP_LABELS.iter().enumerate() {
        if index as i32 == step {
            let _ = SetTextColor(dc, COLORREF(0x00F8BD38));
        } else {
            let _ = SetTextColor(dc, COLORREF(0x00B8A394));
        }
        text_at(dc, dpi, 28 + index as i32 * 185, 90, 180, 18, label);
    }
    if step == 2 {
        let track = RECT { left: px(dpi, 28), top: px(dpi, 150), right: px(dpi, 700), bottom: px(dpi, 176) };
        let card = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.card)).unwrap_or_default();
        let _ = RoundRect(dc, track.left, track.top, track.right, track.bottom, px(dpi, 12), px(dpi, 12));
        let _ = FillRect(dc, &track, card);
        let width = ((track.right - track.left) as u32 * percent as u32 / 100) as i32;
        let fill = RECT { left: track.left, top: track.top, right: track.left + width.max(px(dpi, 8)), bottom: track.bottom };
        let _ = FillRect(dc, &fill, accent);
        let _ = SetTextColor(dc, COLORREF(0x00F0E8E2));
        text_at(dc, dpi, 28, 182, 660, 22, &format!("{percent}%  {status}"));
    }
    let _ = EndPaint(hwnd, &paint);
}

unsafe fn text_at(dc: HDC, dpi: u32, x: i32, y: i32, w: i32, h: i32, text: &str) {
    let mut wide = wide_vec(text);
    let mut rect = RECT { left: px(dpi, x), top: px(dpi, y), right: px(dpi, x + w), bottom: px(dpi, y + h) };
    let _ = DrawTextW(
        dc,
        &mut wide,
        &mut rect,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
}

unsafe fn erase_background(hwnd: HWND, dc: HDC) {
    let mut rect = RECT::default();
    let _ = GetClientRect(hwnd, &mut rect);
    if let Some(brush) = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.header)) {
        let _ = FillRect(dc, &rect, brush);
    }
}

unsafe fn color_static(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let child = HWND(lparam.0 as *mut core::ffi::c_void);
    let id = GetDlgCtrlID(child);
    let dc = HDC(wparam.0 as *mut core::ffi::c_void);
    let (page, card) = STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| (state.header, state.card)))
        .unwrap_or_default();
    let edit = matches_id_edit(id);
    let _ = SetTextColor(dc, if id == ID_BADGE { COLORREF(0x00EED322) } else { COLORREF(0x00F0E8E2) });
    let brush = if edit { card } else { page };
    let _ = SetBkColor(dc, if edit { COLORREF(0x00332016) } else { COLORREF(0x002A170F) });
    LRESULT(brush.0 as isize)
}

fn matches_id_edit(id: i32) -> bool {
    matches!(id, ID_PATH | ID_SEARX | ID_VAULT | ID_SEARCH | ID_FALLBACK | ID_DEFAULT | ID_LOG | ID_SUMMARY)
}

fn show_step(hwnd: HWND, step: i32) {
    unsafe {
        set_visible(hwnd, &[1400], step == 0);
        set_visible(hwnd, STEP1, step == 1);
        set_visible(hwnd, STEP2, step == 2);
        set_visible(hwnd, STEP3, step == 3);
        if let Ok(back) = GetDlgItem(Some(hwnd), ID_BACK) {
            let show_back = crate::wizard_ui::back_shown(step);
            let _ = EnableWindow(back, show_back);
            let _ = ShowWindow(back, if show_back { SW_SHOW } else { SW_HIDE });
        }
        if let Ok(progress) = GetDlgItem(Some(hwnd), ID_PROGRESS) {
            let _ = ShowWindow(
                progress,
                if crate::wizard_ui::native_progress_shown(step) {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
        let upgrading = upgrading_badge();
        if let Ok(quick) = GetDlgItem(Some(hwnd), ID_QUICK) {
            let _ = ShowWindow(quick, if step == 0 && upgrading { SW_SHOW } else { SW_HIDE });
        }
        if let Ok(next) = GetDlgItem(Some(hwnd), ID_NEXT) {
            let caption = match step {
                0 if upgrading => "Customize Options...",
                1 => "Install",
                3 => "Finish",
                _ => "Next",
            };
            set_text(next, caption);
            let _ = ShowWindow(next, if step == 2 { SW_HIDE } else { SW_SHOW });
        }
        if let Ok(mut guard) = STATE.lock() {
            if let Some(state) = guard.as_mut() {
                state.step = step;
            }
        }
    }
}

unsafe fn set_visible(hwnd: HWND, ids: &[i32], show: bool) {
    let flag = if show { SW_SHOW } else { SW_HIDE };
    for id in ids {
        if let Ok(child) = GetDlgItem(Some(hwnd), *id) {
            let _ = ShowWindow(child, flag);
        }
    }
}

unsafe fn on_command(hwnd: HWND, id: i32) {
    match id {
        ID_CANCEL => {
            let _ = DestroyWindow(hwnd);
        }
        ID_BACK => show_step(hwnd, 0),
        ID_BROWSE => browse(hwnd),
        ID_QUICK => begin_install(hwnd, read_request(hwnd)),
        ID_NEXT => advance(hwnd),
        _ => {}
    }
}

unsafe fn advance(hwnd: HWND) {
    let step = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.step)).unwrap_or(0);
    if step == 0 {
        show_step(hwnd, 1);
        return;
    }
    if step == 1 {
        begin_install(hwnd, read_request(hwnd));
        return;
    }
    if step == 3 {
        let launch = IsDlgButtonChecked(hwnd, ID_LAUNCH) == BST_CHECKED.0;
        let (failed, exe) = STATE
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| (s.failed, s.exe.clone())))
            .unwrap_or((true, String::new()));
        if launch && !failed && !exe.is_empty() {
            let _ = std::process::Command::new(exe).spawn();
        }
        let _ = DestroyWindow(hwnd);
    }
}

unsafe fn begin_install(hwnd: HWND, request: doogle_core::install::InstallRequest) {
    show_step(hwnd, 2);
    if let Ok(mut guard) = STATE.lock() {
        if let Some(state) = guard.as_mut() {
            state.busy = true;
            state.log.clear();
            state.failed = false;
        }
    }
    let ui = hwnd.0 as isize;
    std::thread::spawn(move || {
        let result = perform_install(&request, |percent, text| {
            if let Ok(mut guard) = STATE.lock() {
                if let Some(state) = guard.as_mut() {
                    state.percent = percent;
                    state.status = text.to_string();
                    state.log.push(format!("{percent:>3}%  {text}"));
                }
            }
            let _ = PostMessageW(Some(HWND(ui as *mut _)), WM_PROGRESS, WPARAM(0), LPARAM(0));
        });
        if let Ok(mut guard) = STATE.lock() {
            if let Some(state) = guard.as_mut() {
                state.busy = false;
                match result {
                    Ok(summary) => {
                        state.summary = summary.text;
                        state.exe = summary.exe.display().to_string();
                        state.failed = false;
                    }
                    Err(err) => {
                        state.summary = err;
                        state.failed = true;
                    }
                }
            }
        }
        let _ = PostMessageW(Some(HWND(ui as *mut _)), WM_DONE, WPARAM(0), LPARAM(0));
    });
}

fn upgrading_badge() -> bool {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|state| state.badge.starts_with("Upgrade")))
        .unwrap_or(false)
}

fn search_index(engine: &str) -> usize {
    match engine {
        "brave" => 1,
        "searxng" => 2,
        "startpage" => 3,
        "mojeek" => 4,
        _ => 0,
    }
}

unsafe fn select_combo(parent: HWND, id: i32, index: usize) {
    if let Ok(combo) = GetDlgItem(Some(parent), id) {
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
    }
}

unsafe fn read_request(hwnd: HWND) -> doogle_core::install::InstallRequest {
    let mut request = default_request();
    request.root = std::path::PathBuf::from(get_text(hwnd, ID_PATH));
    request.desktop_shortcut = checked(hwnd, ID_DESKTOP);
    request.start_menu_shortcut = checked(hwnd, ID_START);
    request.register_programs = checked(hwnd, ID_APPS);
    request.browsers = BROWSER_CHOICES
        .iter()
        .filter(|(id, _, _)| checked(hwnd, *id))
        .map(|(_, key, _)| (*key).to_string())
        .collect();
    request.close_browsers = checked(hwnd, ID_CLOSE);
    request.reset_wizard = checked(hwnd, ID_RESET);
    request.search_engine = match combo_index(hwnd, ID_SEARCH) {
        1 => "brave",
        2 => "searxng",
        3 => "startpage",
        4 => "mojeek",
        _ => "duckduckgo",
    }
    .into();
    request.searxng_fallback = if combo_index(hwnd, ID_FALLBACK) == 1 {
        "brave".into()
    } else {
        "duckduckgo".into()
    };
    request.searxng_url = if request.search_engine == "searxng" {
        get_text(hwnd, ID_SEARX)
    } else {
        String::new()
    };
    request.vaultwarden_url = get_text(hwnd, ID_VAULT);
    request.password_builtin = checked(hwnd, ID_BUILTIN);
    request.password_bitwarden = checked(hwnd, ID_BITWARDEN);
    request.password_proton = checked(hwnd, ID_PROTON);
    request.password_default = match combo_index(hwnd, ID_DEFAULT) {
        1 => "bitwarden".into(),
        2 => "proton".into(),
        _ => "builtin".into(),
    };
    request.clear_feed = checked(hwnd, ID_CLEARFEED);
    request
}

unsafe fn place_footer(hwnd: HWND) {
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let dpi = GetDpiForWindow(hwnd).max(96);
    let pad = px(dpi, crate::wizard_ui::FOOTER_PAD);
    let height = px(dpi, crate::wizard_ui::BUTTON_H);
    let y = crate::wizard_ui::footer_button_y(client.bottom, height, pad);
    for (id, rect) in [
        (ID_BACK, crate::wizard_ui::back_button()),
        (ID_NEXT, crate::wizard_ui::next_button()),
        (ID_CANCEL, crate::wizard_ui::cancel_button()),
    ] {
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = SetWindowPos(
                child,
                None,
                px(dpi, rect.x),
                y,
                px(dpi, rect.w),
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

unsafe fn refresh_progress(hwnd: HWND) {
    let snapshot = STATE.lock().ok().and_then(|g| {
        g.as_ref().map(|s| (s.percent, s.status.clone(), s.log.clone()))
    });
    let Some((percent, status, log)) = snapshot else { return };
    if let Ok(bar) = GetDlgItem(Some(hwnd), ID_PROGRESS) {
        let _ = SendMessageW(bar, PBM_SETPOS, Some(WPARAM(percent as usize)), Some(LPARAM(0)));
    }
        if let Ok(status_hwnd) = GetDlgItem(Some(hwnd), ID_STATUS) {
        set_text(status_hwnd, &status);
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
    if let Ok(list) = GetDlgItem(Some(hwnd), ID_LOG) {
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for line in log {
            let wide = wide_vec(&line);
            let _ = SendMessageW(
                list,
                LB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(wide.as_ptr() as isize)),
            );
        }
    }
}

unsafe fn finish_page(hwnd: HWND) {
    let (summary, failed) = STATE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| (s.summary.clone(), s.failed)))
        .unwrap_or_default();
    if let Ok(label) = GetDlgItem(Some(hwnd), ID_SUMMARY) {
        let text = if failed {
            format!("Setup did not finish.\n\n{summary}")
        } else {
            summary
        };
        set_text(label, &text);
    }
    show_step(hwnd, 3);
    if failed {
        if let Ok(launch) = GetDlgItem(Some(hwnd), ID_LAUNCH) {
            let _ = EnableWindow(launch, false);
        }
    }
}

unsafe fn browse(hwnd: HWND) {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let Ok(dialog) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else {
        return;
    };
    let Ok(file) = dialog.cast::<IFileDialog>() else { return };
    let current = file.GetOptions().unwrap_or_default();
    let _ = file.SetOptions(current | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
    let Ok(modal) = dialog.cast::<IModalWindow>() else { return };
    if modal.Show(Some(hwnd)).is_err() {
        return;
    }
    let Ok(item) = file.GetResult() else { return };
    let Ok(name) = item.GetDisplayName(SIGDN_FILESYSPATH) else { return };
    let text = name.to_string().unwrap_or_default();
    if let Ok(edit) = GetDlgItem(Some(hwnd), ID_PATH) {
        set_text(edit, &text);
    }
    CoTaskMemFree(Some(name.0 as *const _));
}

fn px(dpi: u32, value: i32) -> i32 {
    value * dpi as i32 / 96
}

unsafe fn label(parent: HWND, instance: HINSTANCE, dpi: u32, id: i32, text: &str, x: i32, y: i32, w: i32, h: i32) {
    let wide = wide_vec(text);
    let _ = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        wide_pcwstr("STATIC"),
        PCWSTR(wide.as_ptr()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_NOPREFIX),
        px(dpi, x),
        px(dpi, y),
        px(dpi, w),
        px(dpi, h),
        Some(parent),
        Some(HMENU(id as *mut _)),
        Some(instance),
        None,
    );
}

unsafe fn edit(parent: HWND, instance: HINSTANCE, dpi: u32, id: i32, text: &str, x: i32, y: i32, w: i32, h: i32) {
    let wide = wide_vec(text);
    let _ = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        wide_pcwstr("EDIT"),
        PCWSTR(wide.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP,
        px(dpi, x),
        px(dpi, y),
        px(dpi, w),
        px(dpi, h),
        Some(parent),
        Some(HMENU(id as *mut _)),
        Some(instance),
        None,
    );
}

unsafe fn button(parent: HWND, instance: HINSTANCE, dpi: u32, id: i32, text: &str, x: i32, y: i32, w: i32, h: i32) {
    let wide = wide_vec(text);
    let _ = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        wide_pcwstr("BUTTON"),
        PCWSTR(wide.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
        px(dpi, x),
        px(dpi, y),
        px(dpi, w),
        px(dpi, h),
        Some(parent),
        Some(HMENU(id as *mut _)),
        Some(instance),
        None,
    );
}

unsafe fn check(parent: HWND, instance: HINSTANCE, dpi: u32, id: i32, text: &str, x: i32, y: i32, w: i32, h: i32, on: bool) {
    let wide = wide_vec(text);
    let _ = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        wide_pcwstr("BUTTON"),
        PCWSTR(wide.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        px(dpi, x),
        px(dpi, y),
        px(dpi, w),
        px(dpi, h),
        Some(parent),
        Some(HMENU(id as *mut _)),
        Some(instance),
        None,
    );
    if on {
        let _ = CheckDlgButton(parent, id, BST_CHECKED);
    }
}

unsafe fn combo(parent: HWND, instance: HINSTANCE, dpi: u32, id: i32, x: i32, y: i32, w: i32, h: i32) {
    let _ = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        wide_pcwstr("COMBOBOX"),
        wide_pcwstr(""),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
        px(dpi, x),
        px(dpi, y),
        px(dpi, w),
        px(dpi, h),
        Some(parent),
        Some(HMENU(id as *mut _)),
        Some(instance),
        None,
    );
}

unsafe fn add_combo(parent: HWND, id: i32, text: &str) {
    if let Ok(combo) = GetDlgItem(Some(parent), id) {
        let wide = wide_vec(text);
        let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
    }
}

unsafe fn progress(parent: HWND, instance: HINSTANCE, dpi: u32) {
    let _ = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        wide_pcwstr("msctls_progress32"),
        wide_pcwstr(""),
        WS_CHILD,
        px(dpi, 28),
        px(dpi, 200),
        px(dpi, 660),
        px(dpi, 24),
        Some(parent),
        Some(HMENU(ID_PROGRESS as *mut _)),
        Some(instance),
        None,
    );
    if let Ok(bar) = GetDlgItem(Some(parent), ID_PROGRESS) {
        let _ = SendMessageW(bar, PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(100)));
    }
}

unsafe fn listbox(parent: HWND, instance: HINSTANCE, dpi: u32, id: i32, x: i32, y: i32, w: i32, h: i32) {
    let _ = CreateWindowExW(
        WINDOW_EX_STYLE::default(),
        wide_pcwstr("LISTBOX"),
        wide_pcwstr(""),
        WS_CHILD | WS_VISIBLE | WS_BORDER | WS_VSCROLL,
        px(dpi, x),
        px(dpi, y),
        px(dpi, w),
        px(dpi, h),
        Some(parent),
        Some(HMENU(id as *mut _)),
        Some(instance),
        None,
    );
}

unsafe fn apply_font(hwnd: HWND) {
    let font = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.font)).unwrap_or_default();
    let ids = [
        ID_TITLE, ID_TAG, ID_BADGE, 1400, 1404, ID_PATH, ID_BROWSE, ID_DESKTOP, ID_START, ID_APPS,
        ID_BRAVE, ID_CHROME, ID_EDGE, ID_VIVALDI, ID_OPERA, ID_OPERAGX, ID_FIREFOX, ID_LIBREWOLF,
        ID_CLOSE, ID_RESET, ID_CLEARFEED, 1401, ID_SEARCH, 1405, ID_SEARX, ID_FALLBACK, 1402, ID_BUILTIN, ID_BITWARDEN,
        ID_PROTON, 1406, 1407, ID_VAULT, 1403, ID_DEFAULT, ID_STATUS, ID_LOG, ID_SUMMARY, ID_LAUNCH,
        ID_QUICK, ID_BACK, ID_NEXT, ID_CANCEL,
    ];
    for id in ids {
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(child, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        }
    }
}

unsafe fn set_text(hwnd: HWND, text: &str) {
    let wide = wide_vec(text);
    let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
}

unsafe fn get_text(parent: HWND, id: i32) -> String {
    let Ok(hwnd) = GetDlgItem(Some(parent), id) else { return String::new() };
    let len = GetWindowTextLengthW(hwnd);
    let mut buf = vec![0u16; len as usize + 1];
    let _ = GetWindowTextW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf).trim_end_matches('\0').to_string()
}

unsafe fn checked(parent: HWND, id: i32) -> bool {
    IsDlgButtonChecked(parent, id) == BST_CHECKED.0
}

unsafe fn combo_index(parent: HWND, id: i32) -> usize {
    let Ok(hwnd) = GetDlgItem(Some(parent), id) else { return 0 };
    let value = SendMessageW(hwnd, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
    if value < 0 { 0 } else { value as usize }
}

fn wide_vec(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_pcwstr(text: &str) -> PCWSTR {
    let leaked = Box::leak(wide_vec(text).into_boxed_slice());
    PCWSTR(leaked.as_ptr())
}

fn load_module_icon(side: i32) -> *mut core::ffi::c_void {
    unsafe {
        LoadImageW(
            Some(module_instance()),
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            side,
            side,
            LR_SHARED,
        )
        .map(|handle| handle.0)
        .unwrap_or(std::ptr::null_mut())
    }
}

fn module_instance() -> HINSTANCE {
    unsafe {
        let module = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        HINSTANCE(module.0)
    }
}
