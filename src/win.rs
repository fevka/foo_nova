//! Hand-written Win32 bindings: only what Nova uses (no `windows` crate, keeps the DLL small).
#![allow(non_snake_case, clippy::upper_case_acronyms)]

use std::ffi::c_void;

pub type HWND = *mut c_void;
pub type HDC = *mut c_void;
pub type HGDIOBJ = *mut c_void;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type BOOL = i32;
pub type WNDPROC = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: u32,
    pub style: u32,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: *mut c_void,
    pub hIcon: *mut c_void,
    pub hCursor: *mut c_void,
    pub hbrBackground: *mut c_void,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: *mut c_void,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}

pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
pub const CW_USEDEFAULT: i32 = 0x8000_0000_u32 as i32;
pub const SW_SHOW: i32 = 5;
pub const SW_MINIMIZE: i32 = 6;
pub const SW_RESTORE: i32 = 9;
pub const CS_HREDRAW: u32 = 0x0002;
pub const CS_VREDRAW: u32 = 0x0001;
pub const IDC_ARROW: usize = 32512;
pub const DT_CENTER: u32 = 0x0001;
pub const DT_VCENTER: u32 = 0x0004;
pub const DT_SINGLELINE: u32 = 0x0020;
pub const TRANSPARENT: i32 = 1;

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(wc: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
        ex: u32, class: *const u16, title: *const u16, style: u32,
        x: i32, y: i32, w: i32, h: i32,
        parent: HWND, menu: *mut c_void, inst: *mut c_void, param: *mut c_void,
    ) -> HWND;
    pub fn DefWindowProcW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    pub fn DestroyWindow(h: HWND) -> BOOL;
    pub fn ShowWindow(h: HWND, cmd: i32) -> BOOL;
    pub fn SetForegroundWindow(h: HWND) -> BOOL;
    pub fn IsWindowVisible(h: HWND) -> BOOL;
    pub fn IsIconic(h: HWND) -> BOOL;
    pub fn BeginPaint(h: HWND, ps: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(h: HWND, ps: *const PAINTSTRUCT) -> BOOL;
    pub fn GetClientRect(h: HWND, r: *mut RECT) -> BOOL;
    pub fn FillRect(dc: HDC, r: *const RECT, brush: HGDIOBJ) -> i32;
    pub fn DrawTextW(dc: HDC, text: *const u16, len: i32, r: *mut RECT, fmt: u32) -> i32;
    pub fn LoadCursorW(inst: *mut c_void, name: *const u16) -> *mut c_void;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateSolidBrush(color: u32) -> HGDIOBJ;
    pub fn CreateFontW(
        h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32,
        charset: u32, out_prec: u32, clip_prec: u32, quality: u32, pitch: u32, face: *const u16,
    ) -> HGDIOBJ;
    pub fn SelectObject(dc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
    pub fn SetTextColor(dc: HDC, color: u32) -> u32;
    pub fn SetBkMode(dc: HDC, mode: i32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    pub fn InvalidateRect(h: HWND, r: *const RECT, erase: BOOL) -> BOOL;
    pub fn SetTimer(h: HWND, id: usize, ms: u32, f: *const c_void) -> usize;
    pub fn KillTimer(h: HWND, id: usize) -> BOOL;
    pub fn SetCapture(h: HWND) -> HWND;
    pub fn ReleaseCapture() -> BOOL;
    pub fn TrackMouseEvent(t: *mut TRACKMOUSEEVENT) -> BOOL;
    pub fn GetDpiForWindow(h: HWND) -> u32;
    pub fn GetSystemMetricsForDpi(i: i32, dpi: u32) -> i32;
    pub fn SetWindowPos(h: HWND, after: HWND, x: i32, y: i32, w: i32, cy: i32, flags: u32) -> BOOL;
    pub fn MoveWindow(h: HWND, x: i32, y: i32, w: i32, cy: i32, repaint: BOOL) -> BOOL;
    pub fn CreatePopupMenu() -> *mut c_void;
    pub fn AppendMenuW(m: *mut c_void, flags: u32, id: usize, text: *const u16) -> BOOL;
    pub fn TrackPopupMenu(m: *mut c_void, flags: u32, x: i32, y: i32, r: i32, h: HWND, rc: *const RECT) -> i32;
    pub fn DestroyMenu(m: *mut c_void) -> BOOL;
    pub fn GetMenuItemCount(m: *mut c_void) -> i32;
    pub fn GetMenuItemID(m: *mut c_void, pos: i32) -> u32;
    pub fn GetSubMenu(m: *mut c_void, pos: i32) -> *mut c_void;
    pub fn GetMenuStringW(m: *mut c_void, item: u32, s: *mut u16, n: i32, flags: u32) -> i32;
    pub fn GetCursorPos(p: *mut POINT) -> BOOL;
    pub fn SendMessageW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    pub fn GetWindowTextW(h: HWND, s: *mut u16, n: i32) -> i32;
    pub fn SetWindowTextW(h: HWND, s: *const u16) -> BOOL;
    pub fn SetFocus(h: HWND) -> HWND;
    pub fn GetFocus() -> HWND;
    pub fn GetKeyState(k: i32) -> i16;
    pub fn GetWindowRect(h: HWND, r: *mut RECT) -> BOOL;
    pub fn IsZoomed(h: HWND) -> BOOL;
    pub fn SetCursor(c: *mut c_void) -> *mut c_void;
    pub fn GetDoubleClickTime() -> u32;
    pub fn PostMessageW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> BOOL;
    pub fn ScreenToClient(h: HWND, p: *mut POINT) -> BOOL;
    pub fn ClientToScreen(h: HWND, p: *mut POINT) -> BOOL;
    pub fn LoadIconW(inst: *mut c_void, name: *const u16) -> *mut c_void;
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetClassNameW(h: HWND, s: *mut u16, n: i32) -> i32;
    pub fn SetWinEventHook(min: u32, max: u32, m: *mut c_void, f: WinEventProc, pid: u32, tid: u32, flags: u32) -> *mut c_void;
    pub fn UnhookWinEvent(h: *mut c_void) -> BOOL;
    pub fn UpdateWindow(h: HWND) -> BOOL;
    pub fn ValidateRect(h: HWND, r: *const RECT) -> BOOL;
    pub fn SetThreadDpiAwarenessContext(ctx: isize) -> isize;
    pub fn GetThreadDpiAwarenessContext() -> isize;
}
pub type WinEventProc = unsafe extern "system" fn(*mut c_void, u32, HWND, i32, i32, u32, u32);
pub const WS_EX_TOPMOST: u32 = 0x8;
pub const WS_EX_TOOLWINDOW: u32 = 0x80;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
pub const WM_MOUSEACTIVATE: u32 = 0x21;
pub const MA_NOACTIVATE: LRESULT = 3;
pub const SW_SHOWNOACTIVATE: i32 = 4;
pub const EVENT_SYSTEM_FOREGROUND: u32 = 3;
pub const DPI_PER_MONITOR_V2: isize = -4;

/// Creates windows as per-monitor-v2 DPI aware whatever context the host left on the thread,
/// so DIP layout, render target and mouse coordinates all use the same real DPI.
/// foobar2000's own DPI context for its thread, read before Nova creates any window.
pub static HOST_DPI: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Runs foobar2000 code that opens its own dialogs (Equalizer, Preferences, Properties...) in
/// foobar2000's DPI context: called from Nova's per-monitor windows they would inherit
/// per-monitor awareness they do not handle, and stay at the first monitor's size.
pub fn with_host_dpi<R>(f: impl FnOnce() -> R) -> R {
    let host = HOST_DPI.load(std::sync::atomic::Ordering::Relaxed);
    if host == 0 {
        return f();
    }
    let old = unsafe { SetThreadDpiAwarenessContext(host) };
    let r = f();
    if old != 0 {
        unsafe { SetThreadDpiAwarenessContext(old) };
    }
    r
}

pub fn with_pmv2<R>(f: impl FnOnce() -> R) -> R {
    let old = unsafe { SetThreadDpiAwarenessContext(DPI_PER_MONITOR_V2) };
    let r = f();
    if old != 0 {
        unsafe { SetThreadDpiAwarenessContext(old) };
    }
    r
}

#[link(name = "dwmapi")]
extern "system" {
    pub fn DwmSetWindowAttribute(h: HWND, attr: u32, v: *const c_void, size: u32) -> i32;
    pub fn DwmExtendFrameIntoClientArea(h: HWND, m: *const [i32; 4]) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn SetBkColor(dc: HDC, c: u32) -> u32;
    pub fn DeleteObject(o: HGDIOBJ) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    pub fn MultiByteToWideChar(cp: u32, flags: u32, s: *const u8, n: i32, out: *mut u16, cap: i32) -> i32;
    pub fn GetTickCount64() -> u64;
    pub fn GetUserDefaultUILanguage() -> u16;
    pub fn LoadLibraryW(name: *const u16) -> *mut c_void;
    pub fn GetProcAddress(m: *mut c_void, name: *const u8) -> *mut c_void;
}

/// Win32 popup menus follow the theme: uxtheme's unnamed SetPreferredAppMode (135) and FlushMenuThemes (136),
/// Windows 10 1903+; older systems keep light menus.
pub fn menus_follow_theme(dark: bool) {
    unsafe {
        let ux = LoadLibraryW(crate::gfx::utf16("uxtheme.dll\0").as_ptr());
        if ux.is_null() {
            return;
        }
        let set = GetProcAddress(ux, 135 as *const u8);
        let flush = GetProcAddress(ux, 136 as *const u8);
        if !set.is_null() {
            let f: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            f(if dark { 2 } else { 3 }); // ForceDark / ForceLight
        }
        if !flush.is_null() {
            let f: unsafe extern "system" fn() = std::mem::transmute(flush);
            f();
        }
    }
}

#[repr(C)]
#[allow(non_snake_case)]
pub struct CHOOSECOLORW {
    pub lStructSize: u32,
    pub hwndOwner: HWND,
    pub hInstance: HWND,
    pub rgbResult: u32,
    pub lpCustColors: *mut u32,
    pub Flags: u32,
    pub lCustData: isize,
    pub lpfnHook: *mut c_void,
    pub lpTemplateName: *const u16,
}

#[repr(C)]
#[allow(non_snake_case)]
pub struct OPENFILENAMEW {
    pub lStructSize: u32,
    pub hwndOwner: HWND,
    pub hInstance: *mut c_void,
    pub lpstrFilter: *const u16,
    pub lpstrCustomFilter: *mut u16,
    pub nMaxCustFilter: u32,
    pub nFilterIndex: u32,
    pub lpstrFile: *mut u16,
    pub nMaxFile: u32,
    pub lpstrFileTitle: *mut u16,
    pub nMaxFileTitle: u32,
    pub lpstrInitialDir: *const u16,
    pub lpstrTitle: *const u16,
    pub Flags: u32,
    pub nFileOffset: u16,
    pub nFileExtension: u16,
    pub lpstrDefExt: *const u16,
    pub lCustData: isize,
    pub lpfnHook: *mut c_void,
    pub lpTemplateName: *const u16,
    pub pvReserved: *mut c_void,
    pub dwReserved: u32,
    pub FlagsEx: u32,
}
impl Default for OPENFILENAMEW {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[link(name = "comdlg32")]
extern "system" {
    pub fn ChooseColorW(c: *mut CHOOSECOLORW) -> BOOL;
    pub fn GetOpenFileNameW(o: *mut OPENFILENAMEW) -> BOOL;
    pub fn GetSaveFileNameW(o: *mut OPENFILENAMEW) -> BOOL;
}

#[link(name = "shell32")]
extern "system" {
    pub fn ShellExecuteW(h: HWND, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
    pub fn DragAcceptFiles(h: HWND, accept: BOOL);
    pub fn DragQueryFileW(drop: *mut c_void, i: u32, buf: *mut u16, n: u32) -> u32;
    pub fn DragFinish(drop: *mut c_void);
}

#[link(name = "user32")]
extern "system" {
    pub fn SetWindowLongPtrW(h: HWND, i: i32, v: isize) -> isize;
    pub fn GetParent(h: HWND) -> HWND;
    pub fn CallWindowProcW(prev: isize, h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT;
    pub fn MessageBoxW(h: HWND, text: *const u16, caption: *const u16, flags: u32) -> i32;
    pub fn GetWindowLongPtrW(h: HWND, i: i32) -> isize;
    pub fn MonitorFromWindow(h: HWND, flags: u32) -> *mut c_void;
    pub fn GetMonitorInfoW(m: *mut c_void, mi: *mut MONITORINFO) -> BOOL;
    pub fn OpenClipboard(h: HWND) -> BOOL;
    pub fn EmptyClipboard() -> BOOL;
    pub fn SetClipboardData(fmt: u32, mem: *mut c_void) -> *mut c_void;
    pub fn CloseClipboard() -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GlobalAlloc(flags: u32, n: usize) -> *mut c_void;
    pub fn GlobalLock(m: *mut c_void) -> *mut c_void;
    pub fn GlobalUnlock(m: *mut c_void) -> BOOL;
    pub fn GetModuleFileNameW(m: *mut c_void, buf: *mut u16, n: u32) -> u32;
}

#[repr(C)]
#[derive(Default)]
pub struct MONITORINFO {
    pub cbSize: u32,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct WINDOWPLACEMENT {
    pub length: u32,
    pub flags: u32,
    pub showCmd: u32,
    pub ptMinPosition: POINT,
    pub ptMaxPosition: POINT,
    pub rcNormalPosition: RECT,
}

#[link(name = "user32")]
extern "system" {
    pub fn GetWindowPlacement(h: HWND, wp: *mut WINDOWPLACEMENT) -> BOOL;
    pub fn IsWindow(h: HWND) -> BOOL;
}

#[link(name = "shell32")]
extern "system" {
    pub fn DragQueryPoint(drop: *mut c_void, p: *mut POINT) -> BOOL;
}

pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_XBUTTONDOWN: u32 = 0x020B;
pub const WM_DROPFILES: u32 = 0x0233;
pub const WM_NCHITTEST: u32 = 0x0084;
pub const HTCAPTION: LRESULT = 2;
pub const HTCLIENT: LRESULT = 1;
pub const HTTOP: LRESULT = 12;
pub const WM_NCCALCSIZE: u32 = 0x0083;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const GWL_STYLE: i32 = -16;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const HWND_TOPMOST: HWND = -1isize as HWND;
pub const HWND_NOTOPMOST: HWND = -2isize as HWND;
pub const HWND_BOTTOM: HWND = 1isize as HWND;
pub const SWP_FRAMECHANGED: u32 = 0x0020;
pub const SW_HIDE: i32 = 0;
pub const CF_UNICODETEXT: u32 = 13;
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_F11: u32 = 0x7A;

/// Puts text on the clipboard.
pub fn set_clipboard(h: HWND, s: &str) {
    let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(h) == 0 {
            return;
        }
        EmptyClipboard();
        let m = GlobalAlloc(2 /*GMEM_MOVEABLE*/, w.len() * 2);
        if !m.is_null() {
            std::ptr::copy_nonoverlapping(w.as_ptr(), GlobalLock(m) as *mut u16, w.len());
            GlobalUnlock(m);
            SetClipboardData(CF_UNICODETEXT, m); // the clipboard owns m now
        }
        CloseClipboard();
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct TRACKMOUSEEVENT {
    pub cbSize: u32,
    pub dwFlags: u32,
    pub hwndTrack: HWND,
    pub dwHoverTime: u32,
}

#[repr(C)]
pub struct MINMAXINFO {
    pub reserved: POINT,
    pub max_size: POINT,
    pub max_pos: POINT,
    pub min_track: POINT,
    pub max_track: POINT,
}

pub const WM_SIZE: u32 = 0x0005;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const EM_SETSEL: u32 = 0x00B1;
pub const GWLP_WNDPROC: i32 = -4;
pub const MB_YESNO_WARN: u32 = 0x0004 | 0x0030 | 0x0100; // MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2
pub const IDYES: i32 = 6;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_CTLCOLOREDIT: u32 = 0x0133;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_DPICHANGED: u32 = 0x02E0;
pub const WM_SETCURSOR: u32 = 0x0020;
pub const CS_DBLCLKS: u32 = 0x0008;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const ES_AUTOHSCROLL: u32 = 0x0080;
pub const EN_CHANGE: u32 = 0x0300;
pub const EM_SETCUEBANNER: u32 = 0x1501;
pub const WM_SETFONT: u32 = 0x0030;
pub const TME_LEAVE: u32 = 0x0002;
pub const MF_STRING: u32 = 0x0000;
pub const MF_POPUP: u32 = 0x0010;
pub const MF_SEPARATOR: u32 = 0x0800;
pub const MF_CHECKED: u32 = 0x0008;
pub const MF_GRAYED: u32 = 0x0001;
pub const TPM_RETURNCMD: u32 = 0x0100;
pub const TPM_RIGHTBUTTON: u32 = 0x0002;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const SW_MAXIMIZE: i32 = 3;
pub const SW_SHOWNORMAL: i32 = 1;
pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const IDC_HAND: usize = 32649;

/// Colour as COLORREF (0x00BBGGRR).
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// Compile-time ASCII -> UTF-16 with trailing NUL, for class names and constant labels.
pub const fn wide<const N: usize>(s: &str) -> [u16; N] {
    let b = s.as_bytes();
    assert!(b.len() + 1 == N);
    let mut out = [0u16; N];
    let mut i = 0;
    while i < b.len() {
        out[i] = b[i] as u16;
        i += 1;
    }
    out
}
