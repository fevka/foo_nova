//! Top-edge hub ("üst ada"): a body stuck to the top edge of the screen with rounded lower corners.
//! Line: the playing track in one row. Event: a new track springs it open for a few seconds.
//! Open: hovering shows cover, controls, progress and volume. Timers run only while the shape springs,
//! a countdown is pending or the open card shows a moving progress bar; otherwise the hub costs nothing.

use crate::app::{fmt_time, App};
use crate::gfx::{utf16, Align, Color, Com, Gfx, Icon, Rect};
use crate::win::*;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

const OFF: f32 = 16.0; // DIPs above the monitor edge: DWM rounds all four corners, the top two stay hidden
const LINE_H: f32 = 30.0;
const LINE_MIN: f32 = 170.0;
const LINE_MAX: f32 = 540.0;
const EVENT_SIZE: (f32, f32) = (440.0, 74.0);
const OPEN_SIZE: (f32, f32) = (600.0, 176.0);
const T_ANIM: usize = 1;
const T_EVENT: usize = 2;
const T_LEAVE: usize = 3;
const T_TICK: usize = 4;
// one-shot retries (15 ms) for a paint, a foreground check or a mouse leave that found the app busy
const T_REPAINT: usize = 5;
const T_FG: usize = 6;
const T_UNHOVER: usize = 7;
const RETRY_MS: u32 = 15;
const EVENT_MS: u32 = 4500;
const LEAVE_MS: u32 = 450;
/// Cover cache key prefix: the hub decodes its own copy because bitmaps belong to one render target.
pub const COVER_KEY: &str = "\u{1}hub:";
pub const COVER_PX: u32 = 192;
const WM_HUB_FG: u32 = 0x8000 + 20;
const WM_HUB_BAR: u32 = 0x8000 + 21; // appbar notifications from the shell

/// Shell appbar registration, used only for its ABN_FULLSCREENAPP notification (F11 in a window that
/// already is the foreground one raises no foreground event). Without ABM_SETPOS no screen space is reserved.
#[repr(C)]
struct APPBARDATA {
    cb: u32,
    hwnd: HWND,
    msg: u32,
    edge: u32,
    rc: RECT,
    lparam: LPARAM,
}
const ABM_NEW: u32 = 0;
const ABM_REMOVE: u32 = 1;
const ABN_FULLSCREENAPP: WPARAM = 2;
#[link(name = "shell32")]
extern "system" {
    fn SHAppBarMessage(msg: u32, data: *mut APPBARDATA) -> usize;
}
unsafe fn appbar(h: HWND, msg: u32) {
    let mut d = APPBARDATA { cb: size_of::<APPBARDATA>() as u32, hwnd: h, msg: WM_HUB_BAR, edge: 0, rc: RECT::default(), lparam: 0 };
    SHAppBarMessage(msg, &mut d);
}
const SEMIBOLD: u32 = 600;
const BOLD: u32 = 700;

static HUB_WND: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// Size factor S/M/L in percent; read by the window proc to map mouse pixels to DIPs.
static HUB_K: AtomicU32 = AtomicU32::new(100);
/// Hub sits above the taskbar as a floating pill (default) instead of hanging from the top edge.
static HUB_BOTTOM: AtomicBool = AtomicBool::new(true);

/// Where the body starts in window DIPs: at the top edge part of the window hides above the screen.
fn top() -> f32 {
    if HUB_BOTTOM.load(Ordering::Relaxed) { 0.0 } else { OFF }
}
const SIZES: [u32; 3] = [85, 100, 120];
/// 0 always on top, 1 normal window, 2 below other windows (default: never covers your work).
static HUB_LAYER: AtomicU32 = AtomicU32::new(2);
/// 0 Ada (title line), 1 Kompakt (cover + bars), 2 Kontrol (line with its own transport, no hover pop).
static HUB_MODE: AtomicU32 = AtomicU32::new(0);
/// 0 left, 1 centre, 2 right of the work area.
static HUB_ALIGN: AtomicU32 = AtomicU32::new(1);
fn mode() -> u32 {
    HUB_MODE.load(Ordering::Relaxed)
}

fn k() -> f32 {
    HUB_K.load(Ordering::Relaxed) as f32 / 100.0
}
static REGISTERED: AtomicBool = AtomicBool::new(false);
static CLASS: [u16; 8] = wide("NovaHub");

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Line,
    Event,
    Open,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HHit {
    None,
    Prev,
    Play,
    Next,
    Seek,
    Full,
    Info,
}

pub struct Hub {
    pub hwnd: HWND,
    g: Gfx,
    pub state: State,
    w: f32,
    h: f32,
    vw: f32,
    vh: f32,
    tw: f32,
    th: f32,
    anim: bool,
    tick_ms: u32,
    hover: bool,
    hot: HHit,
    cover_px: Option<(u32, u32, Vec<u8>)>,
    cover: Option<Com>,
    hook: *mut c_void,
    fs_hidden: bool,
    /// Title and artist the line was last measured for, and their width: most events change neither.
    line_text: (String, String),
    line_w: f32,
}

/// Hit targets of the open card, in DIPs (window coordinates).
fn rect_of(w: f32, h: f32, hit: HHit) -> Rect {
    let top = top();
    let x0 = 178.0;
    let cx = x0 + (w - 30.0 - x0) / 2.0;
    let cy = top + 112.0;
    match hit {
        HHit::Prev => Rect::xywh(cx - 70.0, cy - 16.0, 32.0, 32.0),
        HHit::Play => Rect::xywh(cx - 22.0, cy - 22.0, 44.0, 44.0),
        HHit::Next => Rect::xywh(cx + 38.0, cy - 16.0, 32.0, 32.0),
        HHit::Seek => Rect::new(x0, top + 140.0, w - 30.0, top + 152.0),
        HHit::Full => Rect::xywh(w - 36.0, top + 10.0, 26.0, 26.0),
        HHit::Info => Rect::new(0.0, top, x0 - 8.0, top + h),
        HHit::None => Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

/// Transport of the Kontrol line, right-aligned in the 30 DIP row.
fn line_rect(w: f32, hit: HHit) -> Rect {
    let cy = top() + LINE_H / 2.0;
    match hit {
        HHit::Prev => Rect::xywh(w - 96.0, cy - 11.0, 22.0, 22.0),
        HHit::Play => Rect::xywh(w - 68.0, cy - 12.0, 24.0, 24.0),
        HHit::Next => Rect::xywh(w - 38.0, cy - 11.0, 22.0, 22.0),
        _ => Rect::new(0.0, 0.0, 0.0, 0.0),
    }
}

/// One spring step; `d` is the damping, so lower values wobble more (the "jelly").
fn spring(x: &mut f32, v: &mut f32, t: f32, k: f32, d: f32, dt: f32) {
    let a = k * (t - *x) - d * *v;
    *v += a * dt;
    *x += *v * dt;
}

impl Hub {
    unsafe fn create(main: HWND) -> Option<Hub> {
        let inst = GetModuleHandleW(std::ptr::null());
        if !REGISTERED.swap(true, Ordering::AcqRel) {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: hub_proc,
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: null_mut(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
                hbrBackground: null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: CLASS.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);
        }
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST), &mut mi);
        let m = mi.rcMonitor;
        let title = utf16("Nova Hub\0");
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | if HUB_LAYER.load(Ordering::Relaxed) == 0 { WS_EX_TOPMOST } else { 0 },
            CLASS.as_ptr(), title.as_ptr(), WS_POPUP,
            m.left + (m.right - m.left) / 2 - 100, m.top, 200, 40, // inside the monitor, so its DPI is this monitor's
            null_mut(), null_mut(), inst, null_mut(),
        );
        if h.is_null() {
            return None;
        }
        let round: u32 = 2; // DWMWCP_ROUND
        DwmSetWindowAttribute(h, 33, &round as *const u32 as *const _, 4);
        let none: u32 = 0xFFFF_FFFE; // DWMWA_COLOR_NONE: no 1 px frame
        DwmSetWindowAttribute(h, 34, &none as *const u32 as *const _, 4);
        let Some(mut g) = Gfx::new() else {
            DestroyWindow(h);
            return None;
        };
        g.dpi = GetDpiForWindow(h).max(96) as f32 * k();
        HUB_WND.store(h, Ordering::Release);
        // shortcut: an Explorer restart drops the registration (foreground changes still work); re-register on "TaskbarCreated" if that matters
        appbar(h, ABM_NEW);
        let hook = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), on_foreground, 0, 0, 0);
        Some(Hub {
            hwnd: h,
            g,
            state: State::Line,
            w: LINE_MIN,
            h: 1.0,
            vw: 0.0,
            vh: 0.0,
            tw: LINE_MIN,
            th: LINE_H,
            anim: false,
            tick_ms: 0,
            hover: false,
            hot: HHit::None,
            cover_px: None,
            cover: None,
            hook,
            fs_hidden: false,
            line_text: Default::default(),
            line_w: 0.0,
        })
    }

    fn s(&self) -> f32 {
        self.g.scale()
    }

    /// Moves and sizes the window to the current animated size, centred on its monitor's top edge.
    /// Physical pixels whatever thread calls it (foobar2000 callbacks run system-DPI aware).
    unsafe fn place(&mut self) {
        crate::win::with_pmv2(|| self.place_pm())
    }
    unsafe fn place_pm(&mut self) {
        let s = self.s();
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
        let m = mi.rcMonitor;
        let (wp, hp) = ((self.w.max(40.0) * s).round() as i32, ((self.h.max(1.0) + top()) * s).round() as i32);
        let gap = (16.0 * s).round() as i32;
        let x = match HUB_ALIGN.load(Ordering::Relaxed) {
            0 => mi.rcWork.left + gap,
            2 => mi.rcWork.right - wp - gap,
            _ => m.left + (m.right - m.left - wp) / 2,
        };
        // bottom: grows upward from just above the taskbar, so it never covers browser tabs or title bars
        let y = if top() == 0.0 { mi.rcWork.bottom - hp - (8.0 * s).round() as i32 } else { m.top - (OFF * s).round() as i32 };
        let (after, z) = match HUB_LAYER.load(Ordering::Relaxed) {
            0 => (HWND_TOPMOST, 0),
            2 => (HWND_BOTTOM, 0),
            _ => (null_mut(), SWP_NOZORDER),
        };
        SetWindowPos(self.hwnd, after, x, y, wp, hp, SWP_NOACTIVATE | z);
        self.g.resize(wp as u32, hp as u32);
    }

    fn rect(&self, hit: HHit) -> Rect {
        rect_of(self.w, self.h, hit)
    }

    fn hit(&self, x: f32, y: f32) -> HHit {
        if self.state == State::Line && mode() == 2 {
            return [HHit::Prev, HHit::Play, HHit::Next]
                .into_iter()
                .find(|&h| line_rect(self.w, h).inset(-3.0, -3.0).contains(x, y))
                .unwrap_or(HHit::None);
        }
        if self.state != State::Open || (self.h - OPEN_SIZE.1).abs() > 8.0 {
            return HHit::None;
        }
        [HHit::Prev, HHit::Play, HHit::Next, HHit::Full, HHit::Info]
            .into_iter()
            .find(|&h| self.rect(h).inset(-4.0, -4.0).contains(x, y))
            .or_else(|| self.rect(HHit::Seek).inset(0.0, -4.0).contains(x, y).then_some(HHit::Seek))
            .unwrap_or(HHit::None)
    }

    unsafe fn timer(&mut self, id: usize, ms: u32, on: bool) {
        if on {
            SetTimer(self.hwnd, id, ms, std::ptr::null());
        } else {
            KillTimer(self.hwnd, id);
        }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        unsafe {
            if !self.hook.is_null() {
                UnhookWinEvent(self.hook);
            }
            HUB_WND.store(null_mut(), Ordering::Release);
            appbar(self.hwnd, ABM_REMOVE);
            DestroyWindow(self.hwnd);
        }
    }
}

impl App {
    /// Applies style (DWM backdrop) and size; called on creation and from the settings window.
    pub fn hub_restyle(&mut self) {
        self.hub_statics();
        let glass = self.hub_style == 1;
        let dark = (self.dark || self.hub_style == 2) && self.hub_style != 3;
        let Some(hub) = self.hub.as_mut() else { return };
        unsafe {
            // glass: Windows draws an acrylic blur behind the transparent client area
            let m: [i32; 4] = if glass { [-1; 4] } else { [0; 4] };
            DwmExtendFrameIntoClientArea(hub.hwnd, &m);
            let backdrop: u32 = if glass { 3 } else { 1 }; // DWMSBT_TRANSIENTWINDOW (acrylic) / none
            DwmSetWindowAttribute(hub.hwnd, 38, &backdrop as *const u32 as *const _, 4);
            let d: u32 = dark as u32;
            DwmSetWindowAttribute(hub.hwnd, 20, &d as *const u32 as *const _, 4);
            hub.g.set_dpi(GetDpiForWindow(hub.hwnd).max(96) as f32 * k());
            if self.hub_layer != 0 {
                SetWindowPos(hub.hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | 0x3); // drop TOPMOST; NOSIZE|NOMOVE
            }
        }
        self.hub_tick_sync();
        self.hub_retarget();
        if let Some(hub) = self.hub.as_mut() {
            unsafe {
                hub.place();
                InvalidateRect(hub.hwnd, std::ptr::null(), 0);
            }
        }
    }

    /// Copies the hub settings the window proc and painter read without the app.
    fn hub_statics(&self) {
        HUB_K.store(SIZES[self.hub_size.min(2) as usize], Ordering::Relaxed);
        HUB_BOTTOM.store(!self.hub_top, Ordering::Relaxed);
        HUB_LAYER.store(self.hub_layer.min(2), Ordering::Relaxed);
        HUB_MODE.store(self.hub_mode.min(2), Ordering::Relaxed);
        HUB_ALIGN.store(self.hub_align.min(2), Ordering::Relaxed);
    }

    /// Repaint clock: 500 ms for the open card's progress, 1 s for the Kontrol line's, none otherwise.
    fn hub_tick_sync(&mut self) {
        let playing = self.playing && !self.paused;
        let Some(hub) = self.hub.as_mut() else { return };
        let ms = match hub.state {
            _ if !playing => 0,
            State::Open => 500,
            State::Line if mode() == 2 => 1000,
            _ => 0,
        };
        if ms != hub.tick_ms {
            hub.tick_ms = ms;
            unsafe { hub.timer(T_TICK, ms, ms > 0) };
        }
    }

    pub fn hub_set(&mut self, on: bool) {
        self.hub_on = on;
        if !on {
            self.hub = None;
            return;
        }
        if self.hub.is_some() {
            return;
        }
        let main = self.hwnd;
        self.hub_statics();
        self.hub = with_pmv2(|| unsafe { Hub::create(main) }).map(Box::new);
        self.hub_restyle();
        self.hub_cover_request();
        self.hub_retarget();
        if let Some(hub) = self.hub.as_mut() {
            unsafe {
                hub.place();
                ShowWindow(hub.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn hub_cover_request(&mut self) {
        if self.hub.is_none() || self.np.path.is_empty() {
            return;
        }
        let path = self.np.path.clone();
        self.request_cover_pub(&format!("{COVER_KEY}{path}"), &path, COVER_PX);
    }

    /// Takes a decoded cover meant for the hub; returns false when `key` is not a hub key.
    pub fn hub_take_cover(&mut self, key: &str, img: Option<(u32, u32, Vec<u8>)>) -> bool {
        let Some(path) = key.strip_prefix(COVER_KEY) else { return false };
        if let Some(hub) = self.hub.as_mut() {
            if path == self.np.path {
                hub.cover_px = img;
                hub.cover = None;
                unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
            }
        }
        true
    }

    /// Target size for the current state; the line width follows the text. Returns whether title or
    /// artist changed. Dynamic-info events arrive every second on some streams, so nothing is measured,
    /// animated or repainted here unless the text or the target really changed: callers invalidate.
    fn hub_retarget(&mut self) -> bool {
        let Some(hub) = self.hub.as_mut() else { return false };
        let title = if self.np.valid { self.np.title.as_str() } else { "Nova" };
        let artist = self.np.artist.as_str();
        let changed = hub.line_text.0 != title || hub.line_text.1 != artist;
        if changed {
            let w1 = hub.g.measure(title, 12.5, SEMIBOLD, 2000.0, false).0;
            let w2 = if artist.is_empty() { 0.0 } else { hub.g.measure(artist, 12.0, 400, 2000.0, false).0 + 10.0 };
            hub.line_w = w1 + w2;
            hub.line_text = (title.to_string(), artist.to_string());
        }
        let (tw, th) = match hub.state {
            State::Line if mode() == 1 => (64.0, LINE_H),
            State::Line => {
                let extra = if mode() == 2 { 110.0 } else { 40.0 };
                ((44.0 + hub.line_w + extra).clamp(LINE_MIN, LINE_MAX + extra - 40.0), LINE_H)
            }
            State::Event => EVENT_SIZE,
            State::Open => OPEN_SIZE,
        };
        hub.tw = tw;
        hub.th = th;
        if !hub.anim && (hub.w != tw || hub.h != th) {
            hub.anim = true;
            unsafe { hub.timer(T_ANIM, 15, true) };
        }
        changed
    }

    fn hub_state(&mut self, s: State) {
        let Some(hub) = self.hub.as_mut() else { return };
        if hub.state == s {
            return;
        }
        hub.state = s;
        unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
        self.hub_tick_sync();
        self.hub_retarget();
    }

    /// Called after foobar events: text, play state and the new-track pop.
    pub fn hub_events(&mut self, flags: u32) {
        use crate::ui::ev::*;
        if self.hub.is_none() {
            return;
        }
        if flags & NEW_TRACK != 0 {
            self.hub_cover_request();
            let open = self.hub.as_ref().is_some_and(|h| h.state == State::Open);
            if !open && self.hub_pop {
                self.hub_state(State::Event);
                if let Some(hub) = self.hub.as_mut() {
                    unsafe { hub.timer(T_EVENT, EVENT_MS, true) };
                }
            }
        }
        let mut paint = flags & (STOP | PAUSE | NEW_TRACK | EDITED) != 0;
        if flags & (NEW_TRACK | EDITED | DYN) != 0 {
            paint |= self.hub_retarget(); // dynamic info alone repaints only when the text changed
        }
        if flags & (STOP | PAUSE | NEW_TRACK) != 0 {
            self.hub_tick_sync();
        }
        if let Some(hub) = self.hub.as_ref() {
            // volume shows on the open card only, position there and on the Kontrol line
            let open = hub.state == State::Open;
            paint |= flags & VOLUME != 0 && open;
            paint |= flags & SEEK != 0 && (open || (hub.state == State::Line && mode() == 2));
            if paint {
                unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
            }
        }
    }

    fn hub_timer(&mut self, id: usize) {
        let Some(hub) = self.hub.as_mut() else { return };
        match id {
            T_ANIM => {
                let dt = 1.0 / 120.0;
                for _ in 0..2 {
                    spring(&mut hub.w, &mut hub.vw, hub.tw, 190.0, 13.0, dt); // width wobbles (jelly)
                    spring(&mut hub.h, &mut hub.vh, hub.th, 150.0, 19.0, dt); // height trails softly
                }
                if (hub.w - hub.tw).abs() < 0.3 && hub.vw.abs() < 2.0 && (hub.h - hub.th).abs() < 0.3 && hub.vh.abs() < 2.0 {
                    hub.w = hub.tw;
                    hub.h = hub.th;
                    hub.vw = 0.0;
                    hub.vh = 0.0;
                    hub.anim = false;
                    unsafe { hub.timer(T_ANIM, 0, false) };
                }
                unsafe {
                    hub.place();
                    // painted right below, so drop the resize's WM_PAINT; before the paint, because a lost
                    // device invalidates there and that repaint must survive
                    ValidateRect(hub.hwnd, std::ptr::null());
                }
                self.hub_paint();
            }
            T_EVENT => {
                unsafe { hub.timer(T_EVENT, 0, false) };
                if hub.state == State::Event && !hub.hover {
                    self.hub_state(State::Line);
                }
            }
            T_LEAVE => {
                unsafe { hub.timer(T_LEAVE, 0, false) };
                if !hub.hover {
                    self.hub_state(State::Line);
                }
            }
            _ => {} // T_TICK and the retry timers never get here: the window proc handles them without the app
        }
    }

    fn hub_move(&mut self, x: f32, y: f32) {
        let Some(hub) = self.hub.as_mut() else { return };
        if !hub.hover {
            hub.hover = true;
            unsafe {
                hub.timer(T_LEAVE, 0, false);
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hub.hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
            }
            if mode() != 2 {
                self.hub_state(State::Open);
                return;
            }
        }
        let hit = hub.hit(x, y);
        if hit != hub.hot {
            hub.hot = hit;
            unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
        }
    }

    fn hub_leave(&mut self) {
        let Some(hub) = self.hub.as_mut() else { return };
        hub.hover = false;
        hub.hot = HHit::None;
        unsafe { hub.timer(T_LEAVE, LEAVE_MS, true) };
    }

    fn hub_down(&mut self, x: f32, y: f32) {
        let Some(hub) = self.hub.as_ref() else { return };
        let hit = hub.hit(x, y);
        let seek = hub.rect(HHit::Seek);
        let Some(pb) = &self.pb else { return };
        match hit {
            HHit::Prev => pb.start(crate::fb::CMD_PREV),
            HHit::Next => pb.start(crate::fb::CMD_NEXT),
            HHit::Play => self.play_pause(),
            HHit::Seek if self.np.length > 0.0 => pb.seek(((x - seek.l) / seek.w()).clamp(0.0, 1.0) as f64 * self.np.length),
            HHit::Full => self.toggle_main(),
            HHit::Info => self.show_main(),
            _ => {
                if hub.state != State::Open {
                    self.hub_state(State::Open);
                }
            }
        }
    }

    fn hub_wheel(&mut self, delta: i16) {
        if let Some(pb) = &self.pb {
            let db = (self.vol_db + delta as f32 / 120.0 * 2.0).clamp(-100.0, 0.0);
            pb.set_volume(if db < -60.0 && delta < 0 { -100.0 } else { db });
        }
    }

    /// Hub button: sends the main window to the taskbar, or brings it back.
    fn toggle_main(&mut self) {
        let up = unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 };
        if up && self.mode == crate::app::Mode::Full {
            unsafe { ShowWindow(self.hwnd, SW_MINIMIZE) };
        } else {
            self.show_main();
        }
        if let Some(hub) = self.hub.as_ref() {
            unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
        }
    }

    /// Brings the main window back in full mode (from the hub, tray or mini player).
    pub fn show_main(&mut self) {
        if self.mode != crate::app::Mode::Full {
            self.set_mode(crate::app::Mode::Full);
        }
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            } else {
                ShowWindow(self.hwnd, SW_SHOW);
            }
            SetForegroundWindow(self.hwnd);
        }
    }

    /// Hides the hub while another window covers the whole monitor (games, videos, Nova's own TV mode).
    pub fn hub_foreground(&mut self) {
        let hide_ok = self.hub_fullscreen_hide;
        let Some(hub) = self.hub.as_mut() else { return };
        unsafe {
            let fg = GetForegroundWindow();
            let mut full = false;
            if !fg.is_null() && fg != hub.hwnd {
                let mut cls = [0u16; 32];
                let n = GetClassNameW(fg, cls.as_mut_ptr(), 32).max(0) as usize;
                let cls = String::from_utf16_lossy(&cls[..n]);
                if !matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
                    let mut r = RECT::default();
                    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                    crate::win::with_pmv2(|| {
                        GetWindowRect(fg, &mut r);
                        GetMonitorInfoW(MonitorFromWindow(hub.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi)
                    });
                    let m = mi.rcMonitor;
                    // a maximized window also covers the monitor (its frame hangs over the edges) but keeps
                    // its caption; full screen means no caption, or exactly the monitor's rectangle
                    let caption = GetWindowLongPtrW(fg, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION;
                    let exact = (r.left, r.top, r.right, r.bottom) == (m.left, m.top, m.right, m.bottom);
                    full = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom && (!caption || exact);
                }
            }
            let full = full && hide_ok;
            if full != hub.fs_hidden {
                hub.fs_hidden = full;
                ShowWindow(hub.hwnd, if full { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
        }
    }

    pub fn hub_paint(&mut self) {
        let mut t = self.theme();
        let style = self.hub_style;
        match style {
            2 => {
                t.bg = Color::hex(0x000000);
                t.text = Color::hex(0xF5F5F7);
                t.dim = Color::hex(0x9A9AA2);
                t.panel = Color::hex(0xFFFFFF).alpha(0.08);
                t.line = Color::hex(0xFFFFFF).alpha(0.12);
            }
            3 => {
                t.bg = Color::hex(0xF6F6F8);
                t.text = Color::hex(0x111216);
                t.dim = Color::hex(0x5E6068);
                t.panel = Color::hex(0x000000).alpha(0.06);
                t.line = Color::hex(0x000000).alpha(0.10);
            }
            _ => {}
        }
        let a = self.accent;
        let np = self.np.clone();
        let playing = self.playing && !self.paused;
        let pos = if self.playing { self.pb.as_ref().map_or(0.0, |p| p.position()) } else { 0.0 };
        let vol = self.vol_db;
        let main_up = unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 };
        let corners = self.theme.corners;
        let Some(hub) = self.hub.as_mut() else { return };
        hub.g.corners = corners;
        if !hub.g.begin(hub.hwnd) {
            return;
        }
        if hub.cover.is_none() {
            if let Some((w, h, px)) = &hub.cover_px {
                hub.cover = hub.g.bitmap(*w, *h, px);
            }
        }
        let g = &mut hub.g;
        let body = Rect::new(0.0, top(), hub.w, top() + hub.h);
        if style == 1 {
            // acrylic shows through: a light tint keeps text readable on any wallpaper, a 1 px sheen marks the edge
            g.clear(Color::hex(0).alpha(0.0));
            g.fill(body, t.bg.alpha(0.38));
            g.fill(Rect::new(body.l, body.b - 1.0, body.r, body.b), t.text.alpha(0.10));
        } else {
            g.clear(t.bg);
        }
        // a faint accent glow along the lower edge marks the hub as "live"
        let glow = if hub.state == State::Event { 0.55 } else { 0.22 };
        let gy = if top() == 0.0 { body.t } else { body.b - 2.0 }; // on the edge that faces the screen centre
        g.fill(Rect::new(body.l + 14.0, gy, body.r - 14.0, gy + 2.0), a.alpha(glow));
        let title = if np.valid { np.title.as_str() } else { "Nova" };
        // content fades in as the body reaches its target height, so text never spills while springing
        let grow = ((hub.h - LINE_H) / (hub.th - LINE_H).max(1.0)).clamp(0.0, 1.0);
        match hub.state {
            State::Line => {
                let cy = top() + LINE_H / 2.0;
                match &hub.cover {
                    Some(b) => g.image(b, Rect::xywh(12.0, cy - 10.0, 20.0, 20.0), 1.0, None),
                    None => g.round(Rect::xywh(12.0, cy - 10.0, 20.0, 20.0), 4.0, a.alpha(0.35)),
                }
                let m = mode();
                if m != 1 {
                    let w1 = g.measure(title, 12.5, SEMIBOLD, 2000.0, false).0;
                    let x1 = hub.w - if m == 2 { 104.0 } else { 34.0 };
                    g.text(title, Rect::new(42.0, cy - 10.0, x1, cy + 10.0), 12.5, SEMIBOLD, Align::Left, t.text);
                    if 42.0 + w1 + 10.0 < x1 {
                        g.text(&np.artist, Rect::new(42.0 + w1 + 10.0, cy - 10.0, x1, cy + 10.0), 12.0, 400, Align::Left, t.dim);
                    }
                }
                if m == 2 {
                    for (hh, icon) in [(HHit::Prev, Icon::Prev), (HHit::Next, Icon::Next)] {
                        let r = line_rect(hub.w, hh);
                        if hub.hot == hh {
                            g.circle(r.cx(), r.cy(), r.w() / 2.0, t.panel);
                        }
                        g.icon(icon, Rect::xywh(r.cx() - 5.0, r.cy() - 5.0, 10.0, 10.0), t.text);
                    }
                    let pr = line_rect(hub.w, HHit::Play);
                    g.circle(pr.cx(), pr.cy(), pr.w() / 2.0 + if hub.hot == HHit::Play { 1.0 } else { 0.0 }, a);
                    let ic = Rect::xywh(pr.cx() - 5.0, pr.cy() - 5.5, 11.0, 11.0);
                    g.icon(if playing { Icon::Pause } else { Icon::Play }, ic, Color::hex(0x0B0C10));
                    // progress rides on the glow edge
                    let f = if np.length > 0.0 { (pos / np.length).clamp(0.0, 1.0) as f32 } else { 0.0 };
                    g.fill(Rect::new(body.l + 14.0, gy, body.l + 14.0 + (body.w() - 28.0) * f, gy + 2.0), a);
                } else {
                    hub_state_mark(g, Rect::xywh(hub.w - 26.0, cy - 7.0, 14.0, 14.0), playing, a, t.dim);
                }
            }
            State::Event => {
                let op = grow;
                let c = Rect::xywh(12.0, top() + 10.0, 54.0, 54.0);
                match &hub.cover {
                    Some(b) => g.image(b, c, op, None),
                    None => g.round(c, 8.0, a.alpha(0.35 * op)),
                }
                g.text(crate::lang::tr("NOW PLAYING"), Rect::new(80.0, top() + 10.0, hub.w - 14.0, top() + 24.0), 9.5, BOLD, Align::Left, a.fade(op));
                g.text(title, Rect::new(80.0, top() + 25.0, hub.w - 14.0, top() + 47.0), 15.0, BOLD, Align::Left, t.text.fade(op));
                g.text(&np.artist, Rect::new(80.0, top() + 47.0, hub.w - 14.0, top() + 66.0), 12.5, 400, Align::Left, t.dim.fade(op));
            }
            State::Open => {
                let op = grow;
                let c = Rect::xywh(14.0, top() + 14.0, 148.0, 148.0);
                match &hub.cover {
                    Some(b) => g.image(b, c, op, None),
                    None => g.round(c, 10.0, a.alpha(0.3 * op)),
                }
                let x0 = 178.0;
                let xr = hub.w - 44.0;
                g.text(title, Rect::new(x0, top() + 16.0, xr, top() + 42.0), 17.0, BOLD, Align::Left, t.text.fade(op));
                g.text(&np.artist, Rect::new(x0, top() + 43.0, xr, top() + 63.0), 13.5, SEMIBOLD, Align::Left, a.fade(op));
                let album = match (np.album.is_empty(), np.year.is_empty()) {
                    (false, false) => format!("{}  ·  {}", np.album, np.year),
                    (false, true) => np.album.clone(),
                    _ => np.year.clone(),
                };
                g.text(&album, Rect::new(x0, top() + 64.0, xr, top() + 82.0), 11.5, 400, Align::Left, t.dim.fade(op));
                // transport
                for (hh, icon) in [(HHit::Prev, Icon::Prev), (HHit::Next, Icon::Next)] {
                    let r = rect_of(hub.w, hub.h, hh);
                    if hub.hot == hh {
                        g.circle(r.cx(), r.cy(), r.w() / 2.0, t.panel.fade(op));
                    }
                    g.icon(icon, Rect::xywh(r.cx() - 7.0, r.cy() - 7.0, 14.0, 14.0), t.text.fade(op));
                }
                let pr = rect_of(hub.w, hub.h, HHit::Play);
                g.circle(pr.cx(), pr.cy(), pr.w() / 2.0 + if hub.hot == HHit::Play { 1.5 } else { 0.0 }, a.fade(op));
                let ic = Color::hex(0x0B0C10).fade(op);
                if playing {
                    g.icon(Icon::Pause, Rect::xywh(pr.cx() - 8.0, pr.cy() - 8.0, 16.0, 16.0), ic);
                } else {
                    g.icon(Icon::Play, Rect::xywh(pr.cx() - 7.0, pr.cy() - 8.0, 18.0, 16.0), ic);
                }
                // progress
                let s = rect_of(hub.w, hub.h, HHit::Seek);
                let f = if np.length > 0.0 { (pos / np.length).clamp(0.0, 1.0) as f32 } else { 0.0 };
                let bar = Rect::new(s.l, s.cy() - 2.0, s.r, s.cy() + 2.0);
                g.round(bar, 2.0, t.line.mix(t.text, 0.1).fade(op));
                g.round(Rect::new(bar.l, bar.t, bar.l + bar.w() * f, bar.b), 2.0, a.fade(op));
                g.text(&fmt_time(pos), Rect::new(s.l, top() + 154.0, s.l + 60.0, top() + 168.0), 10.5, 400, Align::Left, t.dim.fade(op));
                if np.length > 0.0 {
                    g.text(&format!("-{}", fmt_time(np.length - pos)), Rect::new(s.r - 60.0, top() + 154.0, s.r, top() + 168.0), 10.5, 400, Align::Right, t.dim.fade(op));
                }
                // volume: thin vertical gauge on the right edge (mouse wheel anywhere changes it)
                let vr = Rect::new(hub.w - 16.0, top() + 48.0, hub.w - 12.0, top() + 132.0);
                let vf = if vol <= -60.0 { 0.0 } else { 10f32.powf(vol / 40.0) };
                g.round(vr, 2.0, t.line.mix(t.text, 0.1).fade(op));
                g.round(Rect::new(vr.l, vr.b - vr.h() * vf, vr.r, vr.b), 2.0, t.dim.fade(op));
                let fr = rect_of(hub.w, hub.h, HHit::Full);
                if hub.hot == HHit::Full {
                    g.round(fr, 6.0, t.panel.fade(op));
                }
                let fi = if main_up { Icon::Shrink } else { Icon::Expand };
                g.icon(fi, fr.inset(7.0, 7.0), if hub.hot == HHit::Full { t.text } else { t.dim }.fade(op));
            }
        }
        if !hub.g.end() {
            hub.cover = None;
            unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) }; // device lost: an idle hub would stay blank
        }
    }
}

/// Small play-state mark at the end of the line: three accent bars while playing, a pause sign otherwise.
fn hub_state_mark(g: &mut Gfx, r: Rect, playing: bool, a: Color, dim: Color) {
    if playing {
        for (i, f) in [0.55f32, 1.0, 0.75].iter().enumerate() {
            let x = r.l + i as f32 * 5.0;
            g.round(Rect::new(x, r.b - r.h() * f, x + 3.0, r.b), 1.5, a);
        }
    } else {
        g.icon(Icon::Pause, r.inset(2.0, 2.0), dim);
    }
}

unsafe extern "system" fn on_foreground(_: *mut c_void, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let h = HUB_WND.load(Ordering::Acquire);
    if !h.is_null() {
        PostMessageW(h, WM_HUB_FG, 0, 0);
    }
}

fn xy(lp: LPARAM, s: f32) -> (f32, f32) {
    (((lp & 0xFFFF) as i16) as f32 / s, (((lp >> 16) & 0xFFFF) as i16) as f32 / s)
}

unsafe extern "system" fn hub_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use crate::ui::with_app;
    let s = || GetDpiForWindow(h).max(96) as f32 / 96.0 * k();
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        // tools that close "the main window" of the process may pick the hub; closing it means closing foobar
        WM_CLOSE => {
            crate::fb::run_main_command(&crate::fb::CMD_MAIN_EXIT);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => 0, // sized by the app itself, which resizes the render target in the same step
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(h, &mut ps);
            let done = with_app(|a| a.hub_paint());
            EndPaint(h, &ps);
            if done.is_none() {
                // busy app: retry through a timer; a posted message would spin the nested message loop
                SetTimer(h, T_REPAINT, RETRY_MS, std::ptr::null());
            }
            0
        }
        WM_TIMER => {
            match wp {
                T_TICK => {
                    InvalidateRect(h, std::ptr::null(), 0);
                }
                T_REPAINT => {
                    KillTimer(h, T_REPAINT);
                    InvalidateRect(h, std::ptr::null(), 0);
                }
                // these two stay armed (15 ms) until the app is free
                T_FG => {
                    if with_app(|a| a.hub_foreground()).is_some() {
                        KillTimer(h, T_FG);
                    }
                }
                T_UNHOVER => {
                    if with_app(|a| a.hub_leave()).is_some() {
                        KillTimer(h, T_UNHOVER);
                    }
                }
                T_ANIM => {
                    with_app(|a| a.hub_timer(wp)); // repeats every 15 ms anyway
                }
                T_EVENT | T_LEAVE => {
                    if with_app(|a| a.hub_timer(wp)).is_none() {
                        SetTimer(h, wp, RETRY_MS, std::ptr::null()); // countdowns must not be lost to a busy app
                    }
                }
                _ => {}
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp, s());
            KillTimer(h, T_UNHOVER); // the mouse is back: a pending leave is stale
            with_app(|a| a.hub_move(x, y));
            0
        }
        WM_MOUSELEAVE => {
            if with_app(|a| a.hub_leave()).is_none() {
                SetTimer(h, T_UNHOVER, RETRY_MS, std::ptr::null()); // or hover would stay set and the card open
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = xy(lp, s());
            with_app(|a| a.hub_down(x, y));
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as i16;
            with_app(|a| a.hub_wheel(delta));
            0
        }
        WM_RBUTTONUP => {
            crate::ui::open_settings();
            0
        }
        WM_DPICHANGED => {
            let dpi = (wp & 0xFFFF) as f32;
            with_app(|a| {
                if let Some(hub) = a.hub.as_mut() {
                    hub.g.set_dpi(dpi * k());
                    hub.place();
                }
                a.hub_retarget();
            });
            InvalidateRect(h, std::ptr::null(), 0);
            0
        }
        // foreground changed, or the shell saw a window enter or leave full screen: look again ourselves
        // (the shell's own verdict in lParam is not used, the check stays in one place)
        WM_HUB_FG | WM_HUB_BAR => {
            if (msg == WM_HUB_FG || wp == ABN_FULLSCREENAPP) && with_app(|a| a.hub_foreground()).is_none() {
                SetTimer(h, T_FG, RETRY_MS, std::ptr::null());
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
