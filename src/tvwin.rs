//! TV mode in a window of its own, on the screen chosen in Settings > Appearance, while the main window stays
//! usable. It is drawn by App::tv() like the full-screen mode: painting swaps this window's render target,
//! size and covers into the App for that moment. Closed, it costs nothing.

use crate::app::{App, CoverSlot, Hit, Mode};
use crate::fb;
use crate::gfx::{utf16, Com, Gfx, Rect};
use crate::lang::tr;
use crate::ui::with_app;
use crate::win::*;
use std::collections::HashMap;
use std::mem::{size_of, swap, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

const T_REPAINT: usize = 1;
const T_CLOSE: usize = 2;

pub struct TvWin {
    pub hwnd: HWND,
    g: Gfx,
    w: f32,
    h: f32,
    /// Bitmaps belong to one render target, so this window has its own covers (the playing track's only).
    pub covers: HashMap<(String, u32), CoverSlot>,
    lights: Option<(u32, Com)>,
    hover: Hit,
    full: bool,
}
impl TvWin {
    pub fn gfx(&self) -> &Gfx {
        &self.g
    }
}
impl Drop for TvWin {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Screen {
    /// Windows' device name, e.g. \\.\DISPLAY2.
    pub name: String,
    pub rc: (i32, i32, i32, i32),
}
impl Screen {
    /// "2 · 1920×1080"
    pub fn label(&self) -> String {
        let n: String = self.name.chars().filter(char::is_ascii_digit).collect();
        format!("{n} · {}×{}", self.rc.2 - self.rc.0, self.rc.3 - self.rc.1)
    }
}
#[repr(C)]
struct InfoEx {
    mi: MONITORINFO,
    name: [u16; 32],
}
unsafe fn screen_of(m: *mut std::ffi::c_void) -> Option<Screen> {
    let mut i = InfoEx { mi: MONITORINFO { cbSize: size_of::<InfoEx>() as u32, ..Default::default() }, name: [0; 32] };
    if GetMonitorInfoW(m, &mut i as *mut InfoEx as *mut MONITORINFO) == 0 {
        return None;
    }
    let n = i.name.iter().position(|c| *c == 0).unwrap_or(32);
    let r = i.mi.rcMonitor;
    Some(Screen { name: String::from_utf16_lossy(&i.name[..n]), rc: (r.left, r.top, r.right, r.bottom) })
}
/// The connected monitors, by name.
pub fn screens() -> Vec<Screen> {
    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(dc: *mut std::ffi::c_void, clip: *const RECT, f: unsafe extern "system" fn(*mut std::ffi::c_void, *mut std::ffi::c_void, *mut RECT, LPARAM) -> BOOL, lp: LPARAM) -> BOOL;
    }
    unsafe extern "system" fn add(m: *mut std::ffi::c_void, _: *mut std::ffi::c_void, _: *mut RECT, lp: LPARAM) -> BOOL {
        (*(lp as *mut Vec<Screen>)).extend(screen_of(m));
        1
    }
    let mut v: Vec<Screen> = Vec::new();
    with_pmv2(|| unsafe { EnumDisplayMonitors(null_mut(), null(), add, &mut v as *mut Vec<Screen> as LPARAM) });
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}
/// The chosen screen if it is connected and the main window is on another one.
fn target(all: Vec<Screen>, want: &str, main: Option<&str>) -> Option<Screen> {
    all.into_iter().find(|s| s.name == want).filter(|s| main != Some(s.name.as_str()))
}

impl App {
    /// The screen TV mode gets its own window on; None: the main window goes full screen where it is.
    pub fn tv_target(&self) -> Option<Screen> {
        if self.tv_screen.is_empty() {
            return None;
        }
        let main = with_pmv2(|| unsafe { screen_of(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST)) });
        target(screens(), &self.tv_screen, main.as_ref().map(|s| s.name.as_str()))
    }
    pub fn tvwin_open(&mut self, s: &Screen) {
        let Some((hwnd, mut g)) = with_pmv2(|| unsafe { create(s) }) else { return };
        g.dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
        let (w, h) = ((s.rc.2 - s.rc.0) as f32 / g.scale(), (s.rc.3 - s.rc.1) as f32 / g.scale());
        self.tvwin = Some(Box::new(TvWin { hwnd, g, w, h, covers: HashMap::new(), lights: None, hover: Hit::None, full: true }));
        if let Some(tb) = &self.taskbar {
            tb.full_screen(hwnd); // or that screen's taskbar stays above it
        }
        // not activated: the keyboard stays with the main window
        unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        self.update_timer();
    }
    pub fn tvwin_close(&mut self) {
        if self.tvwin.take().is_some() {
            self.update_timer();
            self.settings_refresh();
        }
    }
    /// Repaints the TV window, if there is one.
    pub fn tvwin_dirty(&self) {
        if let Some(w) = &self.tvwin {
            unsafe { InvalidateRect(w.hwnd, null(), 0) };
        }
    }
    /// Repaints only the turning record.
    pub fn tvwin_dirty_disc(&self) {
        if let Some(w) = &self.tvwin {
            self.tvwin_dirty_part(crate::tv::disc(w.w, w.h).inset(-5.0, -5.0));
        }
    }
    pub fn tvwin_dirty_part(&self, r: Rect) {
        if let Some(w) = &self.tvwin {
            let s = w.g.scale();
            let rc = RECT { left: (r.l * s) as i32, top: (r.t * s) as i32, right: (r.r * s) as i32 + 1, bottom: (r.b * s) as i32 + 1 };
            unsafe { InvalidateRect(w.hwnd, &rc, 0) };
        }
    }
    fn tvwin_swap(&mut self, w: &mut TvWin) {
        swap(&mut self.g, &mut w.g);
        swap(&mut self.w, &mut w.w);
        swap(&mut self.h, &mut w.h);
        swap(&mut self.covers, &mut w.covers);
        swap(&mut self.tv.bmp, &mut w.lights);
        swap(&mut self.hover, &mut w.hover);
    }
    /// Runs `f` as if the TV window were the main window in TV mode.
    pub fn as_tvwin<R>(&mut self, f: impl FnOnce(&mut App) -> R) -> Option<R> {
        let mut w = self.tvwin.take()?;
        let mode = std::mem::replace(&mut self.mode, Mode::Tv);
        self.tvwin_swap(&mut w);
        let r = f(self);
        self.tvwin_swap(&mut w);
        self.mode = mode;
        self.tvwin = Some(w);
        Some(r)
    }
    fn tvwin_paint(&mut self, dirty: RECT) {
        let Some(w) = self.tvwin.as_mut() else { return };
        let (hwnd, full) = (w.hwnd, std::mem::take(&mut w.full));
        let corners = self.theme.corners;
        let ok = self.as_tvwin(|a| {
            a.g.corners = corners;
            if !a.g.begin(hwnd) {
                return true;
            }
            let s = a.g.scale();
            let d = if full { Rect::new(0.0, 0.0, a.w, a.h) } else { Rect::new(dirty.left as f32 / s, dirty.top as f32 / s, dirty.right as f32 / s, dirty.bottom as f32 / s) };
            a.g.clip(d);
            a.tv();
            a.g.unclip();
            a.g.end()
        });
        let playing = &self.np.path;
        if let Some(w) = self.tvwin.as_mut() {
            w.covers.retain(|(k, _), s| s.pending || k == playing);
            if ok == Some(false) {
                w.covers.clear();
                w.full = true;
                unsafe { InvalidateRect(w.hwnd, null(), 0) };
            }
        }
    }
    fn tvwin_move(&mut self, x: f32, y: f32) {
        let hit = self.as_tvwin(|a| if a.btn(Hit::ModeFull).contains(x, y) { Hit::ModeFull } else { a.lyric_hit(x, y).map_or(Hit::None, Hit::Lyric) });
        if let (Some(h), Some(w)) = (hit, self.tvwin.as_mut()) {
            if w.hover != h {
                w.hover = h;
                self.tvwin_dirty();
            }
        }
    }
    /// The keys TV mode has; false: not one of them.
    fn tvwin_key(&mut self, vk: u32) -> bool {
        let shift = unsafe { GetKeyState(VK_SHIFT) } < 0;
        match vk {
            0x20 => self.play_pause(),
            0x25 | 0x27 => self.seek_by(if vk == 0x25 { -1.0 } else { 1.0 } * if shift { 30.0 } else { 5.0 }),
            0x26 | 0x28 => {
                if let Some(pb) = &self.pb {
                    pb.start(if vk == 0x26 { fb::CMD_PREV } else { fb::CMD_NEXT });
                }
            }
            0xBB | 0x6B => self.nudge_volume(1.0),
            0xBD | 0x6D => self.nudge_volume(-1.0),
            _ => return false,
        }
        true
    }
}

unsafe fn create(s: &Screen) -> Option<(HWND, Gfx)> {
    static CLASS: [u16; 7] = wide("NovaTv");
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    let inst = GetModuleHandleW(null());
    if !REGISTERED.swap(true, Ordering::AcqRel) {
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: crate::taskbar::logo_icons().0,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: CLASS.as_ptr(),
            hIconSm: crate::taskbar::logo_icons().1,
        });
    }
    let g = Gfx::new()?;
    let title = utf16(&format!("Nova · {}\0", tr("TV mode")));
    let (l, t, r, b) = s.rc;
    // no owner: minimizing the main window must not take it along
    let h = CreateWindowExW(0, CLASS.as_ptr(), title.as_ptr(), WS_POPUP, l, t, r - l, b - t, null_mut(), null_mut(), inst, null_mut());
    if h.is_null() {
        return None;
    }
    let square: u32 = 1; // DWMWCP_DONOTROUND
    DwmSetWindowAttribute(h, 33, &square as *const u32 as *const _, 4);
    Some((h, g))
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let xy = || {
        let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
        ((lp as i16) as f32 / s, ((lp >> 16) as i16) as f32 / s)
    };
    let hover = || with_app(|a| a.tvwin.as_ref().map(|w| w.hover)).flatten().unwrap_or(Hit::None);
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(h, &mut ps);
            let done = with_app(|a| a.tvwin_paint(ps.rcPaint));
            EndPaint(h, &ps);
            if done.is_none() {
                SetTimer(h, T_REPAINT, 15, null()); // the app was busy
            }
        }
        WM_ERASEBKGND => return 1,
        WM_TIMER => {
            KillTimer(h, wp);
            if wp == T_CLOSE {
                PostMessageW(h, WM_CLOSE, 0, 0);
            } else {
                InvalidateRect(h, null(), 0);
            }
        }
        WM_CLOSE => {
            // the drop destroys the window; busy: a moment later
            if with_app(|a| a.tvwin_close()).is_none() {
                SetTimer(h, T_CLOSE, 15, null());
            }
        }
        WM_SIZE => {
            with_app(|a| {
                if let Some(w) = a.tvwin.as_mut() {
                    let (pw, ph) = ((lp & 0xFFFF) as u32, (lp >> 16 & 0xFFFF) as u32);
                    w.g.resize(pw, ph);
                    (w.w, w.h, w.full) = (pw as f32 / w.g.scale(), ph as f32 / w.g.scale(), true);
                }
            });
            InvalidateRect(h, null(), 0);
        }
        WM_DPICHANGED => {
            with_app(|a| {
                if let Some(w) = a.tvwin.as_mut() {
                    let px = (w.w * w.g.scale(), w.h * w.g.scale());
                    w.g.set_dpi((wp & 0xFFFF) as f32);
                    (w.w, w.h, w.full) = (px.0 / w.g.scale(), px.1 / w.g.scale(), true);
                }
            });
            InvalidateRect(h, null(), 0);
        }
        0x007E /*WM_DISPLAYCHANGE*/ => {
            // unplugged: close; another resolution: fill it again
            let want = with_app(|a| a.tv_screen.clone()).unwrap_or_default();
            match screens().into_iter().find(|s| s.name == want) {
                Some(Screen { rc: (l, t, r, b), .. }) => {
                    SetWindowPos(h, null_mut(), l, t, r - l, b - t, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                None => {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
            }
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy();
            with_app(|a| a.tvwin_move(x, y));
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
        }
        WM_MOUSELEAVE => {
            with_app(|a| a.tvwin_move(-1.0, -1.0));
        }
        WM_LBUTTONDOWN => {
            let (x, y) = xy();
            with_app(|a| a.tvwin_move(x, y));
            match hover() {
                Hit::ModeFull => {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
                Hit::Lyric(i) => {
                    with_app(|a| a.lyric_seek(i));
                }
                _ => {}
            }
        }
        WM_RBUTTONUP => {
            let mut p = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
            ClientToScreen(h, &mut p);
            crate::quick::menu(h, p.x, p.y, crate::quick::What::Tv);
        }
        // two quick clicks on a line are not meant to close the window
        WM_LBUTTONDBLCLK if !matches!(hover(), Hit::Lyric(_)) => {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
        WM_SETCURSOR if (lp & 0xFFFF) == 1 && hover().clickable() => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND as *const u16));
            return 1;
        }
        WM_KEYDOWN if wp == VK_ESCAPE as usize || wp == VK_F11 as usize => {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
        WM_KEYDOWN => {
            if with_app(|a| a.tvwin_key(wp as u32)) != Some(true) {
                return DefWindowProcW(h, msg, wp, lp);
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
    fn picks_the_screen() {
        let s = |n: u32, x: i32| Screen { name: format!("\\\\.\\DISPLAY{n}"), rc: (x, 0, x + 1920, 1080) };
        let all = || vec![s(1, 0), s(2, 1920)];
        assert_eq!(target(all(), &s(2, 0).name, Some(&s(1, 0).name)), Some(s(2, 1920)));
        assert_eq!(target(all(), &s(2, 0).name, Some(&s(2, 0).name)), None); // Nova is there already
        assert_eq!(target(all(), &s(3, 0).name, Some(&s(1, 0).name)), None); // unplugged
        assert_eq!(s(2, 1920).label(), "2 · 1920×1080");
    }
}
