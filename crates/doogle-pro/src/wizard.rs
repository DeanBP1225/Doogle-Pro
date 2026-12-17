//! Four-step native Win32 installer. The window procedure stays on the UI
//! thread. Copying files and writing the registry run on a worker thread
//! that posts progress back to the window.

use std::sync::Mutex;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, EndPaint, FillRect, GetSysColorBrush,
    SetBkColor, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_WINDOW,
    DEFAULT_CHARSET, HBRUSH, HDC, HFONT, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    CheckDlgButton, InitCommonControlsEx, IsDlgButtonChecked, BST_CHECKED, ICC_PROGRESS_CLASS,
    INITCOMMONCONTROLSEX, PBM_SETRANGE32, PBM_SETPOS,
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
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, DrawIconEx, GetDlgCtrlID, GetDlgItem,
    GetMessageW, GetWindowTextLengthW, GetWindowTextW, LoadIconW, PostMessageW, PostQuitMessage,
    RegisterClassExW, SendMessageW, SetWindowTextW, ShowWindow, TranslateMessage, BS_AUTOCHECKBOX,
    CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBS_DROPDOWNLIST, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
    DI_NORMAL, HMENU, LB_ADDSTRING, LB_RESETCONTENT, MSG, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_CTLCOLORSTATIC, WM_DESTROY, WM_PAINT,
    WM_SETFONT, WNDCLASSEXW, WS_BORDER, WS_CHILD, WS_CLIPCHILDREN, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::{default_request, perform_install};

const WM_PROGRESS: u32 = 0x8000 + 20;
const WM_DONE: u32 = 0x8000 + 21;

const ID_BACK: i32 = 1001;
const ID_NEXT: i32 = 1002;
const ID_CANCEL: i32 = 1003;
const ID_PATH: i32 = 1101;
const ID_BROWSE: i32 = 1102;
const ID_DESKTOP: i32 = 1110;
const ID_START: i32 = 1111;
const ID_APPS: i32 = 1112;
const ID_BRAVE: i32 = 1113;
const ID_RESET: i32 = 1114;
const ID_SEARCH: i32 = 1120;
const ID_SEARX: i32 = 1121;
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

const STEP1: &[i32] = &[
    1404, ID_PATH, ID_BROWSE, ID_DESKTOP, ID_START, ID_APPS, ID_BRAVE, ID_RESET, 1401, ID_SEARCH,
    1405, ID_SEARX, 1402, ID_BUILTIN, ID_BITWARDEN, ID_PROTON, 1403, ID_DEFAULT,
];
const STEP2: &[i32] = &[ID_PROGRESS, ID_STATUS, ID_LOG];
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
    header: HBRUSH,
    font: HFONT,
}

unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub fn run() -> i32 {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        let _ = InitCommonControlsEx(&icc);
        let class_name: Vec<u16> = "DoogleProSetupWizard\0".encode_utf16().collect();
        let instance = module_instance();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return 1;
        }
        let title: Vec<u16> = "Doogle Pro Setup\0".encode_utf16().collect();
        let dpi = GetDpiForSystem().max(96);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED | WS_SYSMENU | WS_CLIPCHILDREN | WINDOW_STYLE(0x00C00000),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            px(dpi, 740),
            px(dpi, 680),
            None,
            None,
            Some(instance),
            None,
        );
        let Ok(hwnd) = hwnd else { return 1 };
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
            LRESULT(0)
        }
        WM_PAINT => {
            paint_header(hwnd);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => color_static(wparam, lparam),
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
    *STATE.lock().unwrap() = Some(State {
        step: 0,
        busy: false,
        percent: 0,
        status: "Ready".into(),
        log: Vec::new(),
        summary: String::new(),
        exe: String::new(),
        failed: false,
        header: CreateSolidBrush(COLORREF(0x0020120b)),
        font,
    });
    let request = default_request();
    let badge = if request.root.exists() {
        "Upgrade existing install"
    } else {
        "Fresh Install"
    };
    label(hwnd, instance, dpi, ID_TITLE, "Doogle Pro", 78, 18, 420, 28);
    label(
        hwnd,
        instance,
        dpi,
        ID_TAG,
        "Version 1.0.0     Zero Google  ·  Zero Microsoft  ·  Local-First",
        78,
        48,
        600,
        22,
    );
    label(hwnd, instance, dpi, ID_BADGE, badge, 78, 74, 320, 22);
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
    check(
        hwnd,
        instance,
        dpi,
        ID_BRAVE,
        "Import bookmarks and extensions from Brave (read-only)",
        28,
        292,
        660,
        24,
        request.import_brave,
    );
    check(
        hwnd,
        instance,
        dpi,
        ID_RESET,
        "Reset settings and re-run the Welcome Wizard (keeps bookmarks)",
        28,
        318,
        660,
        24,
        false,
    );
    label(hwnd, instance, dpi, 1401, "Search engine", 28, 354, 200, 20);
    combo(hwnd, instance, dpi, ID_SEARCH, 28, 376, 460, 160);
    add_combo(hwnd, ID_SEARCH, "DuckDuckGo (Default)");
    add_combo(hwnd, ID_SEARCH, "Doogle SearXNG (with DuckDuckGo fallback)");
    label(hwnd, instance, dpi, 1405, "SearXNG address, used only when that search option is selected", 28, 408, 520, 20);
    edit(hwnd, instance, dpi, ID_SEARX, "", 28, 430, 460, 26);
    label(hwnd, instance, dpi, 1402, "Password managers", 28, 466, 240, 20);
    check(hwnd, instance, dpi, ID_BUILTIN, "Doogle Built-in (Windows PIN)", 28, 488, 280, 22, true);
    check(hwnd, instance, dpi, ID_BITWARDEN, "Bitwarden / Vaultwarden", 320, 488, 260, 22, false);
    check(hwnd, instance, dpi, ID_PROTON, "Proton Pass", 28, 512, 240, 22, false);
    label(hwnd, instance, dpi, 1403, "Default password manager", 28, 542, 220, 20);
    combo(hwnd, instance, dpi, ID_DEFAULT, 260, 538, 280, 120);
    add_combo(hwnd, ID_DEFAULT, "Doogle Built-in");
    add_combo(hwnd, ID_DEFAULT, "Bitwarden / Vaultwarden");
    add_combo(hwnd, ID_DEFAULT, "Proton Pass");
    progress(hwnd, instance, dpi);
    label(hwnd, instance, dpi, ID_STATUS, "Preparing", 28, 236, 660, 24);
    listbox(hwnd, instance, dpi, ID_LOG, 28, 268, 660, 240);
    label(hwnd, instance, dpi, ID_SUMMARY, "", 28, 150, 660, 230);
    check(hwnd, instance, dpi, ID_LAUNCH, "Launch Doogle Pro now", 28, 400, 320, 24, true);
    button(hwnd, instance, dpi, ID_BACK, "Back", 380, 590, 100, 32);
    button(hwnd, instance, dpi, ID_NEXT, "Next", 490, 590, 100, 32);
    button(hwnd, instance, dpi, ID_CANCEL, "Cancel", 600, 590, 100, 32);
    apply_font(hwnd);
    show_step(hwnd, 0);
}

unsafe fn paint_header(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut paint);
    if let Some(brush) = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.header)) {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let rect = RECT { left: 0, top: 0, right: px(dpi, 900), bottom: px(dpi, 112) };
        let _ = FillRect(dc, &rect, brush);
        if let Ok(icon) = LoadIconW(Some(module_instance()), PCWSTR(1 as *const u16)) {
            let side = px(dpi, 48);
            let _ = DrawIconEx(dc, px(dpi, 18), px(dpi, 28), icon, side, side, 0, None, DI_NORMAL);
        }
    }
    let _ = EndPaint(hwnd, &paint);
}

unsafe fn color_static(wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let child = HWND(lparam.0 as *mut core::ffi::c_void);
    let id = GetDlgCtrlID(child);
    let dc = HDC(wparam.0 as *mut core::ffi::c_void);
    if id == ID_TITLE || id == ID_TAG || id == ID_BADGE {
        let _ = SetTextColor(dc, COLORREF(0x00FFFFFF));
        let _ = SetBkColor(dc, COLORREF(0x0020120b));
        if let Some(brush) = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.header)) {
            return LRESULT(brush.0 as isize);
        }
    }
    LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
}

fn show_step(hwnd: HWND, step: i32) {
    unsafe {
        set_visible(hwnd, &[1400], step == 0);
        set_visible(hwnd, STEP1, step == 1);
        set_visible(hwnd, STEP2, step == 2);
        set_visible(hwnd, STEP3, step == 3);
        if let Ok(back) = GetDlgItem(Some(hwnd), ID_BACK) {
            let _ = EnableWindow(back, step == 1);
            let _ = ShowWindow(back, if step == 0 || step == 1 { SW_SHOW } else { SW_HIDE });
        }
        if let Ok(next) = GetDlgItem(Some(hwnd), ID_NEXT) {
            let caption = match step {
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
        let request = read_request(hwnd);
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

unsafe fn read_request(hwnd: HWND) -> doogle_core::install::InstallRequest {
    let mut request = default_request();
    request.root = std::path::PathBuf::from(get_text(hwnd, ID_PATH));
    request.desktop_shortcut = checked(hwnd, ID_DESKTOP);
    request.start_menu_shortcut = checked(hwnd, ID_START);
    request.register_programs = checked(hwnd, ID_APPS);
    request.import_brave = checked(hwnd, ID_BRAVE);
    request.reset_wizard = checked(hwnd, ID_RESET);
    request.searxng_url = if combo_index(hwnd, ID_SEARCH) == 1 {
        get_text(hwnd, ID_SEARX)
    } else {
        String::new()
    };
    request.password_builtin = checked(hwnd, ID_BUILTIN);
    request.password_bitwarden = checked(hwnd, ID_BITWARDEN);
    request.password_proton = checked(hwnd, ID_PROTON);
    request.password_default = match combo_index(hwnd, ID_DEFAULT) {
        1 => "bitwarden".into(),
        2 => "proton".into(),
        _ => "builtin".into(),
    };
    request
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
        WS_CHILD | WS_VISIBLE,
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
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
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
        WS_CHILD | WS_VISIBLE,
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
        ID_BRAVE, ID_RESET, 1401, ID_SEARCH, 1405, ID_SEARX, 1402, ID_BUILTIN, ID_BITWARDEN, ID_PROTON,
        1403, ID_DEFAULT, ID_STATUS, ID_LOG, ID_SUMMARY, ID_LAUNCH, ID_BACK, ID_NEXT, ID_CANCEL,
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

fn module_instance() -> HINSTANCE {
    unsafe {
        let module = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        HINSTANCE(module.0)
    }
}
