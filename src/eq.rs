//! Nova's window for foobar2000's own equalizer (foo_dsp_eq): the sound is made by foobar's DSP, this only
//! edits its 18 values in the playback DSP chain. Switched off, the values stay in nova.cfg ("eq=").
//! Like the settings: immediate mode, painted on change, a timer only while something moves.

use crate::anim::Anims;
use crate::app::App;
use crate::fb;
use crate::gfx::{utf16, Align, Gfx, Rect};
use crate::lang::tr;
use crate::settings::{draw_button, draw_switch, ink_on};
use crate::ui::with_app;
use crate::win::*;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

pub const BANDS: usize = 18;
pub type Values = [i8; BANDS];
const MAX_DB: i8 = 20;
const NAMES: [&str; BANDS] = ["55", "77", "110", "156", "220", "311", "440", "622", "880", "1.2k", "1.8k", "2.5k", "3.5k", "5k", "7k", "10k", "14k", "20k"];
const PRESETS: [(&str, Values); 7] = [
    ("Flat", [0; BANDS]),
    ("Bass", [6, 6, 5, 4, 3, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    ("Treble", [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 5, 6, 6]),
    ("Vocal", [-4, -3, -2, -1, 0, 1, 2, 3, 4, 4, 4, 3, 2, 1, 0, -1, -2, -2]),
    ("Rock", [5, 4, 3, 2, 1, 0, -1, -2, -2, -1, 0, 1, 2, 3, 4, 4, 5, 5]),
    ("Electronic", [5, 5, 4, 2, 0, -1, -2, -1, 0, 1, 1, 0, 1, 2, 3, 4, 5, 5]),
    ("Loudness", [6, 5, 4, 2, 1, 0, -1, -1, -1, -1, -1, 0, 0, 1, 2, 4, 5, 6]),
];

const W: f32 = 784.0;
const H: f32 = 446.0;
const HEAD: f32 = 54.0;
const LEFT: f32 = 26.0;
const STEP: f32 = 38.0;
const TOP: f32 = 86.0; // +20 dB
const LOW: f32 = 296.0; // -20 dB
const MID: f32 = (TOP + LOW) / 2.0;
const T_ANIM: usize = 1;
const T_CLOSE: usize = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Band(usize),
    On,
    Close,
    Preset(usize),
    Level,
    Load,
    Save,
}
mod part {
    pub const HOT: u8 = 0;
    pub const PRESS: u8 = 1;
    pub const VALUE: u8 = 2;
}

pub struct Eq {
    pub hwnd: HWND,
    g: Gfx,
    anims: Anims<Item>,
    items: Vec<(Rect, Item)>,
    hot: Option<Item>,
    press: Option<Item>,
    /// Band the arrow keys change; also the last one touched.
    band: usize,
    on: bool,
    v: Values,
    /// Held while the window is open: tells the core to keep its buffers short, so changes are heard at once.
    _live: Option<fb::Ptr>,
}
impl Drop for Eq {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

fn y_of(db: f32) -> f32 {
    MID - db / MAX_DB as f32 * (LOW - TOP) / 2.0
}
fn db_at(y: f32) -> i8 {
    ((MID - y) / ((LOW - TOP) / 2.0) * MAX_DB as f32).round().clamp(-MAX_DB as f32, MAX_DB as f32) as i8
}
fn x_of(i: usize) -> f32 {
    LEFT + (i as f32 + 0.5) * STEP
}
/// The loudest band comes to 0 dB, so the equalizer cannot make the sound clip.
fn level(v: &Values) -> Values {
    let top = v.iter().copied().max().unwrap_or(0);
    v.map(|x| (x - top).max(-MAX_DB))
}
/// foobar's .feq preset file: one whole number of dB per line.
fn parse_feq(s: &str) -> Option<Values> {
    let n: Vec<i8> = s.split_whitespace().take(BANDS + 1).map(|w| w.parse().ok().filter(|v: &i8| (-MAX_DB..=MAX_DB).contains(v))).collect::<Option<_>>()?;
    n.try_into().ok()
}
/// "eq=" in nova.cfg.
pub fn to_cfg(v: &Values) -> String {
    v.map(|x| x.to_string()).join(" ")
}
pub fn from_cfg(s: &str) -> Values {
    parse_feq(s).unwrap_or([0; BANDS])
}
/// A smooth line through the bands (Catmull-Rom), for the curve behind the sliders.
fn curve(v: &[f32]) -> Vec<(f32, f32)> {
    let at = |i: isize| v[i.clamp(0, v.len() as isize - 1) as usize];
    let mut out = Vec::with_capacity(v.len() * 8);
    for i in 0..v.len() as isize - 1 {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for k in 0..8 {
            let t = k as f32 / 8.0;
            let y = 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t);
            out.push((x_of(i as usize) + t * STEP, y_of(y)));
        }
    }
    out.push((x_of(v.len() - 1), y_of(at(v.len() as isize - 1))));
    out
}

impl App {
    /// Opens the window; without foobar's equalizer component its menu command says so itself.
    pub fn eq_open(&mut self) {
        if let Some(e) = &self.eq {
            unsafe { SetForegroundWindow(e.hwnd) };
            return;
        }
        let Some(cur) = fb::eq_get() else {
            fb::run_menu_path(&["View", "DSP", "Equalizer"]);
            return;
        };
        let owner = self.hwnd;
        let Some((hwnd, g)) = with_pmv2(|| unsafe { create(owner) }) else { return };
        unsafe { crate::dialog::frame(hwnd, &self.theme()) };
        self.eq = Some(Box::new(Eq { hwnd, g, anims: Anims::new(), items: Vec::new(), hot: None, press: None, band: 0, on: cur.is_some(), v: cur.unwrap_or(self.eq_values), _live: fb::dsp_live_edit() }));
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }
    /// Reads the chain again: foobar's own window or a sound profile may have changed it.
    fn eq_sync(&mut self) {
        let keep = self.eq_values;
        if let (Some(e), Some(cur)) = (self.eq.as_mut(), fb::eq_get()) {
            e.on = cur.is_some();
            e.v = cur.unwrap_or(keep);
            unsafe { InvalidateRect(e.hwnd, null(), 0) };
        }
    }
    /// Shows `v` and hands it to the core.
    fn eq_apply(&mut self, v: Values, on: bool) {
        let Some(e) = self.eq.as_mut() else { return };
        if (e.v, e.on) != (v, on) {
            if on || e.on {
                fb::eq_set(on.then_some(&v));
            }
            (e.v, e.on) = (v, on);
        }
        self.eq_values = v;
        unsafe { InvalidateRect(e.hwnd, null(), 0) };
    }
    fn eq_band(&mut self, i: usize, db: i8) {
        let Some(e) = self.eq.as_mut() else { return };
        e.band = i;
        let (mut v, on) = (e.v, e.on);
        v[i] = db.clamp(-MAX_DB, MAX_DB);
        self.eq_apply(v, on);
    }

    fn eq_paint(&mut self) {
        let (t, a) = (self.theme(), self.accent);
        let Some(e) = self.eq.as_mut() else { return };
        e.g.corners = t.corners;
        if !e.g.begin(e.hwnd) {
            return;
        }
        e.items.clear();
        e.anims.begin(crate::anim::wanted());
        let (g, an, items) = (&mut e.g, &mut e.anims, &mut e.items);
        let (hot, press) = (e.hot, e.press);
        let mut state = |it: Item| (it, an.to(&it, part::HOT, (hot == Some(it)) as u8 as f32), an.to(&it, part::PRESS, (press == Some(it)) as u8 as f32));
        let bg = crate::dialog::surface(&t);
        g.clear(bg);
        g.text(tr("Equalizer"), Rect::new(24.0, 14.0, 400.0, HEAD - 8.0), 16.0, 600, Align::Left, t.text);

        let (it, h, _) = state(Item::Close);
        let r = Rect::xywh(W - 46.0, 13.0, 30.0, 28.0);
        g.round(r, 8.0, t.text.alpha(0.10 * h));
        for s in [-1.0, 1.0] {
            g.line(r.cx() - 4.5, r.cy() - 4.5 * s, r.cx() + 4.5, r.cy() + 4.5 * s, t.dim.mix(t.text, h), 1.4);
        }
        items.push((r, it));
        let sw = Rect::xywh(W - 108.0, 15.0, 46.0, 24.0);
        let (it, h, p) = state(Item::On);
        let on = an.to(&Item::On, part::VALUE, e.on as u8 as f32);
        draw_switch(g, &t, a, sw, on, h, p);
        items.push((sw.inset(-6.0, -6.0), it));

        // scale
        for db in [20, 10, 0, -10, -20] {
            let y = y_of(db as f32);
            g.fill(Rect::new(LEFT, y - 0.5, LEFT + STEP * BANDS as f32, y + 0.5), t.text.alpha(if db == 0 { 0.16 } else { 0.05 }));
            g.text(&format!("{db:+}").replace("+0", "0"), Rect::new(W - 70.0, y - 9.0, W - 24.0, y + 9.0), 11.0, 400, Align::Left, t.faint);
        }
        // off: the same picture without colour
        let ink = t.dim.alpha(0.55).mix(a, on);
        let v: Vec<f32> = (0..BANDS).map(|i| an.to(&Item::Band(i), part::VALUE, e.v[i] as f32)).collect();
        let line = curve(&v);
        let mut area = line.clone();
        area.extend([(x_of(BANDS - 1), MID), (x_of(0), MID)]);
        g.poly(&area, ink.fade(0.14));
        g.polyline(&line, ink.fade(0.55), 1.5);
        for (i, &db) in v.iter().enumerate() {
            let it = Item::Band(i);
            let h = an.to(&it, part::HOT, (hot == Some(it) || press == Some(it)) as u8 as f32);
            let p = an.to(&it, part::PRESS, (press == Some(it)) as u8 as f32);
            let (x, y) = (x_of(i), y_of(db));
            g.round(Rect::new(x - 2.0, TOP - 4.0, x + 2.0, LOW + 4.0), 2.0, t.text.alpha(0.08 + 0.06 * h));
            g.round(Rect::new(x - 2.0, y.min(MID), x + 2.0, y.max(MID)), 2.0, ink);
            let k = Rect::xywh(x - 9.0, y - 7.0, 18.0, 14.0).inset(-h, -h);
            if h > 0.0 {
                g.round(k.inset(-5.0, -5.0), 10.0, ink.fade(0.18 * h + 0.14 * p));
            }
            g.round(k, 6.0, bg.mix(ink.alpha(1.0), ink.a));
            g.line(x - 4.0, y, x + 4.0, y, ink_on(a).alpha(0.7), 1.5);
            if h > 0.0 {
                g.text(&format!("{:+} dB", e.v[i]).replace("+0", "0"), Rect::new(x - 30.0, y - 31.0, x + 30.0, y - 13.0), 11.5, 600, Align::Center, t.text.alpha(h));
            }
            g.text(NAMES[i], Rect::new(x - 20.0, LOW + 12.0, x + 20.0, LOW + 28.0), 11.0, 400, Align::Center, t.dim.mix(t.text, h));
            items.push((Rect::new(x - STEP / 2.0, TOP - 14.0, x + STEP / 2.0, LOW + 28.0), it));
        }

        // ready-made curves
        let mut x = 24.0;
        for (i, (name, pv)) in PRESETS.iter().enumerate() {
            let s = tr(name);
            let w = g.measure(s, 12.0, 600, 300.0, false).0 + 24.0;
            let r = Rect::xywh(x, LOW + 46.0, w, 28.0);
            let it = Item::Preset(i);
            let h = an.to(&it, part::HOT, (hot == Some(it)) as u8 as f32);
            let c = an.to(&it, part::VALUE, (e.v == *pv) as u8 as f32);
            g.round(r, 8.0, t.text.alpha(0.06 + 0.06 * h).mix(a, c));
            g.text(s, r, 12.0, 600, Align::Center, t.dim.mix(t.text, h).mix(ink_on(a), c));
            items.push((r, it));
            x += w + 8.0;
        }
        let mut x = 24.0;
        for (it, name) in [(Item::Level, "Auto level"), (Item::Load, "Load…"), (Item::Save, "Save…")] {
            let w = (g.measure(tr(name), 12.5, 600, 300.0, false).0 + 32.0).max(96.0);
            let r = Rect::xywh(x, LOW + 92.0, w, 32.0);
            let h = an.to(&it, part::HOT, (hot == Some(it)) as u8 as f32);
            let p = an.to(&it, part::PRESS, (press == Some(it)) as u8 as f32);
            draw_button(g, &t, a, r, tr(name), h, p);
            items.push((r, it));
            x += w + 10.0;
        }
        let moving = an.end();
        unsafe {
            if !e.g.end() {
                InvalidateRect(e.hwnd, null(), 0);
            } else if moving {
                SetTimer(e.hwnd, T_ANIM, 10, null());
            }
        }
    }

    fn eq_move(&mut self, x: f32, y: f32) {
        let Some(e) = self.eq.as_mut() else { return };
        if let Some(Item::Band(i)) = e.press {
            if e.v[i] != db_at(y) {
                self.eq_band(i, db_at(y));
            }
            return;
        }
        let hit = e.items.iter().find(|(r, _)| r.contains(x, y)).map(|i| i.1);
        if hit != e.hot {
            e.hot = hit;
            unsafe { InvalidateRect(e.hwnd, null(), 0) };
        }
    }
    /// Returns Load or Save: they run dialogs, with the app not borrowed.
    fn eq_down(&mut self, x: f32, y: f32, twice: bool) -> Option<Item> {
        self.eq_move(x, y);
        let e = self.eq.as_mut()?;
        let it = e.hot?;
        e.press = Some(it);
        let (v, on) = (e.v, e.on);
        unsafe { InvalidateRect(e.hwnd, null(), 0) };
        match it {
            Item::Band(i) if twice => {
                e.press = None; // a shaky second click must not drag it away again
                self.eq_band(i, 0);
                self.save_config(); // eq_up saves only after a press
            }
            Item::Band(i) => {
                unsafe { SetCapture(e.hwnd) };
                self.eq_band(i, db_at(y));
            }
            Item::On => self.eq_apply(v, !on),
            Item::Preset(i) => self.eq_apply(PRESETS[i].1, on),
            Item::Level => self.eq_apply(level(&v), on),
            Item::Close => unsafe {
                PostMessageW(e.hwnd, WM_CLOSE, 0, 0);
            },
            Item::Load | Item::Save => return Some(it),
        }
        None
    }
    fn eq_up(&mut self) {
        if let Some(e) = self.eq.as_mut().filter(|e| e.press.is_some()) {
            e.press = None;
            unsafe { InvalidateRect(e.hwnd, null(), 0) };
            self.save_config();
        }
    }
    fn eq_key(&mut self, vk: u32) -> bool {
        let Some(e) = self.eq.as_mut() else { return false };
        let (i, v, on) = (e.band, e.v, e.on);
        match vk {
            0x25 | 0x27 => {
                e.band = if vk == 0x25 { i.saturating_sub(1) } else { (i + 1).min(BANDS - 1) };
                e.hot = Some(Item::Band(e.band)); // shows which one the keys change
                unsafe { InvalidateRect(e.hwnd, null(), 0) };
            }
            0x26 => self.eq_band(i, v[i] + 1),
            0x28 => self.eq_band(i, v[i] - 1),
            0x24 | 0x2E => self.eq_band(i, 0),
            0x20 => self.eq_apply(v, !on),
            _ => return false,
        }
        self.save_config();
        true
    }
}

fn filter() -> String {
    format!("{}\0*.feq\0\0", tr("Equalizer preset (*.feq)"))
}
fn load(owner: HWND) {
    let Some(path) = crate::designer::file_dialog(owner, false, &filter(), None, "", "feq") else { return };
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() < 4096);
    match if small { std::fs::read_to_string(&path).ok().and_then(|s| parse_feq(&s)) } else { None } {
        Some(v) => {
            with_app(|a| {
                a.eq_apply(v, true);
                a.save_config();
            });
        }
        None => crate::dialog::tell(owner, tr("This file is not an equalizer preset.")),
    }
}
fn save(owner: HWND) {
    let Some(v) = with_app(|a| a.eq_values) else { return };
    let Some(path) = crate::designer::file_dialog(owner, true, &filter(), None, "equalizer", "feq") else { return };
    if std::fs::write(path, v.map(|x| format!("{x}\r\n")).concat()).is_err() {
        crate::dialog::tell(owner, tr("Could not write the file."));
    }
}

unsafe fn create(owner: HWND) -> Option<(HWND, Gfx)> {
    static CLASS: [u16; 7] = wide("NovaEq");
    static REGISTERED: AtomicBool = AtomicBool::new(false);
    let inst = GetModuleHandleW(null());
    if !REGISTERED.swap(true, Ordering::AcqRel) {
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS | 0x0002_0000, // CS_DROPSHADOW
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
    let mut g = Gfx::new()?;
    let mut or = RECT::default();
    GetWindowRect(owner, &mut or);
    let (cx, cy) = ((or.left + or.right) / 2, (or.top + or.bottom) / 2);
    let title = utf16(&format!("{}\0", tr("Equalizer")));
    let h = CreateWindowExW(0, CLASS.as_ptr(), title.as_ptr(), WS_POPUP, cx, cy, 100, 100, owner, null_mut(), inst, null_mut());
    if h.is_null() {
        return None;
    }
    g.dpi = GetDpiForWindow(h).max(96) as f32;
    let (w, hh) = ((W * g.scale()) as i32, (H * g.scale()) as i32);
    crate::dialog::center(h, owner, w, hh);
    Some((h, g))
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let s = || GetDpiForWindow(h).max(96) as f32 / 96.0;
    let xy = || ((lp as i16) as f32 / s(), ((lp >> 16) as i16) as f32 / s());
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            BeginPaint(h, &mut ps);
            let done = with_app(|a| a.eq_paint());
            EndPaint(h, &ps);
            if done.is_none() {
                SetTimer(h, T_ANIM, 15, null()); // the app was busy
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
            if with_app(|a| a.eq = None).is_none() {
                SetTimer(h, T_CLOSE, 15, null());
            }
        }
        WM_NCHITTEST => {
            let mut r = RECT::default();
            GetWindowRect(h, &mut r);
            let (x, y) = ((lp as i16 as i32 - r.left) as f32 / s(), ((lp >> 16) as i16 as i32 - r.top) as f32 / s());
            return if y < HEAD && x < W - 120.0 { 2 /*HTCAPTION*/ } else { 1 };
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy();
            with_app(|a| a.eq_move(x, y));
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
        }
        WM_MOUSELEAVE => {
            with_app(|a| {
                // while a band is dragged the mouse may leave: (-1, -1) is not a position for it
                if a.eq.as_ref().is_some_and(|e| e.press.is_none()) {
                    a.eq_move(-1.0, -1.0);
                }
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = xy();
            if let Some(it) = with_app(|a| a.eq_down(x, y, msg == WM_LBUTTONDBLCLK)).flatten() {
                if it == Item::Load {
                    load(h)
                } else {
                    save(h)
                }
                with_app(|a| a.eq_up()); // the dialog took the button-up message
            }
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            with_app(|a| a.eq_up());
        }
        0x0215 /*WM_CAPTURECHANGED*/ => {
            with_app(|a| a.eq_up());
        }
        WM_MOUSEWHEEL => {
            let up = (wp >> 16) as i16 > 0;
            with_app(|a| {
                if let Some((i, db)) = a.eq.as_ref().and_then(|e| if let Some(Item::Band(i)) = e.hot { Some((i, e.v[i])) } else { None }) {
                    a.eq_band(i, db + if up { 1 } else { -1 });
                    a.save_config();
                }
            });
        }
        WM_KEYDOWN if wp == VK_ESCAPE as usize => {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
        WM_KEYDOWN => {
            if with_app(|a| a.eq_key(wp as u32)) != Some(true) {
                return DefWindowProcW(h, msg, wp, lp);
            }
        }
        0x0006 /*WM_ACTIVATE*/ if wp & 0xFFFF != 0 => {
            with_app(|a| a.eq_sync());
            return DefWindowProcW(h, msg, wp, lp);
        }
        WM_SIZE => {
            with_app(|a| {
                if let Some(e) = a.eq.as_mut() {
                    e.g.resize((lp & 0xFFFF) as u32, (lp >> 16 & 0xFFFF) as u32);
                }
            });
        }
        WM_DPICHANGED => {
            with_app(|a| {
                if let Some(e) = a.eq.as_mut() {
                    e.g.set_dpi((wp & 0xFFFF) as f32);
                }
            });
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn values_and_files() {
        let mut v = PRESETS[4].1;
        assert_eq!(from_cfg(&to_cfg(&v)), v);
        assert_eq!(parse_feq(&v.map(|x| format!("{x}\r\n")).concat()), Some(v));
        assert_eq!(parse_feq("1 2 3"), None);
        assert_eq!(parse_feq(&"0\n".repeat(19)), None);
        assert_eq!(parse_feq(&format!("99{}", " 0".repeat(17))), None);
        v[0] = -20;
        v[1] = 20;
        let l = level(&v);
        assert_eq!((l[0], l[1], l.iter().max()), (-20, 0, Some(&0))); // never below the scale
        for db in -MAX_DB..=MAX_DB {
            assert_eq!(db_at(y_of(db as f32)), db);
        }
        assert_eq!((db_at(-500.0), db_at(5000.0)), (20, -20));
        let c = curve(&[0.0; BANDS]);
        assert!(c.iter().all(|p| (p.1 - MID).abs() < 0.01) && c.len() == 17 * 8 + 1);
    }
}
