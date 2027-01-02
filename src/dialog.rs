//! Nova's own small dialogs, in the theme's colours: a message, a yes / no question, or a few text fields.
//! Labels, text boxes and buttons are real Windows controls, so Tab, Space and screen readers work;
//! only their looks are ours. All of them run a message loop: call with the app NOT borrowed.

use crate::app::colorref;
use crate::gfx::{utf16, Align, Color, Gfx, Rect};
use crate::lang::tr;
use crate::theme::Theme;
use crate::win::*;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const W: f32 = 480.0;
const PAD: f32 = 24.0;
const HEAD: f32 = 56.0;
const FIELD_H: f32 = 36.0;
const BTN_H: f32 = 34.0;
const SEMIBOLD: u32 = 600;
const OK: usize = 1;
const CANCEL: usize = 2;
/// Ids of the text boxes: FIELD0 + n.
const FIELD0: usize = 10;

#[repr(C)]
struct Msg {
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    time: u32,
    pt: POINT,
    private: u32,
}
#[repr(C)]
struct DrawItem {
    kind: u32,
    id: u32,
    item: u32,
    action: u32,
    state: u32,
    hwnd: HWND,
    dc: HDC,
    rc: RECT,
    data: usize,
}
#[link(name = "user32")]
extern "system" {
    fn GetMessageW(msg: *mut Msg, h: HWND, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> LRESULT;
    fn IsDialogMessageW(h: HWND, msg: *mut Msg) -> i32;
    fn EnableWindow(h: HWND, on: i32) -> i32;
    fn PostQuitMessage(code: i32);
    fn DrawTextW(dc: HDC, s: *const u16, n: i32, r: *mut RECT, flags: u32) -> i32;
    fn GetDC(h: HWND) -> HDC;
    fn ReleaseDC(h: HWND, dc: HDC) -> i32;
}
#[link(name = "gdi32")]
extern "system" {
    fn SelectObject(dc: HDC, o: HGDIOBJ) -> HGDIOBJ;
}

struct Button {
    hwnd: HWND,
    text: String,
    g: Gfx,
}
struct Dlg {
    title: String,
    text: String,
    theme: Theme,
    accent: Color,
    bg: Color,
    field_bg: Color,
    g: Gfx,
    font: HGDIOBJ,
    bg_brush: HGDIOBJ,
    field_brush: HGDIOBJ,
    fields: Vec<(HWND, HWND)>, // label, text box
    note: HWND,
    /// The affirmative button first.
    buttons: Vec<Button>,
    hot: HWND,
}
impl Drop for Dlg {
    fn drop(&mut self) {
        for o in [self.font, self.bg_brush, self.field_brush] {
            unsafe { DeleteObject(o) };
        }
    }
}

/// 0 open, 1 OK, 2 cancelled. Main thread only, one dialog at a time.
static DONE: AtomicU32 = AtomicU32::new(0);

/// A message with one button.
pub fn tell(owner: HWND, text: &str) {
    unsafe { run(owner, "Nova", &[], text, tr("OK"), false, false) };
}
/// A question; Enter answers no when `careful` (something would be lost).
pub fn confirm(owner: HWND, text: &str, careful: bool) -> bool {
    unsafe { run(owner, "Nova", &[], text, tr("Yes"), true, careful) }.is_some()
}
/// Asks for the values of `fields` (label, start value).
pub fn prompt(owner: HWND, title: &str, fields: &[(&str, &str)], hint: &str, ok: &str) -> Option<Vec<String>> {
    unsafe { run(owner, title, fields, hint, ok, true, false) }
}

unsafe fn run(owner: HWND, title: &str, fields: &[(&str, &str)], text: &str, ok: &str, cancel: bool, careful: bool) -> Option<Vec<String>> {
    // only the windows are made per-monitor aware: the loop below also runs foobar2000's own messages
    let dlg = with_pmv2(|| build(owner, title, fields, text, ok, cancel))?;
    let d = GetWindowLongPtrW(dlg, GWLP_USERDATA) as *mut Dlg;
    let boxes: Vec<HWND> = (*d).fields.iter().map(|f| f.1).collect();
    let buttons: Vec<HWND> = (*d).buttons.iter().map(|b| b.hwnd).collect();
    DONE.store(0, Ordering::Relaxed);
    EnableWindow(owner, 0);
    ShowWindow(dlg, SW_SHOW);
    match boxes.first() {
        Some(&e) => {
            SendMessageW(e, EM_SETSEL, 0, -1);
            SetFocus(e);
        }
        None => {
            SetFocus(buttons[careful as usize]);
        }
    }
    let mut msg: Msg = zeroed();
    while DONE.load(Ordering::Relaxed) == 0 && IsWindow(dlg) != 0 {
        let r = GetMessageW(&mut msg, null_mut(), 0, 0);
        if r <= 0 {
            if r == 0 {
                PostQuitMessage(msg.wparam as i32); // foobar2000 is quitting: pass it on to its own loop
            }
            DONE.store(CANCEL as u32, Ordering::Relaxed);
            continue;
        }
        // owner-drawn buttons have no "default button" state: Enter presses the focused one, else OK
        if msg.message == WM_KEYDOWN && msg.wparam == 0x0D && (msg.hwnd == dlg || boxes.contains(&msg.hwnd) || buttons.contains(&msg.hwnd)) {
            DONE.store(if buttons.get(1) == Some(&msg.hwnd) { CANCEL } else { OK } as u32, Ordering::Relaxed);
            continue;
        }
        if matches!(msg.message, WM_MOUSEMOVE | 0x00A0 /*WM_NCMOUSEMOVE*/) {
            let now = if buttons.contains(&msg.hwnd) { msg.hwnd } else { null_mut() };
            let old = std::mem::replace(&mut (*d).hot, now);
            if old != now {
                for h in [old, now].into_iter().filter(|h| !h.is_null()) {
                    InvalidateRect(h, null(), 0);
                }
            }
        }
        if IsDialogMessageW(dlg, &mut msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let read = |e: &HWND| {
        let mut buf = [0u16; 1024];
        let n = GetWindowTextW(*e, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    };
    let out = (DONE.load(Ordering::Relaxed) == OK as u32).then(|| boxes.iter().map(read).collect());
    EnableWindow(owner, 1); // before the dialog goes, so the owner gets the activation back
    DestroyWindow(dlg); // frees `d` (WM_NCDESTROY)
    out
}

/// Background of Nova's small windows.
pub fn surface(t: &Theme) -> Color {
    t.bg.mix(t.text, if t.dark { 0.07 } else { 0.02 })
}
/// Rounded corners and a frame line in the theme's colour for a window without a caption.
pub unsafe fn frame(h: HWND, t: &Theme) {
    let round: u32 = 2; // DWMWCP_ROUND
    DwmSetWindowAttribute(h, 33, &round as *const u32 as *const _, 4);
    let line = colorref(surface(t).mix(t.text, 0.14));
    DwmSetWindowAttribute(h, 34, &line as *const u32 as *const _, 4);
}
/// Sizes `h` (pixels) and puts it over the middle of `owner`, inside its monitor.
pub unsafe fn center(h: HWND, owner: HWND, w: i32, hh: i32) {
    let mut or = RECT::default();
    GetWindowRect(owner, &mut or);
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi);
    let wa = mi.rcWork;
    let x = ((or.left + or.right - w) / 2).clamp(wa.left, (wa.right - w).max(wa.left));
    let y = ((or.top + or.bottom - hh) / 2).clamp(wa.top, (wa.bottom - hh).max(wa.top));
    SetWindowPos(h, null_mut(), x, y, w, hh, SWP_NOZORDER);
}

unsafe fn build(owner: HWND, title: &str, fields: &[(&str, &str)], text: &str, ok: &str, cancel: bool) -> Option<HWND> {
    static CLASS: [u16; 11] = wide("NovaPrompt");
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    let inst = GetModuleHandleW(null());
    if !REGISTERED.swap(true, Ordering::AcqRel) {
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0x0002_0000, // CS_DROPSHADOW
            lpfnWndProc: proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: CLASS.as_ptr(),
            hIconSm: null_mut(),
        });
    }
    let (theme, accent) = crate::ui::with_app(|a| (a.theme(), a.accent)).unwrap_or_else(|| (crate::theme::find("Midnight"), Color::hex(0xE0A050)));
    let g = Gfx::new()?;
    let wt = utf16(&format!("{title}\0"));
    let mut or = RECT::default();
    GetWindowRect(owner, &mut or);
    // made on the owner's monitor, so it gets that monitor's DPI
    let (cx, cy) = ((or.left + or.right) / 2, (or.top + or.bottom) / 2);
    let h = CreateWindowExW(0, CLASS.as_ptr(), wt.as_ptr(), WS_POPUP | WS_CLIPCHILDREN, cx, cy, 100, 100, owner, null_mut(), inst, null_mut());
    if h.is_null() {
        return None;
    }
    const TAB: u32 = 0x0001_0000; // WS_TABSTOP
    const STATIC: u32 = 0x80 | 0x2000; // SS_NOPREFIX, SS_EDITCONTROL: a long path wraps too
    let child = |class: &str, text: &str, style: u32, id: usize| {
        CreateWindowExW(0, utf16(&format!("{class}\0")).as_ptr(), utf16(&format!("{text}\0")).as_ptr(), WS_CHILD | WS_VISIBLE | style, 0, 0, 10, 10, h, id as *mut _, inst, null_mut())
    };
    // in Tab order; a label in front of its box names it for screen readers
    let fields = fields.iter().enumerate().map(|(i, (l, v))| (child("STATIC", l, STATIC, 0), child("EDIT", v, TAB | ES_AUTOHSCROLL, FIELD0 + i))).collect();
    let note = child("STATIC", text, STATIC, 0);
    let mut buttons = Vec::new();
    for (t, id) in [(ok, OK), (tr("Cancel"), CANCEL)].into_iter().take(1 + cancel as usize) {
        let hwnd = child("BUTTON", t, TAB | 0xB /*BS_OWNERDRAW*/, id);
        let Some(g) = Gfx::new() else {
            DestroyWindow(h);
            return None;
        };
        buttons.push(Button { hwnd, text: t.to_string(), g });
    }
    let bg = surface(&theme);
    let field_bg = bg.mix(theme.text, 0.06);
    let d = Box::into_raw(Box::new(Dlg {
        title: title.to_string(),
        text: text.to_string(),
        theme,
        accent,
        bg,
        field_bg,
        g,
        font: null_mut(),
        bg_brush: CreateSolidBrush(colorref(bg)),
        field_brush: CreateSolidBrush(colorref(field_bg)),
        fields,
        note,
        buttons,
        hot: null_mut(),
    }));
    SetWindowLongPtrW(h, GWLP_USERDATA, d as isize);
    frame(h, &(*d).theme);
    let (w, hh) = layout(h, &mut *d);
    center(h, owner, w, hh);
    Some(h)
}

/// Frame of text box `i` in DIPs.
fn field_rect(i: usize) -> Rect {
    Rect::xywh(PAD, HEAD + 22.0 + i as f32 * (FIELD_H + 34.0), W - 2.0 * PAD, FIELD_H)
}

/// Places everything for the window's DPI; returns the window size in pixels.
unsafe fn layout(h: HWND, d: &mut Dlg) -> (i32, i32) {
    let dpi = GetDpiForWindow(h).max(96) as f32;
    let px = |v: f32| (v * dpi / 96.0).round() as i32;
    let put = |c: HWND, r: Rect| {
        SetWindowPos(c, null_mut(), px(r.l), px(r.t), px(r.w()), px(r.h()), SWP_NOZORDER | SWP_NOACTIVATE);
    };
    let face = utf16("Segoe UI Variable Text\0");
    let old = std::mem::replace(&mut d.font, CreateFontW(-px(14.0), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()));
    for c in d.fields.iter().flat_map(|f| [f.0, f.1]).chain([d.note]) {
        SendMessageW(c, WM_SETFONT, d.font as usize, 1);
    }
    DeleteObject(old);
    for (i, (label, edit)) in d.fields.iter().enumerate() {
        let r = field_rect(i);
        put(*label, Rect::new(r.l, r.t - 22.0, r.r, r.t - 2.0));
        put(*edit, Rect::new(r.l + 10.0, r.cy() - 10.0, r.r - 10.0, r.cy() + 10.0));
    }
    let top = d.fields.len().checked_sub(1).map_or(HEAD, |i| field_rect(i).b + 12.0);
    let mut tr = RECT { right: px(W - 2.0 * PAD), ..Default::default() };
    let dc = GetDC(h);
    let sel = SelectObject(dc, d.font);
    // the \0: an empty text would be a dangling pointer, and Windows reads it even for 0 characters
    DrawTextW(dc, utf16(&format!("{}\0", d.text)).as_ptr(), d.text.encode_utf16().count() as i32, &mut tr, 0x400 | 0x10 | 0x800 | 0x2000); // CALCRECT, WORDBREAK, NOPREFIX, EDITCONTROL
    SelectObject(dc, sel);
    ReleaseDC(h, dc);
    let th = tr.bottom as f32 * 96.0 / dpi + 2.0;
    put(d.note, Rect::xywh(PAD, top, W - 2.0 * PAD, th));
    let y = top + th + 20.0;
    let mut x = W - PAD;
    for b in d.buttons.iter_mut().rev() {
        let w = (b.g.measure(&b.text, 14.0, SEMIBOLD, 400.0, false).0 + 36.0).max(96.0);
        put(b.hwnd, Rect::xywh(x - w, y, w, BTN_H));
        x -= w + 10.0;
    }
    for g in d.buttons.iter_mut().map(|b| &mut b.g).chain([&mut d.g]) {
        g.discard(); // the next paint makes a target of the new size
        g.dpi = dpi;
        g.corners = d.theme.corners;
    }
    (px(W), px(y + BTN_H + PAD - 4.0))
}

unsafe fn paint(d: &mut Dlg, h: HWND) {
    if !d.g.begin(h) {
        return;
    }
    let t = &d.theme;
    d.g.clear(d.bg);
    d.g.text(&d.title, Rect::new(PAD, 14.0, W - PAD, HEAD - 8.0), 16.0, SEMIBOLD, Align::Left, t.text);
    let focus = GetFocus();
    for (i, f) in d.fields.iter().enumerate() {
        let r = field_rect(i);
        d.g.round(r, 8.0, d.field_bg);
        let on = focus == f.1;
        d.g.round_stroke(r.inset(0.5, 0.5), 8.0, if on { d.accent } else { t.text.alpha(0.16) }, if on { 1.5 } else { 1.0 });
    }
    if !d.g.end() {
        InvalidateRect(h, null(), 0);
    }
}

unsafe fn paint_button(d: &mut Dlg, it: &DrawItem) {
    let (hot, bg, accent, text, page) = (d.hot == it.hwnd, d.bg, d.accent, d.theme.text, d.theme.bg);
    let Some((i, b)) = d.buttons.iter_mut().enumerate().find(|(_, b)| b.hwnd == it.hwnd) else { return };
    if !b.g.begin(it.hwnd) {
        return;
    }
    let s = b.g.scale();
    let r = Rect::new(0.0, 0.0, it.rc.right as f32 / s, it.rc.bottom as f32 / s);
    let lift = if it.state & 1 != 0 /*ODS_SELECTED*/ { 0.22 } else if hot { 0.12 } else { 0.0 };
    let (fill, ink) = if i == 0 { (accent.mix(text, lift), page) } else { (bg.mix(text, 0.08 + lift), text) };
    b.g.clear(bg);
    b.g.round(r, 8.0, fill);
    if it.state & 0x10 != 0 /*ODS_FOCUS*/ {
        b.g.round_stroke(r.inset(2.5, 2.5), 6.0, if i == 0 { page } else { accent }, 1.5);
    }
    b.g.text(&b.text, r, 14.0, SEMIBOLD, Align::Center, ink);
    if !b.g.end() {
        InvalidateRect(it.hwnd, null(), 0);
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let d = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Dlg;
    if d.is_null() {
        return DefWindowProcW(h, msg, wp, lp);
    }
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(h, &mut ps);
            paint(&mut *d, h);
            EndPaint(h, &ps);
        }
        WM_ERASEBKGND => return 1,
        0x002B /*WM_DRAWITEM*/ => {
            paint_button(&mut *d, &*(lp as *const DrawItem));
            return 1;
        }
        0x0138 /*WM_CTLCOLORSTATIC*/ | WM_CTLCOLOREDIT => {
            let dc = wp as HDC;
            let d = &*d;
            let edit = msg == WM_CTLCOLOREDIT;
            // the hint under text boxes is quieter than a message of its own
            let quiet = !edit && !d.fields.is_empty();
            SetTextColor(dc, colorref(if quiet { d.bg.mix(d.theme.text, 0.72) } else { d.theme.text }));
            SetBkColor(dc, colorref(if edit { d.field_bg } else { d.bg }));
            return if edit { d.field_brush } else { d.bg_brush } as LRESULT;
        }
        // a button, or Esc through IsDialogMessageW
        WM_COMMAND if matches!(wp & 0xFFFF, OK | CANCEL) => DONE.store((wp & 0xFFFF) as u32, Ordering::Relaxed),
        WM_COMMAND if matches!(wp >> 16, 0x100 | 0x200) => { // EN_SETFOCUS, EN_KILLFOCUS: the frame changes
            InvalidateRect(h, null(), 0);
        }
        WM_CLOSE => DONE.store(CANCEL as u32, Ordering::Relaxed),
        WM_NCHITTEST => {
            let mut r = RECT::default();
            GetWindowRect(h, &mut r);
            let y = (lp >> 16) as i16 as i32 - r.top;
            return if (y as f32) < HEAD * GetDpiForWindow(h).max(96) as f32 / 96.0 { 2 /*HTCAPTION*/ } else { 1 };
        }
        WM_DPICHANGED => {
            let to = &*(lp as *const RECT);
            let (w, hh) = layout(h, &mut *d);
            SetWindowPos(h, null_mut(), to.left, to.top, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
            InvalidateRect(h, null(), 0);
        }
        0x0082 /*WM_NCDESTROY*/ => {
            SetWindowLongPtrW(h, GWLP_USERDATA, 0);
            drop(Box::from_raw(d));
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}
