//! Desktop lyrics: the current line floats over the other windows, with its translation or the next line below
//! it. The window is as large as its text and is handed to Windows as a finished picture with transparency
//! (UpdateLayeredWindow), so it has no paint message and no timer: App::desk_sync draws when the line, the
//! sung word or a colour has changed. Locked, clicks go through it.

use crate::app::App;
use crate::draw::{BOLD, SEMIBOLD};
use crate::gfx::{utf16, Align, Color, Gfx, Rect};
use crate::lang::tr;
use crate::ui::with_app;
use crate::win::*;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

const WM_DESK_FG: u32 = 0x8000 + 44; // WM_APP + 44: another window came to the front
const WM_DESK_BAR: u32 = 0x8000 + 45; // WM_APP + 45: the shell saw a window enter or leave full screen
/// One-shot: something changed while the app was busy, look again.
const T_RETRY: usize = 50;
const MIN: f32 = 16.0;
const MAX: f32 = 96.0;
/// Text sizes of the right-click menu.
const SIZES: [(&str, f32); 4] = [("S", 24.0), ("M", 32.0), ("L", 44.0), ("XL", 64.0)];

static WND: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

#[derive(Clone, PartialEq, Debug)]
pub struct Cfg {
    pub on: bool,
    pub lock: bool,
    /// Text size in DIPs.
    size: f32,
    /// Middle of the upper edge in screen pixels; None: low on the main window's screen.
    pos: Option<(i32, i32)>,
}
impl Default for Cfg {
    fn default() -> Cfg {
        Cfg { on: false, lock: false, size: 32.0, pos: None }
    }
}
impl Cfg {
    /// "on,lock,size" and, once it was moved, ",x,y".
    pub fn save(&self) -> String {
        format!("{},{},{}{}", self.on as u8, self.lock as u8, self.size, self.pos.map_or(String::new(), |p| format!(",{},{}", p.0, p.1)))
    }
    pub fn parse(s: &str) -> Cfg {
        let f: Vec<&str> = s.split(',').collect();
        let n = |i: usize| f.get(i).and_then(|v| v.parse::<i32>().ok());
        let size = f.get(2).and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(32.0);
        Cfg { on: n(0) == Some(1), lock: n(1) == Some(1), size: size.clamp(MIN, MAX), pos: n(3).zip(n(4)) }
    }
}

/// What is on screen now.
struct Look {
    main: String,
    below: String,
    sung: Option<usize>,
    accent: [f32; 3],
}

pub struct Desk {
    hwnd: HWND,
    g: Gfx,
    /// The picture: a memory DC and its bitmap of `px` pixels.
    dc: HDC,
    bmp: HGDIOBJ,
    px: (i32, i32),
    look: Option<Look>,
    shown: bool,
    /// A full-screen window covers this screen.
    pub covered: bool,
    /// Being dragged: where the cursor is, seen from Cfg::pos.
    grab: Option<(i32, i32)>,
    dpi: u32,
    hook: *mut c_void,
}
impl Drop for Desk {
    fn drop(&mut self) {
        unsafe {
            WND.store(null_mut(), Ordering::Release);
            UnhookWinEvent(self.hook);
            crate::hub::appbar(self.hwnd, crate::hub::ABM_REMOVE, WM_DESK_BAR);
            DestroyWindow(self.hwnd);
            DeleteDC(self.dc);
            DeleteObject(self.bmp);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SIZE {
    w: i32,
    h: i32,
}
#[link(name = "user32")]
extern "system" {
    fn UpdateLayeredWindow(h: HWND, screen: HDC, at: *const POINT, size: *const SIZE, src: HDC, from: *const POINT, key: u32, blend: *const [u8; 4], flags: u32) -> BOOL;
    fn MonitorFromPoint(p: POINT, flags: u32) -> *mut c_void;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: HDC) -> HDC;
    fn DeleteDC(dc: HDC) -> BOOL;
    fn SelectObject(dc: HDC, o: HGDIOBJ) -> HGDIOBJ;
    fn CreateDIBSection(dc: HDC, bi: *const [u32; 11], usage: u32, bits: *mut *mut c_void, section: *mut c_void, off: u32) -> HGDIOBJ;
}
#[link(name = "shcore")]
extern "system" {
    fn GetDpiForMonitor(m: *mut c_void, kind: u32, x: *mut u32, y: *mut u32) -> i32;
}
const GWL_EXSTYLE: i32 = -20;
const WS_EX_LAYERED: u32 = 0x8_0000;
const WS_EX_TRANSPARENT: u32 = 0x20;

/// Work area and DPI of the screen at (or nearest to) a point.
unsafe fn screen_at(p: (i32, i32)) -> (RECT, u32) {
    let m = MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(m, &mut mi);
    let (mut x, mut y) = (96, 96);
    GetDpiForMonitor(m, 0, &mut x, &mut y);
    (mi.rcWork, x.max(96))
}
/// Upper left corner of a w x h window whose upper edge has its middle at `p`, kept inside `wa`.
fn corner(p: (i32, i32), w: i32, h: i32, wa: &RECT) -> (i32, i32) {
    ((p.0 - w / 2).min(wa.right - w).max(wa.left), p.1.min(wa.bottom - h).max(wa.top))
}
/// The accent, light enough to be read with a dark edge.
fn light(a: Color) -> Color {
    let l = a.r * 0.299 + a.g * 0.587 + a.b * 0.114;
    a.mix(Color::hex(0xFFFFFF), ((0.6 - l) / (1.0 - l).max(0.01)).max(0.0))
}

impl Desk {
    unsafe fn create(at: (i32, i32)) -> Option<Desk> {
        static CLASS: [u16; 11] = wide("NovaLyrics");
        static REGISTERED: AtomicBool = AtomicBool::new(false);
        let inst = GetModuleHandleW(null());
        if !REGISTERED.swap(true, Ordering::AcqRel) {
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: proc,
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), 32646 as *const u16), // IDC_SIZEALL
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: CLASS.as_ptr(),
                hIconSm: null_mut(),
            });
        }
        let g = Gfx::new()?;
        let title = utf16(&format!("Nova · {}\0", tr("Desktop lyrics")));
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS.as_ptr(), title.as_ptr(), WS_POPUP, at.0, at.1, 1, 1, null_mut(), null_mut(), inst, null_mut(),
        );
        if h.is_null() {
            return None;
        }
        WND.store(h, Ordering::Release);
        crate::hub::appbar(h, crate::hub::ABM_NEW, WM_DESK_BAR);
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), on_foreground, 0, 0, 0);
        Some(Desk { hwnd: h, g, dc: CreateCompatibleDC(null_mut()), bmp: null_mut(), px: (0, 0), look: None, shown: false, covered: false, grab: None, dpi: 96, hook })
    }

    /// Makes the bitmap w x h pixels.
    unsafe fn resize(&mut self, w: i32, h: i32) -> bool {
        if self.px != (w, h) {
            // BITMAPINFOHEADER: size, width, height (negative: top row first), 1 plane + 32 bits, no compression
            let bi = [40u32, w as u32, (-h) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0, 0];
            let mut bits = null_mut();
            let b = CreateDIBSection(null_mut(), &bi, 0, &mut bits, null_mut(), 0);
            if b.is_null() {
                return false;
            }
            SelectObject(self.dc, b);
            DeleteObject(std::mem::replace(&mut self.bmp, b));
            self.px = (w, h);
        }
        self.g.draw_dc(self.dc, w, h)
    }

    /// Draws `l` and shows it with the middle of its upper edge at `pos`.
    unsafe fn draw(&mut self, l: &Look, cfg: &Cfg, pos: (i32, i32)) {
        let (wa, dpi) = screen_at(pos);
        self.dpi = dpi;
        let size = cfg.size * dpi as f32 / 96.0; // the picture is drawn in pixels
        let max_w = (wa.right - wa.left) as f32 * 0.94;
        // a long line gets smaller instead of losing its end
        let mut fit = |t: &str, size: f32, weight: u32| {
            let w = self.g.measure(t, size, weight, 20_000.0, false).0.max(1.0);
            let k = (max_w / w).clamp(0.5, 1.0);
            (size * k, w * k)
        };
        let ((s1, w1), (s2, w2)) = (fit(&l.main, size, BOLD), fit(&l.below, size * 0.58, SEMIBOLD));
        let pad = size * 0.3;
        let (h1, h2) = (size * 1.3, size * 0.8 * l.below.lines().count() as f32);
        let (w, h) = ((w1.max(w2).min(max_w) + pad * 2.0).ceil() as i32, (h1 + h2 + pad).ceil() as i32);
        if !self.resize(w, h) || !self.g.begin(null_mut()) {
            return;
        }
        let g = &mut self.g;
        let full = Rect::new(0.0, 0.0, w as f32, h as f32);
        g.clear(Color::hex(0).alpha(0.0));
        if !cfg.lock {
            g.fill(full, Color::hex(0).alpha(0.012)); // not seen, but the mouse finds the gaps between letters too
        }
        let (r1, r2) = (Rect { t: pad / 2.0, b: pad / 2.0 + h1, ..full }, Rect { t: pad / 2.0 + h1, b: pad / 2.0 + h1 + h2, ..full });
        let edge = |g: &mut Gfx, t: &str, r: Rect, size: f32, weight: u32| {
            for (d, a) in [(size * 0.09, 0.10), (size * 0.045, 0.45)] {
                for k in 0..8 {
                    let (y, x) = (k as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    g.text(t, Rect::new(r.l + x * d, r.t + y * d, r.r + x * d, r.b + y * d), size, weight, Align::Center, Color::hex(0).alpha(a));
                }
            }
        };
        let accent = light(Color { r: l.accent[0], g: l.accent[1], b: l.accent[2], a: 1.0 });
        let white = Color::hex(0xFFFFFF);
        edge(g, &l.main, r1, s1, BOLD);
        match l.sung {
            Some(n) => g.text_split(&l.main, n, r1, s1, BOLD, Align::Center, accent, white),
            None => g.text(&l.main, r1, s1, BOLD, Align::Center, accent),
        }
        edge(g, &l.below, r2, s2, SEMIBOLD);
        g.text(&l.below, r2, s2, SEMIBOLD, Align::Center, white.alpha(0.85));
        g.end();
        // while it is dragged it may hang over an edge, on its way to another screen
        let at = if self.grab.is_some() { (pos.0 - w / 2, pos.1) } else { corner(pos, w, h, &wa) };
        // blend: source over, no flags, opaque as a whole, alpha per pixel; 2 = ULW_ALPHA
        UpdateLayeredWindow(self.hwnd, null_mut(), &POINT { x: at.0, y: at.1 }, &SIZE { w, h }, self.dc, &POINT::default(), 0, &[0, 0, 255, 1], 2);
        if !std::mem::replace(&mut self.shown, true) {
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

impl App {
    fn desk_pos(&self) -> (i32, i32) {
        self.desk_cfg.pos.unwrap_or_else(|| unsafe {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
            let (wa, dpi) = (mi.rcWork, GetDpiForWindow(self.hwnd).max(96));
            ((wa.left + wa.right) / 2, wa.bottom - (self.desk_cfg.size * 3.5 * dpi as f32 / 96.0) as i32)
        })
    }

    /// Switches the window on or off and brings it in line with its settings.
    pub fn desk_set(&mut self, on: bool) {
        self.desk_cfg.on = on;
        if !on {
            self.desk = None;
            return;
        }
        if self.desk.is_none() {
            self.desk = with_pmv2(|| unsafe { Desk::create(self.desk_pos()) }).map(Box::new);
        }
        if let Some(d) = &self.desk {
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if self.desk_cfg.lock { WS_EX_TRANSPARENT } else { 0 };
            unsafe { SetWindowLongPtrW(d.hwnd, GWL_EXSTYLE, ex as isize) };
        }
        self.desk_foreground();
        self.desk_redraw();
    }
    /// Switches it and keeps that: palette, menus, settings.
    pub fn desk_toggle(&mut self) {
        self.desk_set(!self.desk_cfg.on);
        self.save_config();
        self.settings_refresh();
    }
    pub fn desk_lock_toggle(&mut self) {
        self.desk_cfg.lock = !self.desk_cfg.lock;
        self.desk_set(self.desk_cfg.on);
        self.save_config();
    }

    /// Shows, redraws or hides the window when that is due; called after everything that can change it.
    pub fn desk_sync(&mut self) {
        let Some(mut d) = self.desk.take() else { return };
        let ly = &self.lyrics;
        if self.playing && !self.hidden && ly.synced && !ly.lines.is_empty() && !d.covered {
            let line = |i: usize| ly.lines.get(i).map(|l| l.1.as_str()).filter(|t| !t.is_empty());
            let main = ly.current.and_then(line);
            let below = ly.current.and_then(|i| self.lyric_trans(i)).or_else(|| line(ly.current.map_or(0, |i| i + 1))).unwrap_or("");
            let sung = ly.current.filter(|&i| main.is_some() && ly.words.get(i).is_some_and(|w| !w.is_empty())).map(|_| ly.sung);
            let main = main.unwrap_or("♪");
            let accent = [self.accent.r, self.accent.g, self.accent.b];
            if !d.look.as_ref().is_some_and(|l| l.main == main && l.below == below && l.sung == sung && l.accent == accent) {
                let l = Look { main: main.into(), below: below.into(), sung, accent };
                // foobar2000 may call from a thread state where Windows scales coordinates
                with_pmv2(|| unsafe { d.draw(&l, &self.desk_cfg, self.desk_pos()) });
                d.look = Some(l);
            }
        } else if std::mem::take(&mut d.shown) {
            d.look = None;
            unsafe { ShowWindow(d.hwnd, SW_HIDE) };
        }
        self.desk = Some(d);
    }
    fn desk_redraw(&mut self) {
        if let Some(d) = self.desk.as_mut() {
            d.look = None;
        }
        self.desk_sync();
    }
    /// Play state changed: also gets the line changes going while the main window is minimized.
    pub fn desk_events(&mut self) {
        if self.desk.is_some() {
            self.lyric_timer();
            self.desk_sync();
        }
    }
    fn desk_foreground(&mut self) {
        let Some(d) = self.desk.as_mut() else { return };
        let covered = unsafe { crate::hub::covered(d.hwnd) };
        if covered != std::mem::replace(&mut d.covered, covered) {
            self.desk_events();
        }
    }

    fn desk_grab(&mut self) {
        let pos = self.desk_pos();
        if let Some(d) = self.desk.as_mut() {
            let p = cursor();
            // the window may have been pushed back onto the screen: what the user sees is where it is
            let mut r = RECT::default();
            unsafe { GetWindowRect(d.hwnd, &mut r) };
            let seen = ((r.left + r.right) / 2, r.top);
            self.desk_cfg.pos = Some(if r.right > r.left { seen } else { pos });
            d.grab = self.desk_cfg.pos.map(|q| (p.x - q.0, p.y - q.1));
        }
    }
    fn desk_drag(&mut self) {
        let Some(d) = self.desk.as_mut() else { return };
        let Some(grab) = d.grab else { return };
        let p = cursor();
        let pos = (p.x - grab.0, p.y - grab.1);
        self.desk_cfg.pos = Some(pos);
        unsafe {
            if screen_at(pos).1 != d.dpi {
                return self.desk_redraw(); // a screen with another scaling
            }
            SetWindowPos(d.hwnd, null_mut(), pos.0 - d.px.0 / 2, pos.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    fn desk_drop(&mut self) {
        let Some(d) = self.desk.as_mut() else { return };
        if d.grab.take().is_none() {
            return;
        }
        if let Some(p) = self.desk_cfg.pos {
            let (x, y) = corner(p, d.px.0, d.px.1, &unsafe { screen_at(p) }.0);
            self.desk_cfg.pos = Some((x + d.px.0 / 2, y));
        }
        self.desk_redraw();
        self.save_config();
    }
    fn desk_size(&mut self, size: f32) {
        self.desk_cfg.size = size.clamp(MIN, MAX); // saved with the next change or on exit
        self.desk_redraw();
    }
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) };
    p
}

/// Lock, size, close. Call with the app not borrowed.
unsafe fn menu(h: HWND, mut p: POINT) {
    let size = with_app(|a| a.desk_cfg.size).unwrap_or(0.0);
    let (m, sub) = (CreatePopupMenu(), CreatePopupMenu());
    let item = |m: *mut c_void, flags: u32, id: usize, label: &str| {
        AppendMenuW(m, flags, id, utf16(&format!("{label}\0")).as_ptr());
    };
    for (i, (label, v)) in SIZES.iter().enumerate() {
        item(sub, if *v == size { MF_CHECKED } else { MF_STRING }, 10 + i, label);
    }
    item(m, MF_STRING, 1, tr("Lock desktop lyrics"));
    item(m, MF_POPUP, sub as usize, tr("Size"));
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    item(m, MF_STRING, 2, tr("Close"));
    // a menu closes on a click elsewhere only while its window is in front; afterwards the old one is again
    let front = GetForegroundWindow();
    SetForegroundWindow(h);
    ClientToScreen(h, &mut p);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
    DestroyMenu(m); // and the submenu with it
    if GetForegroundWindow() == h {
        SetForegroundWindow(front);
    }
    with_app(|a| match id as usize {
        1 => a.desk_lock_toggle(),
        2 => a.desk_toggle(),
        i @ 10..=13 => a.desk_size(SIZES[i - 10].1),
        _ => {}
    });
}

unsafe extern "system" fn on_foreground(_: *mut c_void, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let h = WND.load(Ordering::Acquire);
    if !h.is_null() {
        PostMessageW(h, WM_DESK_FG, 0, 0);
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE,
        WM_CLOSE => {} // sent to every window of the process by tools that end it: not the user's choice
        WM_LBUTTONDOWN => {
            SetCapture(h);
            with_app(|a| a.desk_grab());
        }
        WM_MOUSEMOVE => {
            with_app(|a| a.desk_drag());
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
        }
        WM_CAPTURECHANGED => {
            with_app(|a| a.desk_drop());
        }
        WM_MOUSEWHEEL => {
            let notches = ((wp >> 16) as i16) as f32 / 120.0;
            with_app(|a| a.desk_size(a.desk_cfg.size + notches * 2.0));
        }
        WM_RBUTTONUP => menu(h, POINT { x: (lp as i16) as i32, y: ((lp >> 16) as i16) as i32 }),
        // screens changed, or another scaling; a busy app (it may be moving the window itself) is asked again
        WM_DPICHANGED | 0x007E /*WM_DISPLAYCHANGE*/ => {
            SetTimer(h, T_RETRY, 15, null());
        }
        WM_TIMER if wp == T_RETRY => {
            let done = with_app(|a| {
                a.desk_foreground();
                a.desk_redraw();
            });
            if done.is_some() {
                KillTimer(h, T_RETRY);
            }
        }
        WM_DESK_FG | WM_DESK_BAR => {
            if with_app(|a| a.desk_foreground()).is_none() {
                SetTimer(h, T_RETRY, 15, null());
            }
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cfg_and_place() {
        let c = Cfg { on: true, lock: true, size: 44.0, pos: Some((-900, 20)) };
        assert_eq!(Cfg::parse(&c.save()), c);
        assert_eq!(Cfg::parse(""), Cfg::default());
        assert_eq!(Cfg::parse("1,0,NaN,5"), Cfg { on: true, ..Cfg::default() });
        assert_eq!(Cfg::parse("0,0,900").size, MAX);
        let wa = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };
        assert_eq!(corner((-900, 20), 400, 100, &wa), (-1100, 20));
        assert_eq!(corner((500, 5000), 400, 100, &wa), (-400, 940)); // from a screen that is gone
        assert_eq!(corner((-900, -50), 3000, 100, &wa), (-1920, 0)); // wider than the screen: its start shows
    }
}
