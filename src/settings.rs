//! Nova's own settings window: every option in one place, drawn with Direct2D like the player.
//! Immediate mode: each paint lays the page out and records the clickable rects, the click looks them up.
//! It paints only on change; a timer runs just while something moves (anim.rs). Every visible string goes through `tr` (English source).

use crate::app::{App, Mode};
use crate::gfx::{utf16, Align, Color, Gfx, Rect};
use crate::lang::tr;
use crate::theme::{Style, Theme};
use crate::win::*;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

/// Client size it opens with, in DIPs. The page is never laid out smaller: a lower window scrolls.
const W: f32 = 900.0;
const H: f32 = 620.0;
/// Rows stop growing here in a wide window.
const MAX_W: f32 = 820.0;
const SIDE: f32 = 210.0;
const SEMIBOLD: u32 = 600;
const BOLD: u32 = 700;
const T_REPAINT: usize = 1;
const T_UNHOT: usize = 2;
const T_CLOSE: usize = 3;
const T_ANIM: usize = 4;
/// What an animated value is for (several can belong to one Act).
mod part {
    pub const HOT: u8 = 0; // row, sidebar entry or button under the mouse
    pub const PRESS: u8 = 1;
    pub const ON: u8 = 2; // switch position, chosen option
    pub const X: u8 = 3; // segmented control: where the filled part is
    pub const W: u8 = 4;
    pub const PAGE: u8 = 5;
    pub const SCROLL: u8 = 6;
}
const RETRY_MS: u32 = 15;

static REGISTERED: AtomicBool = AtomicBool::new(false);
static CLASS: [u16; 13] = wide("NovaSettings");

pub const SECTIONS: [&str; 11] = ["Appearance", "Themes", "Designer", "Hub", "Streamer kit", "Overlay", "Stream Deck", "Requests & Discord", "Services", "Columns", "About"];
pub const SEC_APPEARANCE: usize = 0;
pub const SEC_DESIGNER: usize = 2;
const SEC_REQUESTS: usize = 7;
const SEC_SERVICES: usize = 8;
const SEC_COLUMNS: usize = 9;
const WM_FIELD_DONE: u32 = 0x8000 + 21; // WM_APP + 21: a text field's edit box asks to close (wp 1 = keep the text)
static FIELD_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Settings that are typed: the row opens an edit box over itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Field {
    BanUsers,
    BanWords,
    DiscordId,
    /// Name / title-formatting pattern of custom column n.
    ColName(usize),
    ColPattern(usize),
}
/// Settings > Columns buttons.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ColOp {
    Add,
    Up,
    Remove,
    Size(u8),
}
/// Designer colour slots, in the order of ui::id::DESIGN_COLOR0..
pub const COLOR_SLOTS: [&str; 7] = ["Background", "Panels", "Lines", "Text", "Secondary", "Faint", "Accent"];

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Section(usize),
    Theme(String),
    Mode(Mode),
    Toggle(Key),
    Cooldown(u64),
    Pick(Pick, u32),
    /// A Nova menu command, run after the app borrow ends (see ui::nova_command).
    Cmd(u32),
    /// Approve (true) or reject the pending song request with this id.
    Req(u32, bool),
    /// Shows the guests' address of the phone remote (true) or the owner's.
    Link(bool),
    NewGuest,
    Field(Field),
    /// Column n (ignored for Add).
    Col(usize, ColOp),
}

/// Chip rows that choose one value.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    HubStyle,
    HubSize,
    HubPos,
    HubLayer,
    HubMode,
    HubAlign,
    OvStyle,
    OvPos,
    OvHide,
    OvScale,
    LibMode,
    TvScreen,
    TvBack,
    DStyle,
    DGlow,
    DCorners,
    DBars,
    DBg,
    DDim,
    ReqMax,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Spectrum,
    Waveform,
    LyricsOnline,
    Hub,
    HubPop,
    HubCloseMin,
    Tray,
    HubFullscreen,
    Lan,
    Guest,
    Requests,
    Safe,
    NpFile,
    OvCover,
    OvProgress,
    OvAlbum,
    OvTime,
    AccentCover,
    WebOn,
    OvLyric,
    OvNext,
    OvBy,
    Moderate,
    History,
    Discord,
    Scrobble,
    Radio,
    UpdateCheck,
    CoverOnline,
    ArtistBio,
    Diary,
    TvVinyl,
    DeskLyrics,
}

pub struct Settings {
    /// The text field being edited and its edit box.
    field: Option<(Field, HWND)>,
    pub hwnd: HWND,
    g: Gfx,
    section: usize,
    hot: Option<Act>,
    /// What the mouse button is down on.
    press: Option<Act>,
    anims: crate::anim::Anims<Act>,
    /// How far the page is scrolled (only when the window is lower than the page), and its limit.
    scroll: f32,
    scroll_max: f32,
    /// Height of the open page, Appearance, Streamer kit or Services, measured while it is drawn: its texts wrap differently in each language.
    page_h: f32,
    /// The scrollbar thumb is held this far below its top.
    grab: Option<f32>,
    items: Vec<(Rect, Act)>,
    themes: Vec<(String, Theme)>,
    langs: Vec<(String, String)>,
    /// LAN address for the Stream Deck page: finding it opens a socket, so it is looked up once per visit.
    lan_ip: Option<Option<std::net::IpAddr>>,
    /// QR code of the phone remote address (Streamer kit page), made again only when the address changes.
    qr: Option<(String, crate::qr::Qr)>,
    /// The code is the guests' one.
    qr_guest: bool,
}

impl Drop for Settings {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.hwnd) };
    }
}

impl Settings {
    unsafe fn create(owner: HWND) -> Option<Settings> {
        let inst = GetModuleHandleW(std::ptr::null());
        if !REGISTERED.swap(true, Ordering::AcqRel) {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: settings_proc,
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: inst,
                hIcon: crate::taskbar::logo_icons().0,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
                hbrBackground: null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: CLASS.as_ptr(),
                hIconSm: crate::taskbar::logo_icons().1,
            };
            RegisterClassExW(&wc);
        }
        let mut r = RECT::default();
        GetWindowRect(owner, &mut r);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let title = utf16(&format!("Nova · {}\0", tr("Settings")));
        const STYLE: u32 = 0x00C0_0000 /*WS_CAPTION*/ | 0x0008_0000 /*WS_SYSMENU*/ | 0x0002_0000 /*WS_MINIMIZEBOX*/ | 0x0001_0000 /*WS_MAXIMIZEBOX*/ | 0x0004_0000 /*WS_THICKFRAME*/;
        // created small on the owner's monitor, then sized by its own DPI there: the owner's DPI
        // can differ (another monitor), and mixing the two left the content in one corner
        let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let hwnd = CreateWindowExW(0, CLASS.as_ptr(), title.as_ptr(), STYLE, cx, cy, 100, 100, owner, null_mut(), inst, null_mut());
        if hwnd.is_null() {
            return None;
        }
        let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let (w, h) = ((W * s) as i32, (H * s) as i32);
        // client area of exactly W x H DIPs
        let mut wr = RECT::default();
        let mut cr = RECT::default();
        GetWindowRect(hwnd, &mut wr);
        GetClientRect(hwnd, &mut cr);
        let (w, h) = (w + (wr.right - wr.left) - cr.right, (h + (wr.bottom - wr.top) - cr.bottom).min(wa.bottom - wa.top));
        let x = (cx - w / 2).clamp(wa.left, (wa.right - w).max(wa.left));
        let y = (cy - h / 2).clamp(wa.top, (wa.bottom - h).max(wa.top));
        SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        let Some(mut g) = Gfx::new() else {
            DestroyWindow(hwnd);
            return None;
        };
        g.dpi = GetDpiForWindow(hwnd).max(96) as f32;
        Some(Settings { field: None, hwnd, g, section: 0, hot: None, press: None, anims: crate::anim::Anims::new(), scroll: 0.0, scroll_max: 0.0, page_h: H, grab: None, items: Vec::new(), themes: crate::theme::all(), langs: crate::lang::choices(), lan_ip: None, qr: None, qr_guest: false })
    }
}

impl Settings {
    /// Re-reads theme and language files (after the designer saved one).
    pub fn reload_lists(&mut self) {
        self.themes = crate::theme::all();
        self.langs = crate::lang::choices();
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }
}

impl App {
    /// Opens the settings window on page `i` (index into SECTIONS).
    pub fn settings_section(&mut self, i: usize) {
        self.settings_open();
        if let Some(st) = self.settings.as_mut() {
            st.section = i;
            st.scroll = 0.0;
            unsafe { InvalidateRect(st.hwnd, std::ptr::null(), 0) };
        }
    }
    pub fn settings_open(&mut self) {
        if let Some(s) = &self.settings {
            unsafe {
                ShowWindow(s.hwnd, SW_RESTORE);
                SetForegroundWindow(s.hwnd);
            }
            return;
        }
        let owner = self.hwnd;
        self.settings = with_pmv2(|| unsafe { Settings::create(owner) }).map(Box::new);
        if let Some(s) = &self.settings {
            unsafe {
                let v: u32 = self.dark as u32;
                DwmSetWindowAttribute(s.hwnd, 20, &v as *const u32 as *const _, 4);
                ShowWindow(s.hwnd, SW_SHOW);
                SetForegroundWindow(s.hwnd);
            }
        }
    }

    pub fn settings_hwnd(&self) -> HWND {
        self.settings.as_ref().map_or(self.hwnd, |s| s.hwnd)
    }

    pub fn settings_refresh(&self) {
        if let Some(s) = &self.settings {
            unsafe {
                let v: u32 = self.dark as u32;
                DwmSetWindowAttribute(s.hwnd, 20, &v as *const u32 as *const _, 4);
                InvalidateRect(s.hwnd, std::ptr::null(), 0);
            }
        }
    }

    pub fn toggle_value(&self, k: Key) -> bool {
        match k {
            Key::Spectrum => self.show_spectrum,
            Key::Waveform => self.wave.on,
            Key::LyricsOnline => self.lyrics_online,
            Key::Hub => self.hub_on,
            Key::HubPop => self.hub_pop,
            Key::HubCloseMin => self.close_min,
            Key::Tray => self.tray,
            Key::HubFullscreen => self.hub_fullscreen_hide,
            Key::Lan => self.web_lan,
            Key::Guest => self.web_guest,
            Key::Requests => self.requests_on,
            Key::Safe => self.safe_mode,
            Key::NpFile => !self.np_dir.is_empty(),
            Key::OvCover => self.ov.cover,
            Key::OvProgress => self.ov.progress,
            Key::OvAlbum => self.ov.album,
            Key::OvTime => self.ov.time,
            Key::AccentCover => self.theme.accent.is_none(),
            Key::WebOn => self.web_on,
            Key::OvLyric => self.ov.lyric,
            Key::OvNext => self.ov.next,
            Key::OvBy => self.ov.by,
            Key::Moderate => self.stream.moderate,
            Key::History => self.stream.history_save,
            Key::Discord => self.stream.discord_on,
            Key::Scrobble => self.svc.lb_on,
            Key::Radio => self.svc.radio_on,
            Key::UpdateCheck => self.svc.update_on,
            Key::CoverOnline => self.svc.cover_on,
            Key::ArtistBio => self.bio_on,
            Key::Diary => !self.svc.diary_off,
            Key::TvVinyl => self.tv.vinyl,
            Key::DeskLyrics => self.desk_cfg.on,
        }
    }

    pub fn pick_value(&self, p: Pick) -> u32 {
        let th = &self.theme;
        match p {
            Pick::HubStyle => self.hub_style,
            Pick::HubSize => self.hub_size,
            Pick::HubPos => self.hub_top as u32,
            Pick::HubLayer => self.hub_layer,
            Pick::HubMode => self.hub_mode,
            Pick::HubAlign => self.hub_align,
            Pick::OvStyle => self.ov.style,
            Pick::OvPos => self.ov.pos,
            Pick::OvHide => self.ov.hide,
            Pick::OvScale => self.ov.scale,
            Pick::LibMode => self.lib_mode,
            Pick::TvBack => self.tv.back,
            Pick::TvScreen => 0, // drawn from the list of connected screens
            Pick::DStyle => th.style as u32,
            Pick::DGlow => nearest(th.glow, &[0, 30, 60, 100]),
            Pick::DCorners => nearest(th.corners, &[0, 35, 100]),
            Pick::DBars => th.bars as u32,
            Pick::DBg => if self.theme_image.is_some() { 2 } else { th.cover_bg as u32 },
            Pick::DDim => nearest(if self.theme_image.is_some() { th.image_dim } else { th.overlay }, &[30, 50, 70, 85, 100]),
            Pick::ReqMax => self.stream.max_min,
        }
    }

    fn settings_paint(&mut self) {
        const ALL_KEYS: [Key; 33] = [Key::Tray, Key::Guest, Key::Radio, Key::DeskLyrics, Key::TvVinyl, Key::Diary, Key::Scrobble, Key::UpdateCheck, Key::CoverOnline, Key::ArtistBio, Key::WebOn, Key::Spectrum, Key::Waveform, Key::LyricsOnline, Key::Hub, Key::HubPop, Key::HubCloseMin, Key::HubFullscreen, Key::Lan, Key::Requests, Key::Safe, Key::NpFile, Key::OvCover, Key::OvProgress, Key::OvAlbum, Key::OvTime, Key::AccentCover, Key::OvLyric, Key::OvNext, Key::OvBy, Key::Moderate, Key::History, Key::Discord];
        const ALL_PICKS: [Pick; 19] = [Pick::TvBack, Pick::DCorners, Pick::DBars, Pick::LibMode, Pick::HubStyle, Pick::HubSize, Pick::HubPos, Pick::HubLayer, Pick::HubMode, Pick::HubAlign, Pick::OvStyle, Pick::OvPos, Pick::OvHide, Pick::OvScale, Pick::DStyle, Pick::DGlow, Pick::DBg, Pick::DDim, Pick::ReqMax];
        // only the Requests & Discord page reads these
        let on_requests = self.settings.as_ref().is_some_and(|st| st.section == SEC_REQUESTS);
        let pending: Vec<(u32, String)> = if on_requests { self.stream.pending.iter().map(|p| (p.id, if p.user.is_empty() { p.name.clone() } else { format!("@{} · {}", p.user, p.name) })).collect() } else { Vec::new() };
        let (ban_users, ban_words, discord_id) = (self.stream.banned_users.clone(), self.stream.banned_words.clone(), self.stream.discord_id.clone());
        let discord_ready = crate::discord::valid_id(self.stream.discord_app());
        let t = self.theme();
        let a = self.accent;
        let cur_theme = self.theme_name.clone();
        let mode = if self.tvwin.is_some() { Mode::Tv } else { self.mode };
        // only the Appearance page shows them
        let screens = if self.settings.as_ref().is_some_and(|st| st.section == 0) { crate::tvwin::screens() } else { Vec::new() };
        let tv_screen = screens.iter().position(|s| s.name == self.tv_screen).map_or(0, |i| i as u32 + 1);
        let toggles: Vec<(Key, bool)> = ALL_KEYS.into_iter().map(|k| (k, self.toggle_value(k))).collect();
        let on = |k: Key| toggles.iter().find(|(kk, _)| *kk == k).is_some_and(|(_, v)| *v);
        let picks: Vec<(Pick, u32)> = ALL_PICKS.into_iter().map(|p| (p, self.pick_value(p))).collect();
        let cur = |p: Pick| picks.iter().find(|(k, _)| *k == p).map_or(0, |(_, v)| *v);
        let cooldown = self.req_cooldown_s;
        let np_dir = self.np_dir.clone();
        let cols = self.cols.clone();
        let lang = self.lang.clone();
        let image = self.theme_image.clone();
        let port = crate::web::port();
        let corners = self.theme.corners;
        let (has_token, new_version, crash) = (!self.svc.lb_token.is_empty(), crate::update::available(), self.svc.crash_pending);
        let guest = self.web_guest && self.settings.as_ref().is_some_and(|st| st.qr_guest);
        let web_key = if guest { &self.web_guest_key } else { &self.web_key }.clone();
        let Some(st) = self.settings.as_mut() else { return };
        let lan_ip = if (st.section == 4 || st.section == 6) && on(Key::Lan) { *st.lan_ip.get_or_insert_with(crate::web::lan_ip) } else { None };
        if st.section == 4 {
            // the phone can only open the remote while the server listens on the LAN
            let url = lan_ip.filter(|_| on(Key::WebOn) && port != 0).map(|ip| crate::web::lan_remote_url(ip, port, &web_key));
            if st.qr.as_ref().map(|(u, _)| u) != url.as_ref() {
                st.qr = url.and_then(|u| crate::qr::Qr::encode(&u).map(|q| (u, q)));
            }
        }
        st.g.corners = corners;
        if !st.g.begin(st.hwnd) {
            return;
        }
        st.items.clear();
        st.anims.begin(crate::anim::wanted());
        let mut rc = RECT::default();
        unsafe { GetClientRect(st.hwnd, &mut rc) };
        let dip = st.g.scale();
        let (ww, wh) = ((rc.right as f32 / dip).max(W), rc.bottom as f32 / dip);
        let ph = wh.max(if matches!(st.section, 0 | SEC_SERVICES) || (st.section == 4 && on(Key::Lan)) { st.page_h.max(H) } else { H }); // page height
        let mut page_h = st.page_h;
        st.scroll_max = ph - wh;
        st.scroll = st.scroll.clamp(0.0, st.scroll_max);
        // whole pixels, so text stays sharp
        let scroll = (st.anims.to(&Act::Section(0), part::SCROLL, st.scroll) * dip).round() / dip;
        let hot = st.hot.clone();
        let press = st.press.clone();
        let sec = st.section;
        let themes = st.themes.clone();
        let langs = st.langs.clone();
        let g = &mut st.g;
        let items = &mut st.items;
        let qr = st.qr.as_ref().map(|(_, q)| q);
        let an = &mut st.anims;
        let mut add = |r: Rect, act: Act| items.push((Rect::new(r.l, r.t - scroll, r.r, r.b - scroll), act));
        // 0..1: how much the mouse is on it / holds it down
        macro_rules! hot {
            ($act:expr) => {
                an.to($act, part::HOT, (hot.as_ref() == Some($act)) as u8 as f32)
            };
        }
        macro_rules! pressed {
            ($act:expr) => {
                an.to($act, part::PRESS, (press.as_ref() == Some($act)) as u8 as f32)
            };
        }
        g.clear(t.bg);
        // sidebar
        g.fill(Rect::new(0.0, 0.0, SIDE, wh), t.panel);
        g.shift(0.0, -scroll);
        // the mark glides to the open section
        let at = Rect::xywh(12.0, 88.0 + an.to(&Act::Section(0), part::X, sec as f32 * 36.0), SIDE - 24.0, 32.0);
        g.round(at, 8.0, a.alpha(0.14));
        g.round(Rect::xywh(at.l, at.t + 8.0, 3.0, 16.0), 1.5, a);
        g.text("Nova", Rect::new(24.0, 24.0, SIDE, 50.0), 20.0, BOLD, Align::Left, t.text);
        g.text(tr("Settings"), Rect::new(24.0, 49.0, SIDE, 67.0), 12.0, 400, Align::Left, t.faint);
        for (i, name) in SECTIONS.iter().enumerate() {
            let r = Rect::xywh(12.0, 88.0 + i as f32 * 36.0, SIDE - 24.0, 32.0);
            let act = Act::Section(i);
            let h = hot!(&act);
            if i != sec && h > 0.0 {
                g.round(r, 8.0, t.text.alpha(0.06 * h));
            }
            g.text(tr(name), r.inset(16.0, 0.0), 13.0, if i == sec { SEMIBOLD } else { 400 }, Align::Left, if i == sec { t.text } else { t.dim.mix(t.text, h * 0.6) });
            add(r, act);
        }
        g.text(&format!("v{}", crate::VERSION), Rect::new(24.0, ph - 34.0, SIDE, ph - 14.0), 11.0, 400, Align::Left, t.faint);

        let x0 = SIDE + 36.0;
        let x1 = (ww - 36.0).min(x0 + MAX_W);
        let col2 = x0 + (x1 - x0 + 2.0) / 2.0; // second column for side-by-side picture pickers
        let mut y = 26.0;
        g.text(tr(SECTIONS[sec]), Rect::new(x0, y, x1, y + 32.0), 21.0, BOLD, Align::Left, t.text);
        y += 50.0;
        let mut rh = 44.0f32; // height of the current row
        let on_accent = ink_on(a);
        let pk = |p: Pick, list: &[(u32, &str)]| -> Vec<(Act, u32, bool, String)> { list.iter().map(|&(v, s)| (Act::Pick(p, v), v, cur(p) == v, tr(s).to_string())).collect() };

        // helpers drawn inline (closures cannot borrow g and add together)
        macro_rules! group {
            ($label:expr) => {{
                g.text(tr($label), Rect::new(x0, y, x1, y + 16.0), 10.5, BOLD, Align::Left, t.faint);
                y += 22.0;
            }};
        }
        // row height for a description: none, one line, or two when it is too long for one
        // (only texts over 80 characters can be, so the usual ones are not measured)
        macro_rules! desc_h {
            ($d:expr) => {{
                let d: &str = $d;
                if d.is_empty() {
                    44.0
                } else if d.chars().count() > 80 && g.measure(d, 11.5, 400, 4000.0, false).0 > x1 - 64.0 - x0 {
                    70.0
                } else {
                    54.0
                }
            }};
        }
        // left side of a row: name and an optional description
        macro_rules! label {
            ($label:expr, $desc:expr) => {{
                let d: &str = &$desc;
                rh = desc_h!(d);
                let ty = if d.is_empty() { y + 12.0 } else { y + 8.0 };
                g.text(tr($label), Rect::new(x0, ty, x1 - 250.0, ty + 20.0), 13.5, SEMIBOLD, Align::Left, t.text);
                if rh > 60.0 {
                    g.para(d, Rect::new(x0, y + 29.0, x1 - 64.0, y + 62.0), 11.5, 400, Align::Left, t.dim);
                } else if !d.is_empty() {
                    g.text(d, Rect::new(x0, y + 29.0, x1 - 64.0, y + 46.0), 11.5, 400, Align::Left, t.dim);
                }
            }};
        }
        // hairline under the row, then move on
        macro_rules! next {
            () => {{
                g.fill(Rect::new(x0, y + rh - 0.5, x1, y + rh + 0.5), t.line);
                y += rh;
            }};
        }
        // row with an on/off switch; the whole row is the click target
        macro_rules! switch {
            ($key:expr, $label:expr, $desc:expr) => {{
                let d: String = ($desc).to_string();
                let act = Act::Toggle($key);
                rh = desc_h!(&d);
                let (h, p) = (hot!(&act), pressed!(&act));
                if h > 0.0 {
                    g.round(Rect::new(x0 - 10.0, y + 2.0, x1 + 10.0, y + rh - 2.0), 8.0, t.text.alpha(0.04 * h));
                }
                label!($label, d);
                let v = an.to(&act, part::ON, on($key) as u8 as f32);
                let sw = Rect::xywh(x1 - 46.0, y + rh / 2.0 - 12.0, 46.0, 24.0);
                draw_switch(g, &t, a, sw, v, h, p);
                add(Rect::new(x0 - 10.0, y, x1 + 10.0, y + rh), act);
                next!();
            }};
        }
        // segmented control at the right end of the row: one frame, the chosen part filled
        macro_rules! seg_acts {
            ($opts:expr) => {{
                let opts: Vec<(Act, String, bool)> = $opts;
                let ws: Vec<f32> = opts.iter().map(|(_, s, _)| g.measure(s, 12.0, SEMIBOLD, 400.0, false).0 + 22.0).collect();
                let total = ws.iter().sum::<f32>() + 6.0;
                let bx = Rect::xywh(x1 - total, y + rh / 2.0 - 15.0, total, 30.0);
                g.round(bx, 9.0, t.text.alpha(0.05));
                g.round_stroke(bx.inset(0.5, 0.5), 8.5, t.line, 1.0);
                // one choice: a single filled part that glides; several switches: each fades on its own
                let many = matches!(opts.first(), Some((Act::Toggle(_), ..)));
                if let (false, Some(i), Some((key, ..))) = (many, opts.iter().position(|o| o.2), opts.first()) {
                    let (key, left) = (key.clone(), ws[..i].iter().sum::<f32>());
                    let r = Rect::xywh(bx.l + 3.0 + an.to(&key, part::X, left), bx.t + 3.0, an.to(&key, part::W, ws[i]), 24.0);
                    g.round(r, 7.0, a);
                }
                let mut sx = bx.l + 3.0;
                for ((act, s, sel), w) in opts.into_iter().zip(ws) {
                    let r = Rect::xywh(sx, bx.t + 3.0, w, 24.0);
                    let (h, p, v) = (hot!(&act), pressed!(&act), an.to(&act, part::ON, sel as u8 as f32));
                    if many {
                        g.round(r.inset(1.0, 0.0), 7.0, a.alpha(v));
                    }
                    g.round(r.inset(1.0, 0.0), 7.0, t.text.alpha((0.08 * h + 0.06 * p) * (1.0 - v)));
                    g.text(&s, r, 12.0, SEMIBOLD, Align::Center, t.dim.mix(t.text, h * 0.7).mix(on_accent, v));
                    add(r, act);
                    sx += w;
                }
            }};
        }
        macro_rules! seg_row {
            ($label:expr, $pick:expr, [$(($val:expr, $text:expr)),* $(,)?]) => {{
                label!($label, "");
                seg_acts!(vec![$((Act::Pick($pick, $val), ($text).to_string(), cur($pick) == $val)),*]);
                next!();
            }};
        }
        // picture tiles that show what each choice looks like; leaves y alone
        macro_rules! pics {
            ($x:expr, $label:expr, $kind:expr, $tw:expr, $opts:expr) => {{
                g.text(tr($label), Rect::new($x, y, x1, y + 16.0), 10.5, BOLD, Align::Left, t.faint);
                let mut px = $x;
                for (act, v, sel, cap) in $opts {
                    let r = Rect::xywh(px, y + 24.0, $tw, 50.0);
                    mini(g, $kind, v, r, &t, a);
                    let (h, v) = (hot!(&act), an.to(&act, part::ON, sel as u8 as f32));
                    ring(g, r, 10.0, h, v, &t, a);
                    g.text(&cap, Rect::new(px - 6.0, y + 80.0, px + $tw + 6.0, y + 96.0), 11.0, if sel { SEMIBOLD } else { 400 }, Align::Center, if sel { t.text } else { t.dim });
                    add(r.inset(-3.0, -3.0), act);
                    px += $tw + 10.0;
                }
            }};
        }
        // row for a typed setting: shows the value (or a hint), a click opens an edit box over it
        macro_rules! field {
            ($f:expr, $label:expr, $value:expr, $hint:expr) => {{
                let v: &str = &$value;
                let act = Act::Field($f);
                // cut so the row stays one line high; the edit box shows all of it
                let d: String = if v.is_empty() { tr($hint).to_string() } else if v.chars().count() > 70 { v.chars().take(69).chain(Some('…')).collect() } else { v.to_string() };
                let h = hot!(&act);
                if h > 0.0 {
                    g.round(Rect::new(x0 - 10.0, y + 2.0, x1 + 10.0, y + 52.0), 8.0, t.text.alpha(0.04 * h));
                }
                label!($label, d);
                g.text(tr("Change"), Rect::new(x1 - 60.0, y, x1, y + rh), 12.0, SEMIBOLD, Align::Right, a);
                add(Rect::new(x0 - 10.0, y, x1 + 10.0, y + rh), act);
                next!();
            }};
        }
        macro_rules! button {
            ($r:expr, $label:expr, $act:expr) => {{
                let r: Rect = $r;
                let act: Act = $act;
                let (h, p) = (hot!(&act), pressed!(&act));
                draw_button(g, &t, a, r, tr($label), h, p);
                add(r, act);
            }};
        }

        match sec {
            0 => {
                label!("Language", "");
                let name = langs.iter().find(|(c, _)| *c == lang).map_or(lang.as_str(), |(_, l)| tr(l));
                let r = Rect::xywh(x1 - 200.0, y + rh / 2.0 - 15.0, 200.0, 30.0);
                button!(r, name, Act::Cmd(crate::ui::id::LANG_MENU));
                g.text("▾", Rect::new(r.r - 28.0, r.t, r.r - 10.0, r.b), 12.0, 400, Align::Center, t.dim);
                next!();
                switch!(Key::Spectrum, "Spectrum", tr("Live frequency bars in the bottom bar, drawn only while playing."));
                switch!(Key::Waveform, "Waveform seek bar", tr("Draws the track's waveform as the seek bar. It fills in as the track plays and is remembered for next time."));
                switch!(Key::LyricsOnline, "Download lyrics", tr("Missing lyrics come from LRCLIB (lrclib.net) and are saved to profile\\lyrics."));
                switch!(Key::DeskLyrics, "Desktop lyrics", tr("Floats above other windows. Drag to move, wheel for size, right-click to lock."));
                y += 18.0;
                let modes: Vec<(Act, u32, bool, String)> = [(Mode::Full, "Full window"), (Mode::Mini, "Mini player"), (Mode::Tv, "TV mode")]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (m, l))| (Act::Mode(m), i as u32, m == mode, tr(l).to_string()))
                    .collect();
                pics!(x0, "WINDOW", Mini::Window, 84.0, modes);
                pics!(col2, "LIBRARY LAYOUT", Mini::Lib, 84.0, pk(Pick::LibMode, &[(0, "Large grid"), (1, "Small grid"), (2, "List")]));
                y += 106.0;
                switch!(Key::Tray, "Keep playing in the notification area when closed", tr("X hides the window; the icon brings it back. Quit: right-click the icon."));
                if screens.len() > 1 {
                    label!("TV mode screen", tr("Another screen: a window of its own."));
                    let mut opts = vec![(Act::Pick(Pick::TvScreen, 0), tr("This screen").to_string(), tv_screen == 0)];
                    opts.extend(screens.iter().enumerate().map(|(i, s)| (Act::Pick(Pick::TvScreen, i as u32 + 1), s.label(), tv_screen == i as u32 + 1)));
                    seg_acts!(opts);
                    next!();
                }
                label!("TV mode background", "");
                seg_acts!(pk(Pick::TvBack, &crate::tv::BACKS).into_iter().map(|(act, _, on, name)| (act, name, on)).collect());
                next!();
                switch!(Key::TvVinyl, "Record in TV mode", tr("The cover turns as a record while music plays."));
                g.para(tr("Other languages: copy profile\\nova\\lang\\_template.lang to <code>.lang and fill it in; it shows up here."), Rect::new(x0, y + 6.0, x1, y + 40.0), 11.5, 400, Align::Left, t.faint);
                page_h = y + 46.0;
            }
            1 => {
                let (cw, ch, gap) = (112.0, 72.0, 14.0);
                let cols = ((x1 - x0 + gap) / (cw + gap)).floor().max(1.0) as usize;
                for (i, (name, th)) in themes.iter().enumerate() {
                    let (cx, cy) = (x0 + (i % cols) as f32 * (cw + gap), y + (i / cols) as f32 * (ch + 28.0));
                    if cy + ch > ph - 70.0 {
                        break; // shortcut: no scrolling; ~20 themes fit, more stay in the ☰ > Theme menu
                    }
                    let r = Rect::xywh(cx, cy, cw, ch);
                    let act = Act::Theme(name.clone());
                    let sel = *name == cur_theme;
                    let acc = th.accent.unwrap_or(a);
                    theme_preview(g, r, th, acc);
                    let (h, v) = (hot!(&act), an.to(&act, part::ON, sel as u8 as f32));
                    ring(g, r, 12.0, h, v, &t, a);
                    g.text(tr(name), Rect::new(cx, cy + ch + 5.0, cx + cw, cy + ch + 22.0), 11.5, if sel { SEMIBOLD } else { 400 }, Align::Left, if sel { t.text } else { t.dim });
                    add(r, act);
                }
                let bw = (x1 - x0 - 30.0) / 4.0;
                button!(Rect::xywh(x0, ph - 52.0, bw, 32.0), "Open themes folder…", Act::Cmd(crate::ui::id::THEME_DIR));
                button!(Rect::xywh(x0 + bw + 10.0, ph - 52.0, bw, 32.0), "Designer", Act::Section(2));
                button!(Rect::xywh(x0 + (bw + 10.0) * 2.0, ph - 52.0, bw, 32.0), "Export pack…", Act::Cmd(crate::ui::id::THEME_PACK_EXPORT));
                button!(Rect::xywh(x0 + (bw + 10.0) * 3.0, ph - 52.0, bw, 32.0), "Import pack…", Act::Cmd(crate::ui::id::THEME_PACK_IMPORT));
            }
            2 => {
                let slots = [t.bg, t.panel, t.line, t.text, t.dim, t.faint, a];
                for (i, (label, c)) in COLOR_SLOTS.iter().zip(slots).enumerate() {
                    let cx = x0 + i as f32 * 88.0;
                    let r = Rect::xywh(cx, y, 80.0, 62.0);
                    let act = Act::Cmd(crate::ui::id::DESIGN_COLOR0 + i as u32);
                    let h = hot!(&act);
                    g.round(r.inset(-2.0, -2.0), 10.0, t.text.alpha(0.05 * h));
                    let (sx, sy) = (cx + 40.0, y + 19.0);
                    g.circle(sx, sy, 17.5 + 1.5 * h, t.line.mix(t.text, 0.3 + 0.3 * h));
                    g.circle(sx, sy, 16.0, if i == 1 || i == 2 { t.bg.mix(Color { a: 1.0, ..c }, c.a.max(0.25)) } else { c });
                    let label = tr(label).to_string();
                    g.text(&label, Rect::new(cx - 4.0, y + 42.0, cx + 84.0, y + 60.0), 11.0, 400, Align::Center, t.dim);
                    add(r, act);
                }
                y += 68.0;
                switch!(Key::AccentCover, "Accent from cover", tr("The accent colour follows the album art."));
                y += 14.0;
                pics!(x0, "STYLE", Mini::Style, 84.0, pk(Pick::DStyle, &[(0, "Flat"), (1, "Glass"), (2, "Cyber")]));
                pics!(col2, "CORNERS", Mini::Corners, 84.0, pk(Pick::DCorners, &[(0, "Sharp"), (35, "Soft"), (100, "Round")]));
                y += 104.0;
                pics!(x0, "SPECTRUM", Mini::Bars, 62.0, pk(Pick::DBars, &[(0, "Bars"), (1, "Thin"), (2, "LED"), (3, "Peaks")]));
                pics!(col2, "GLOW", Mini::Glow, 62.0, pk(Pick::DGlow, &[(0, "Off"), (30, "Soft"), (60, "Medium"), (100, "Strong")]));
                y += 104.0;
                let pic = match &image {
                    Some(p) => {
                        // a long file name would stretch the chip over the row label
                        let name = p.rsplit(['\\', '/']).next().unwrap_or("");
                        if name.chars().count() > 19 { name.chars().take(18).chain(Some('…')).collect() } else { name.to_string() }
                    }
                    None => tr("Picture…").to_string(),
                };
                seg_row!("Background", Pick::DBg, [(0, tr("Colour")), (1, tr("Blurred cover")), (2, pic)]);
                seg_row!("Darken picture / cover", Pick::DDim, [(30, "30%"), (50, "50%"), (70, "70%"), (85, "85%"), (100, "100%")]);
                button!(Rect::xywh(x0, ph - 52.0, 190.0, 32.0), "Save as theme…", Act::Cmd(crate::ui::id::DESIGN_SAVE));
                button!(Rect::xywh(x0 + 200.0, ph - 52.0, 190.0, 32.0), "Undo changes", Act::Theme(cur_theme.clone()));
            }
            3 => {
                switch!(Key::Hub, "Hub", tr("A small strip at the screen edge; hover it for the controls."));
                switch!(Key::HubPop, "Show on track change", "");
                switch!(Key::HubFullscreen, "Hide in full screen", "");
                switch!(Key::HubCloseMin, "Close to the taskbar", tr("With the hub on, X keeps foobar running. Quit: Menu > File > Exit."));
                y += 14.0;
                pics!(x0, "MODE", Mini::HubMode, 84.0, pk(Pick::HubMode, &[(0, "Island"), (1, "Compact"), (2, "Control")]));
                pics!(col2, "POSITION", Mini::HubPos, 84.0, pk(Pick::HubPos, &[(0, "Bottom"), (1, "Top")]));
                y += 104.0;
                seg_row!("Style", Pick::HubStyle, [(0, tr("Theme")), (1, tr("Glass")), (2, tr("Black")), (3, tr("White"))]);
                seg_row!("Size", Pick::HubSize, [(0, "S"), (1, "M"), (2, "L")]);
                seg_row!("Align", Pick::HubAlign, [(0, tr("Left")), (1, tr("Centre")), (2, tr("Right"))]);
                seg_row!("Layer", Pick::HubLayer, [(0, tr("Always on top")), (1, tr("Normal")), (2, tr("Below windows"))]);
            }
            4 => {
                // remote, requests and Stream Deck all need the web server, which is off by default
                let kit_desc = if !on(Key::WebOn) { tr("Off: remote, song requests and Stream Deck do not work until it is on.").to_string() } else if port != 0 { format!("{}http://127.0.0.1:{port}", tr("Listening: ")) } else { tr("Not running: another program holds the port, often the Beefweb plugin. Remove it: Nova has the same API.").to_string() };
                switch!(Key::WebOn, "Web server", kit_desc);
                y += 4.0;
                switch!(Key::Lan, "Allow network access", tr("Phone and tablet remote, protected by a key. Windows Firewall may ask."));
                let guests = on(Key::Lan) && on(Key::Guest);
                if on(Key::Lan) {
                    switch!(Key::Guest, "Guest link", tr("A second address for guests: they see what plays and request songs, nothing else."));
                }
                switch!(Key::Requests, "Accept song requests", tr("A chat bot adds the track to the queue with !sr."));
                switch!(Key::Safe, "Stream safe mode", tr("Tracks tagged NOSTREAM are skipped automatically."));
                let np_desc = if np_dir.is_empty() { tr("For overlays that read a file. Off: nothing is written to disk.").to_string() } else { format!("{}{np_dir}\\nowplaying.json", tr("Writing: ")) };
                switch!(Key::NpFile, "Write nowplaying.json", np_desc);
                label!("Request cooldown", "");
                seg_acts!([30u64, 60, 120, 300]
                    .into_iter()
                    .map(|s| {
                        let l = if s < 60 { tr("{n} s").replace("{n}", &s.to_string()) } else { tr("{n} min").replace("{n}", &(s / 60).to_string()) };
                        (Act::Cooldown(s), l, s == cooldown)
                    })
                    .collect());
                next!();
                y += 8.0;
                group!("COPY TO CLIPBOARD");
                // the buttons leave the bottom-right corner to the phone remote's QR code
                const QR: f32 = 164.0;
                // in the corner, lower when two-line descriptions push the rows down
                let qb = Rect::xywh(x1 - QR, (ph - 30.0 - QR).max(y + if guests { 14.0 } else { -40.0 }), QR, QR);
                if on(Key::Lan) {
                    page_h = y + if guests { 210.0 } else { 164.0 };
                }
                if guests {
                    let row = (y, rh);
                    (y, rh) = (qb.t - 38.0, 32.0);
                    seg_acts!(vec![(Act::Link(false), tr("Full control").to_string(), !guest), (Act::Link(true), tr("Guest").to_string(), guest)]);
                    (y, rh) = row;
                }
                let bw = (x1 - x0 - QR - 30.0) / 2.0;
                button!(Rect::xywh(x0, y, bw, 32.0), "Now playing (!song)", Act::Cmd(crate::ui::id::COPY_NP));
                button!(Rect::xywh(x0 + bw + 10.0, y, bw, 32.0), "Song request (!sr)", Act::Cmd(crate::ui::id::COPY_REQ));
                y += 42.0;
                button!(Rect::xywh(x0, y, bw, 32.0), "Remote address", Act::Cmd(if guest { crate::ui::id::COPY_GUEST } else { crate::ui::id::COPY_REMOTE }));
                button!(Rect::xywh(x0 + bw + 10.0, y, bw, 32.0), "Stream files folder…", Act::Cmd(crate::ui::id::STREAM_DIR));
                y += 42.0;
                button!(Rect::xywh(x0, y, bw * 2.0 + 10.0, 32.0), "Request moderation, history, Discord…", Act::Section(SEC_REQUESTS));
                if guests && guest {
                    y += 42.0;
                    button!(Rect::xywh(x0, y, bw * 2.0 + 10.0, 32.0), "New guest link", Act::NewGuest);
                }
                if qr.is_some() {
                    g.para(tr("Phone does not open the page? Allow foobar2000 in Windows Firewall; phone and PC must be on the same network."), Rect::new(x0, y + 40.0, x0 + bw * 2.0 + 10.0, ph - 4.0), 11.5, 400, Align::Left, t.dim);
                }
                match qr {
                    Some(q) => {
                        draw_qr(g, q, qb);
                        g.text(tr("Scan with your phone"), Rect::new(qb.l - 30.0, qb.b + 2.0, qb.r + 30.0, qb.b + 18.0), 11.0, 400, Align::Center, t.faint);
                    }
                    None => {
                        g.round_stroke(qb, 10.0, t.line, 1.0);
                        let why = if on(Key::WebOn) && on(Key::Lan) && port != 0 { "No local network address was found." } else { "Turn on the web server and network access to get a QR code for your phone." };
                        g.para(tr(why), qb.inset(16.0, 40.0), 11.5, 400, Align::Center, t.faint);
                    }
                }
            }
            5 => {
                // the overlay is served by the web server, which is off by default: offer the switch here too
                let ov_desc = if !on(Key::WebOn) { tr("Off: OBS shows nothing until the web server is on.").to_string() } else if port != 0 { format!("{}http://127.0.0.1:{port}/overlay", tr("Listening: ")) } else { tr("Not running: another program holds the port, often the Beefweb plugin. Remove it: Nova has the same API.").to_string() };
                switch!(Key::WebOn, "Web server", ov_desc);
                y += 14.0;
                pics!(x0, "STYLE", Mini::OvStyle, 100.0, pk(Pick::OvStyle, &[(0, "Card"), (1, "Bottom band"), (2, "Minimal"), (3, "Vinyl"), (4, "Glass")]));
                y += 104.0;
                pics!(x0, "POSITION", Mini::OvPos, 84.0, pk(Pick::OvPos, &[(0, "Bottom left"), (1, "Bottom right"), (2, "Top left"), (3, "Top right")]));
                y += 108.0;
                label!("Show", "");
                seg_acts!([(Key::OvCover, "Cover"), (Key::OvProgress, "Progress"), (Key::OvAlbum, "Album"), (Key::OvTime, "Time")]
                    .into_iter()
                    .map(|(k, l)| (Act::Toggle(k), tr(l).to_string(), on(k)))
                    .collect());
                next!();
                label!("Extras", "");
                seg_acts!([(Key::OvLyric, "Lyric line"), (Key::OvNext, "Next up"), (Key::OvBy, "Requested by")]
                    .into_iter()
                    .map(|(k, l)| (Act::Toggle(k), tr(l).to_string(), on(k)))
                    .collect());
                next!();
                let sec_label = |n: u32| tr("{n} s").replace("{n}", &n.to_string());
                seg_row!("Auto-hide", Pick::OvHide, [(0, tr("Always").to_string()), (10, sec_label(10)), (20, sec_label(20)), (30, sec_label(30))]);
                seg_row!("Size", Pick::OvScale, [(80, "80%"), (100, "100%"), (125, "125%"), (150, "150%")]);
                g.para(tr("Changes reach OBS at once; the address stays the same."), Rect::new(x0, ph - 84.0, x1, ph - 62.0), 11.5, 400, Align::Left, t.faint);
                button!(Rect::xywh(x0, ph - 52.0, 190.0, 32.0), "Copy overlay URL", Act::Cmd(crate::ui::id::OVERLAY_LIVE));
                button!(Rect::xywh(x0 + 200.0, ph - 52.0, 190.0, 32.0), "Open in browser", Act::Cmd(crate::ui::id::OPEN_OVERLAY));
            }
            6 => {
                switch!(Key::WebOn, "Web server", tr("Stream Deck, phone remote and OBS overlays. Off: no port is opened."));
                y += 18.0;
                group!("CONNECTION");
                let ok = port != 0;
                g.circle(x0 + 5.0, y + 9.0, 4.5, if ok { Color::hex(0x2BD576) } else { t.faint });
                let line = if !on(Key::WebOn) { tr("Off: no port is open.").to_string() } else if ok { format!("{}http://127.0.0.1:{port}/api", tr("Listening: ")) } else { tr("Not running: another program holds the port, often the Beefweb plugin. Remove it: Nova has the same API.").into() };
                // the "Not running" text needs two lines
                let lh = g.measure(&line, 12.5, SEMIBOLD, x1 - x0 - 18.0, true).1.max(18.0);
                g.para(&line, Rect::new(x0 + 18.0, y, x1, y + lh), 12.5, SEMIBOLD, Align::Left, t.text);
                y += lh + 10.0;
                if port != 8880 && ok {
                    g.para(tr("Note: 8880 was taken. Point FOOBAR_BASE in the plugins to this port, or close the program using 8880."), Rect::new(x0, y, x1, y + 36.0), 11.5, 400, Align::Left, Color::hex(0xE5A13B));
                    y += 40.0;
                }
                if let Some(ip) = lan_ip {
                    g.text(&format!("{}http://{ip}:{port}/api{}", tr("Network address: "), tr(" (key required)")), Rect::new(x0 + 18.0, y, x1, y + 18.0), 12.0, 400, Align::Left, t.dim);
                    y += 26.0;
                }
                y += 10.0;
                group!("STREAM DECK");
                g.para(
                    tr("Nova speaks Beefweb's API at the same address. Your Stream Deck plugins (Foobar2000 Control, Foobar2000 Knobs) connect straight to Nova without another component."),
                    Rect::new(x0, y, x1, y + 54.0), 12.0, 400, Align::Left, t.dim,
                );
                y += 62.0;
                g.para(
                    tr("Play / Pause, Stop, Next / Previous, Random, Volume +/− and mute, Volume knob, Seek, Playback order, Playlist select and browse, Now playing + cover, Favourite playlist, Sleep timer."),
                    Rect::new(x0, y, x1, y + 54.0), 12.0, 400, Align::Left, t.faint,
                );
                button!(Rect::xywh(x0, ph - 52.0, 220.0, 32.0), "Open remote in browser", Act::Cmd(crate::ui::id::OPEN_REMOTE));
            }
            SEC_REQUESTS => {
                switch!(Key::Moderate, "Approve requests first", tr("Requests wait below and on the phone remote until you approve them."));
                let min_label = |n: u32| tr("{n} min").replace("{n}", &n.to_string());
                seg_row!("Longest requested track", Pick::ReqMax, [(0, tr("No limit").to_string()), (5, min_label(5)), (8, min_label(8)), (10, min_label(10)), (15, min_label(15))]);
                field!(Field::BanUsers, "Banned users", ban_users, "Chat names separated by commas. Empty: nobody is banned.");
                field!(Field::BanWords, "Banned words and tracks", ban_words, "Words separated by commas; a request or track with one is refused.");
                switch!(Key::History, "Save play history", tr("Keeps the last 100 tracks in profile\\nova\\history.txt."));
                let discord_desc = if discord_ready { tr("Shows the playing track on your Discord profile as \"Listening to\".") } else { tr("Needs a Discord application ID (next row) before it can show anything.") };
                switch!(Key::Discord, "Discord Rich Presence", discord_desc);
                field!(Field::DiscordId, "Discord application ID", discord_id, "discord.com/developers/applications > New Application > Application ID");
                y += 12.0;
                group!("WAITING FOR APPROVAL");
                if pending.is_empty() {
                    g.text(tr("No requests are waiting."), Rect::new(x0, y, x1, y + 24.0), 12.0, 400, Align::Left, t.faint);
                }
                // shortcut: four rows fit the fixed page; the rest shows as they are answered (the phone remote lists all)
                for (id, text) in pending.iter().take(4) {
                    g.text(text, Rect::new(x0, y, x1 - 86.0, y + 30.0), 12.5, 400, Align::Left, t.text);
                    button!(Rect::xywh(x1 - 76.0, y + 3.0, 34.0, 24.0), "✓", Act::Req(*id, true));
                    button!(Rect::xywh(x1 - 34.0, y + 3.0, 34.0, 24.0), "✕", Act::Req(*id, false));
                    y += 30.0;
                }
                if pending.len() > 4 {
                    g.text(&tr("+{n} more").replace("{n}", &(pending.len() - 4).to_string()), Rect::new(x0, y, x1, y + 20.0), 11.5, 400, Align::Left, t.faint);
                }
            }
            SEC_SERVICES => {
                switch!(Key::Scrobble, "Scrobble to ListenBrainz", tr("Sends the artist, title, album and length of what you play to listenbrainz.org. Off: nothing is sent."));
                label!("ListenBrainz token", if has_token { tr("Saved. It is never shown and is left out of backups.") } else { tr("Not set. Copy your user token from listenbrainz.org/settings, then paste it here.") });
                // in the row itself: with the update button and a crash notice the page is full
                button!(Rect::xywh(x1 - 200.0, y + 3.0, 200.0, 25.0), "Paste token from clipboard", Act::Cmd(crate::services::id::LB_PASTE));
                if has_token {
                    button!(Rect::xywh(x1 - 340.0, y + 3.0, 130.0, 25.0), "Remove token", Act::Cmd(crate::services::id::LB_CLEAR));
                }
                next!();
                switch!(Key::Radio, "Internet radio", tr("Finds stations through radio-browser.info. What you search for goes there, and only while the Radio tab is open."));
                let up_desc = match &new_version {
                    Some(v) => tr("Update available: {v}").replace("{v}", v),
                    None => tr("Once a day at start-up Nova asks GitHub for the newest release. Nothing is downloaded or installed.").to_string(),
                };
                switch!(Key::UpdateCheck, "Check for updates", up_desc);
                if new_version.is_some() {
                    y += 10.0;
                    button!(Rect::xywh(x0, y, 230.0, 32.0), "Open release page", Act::Cmd(crate::services::id::UPDATE_PAGE));
                    y += 32.0;
                }
                switch!(Key::CoverOnline, "Find covers online", tr("Adds \"Find cover online\" to the menu of an album without a cover: it asks MusicBrainz and saves the picture as cover.jpg in the album's folder."));
                switch!(Key::ArtistBio, "Artist info from Wikipedia", tr("The person button next to the playing artist opens their Wikipedia summary and photo. Asked for only when you open it; kept in profile\\nova\\bio for 30 days."));
                switch!(Key::Diary, "Listening diary", tr("Notes the date of every play in profile\\nova\\listens.txt, for the listening card and Rediscover. It stays on this computer."));
                y += 20.0;
                group!("BACKUP");
                let bw = (x1 - x0 - 20.0) / 3.0;
                button!(Rect::xywh(x0, y, bw, 32.0), "Export settings…", Act::Cmd(crate::services::id::EXPORT));
                button!(Rect::xywh(x0 + bw + 10.0, y, bw, 32.0), "Import settings…", Act::Cmd(crate::services::id::IMPORT));
                button!(Rect::xywh(x0 + (bw + 10.0) * 2.0, y, bw, 32.0), "Reset to defaults", Act::Cmd(crate::services::id::RESET));
                y += 52.0;
                if crash {
                    group!("CRASH REPORT");
                    g.text(tr("Nova recovered from a crash"), Rect::new(x0, y, x1, y + 18.0), 12.5, SEMIBOLD, Align::Left, t.text);
                    y += 28.0;
                    button!(Rect::xywh(x0, y, bw, 32.0), "Open log", Act::Cmd(crate::services::id::CRASH_OPEN));
                    button!(Rect::xywh(x0 + bw + 10.0, y, bw, 32.0), "Copy report", Act::Cmd(crate::services::id::CRASH_COPY));
                    button!(Rect::xywh(x0 + (bw + 10.0) * 2.0, y, bw, 32.0), "Dismiss", Act::Cmd(crate::services::id::CRASH_DISMISS));
                    y += 52.0;
                }
                page_h = y - 8.0;
            }
            SEC_COLUMNS => {
                g.para(tr("Extra playlist columns, each a foobar2000 title formatting pattern such as %bpm%, %mood%, %codec%, %play_count% or %genre%."), Rect::new(x0, y, x1, y + 36.0), 11.5, 400, Align::Left, t.dim);
                y += 46.0;
                // one caption line over the table, each caption at the left edge of its boxes
                if !cols.is_empty() {
                    for (cap, x) in [("Name", x0), ("Pattern", x0 + 150.0), ("Size", x1 - 96.0)] {
                        g.text(tr(cap), Rect::new(x, y, x1, y + 16.0), 10.5, BOLD, Align::Left, t.dim);
                    }
                    y += 18.0;
                }
                for (i, c) in cols.iter().enumerate() {
                    rh = 44.0;
                    let cells = [(Field::ColName(i), &c.name, Rect::xywh(x0, y + 6.0, 140.0, 32.0)), (Field::ColPattern(i), &c.pattern, Rect::new(x0 + 150.0, y + 6.0, x1 - 196.0, y + 38.0))];
                    for (f, v, r) in cells {
                        let act = Act::Field(f);
                        let h = hot!(&act);
                        g.round(r, 8.0, t.text.alpha(0.05 + 0.03 * h));
                        g.round_stroke(r.inset(0.5, 0.5), 7.5, t.line.mix(a.alpha(0.6), h), 1.0);
                        g.text(v, r.inset(10.0, 0.0), 13.0, 400, Align::Left, t.text);
                        add(r, act);
                    }
                    let up = Rect::xywh(x1 - 184.0, y + rh / 2.0 - 14.0, 34.0, 28.0);
                    if i > 0 {
                        button!(up, "↑", Act::Col(i, ColOp::Up));
                    } else {
                        g.text("↑", up, 12.5, SEMIBOLD, Align::Center, t.faint); // the first column cannot move up
                    }
                    button!(Rect::xywh(x1 - 144.0, y + rh / 2.0 - 14.0, 34.0, 28.0), "✕", Act::Col(i, ColOp::Remove));
                    seg_acts!((0..3u8).map(|s| (Act::Col(i, ColOp::Size(s)), ["S", "M", "L"][s as usize].to_string(), c.size == s)).collect());
                    y += rh;
                }
                y += 10.0;
                if cols.len() < crate::cols::MAX {
                    button!(Rect::xywh(x0, y, 190.0, 32.0), "Add column", Act::Col(0, ColOp::Add));
                    y += 46.0;
                }
                g.para(tr("A click on a column name above the playlist sorts the playlist by it. Columns that do not fit the window are hidden from the right."), Rect::new(x0, y, x1, y + 38.0), 11.5, 400, Align::Left, t.dim);
            }
            _ => {
                g.text(&format!("Nova {}", crate::VERSION), Rect::new(x0, y, x1, y + 24.0), 16.0, SEMIBOLD, Align::Left, t.text);
                y += 30.0;
                g.para(
                    tr("A foobar2000 interface written from scratch in pure Rust. No outside components; it uses no CPU when idle and draws only when something changes."),
                    Rect::new(x0, y, x1, y + 54.0), 12.5, 400, Align::Left, t.dim,
                );
                y += 70.0;
                let lines = [
                    ("Settings file", "profile\\nova.cfg"),
                    ("Themes", "profile\\nova\\themes\\*.ini"),
                    ("Languages", "profile\\nova\\lang\\*.lang"),
                    ("Stream files", "profile\\nova\\stream"),
                    ("Shortcuts", tr("F11 TV mode · Esc full window · Space play/pause")),
                ];
                for (k, v) in lines {
                    rh = 40.0;
                    g.text(tr(k), Rect::new(x0, y + 10.0, x0 + 150.0, y + 30.0), 12.5, SEMIBOLD, Align::Left, t.text);
                    g.text(v, Rect::new(x0 + 160.0, y + 10.0, x1, y + 30.0), 12.5, 400, Align::Left, t.dim);
                    next!();
                }
            }
        }
        let _ = (y, rh);
        g.shift(0.0, 0.0);
        // a page that was just opened fades in
        let fresh = an.from(&Act::Section(sec), part::PAGE, 1.0, 0.0);
        if fresh < 1.0 {
            g.fill(Rect::new(SIDE, 0.0, ww, wh), t.bg.alpha(1.0 - fresh));
        }
        if st.scroll_max > 0.0 {
            let len = wh * wh / ph;
            g.round(Rect::xywh(ww - 7.0, 3.0 + (wh - 6.0 - len) * scroll / st.scroll_max, 4.0, len), 2.0, t.text.alpha(0.22));
        }
        let moving = st.anims.end();
        let grew = std::mem::replace(&mut st.page_h, page_h) != page_h;
        if !st.g.end() || grew {
            unsafe { InvalidateRect(st.hwnd, std::ptr::null(), 0) };
        } else if moving {
            unsafe { SetTimer(st.hwnd, T_ANIM, 10, std::ptr::null()) };
        }
    }

    /// Opens an edit box over the field's row; Enter or leaving it keeps the text, Esc cancels.
    fn settings_field_start(&mut self, f: Field) {
        let text = match f {
            Field::BanUsers => &self.stream.banned_users,
            Field::BanWords => &self.stream.banned_words,
            Field::DiscordId => &self.stream.discord_id,
            Field::ColName(i) => self.cols.get(i).map_or("", |c| &c.name),
            Field::ColPattern(i) => self.cols.get(i).map_or("", |c| &c.pattern),
        };
        let text = utf16(&format!("{text}\0"));
        // a column cell is a box of its own: the edit fills it
        let col = matches!(f, Field::ColName(_) | Field::ColPattern(_));
        let font = self.edit_font_handle();
        let Some(st) = self.settings.as_mut() else { return };
        let Some(r) = st.items.iter().find(|(_, a)| *a == Act::Field(f)).map(|(r, _)| *r) else { return };
        unsafe {
            let s = GetDpiForWindow(st.hwnd).max(96) as f32 / 96.0;
            let cls = utf16("EDIT\0");
            let e = CreateWindowExW(
                0, cls.as_ptr(), text.as_ptr(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL | 0x0080_0000 /*WS_BORDER*/,
                ((r.l + if col { 5.0 } else { 10.0 }) * s) as i32, ((r.t + if col { 4.5 } else { 26.0 }) * s) as i32, ((r.w() - if col { 10.0 } else { 84.0 }) * s) as i32, (23.0 * s) as i32,
                st.hwnd, null_mut(), GetModuleHandleW(std::ptr::null()), null_mut(),
            );
            if e.is_null() {
                return;
            }
            SendMessageW(e, WM_SETFONT, font as usize, 1);
            SendMessageW(e, 0x00C5 /*EM_LIMITTEXT*/, 400, 0);
            let old = SetWindowLongPtrW(e, GWLP_WNDPROC, field_proc as *const () as isize);
            FIELD_PROC.store(old, Ordering::Release);
            SendMessageW(e, EM_SETSEL, 0, -1);
            SetFocus(e);
            st.field = Some((f, e));
        }
    }

    /// `from`: the edit box that asked (null: whichever is open).
    fn settings_field_end(&mut self, commit: bool, from: HWND) {
        let Some(st) = self.settings.as_mut() else { return };
        if !from.is_null() && st.field.is_some_and(|(_, e)| e != from) {
            return;
        }
        let Some((f, e)) = st.field.take() else { return };
        let owner = st.hwnd;
        let text = unsafe {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(e, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            let focused = GetFocus() == e;
            DestroyWindow(e);
            if focused {
                SetFocus(owner); // not when the user clicked into another window
            }
            String::from_utf16_lossy(&buf[..n])
        };
        if commit {
            let v = text.replace(['\r', '\n'], " ").trim().to_string(); // one cfg line
            match f {
                Field::BanUsers => self.stream.banned_users = v,
                Field::BanWords => self.stream.banned_words = v,
                Field::DiscordId => {
                    self.stream.discord_id = v;
                    if self.stream.discord_on {
                        self.discord_update();
                    }
                }
                Field::ColName(i) | Field::ColPattern(i) => {
                    let mut cols = self.cols.clone();
                    match (f, cols.get_mut(i)) {
                        (Field::ColName(_), Some(c)) => c.name = crate::cols::clean(&v),
                        (_, Some(c)) if !v.is_empty() => c.pattern = crate::cols::clean(&v), // an empty pattern keeps the old one
                        _ => {}
                    }
                    self.cols_set(cols);
                    self.invalidate_all();
                }
            }
            self.save_config();
        }
        self.settings_refresh();
    }

    fn settings_hit(&self, x: f32, y: f32) -> Option<Act> {
        let st = self.settings.as_ref()?;
        st.items.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a.clone())
    }

    fn settings_move(&mut self, x: f32, y: f32) {
        let hit = self.settings_hit(x, y);
        if let Some(st) = self.settings.as_mut() {
            if hit != st.hot {
                st.hot = hit;
                unsafe { InvalidateRect(st.hwnd, std::ptr::null(), 0) };
            }
        }
    }

    /// The mouse button went up, or the mouse left.
    fn settings_release(&mut self) {
        if let Some(st) = self.settings.as_mut().filter(|st| st.press.is_some()) {
            st.press = None;
            unsafe { InvalidateRect(st.hwnd, std::ptr::null(), 0) };
        }
    }
    /// Mouse on the scrollbar, `down`: just pressed. True: the bar has the mouse.
    fn settings_bar(&mut self, x: f32, y: f32, down: bool) -> bool {
        let Some(st) = self.settings.as_mut().filter(|st| st.scroll_max > 0.0) else { return false };
        let mut rc = RECT::default();
        unsafe { GetClientRect(st.hwnd, &mut rc) };
        let (ww, wh) = (rc.right as f32 / st.g.scale(), rc.bottom as f32 / st.g.scale());
        let len = wh * wh / (wh + st.scroll_max);
        let room = (wh - 6.0 - len).max(1.0);
        if down {
            if x < ww - 14.0 {
                return false;
            }
            let top = 3.0 + room * st.scroll / st.scroll_max;
            // beside the thumb: it jumps there first
            st.grab = Some(if y >= top && y < top + len { y - top } else { len / 2.0 });
            unsafe { SetCapture(st.hwnd) };
        }
        let Some(grab) = st.grab else { return false };
        let by = (y - grab - 3.0) / room * st.scroll_max - st.scroll;
        self.settings_scroll(by);
        true
    }
    fn settings_scroll(&mut self, by: f32) {
        if self.settings.as_ref().is_some_and(|st| st.scroll_max > 0.0) {
            self.settings_field_end(true, null_mut()); // the edit box would stay behind
            if let Some(st) = self.settings.as_mut() {
                st.scroll = (st.scroll + by).clamp(0.0, st.scroll_max);
                unsafe { InvalidateRect(st.hwnd, std::ptr::null(), 0) };
            }
        }
    }

    /// Repaints everything after the designer changed `self.theme` in place.
    pub fn design_applied(&mut self) {
        self.dark = self.theme.dark;
        self.accent = self.theme.accent.unwrap_or(self.cover_accent);
        self.apply_theme();
        self.invalidate_all();
        self.publish_web();
        if let Some(hub) = &self.hub {
            unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
        }
        self.settings_refresh();
    }

    /// Switches the UI language and redraws every window that shows text.
    pub fn set_lang(&mut self, code: &str) {
        self.lang = code.to_string();
        crate::lang::set(code);
        self.retext_edit();
        self.invalidate_all();
        if let Some(hub) = &self.hub {
            unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
        }
        if let Some(st) = &self.settings {
            let title = utf16(&format!("Nova · {}\0", tr("Settings")));
            unsafe { SetWindowTextW(st.hwnd, title.as_ptr()) };
        }
    }

    /// Applies a click; returns a menu command that must run with the app not borrowed.
    fn settings_click(&mut self, x: f32, y: f32) -> Option<u32> {
        self.settings_field_end(true, null_mut()); // a click outside an open edit box keeps its text
        let act = self.settings_hit(x, y)?;
        if let Some(st) = self.settings.as_mut() {
            st.press = Some(act.clone());
        }
        self.settings_act(act)
    }
    /// Does what a click on `act` does (also from the right-click menus). Returns a menu command to run unborrowed.
    pub fn settings_act(&mut self, act: Act) -> Option<u32> {
        let mut designed = false;
        match act {
            Act::Req(id, approve) => {
                self.request_decide(id, approve);
            }
            Act::Field(f) => {
                self.settings_field_start(f);
                return None;
            }
            Act::Col(i, op) => {
                if op == ColOp::Add {
                    self.col_add();
                } else if i < self.cols.len() {
                    let mut cols = self.cols.clone();
                    match op {
                        ColOp::Up if i > 0 => cols.swap(i, i - 1),
                        ColOp::Remove => drop(cols.remove(i)),
                        ColOp::Size(s) => cols[i].size = s.min(2),
                        _ => {}
                    }
                    self.cols_set(cols);
                }
                self.invalidate_all();
            }
            Act::Section(i) => {
                if let Some(st) = self.settings.as_mut() {
                    st.section = i;
                    st.scroll = 0.0;
                    st.lan_ip = None;
                    st.themes = crate::theme::all(); // user files may have changed
                    st.langs = crate::lang::choices();
                }
            }
            Act::Theme(name) => {
                self.set_theme(&name);
                self.apply_theme();
                self.publish_web();
                if let Some(hub) = &self.hub {
                    unsafe { InvalidateRect(hub.hwnd, std::ptr::null(), 0) };
                }
            }
            Act::Mode(m) => self.set_mode(m),
            Act::Toggle(k) => match k {
                Key::Spectrum => {
                    self.show_spectrum = !self.show_spectrum;
                    self.invalidate_all();
                }
                Key::Waveform => self.wave_set(!self.wave.on),
                Key::LyricsOnline => {
                    self.lyrics_online = !self.lyrics_online;
                    if self.lyrics_online {
                        self.on_lyrics_ready(); // look up the playing track now
                    }
                }
                Key::DeskLyrics => self.desk_toggle(),
                Key::Hub => self.hub_set(!self.hub_on),
                Key::HubPop => self.hub_pop = !self.hub_pop,
                Key::HubCloseMin => self.close_min = !self.close_min,
                Key::Tray => {
                    self.tray = !self.tray;
                    self.tray_sync();
                }
                Key::HubFullscreen => {
                    self.hub_fullscreen_hide = !self.hub_fullscreen_hide;
                    self.hub_foreground(); // off: a hub hidden behind a full-screen window comes back now
                }
                Key::Lan => {
                    self.web_lan = !self.web_lan;
                    crate::web::set_lan(self.web_lan);
                }
                Key::Guest => {
                    self.web_guest = !self.web_guest;
                    self.guest_sync();
                }
                Key::Requests => self.requests_on = !self.requests_on,
                Key::Safe => self.safe_mode = !self.safe_mode,
                Key::NpFile => self.np_file_toggle(),
                Key::OvCover => self.ov.cover = !self.ov.cover,
                Key::OvProgress => self.ov.progress = !self.ov.progress,
                Key::OvAlbum => self.ov.album = !self.ov.album,
                Key::OvTime => self.ov.time = !self.ov.time,
                Key::WebOn => {
                    self.web_on = !self.web_on;
                    if self.web_on {
                        crate::web::start(self.hwnd, self.web_port, self.web_lan, &self.web_key, crate::ui::nova_dir("stream"));
                    } else {
                        crate::web::stop();
                    }
                }
                Key::Scrobble => {
                    self.svc.lb_on = !self.svc.lb_on;
                    self.scrobble_configure();
                }
                Key::Radio => self.radio_set(!self.svc.radio_on),
                Key::UpdateCheck => {
                    self.svc.update_on = !self.svc.update_on;
                    self.update_check();
                }
                Key::CoverOnline => self.svc.cover_on = !self.svc.cover_on,
                Key::TvVinyl => {
                    self.tv.vinyl = !self.tv.vinyl;
                    self.update_timer();
                    self.invalidate_all();
                }
                Key::Diary => self.svc.diary_off = !self.svc.diary_off,
                Key::ArtistBio => {
                    self.bio_on = !self.bio_on;
                    self.bio = None;
                    self.invalidate_all(); // the button next to the artist comes and goes
                }
                Key::AccentCover => {
                    self.theme.accent = if self.theme.accent.is_some() { None } else { Some(self.accent) };
                    designed = true;
                }
                Key::OvLyric => self.ov.lyric = !self.ov.lyric,
                Key::OvNext => {
                    self.ov.next = !self.ov.next;
                    self.stream_events(crate::ui::ev::QUEUE); // works out (or drops) what plays next
                }
                Key::OvBy => self.ov.by = !self.ov.by,
                Key::Moderate => self.stream.moderate = !self.stream.moderate,
                Key::History => self.stream.set_history_save(!self.stream.history_save),
                Key::Discord => self.set_discord(!self.stream.discord_on),
            },
            Act::Pick(p, v) => match p {
                Pick::HubStyle => {
                    self.hub_style = v;
                    self.hub_restyle();
                }
                Pick::HubSize => {
                    self.hub_size = v;
                    self.hub_restyle();
                }
                Pick::HubPos => {
                    self.hub_top = v == 1;
                    self.hub_restyle();
                }
                Pick::HubLayer => {
                    self.hub_layer = v;
                    self.hub_restyle();
                }
                Pick::HubMode => {
                    self.hub_mode = v;
                    self.hub_restyle();
                }
                Pick::HubAlign => {
                    self.hub_align = v;
                    self.hub_restyle();
                }
                Pick::OvStyle => self.ov.style = v,
                Pick::OvPos => self.ov.pos = v,
                Pick::OvHide => self.ov.hide = v,
                Pick::OvScale => self.ov.scale = v,
                Pick::TvBack => {
                    self.tv.set_back(v);
                    self.update_timer();
                    self.invalidate_all();
                }
                Pick::TvScreen => {
                    self.tv_screen = (v as usize).checked_sub(1).and_then(|i| crate::tvwin::screens().into_iter().nth(i)).map_or(String::new(), |s| s.name);
                    if self.mode == Mode::Tv || self.tvwin.is_some() {
                        // already on: leave and enter again, on the chosen screen
                        self.set_mode(Mode::Full);
                        self.tvwin_close();
                        if self.tv_target().is_none() && unsafe { IsWindowVisible(self.hwnd) == 0 || IsIconic(self.hwnd) != 0 } {
                            unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) }; // the main window becomes the TV
                        }
                        self.set_mode(Mode::Tv);
                    }
                }
                Pick::LibMode => {
                    self.lib_mode = v;
                    self.lib.scroll = 0.0;
                    self.invalidate_all();
                }
                Pick::DStyle => {
                    self.theme.style = [Style::Flat, Style::Glass, Style::Cyber][v.min(2) as usize];
                    designed = true;
                }
                Pick::DGlow => {
                    self.theme.glow = v as f32 / 100.0;
                    designed = true;
                }
                Pick::DCorners => {
                    self.theme.corners = v as f32 / 100.0;
                    designed = true;
                }
                Pick::DBars => {
                    self.theme.bars = v.min(3) as u8;
                    designed = true;
                }
                Pick::DBg => match v {
                    2 => return Some(crate::ui::id::DESIGN_IMAGE), // file dialog runs unborrowed
                    _ => {
                        self.theme_image = None;
                        self.theme.cover_bg = v == 1;
                        designed = true;
                    }
                },
                Pick::DDim => {
                    let f = v as f32 / 100.0;
                    if self.theme_image.is_some() {
                        self.theme.image_dim = f;
                    } else {
                        self.theme.overlay = f;
                    }
                    designed = true;
                }
                Pick::ReqMax => self.stream.max_min = v,
            },
            Act::Link(guest) => {
                if let Some(st) = self.settings.as_mut() {
                    st.qr_guest = guest;
                }
            }
            Act::NewGuest => {
                self.web_guest_key.clear(); // the old link and its cookies stop working
                self.guest_sync();
            }
            Act::Cooldown(s) => self.req_cooldown_s = s,
            Act::Cmd(c) => return Some(c),
        }
        if designed {
            self.design_applied(); // a draft: kept in memory until saved as a theme
        }
        self.publish_web(); // overlay pages pick up the new look through their event stream
        self.save_config();
        self.settings_refresh();
        None
    }
}

/// The chip value closest to `v` (0..1) among percent steps.
fn nearest(v: f32, steps: &[u32]) -> u32 {
    let p = (v * 100.0).round() as i32;
    *steps.iter().min_by_key(|s| (**s as i32 - p).abs()).unwrap_or(&0)
}

/// A small live mock-up of the player in the theme's colours.
fn theme_preview(g: &mut Gfx, r: Rect, th: &Theme, acc: Color) {
    g.round(r, 10.0, th.bg);
    if th.style == Style::Cyber {
        let mut x = r.l + 10.0;
        while x < r.r {
            g.fill(Rect::new(x, r.t + 2.0, x + 1.0, r.b - 2.0), acc.alpha(0.10));
            x += 12.0;
        }
    }
    let side = Rect::new(r.l + 7.0, r.t + 7.0, r.l + 36.0, r.b - 19.0);
    g.round(side, 5.0, acc.alpha(0.55));
    for i in 0..4 {
        let y = r.t + 10.0 + i as f32 * 10.0;
        g.round(Rect::new(r.l + 43.0, y, r.r - 8.0 - (i % 2) as f32 * 18.0, y + 4.0), 2.0, if i == 1 { acc } else { th.text.alpha(0.35) });
    }
    let bar = Rect::new(r.l, r.b - 15.0, r.r, r.b);
    g.round(bar, 10.0, th.panel.alpha(th.panel.a.max(0.06) * 2.0));
    if th.glow > 0.0 {
        g.circle(r.cx(), bar.cy(), 8.0, acc.alpha(0.25 * th.glow));
    }
    g.circle(r.cx(), bar.cy(), 4.5, acc);
    g.round_stroke(r, 10.0, th.line.alpha(th.line.a.max(0.1)), 1.0);
}

/// Ink on the accent colour: dark on a light accent, white on a deep one.
pub fn ink_on(a: Color) -> Color {
    Color::hex(if a.r * 0.299 + a.g * 0.587 + a.b * 0.114 > 0.6 { 0x0B0C10 } else { 0xFFFFFF })
}
/// On/off switch. `v` 0 off .. 1 on, `h` under the mouse, `p` held down.
pub fn draw_switch(g: &Gfx, t: &Theme, a: Color, sw: Rect, v: f32, h: f32, p: f32) {
    // off: a quiet outlined track; on: filled with the accent
    g.round(sw, 12.0, t.text.alpha(0.07 + 0.05 * h).mix(a.mix(t.text, 0.10 * h), v));
    g.round_stroke(sw.inset(0.5, 0.5), 11.5, t.text.alpha((0.22 + 0.16 * h) * (1.0 - v)), 1.0);
    // the knob follows the theme's corners like the track, and stretches while it is held or on its way
    let kw = 18.0 + 5.0 * p.max(4.0 * v * (1.0 - v));
    let kx = sw.l + 3.0 + (sw.w() - 6.0 - kw) * v;
    let knob = Rect::xywh(kx, sw.t + 3.0, kw, 18.0);
    g.round(knob, 9.0, t.dim.mix(t.text, 0.5 * h).mix(ink_on(a), v));
    if v > 0.4 {
        // a tick, so the state does not hang on colour alone
        let (cx, cy, c) = (knob.cx(), knob.cy(), a.fade((v - 0.4) / 0.6));
        g.polyline(&[(cx - 4.0, cy + 0.2), (cx - 1.2, cy + 3.0), (cx + 4.2, cy - 2.8)], c, 1.8);
    }
}
pub fn draw_button(g: &mut Gfx, t: &Theme, a: Color, r: Rect, label: &str, h: f32, p: f32) {
    let b = r.inset(1.5 * p, p);
    g.round(b, 8.0, t.text.alpha(0.06).mix(a.alpha(0.18 + 0.14 * p), h));
    g.round_stroke(b.inset(0.5, 0.5), 7.5, t.line.mix(a.alpha(0.6), h), 1.0);
    g.text(label, b.inset(10.0, 0.0), 12.5, SEMIBOLD, Align::Center, t.text);
}

/// Frame of a picture tile: `h` under the mouse, `v` chosen (both 0..1).
fn ring(g: &Gfx, r: Rect, rad: f32, h: f32, v: f32, t: &Theme, a: Color) {
    if v < 1.0 && h > 0.0 {
        g.round_stroke(r.inset(-3.0, -3.0), rad, t.dim.fade(h * (1.0 - v)), 1.0);
    }
    if v > 0.0 {
        let d = -1.0 - 2.0 * v; // grows out of the tile
        g.round_stroke(r.inset(d, d), rad, a.alpha(v), 2.0);
    }
}

/// What a picture tile in the settings shows.
#[derive(Clone, Copy)]
enum Mini {
    Window,
    Lib,
    Style,
    Corners,
    Bars,
    Glow,
    HubMode,
    HubPos,
    OvStyle,
    OvPos,
}

/// A QR code centred in `r`: black on a white square in every theme (phone cameras expect dark on
/// light), with a 4-module quiet zone, modules a whole number of
/// device pixels (no blurred seams), each row's dark runs filled as one rectangle.
fn draw_qr(g: &mut Gfx, q: &crate::qr::Qr, r: Rect) {
    let s = g.scale();
    let n = q.size + 8;
    let m = ((r.w() * s) / n as f32).floor().max(1.0) / s;
    let side = m * n as f32;
    let snap = |v: f32| (v * s).round() / s;
    let (l, t) = (snap(r.cx() - side / 2.0), snap(r.cy() - side / 2.0));
    g.round(Rect::xywh(l, t, side, side), 6.0, Color::hex(0xFFFFFF));
    for y in 0..q.size {
        let mut x = 0;
        while x < q.size {
            let x0 = x;
            while x < q.size && q.get(x, y) {
                x += 1;
            }
            if x > x0 {
                g.fill(Rect::xywh(l + (x0 + 4) as f32 * m, t + (y + 4) as f32 * m, (x - x0) as f32 * m, m), Color::hex(0));
            }
            x += 1;
        }
    }
}

/// Small drawn previews for the picture pickers, in the current theme's colours: each shows what
/// its choice changes. Plain shapes, so they cost nothing and stay sharp at any DPI.
fn mini(g: &mut Gfx, kind: Mini, v: u32, r: Rect, t: &Theme, a: Color) {
    let ink = t.text.alpha(0.35);
    let card = t.text.alpha(0.10);
    g.round(r, 8.0, t.text.alpha(0.05));
    let i = r.inset(8.0, 8.0);
    let lines = |g: &mut Gfx, x: f32, y: f32, r: f32, n: usize, hi: usize| {
        for k in 0..n {
            let ly = y + k as f32 * 7.0;
            g.round(Rect::new(x, ly, r - (k % 2) as f32 * 10.0, ly + 3.0), 1.5, if k == hi { a } else { ink });
        }
    };
    // a screen frame for "where on the screen" pickers
    let screen = |g: &mut Gfx| {
        g.round_stroke(i, 3.0, ink, 1.0);
    };
    match kind {
        Mini::Window => match v {
            0 => {
                g.round(Rect::xywh(i.l, i.t, 18.0, 18.0), 3.0, a.alpha(0.7));
                lines(g, i.l + 24.0, i.t + 2.0, i.r, 3, 9);
                g.round(Rect::new(i.l, i.b - 6.0, i.r, i.b), 2.0, card);
                g.circle(i.cx(), i.b - 3.0, 2.5, a);
            }
            1 => {
                screen(g);
                let c = Rect::new(i.r - 36.0, i.b - 16.0, i.r - 3.0, i.b - 3.0);
                g.round(c, 3.0, t.text.alpha(0.22));
                g.round(Rect::xywh(c.l + 2.0, c.t + 2.0, 9.0, 9.0), 2.0, a);
            }
            _ => {
                g.round(Rect::xywh(i.l, i.t, i.h(), i.h()), 3.0, a.alpha(0.7));
                lines(g, i.l + i.h() + 8.0, i.t + 6.0, i.r, 3, 1);
            }
        },
        Mini::Lib => {
            let (cols, rows) = match v {
                0 => (3, 1),
                1 => (5, 2),
                _ => (0, 0),
            };
            if cols == 0 {
                for k in 0..4 {
                    let y = i.t + k as f32 * 9.0;
                    g.round(Rect::xywh(i.l, y, 7.0, 7.0), 1.5, a.alpha(0.7));
                    g.round(Rect::new(i.l + 11.0, y + 2.0, i.r - (k % 2) as f32 * 14.0, y + 5.0), 1.5, ink);
                }
            } else {
                let gap = 4.0;
                let s = ((i.w() - gap * (cols - 1) as f32) / cols as f32).min((i.h() - gap * (rows - 1) as f32) / rows as f32);
                for row in 0..rows {
                    for c in 0..cols {
                        g.round(Rect::xywh(i.l + c as f32 * (s + gap), i.t + row as f32 * (s + gap), s, s), 2.0, if (row + c) % 3 == 0 { a.alpha(0.7) } else { t.text.alpha(0.22) });
                    }
                }
            }
        }
        Mini::Style => {
            match v {
                1 => {
                    // glass: soft colour behind translucent panels with a bright top edge
                    g.circle(i.l + 14.0, i.t + 10.0, 14.0, a.alpha(0.35));
                    g.circle(i.r - 10.0, i.b - 4.0, 12.0, t.text.alpha(0.12));
                    let p = Rect::new(i.l + 4.0, i.t + 4.0, i.r - 4.0, i.b - 2.0);
                    g.round(p, 6.0, t.text.alpha(0.10));
                    g.line(p.l + 6.0, p.t + 0.5, p.r - 6.0, p.t + 0.5, t.text.alpha(0.5), 1.0);
                }
                2 => {
                    // cyber: grid and corner brackets
                    let mut x = r.l + 6.0;
                    while x < r.r {
                        g.line(x, r.t + 3.0, x, r.b - 3.0, a.alpha(0.14), 1.0);
                        x += 8.0;
                    }
                    let b = Rect::new(i.l + 6.0, i.t + 2.0, i.r - 6.0, i.b - 2.0);
                    for (x, y, dx, dy) in [(b.l, b.t, 1.0, 1.0), (b.r, b.t, -1.0, 1.0), (b.l, b.b, 1.0, -1.0), (b.r, b.b, -1.0, -1.0)] {
                        g.line(x, y, x + dx * 8.0, y, a, 1.5);
                        g.line(x, y, x, y + dy * 8.0, a, 1.5);
                    }
                }
                _ => {
                    g.round(Rect::new(i.l + 4.0, i.t + 4.0, i.r - 4.0, i.b - 2.0), 4.0, card);
                }
            }
            g.circle(i.cx(), i.cy() + 1.0, 6.0, a);
        }
        Mini::Corners => {
            // drawn with the option's own corner factor, not the window's (which is 0 for "Sharp")
            let own = std::mem::replace(&mut g.corners, v as f32 / 100.0);
            let p = Rect::new(i.l + 2.0, i.t, i.r - 2.0, i.b);
            g.round(p, 8.0, card);
            g.round_stroke(p, 8.0, ink, 1.0);
            g.round(Rect::new(p.l + 8.0, p.b - 14.0, p.l + 38.0, p.b - 5.0), 4.5, a);
            g.corners = own;
        }
        Mini::Bars => {
            const H: [f32; 7] = [0.45, 0.8, 1.0, 0.7, 0.55, 0.85, 0.4];
            let bw = i.w() / H.len() as f32;
            for (k, h) in H.iter().enumerate() {
                let b = Rect::new(i.l + k as f32 * bw + 1.0, i.b - i.h() * h, i.l + (k + 1) as f32 * bw - 1.0, i.b);
                match v {
                    1 => g.line(b.cx(), b.t, b.cx(), b.b, a, 2.0),
                    2 => {
                        let mut y = b.b;
                        while y - 3.0 >= b.t {
                            g.fill(Rect::new(b.l, y - 3.0, b.r, y), a);
                            y -= 4.5;
                        }
                    }
                    3 => {
                        g.fill(b, a.alpha(0.18));
                        g.fill(Rect::new(b.l, b.t, b.r, b.t + 2.5), a);
                    }
                    _ => g.round(b, 1.5, a),
                }
            }
        }
        Mini::Glow => {
            let (cx, cy, rad) = (r.cx(), r.cy(), 9.0);
            let amt = v as f32 / 100.0;
            for k in (1..=4).rev() {
                let kf = k as f32;
                g.circle(cx, cy, rad + kf * 3.0, a.alpha(0.08 * amt * (5.0 - kf) / 4.0 * 1.6));
            }
            g.circle(cx, cy, rad, a);
            g.icon(crate::gfx::Icon::Play, Rect::xywh(cx - 4.0, cy - 5.0, 10.0, 10.0), Color::hex(0x0B0C10));
        }
        Mini::HubMode => {
            screen(g);
            let w = [52.0, 30.0, 56.0][v.min(2) as usize];
            let p = Rect::xywh(i.cx() - w / 2.0, i.b - 14.0, w, 10.0);
            g.round(p, 5.0, t.text.alpha(0.25));
            g.circle(p.l + 5.0, p.cy(), 3.0, a);
            match v {
                1 => {
                    for k in 0..3 {
                        let x = p.l + 12.0 + k as f32 * 4.0;
                        g.line(x, p.b - 2.5, x, p.t + 2.5 + (k % 2) as f32 * 2.0, a, 1.5);
                    }
                }
                2 => {
                    for k in 0..3 {
                        g.circle(p.l + 20.0 + k as f32 * 9.0, p.cy(), if k == 1 { 2.5 } else { 1.8 }, t.text);
                    }
                    g.line(p.l + 4.0, p.b + 2.0, p.l + w * 0.55, p.b + 2.0, a, 1.0);
                }
                _ => g.round(Rect::new(p.l + 11.0, p.cy() - 1.5, p.r - 6.0, p.cy() + 1.5), 1.5, ink),
            }
        }
        Mini::HubPos => {
            screen(g);
            let y = if v == 1 { i.t + 4.0 } else { i.b - 12.0 };
            let p = Rect::xywh(i.cx() - 24.0, y, 48.0, 8.0);
            g.round(p, 4.0, a);
        }
        Mini::OvStyle => {
            // a dark "video" with the overlay in the corner
            g.round(r, 8.0, Color::hex(0x15171C));
            g.circle(r.r - 22.0, r.t + 16.0, 10.0, Color::hex(0x2A2E38));
            let base = Rect::new(r.l + 7.0, r.b - 20.0, r.l + 62.0, r.b - 6.0);
            let w = Color::hex(0xFFFFFF);
            match v {
                1 => {
                    g.fill(Rect::new(r.l + 1.0, r.b - 14.0, r.r - 1.0, r.b - 4.0), Color::hex(0x000000).alpha(0.7));
                    g.round(Rect::new(r.l + 8.0, r.b - 11.0, r.l + 50.0, r.b - 8.0), 1.5, w.alpha(0.8));
                }
                2 => {
                    g.round(Rect::new(base.l, base.t + 2.0, base.r, base.t + 5.0), 1.5, w.alpha(0.9));
                    g.round(Rect::new(base.l, base.t + 8.0, base.r - 18.0, base.t + 11.0), 1.5, w.alpha(0.5));
                }
                3 => {
                    g.circle(base.l + 7.0, base.cy(), 7.5, Color::hex(0x0A0A0A));
                    g.circle(base.l + 7.0, base.cy(), 2.5, a);
                    g.round(Rect::new(base.l + 18.0, base.cy() - 1.5, base.r, base.cy() + 1.5), 1.5, w.alpha(0.8));
                }
                4 => {
                    g.round(base, 4.0, w.alpha(0.16));
                    g.round_stroke(base, 4.0, w.alpha(0.45), 1.0);
                    g.round(Rect::xywh(base.l + 3.0, base.t + 3.0, 8.0, 8.0), 1.5, a);
                    g.round(Rect::new(base.l + 14.0, base.cy() - 1.5, base.r - 4.0, base.cy() + 1.5), 1.5, w.alpha(0.8));
                }
                _ => {
                    g.round(base, 3.0, Color::hex(0x000000).alpha(0.75));
                    g.round(Rect::xywh(base.l + 3.0, base.t + 3.0, 8.0, 8.0), 1.5, a);
                    g.round(Rect::new(base.l + 14.0, base.cy() - 1.5, base.r - 4.0, base.cy() + 1.5), 1.5, w.alpha(0.8));
                }
            }
        }
        Mini::OvPos => {
            screen(g);
            let (w, h) = (24.0, 9.0);
            let x = if v % 2 == 1 { i.r - w - 3.0 } else { i.l + 3.0 };
            let y = if v >= 2 { i.t + 3.0 } else { i.b - h - 3.0 };
            g.round(Rect::xywh(x, y, w, h), 2.5, a);
        }
    }
}

fn xy(lp: LPARAM, s: f32) -> (f32, f32) {
    (((lp & 0xFFFF) as i16) as f32 / s, (((lp >> 16) & 0xFFFF) as i16) as f32 / s)
}

unsafe extern "system" fn field_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let parent = GetParent(h);
    match msg {
        WM_KEYDOWN if wp == 0x0D || wp == VK_ESCAPE as usize => {
            PostMessageW(parent, WM_FIELD_DONE, (wp == 0x0D) as usize, h as isize);
            return 0;
        }
        WM_CHAR if wp == 0x0D || wp == 0x1B => return 0, // no beep
        WM_KILLFOCUS => {
            PostMessageW(parent, WM_FIELD_DONE, 1, h as isize);
        }
        _ => {}
    }
    CallWindowProcW(FIELD_PROC.load(Ordering::Acquire), h, msg, wp, lp)
}

unsafe extern "system" fn settings_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use crate::ui::with_app;
    let s = || GetDpiForWindow(h).max(96) as f32 / 96.0;
    match msg {
        WM_CLOSE => {
            // dropping the Settings destroys the window; destroying it here while the app is busy
            // would leave the app holding a dead HWND, so close a moment later instead
            if with_app(|a| a.settings = None).is_none() {
                SetTimer(h, T_CLOSE, RETRY_MS, std::ptr::null());
            }
            0
        }
        // one-shot retries for work that found the app busy; a posted message would spin the nested loop
        WM_TIMER => {
            KillTimer(h, wp);
            match wp {
                T_REPAINT | T_ANIM => {
                    InvalidateRect(h, std::ptr::null(), 0);
                }
                T_UNHOT => {
                    if with_app(|a| a.settings_move(-1.0, -1.0)).is_none() {
                        SetTimer(h, T_UNHOT, RETRY_MS, std::ptr::null());
                    }
                }
                T_CLOSE => {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
                _ => {}
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(h, &mut ps);
            let done = with_app(|a| a.settings_paint());
            EndPaint(h, &ps);
            if done.is_none() {
                SetTimer(h, T_REPAINT, RETRY_MS, std::ptr::null());
            }
            0
        }
        WM_CTLCOLOREDIT => crate::ui::edit_color(h, wp, lp),
        WM_SIZE => {
            let (w, hh) = ((lp & 0xFFFF) as u32, ((lp >> 16) & 0xFFFF) as u32);
            with_app(|a| {
                if let Some(st) = a.settings.as_mut() {
                    st.g.resize(w, hh);
                }
            });
            InvalidateRect(h, std::ptr::null(), 0);
            0
        }
        WM_GETMINMAXINFO => {
            // as wide as the page and a screen's height at most: a lower window scrolls
            let mut r = RECT { left: 0, top: 0, right: (W * s()) as i32, bottom: 0 };
            AdjustWindowRectExForDpi(&mut r, GetWindowLongPtrW(h, GWL_STYLE) as u32, 0, 0, GetDpiForWindow(h).max(96));
            (*(lp as *mut MINMAXINFO)).min_track = POINT { x: r.right - r.left, y: (360.0 * s()) as i32 };
            0
        }
        WM_MOUSEWHEEL => {
            let notches = (wp >> 16) as i16 as f32 / 120.0;
            with_app(|a| a.settings_scroll(-notches * 72.0));
            0
        }
        WM_LBUTTONUP => {
            with_app(|a| {
                if a.settings.as_mut().is_some_and(|st| st.grab.take().is_some()) {
                    ReleaseCapture();
                }
            });
            with_app(|a| a.settings_release());
            0
        }
        WM_DPICHANGED => {
            let dpi = (wp & 0xFFFF) as f32;
            with_app(|a| {
                if let Some(st) = a.settings.as_mut() {
                    st.g.set_dpi(dpi);
                }
            });
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp, s());
            KillTimer(h, T_UNHOT); // the mouse is back: a pending leave is stale
            let held = wp & 1 != 0; // the left button
            with_app(|a| {
                if let (false, Some(st)) = (held, a.settings.as_mut()) {
                    st.grab = None;
                }
                if !a.settings_bar(x, y, false) {
                    a.settings_move(x, y);
                }
            });
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            0
        }
        WM_MOUSELEAVE => {
            if with_app(|a| {
                a.settings_release();
                a.settings_move(-1.0, -1.0)
            }).is_none() {
                SetTimer(h, T_UNHOT, RETRY_MS, std::ptr::null()); // or the last row would stay highlighted
            }
            0
        }
        WM_SETCURSOR => {
            if (lp & 0xFFFF) == 1 && with_app(|a| a.settings.as_ref().is_some_and(|st| st.hot.is_some())).unwrap_or(false) {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND as *const u16));
                return 1;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = xy(lp, s());
            if with_app(|a| a.settings_bar(x, y, true)).unwrap_or(false) {
                return 0;
            }
            if let Some(cmd) = with_app(|a| a.settings_click(x, y)).flatten() {
                crate::ui::run_command(cmd);
                with_app(|a| {
                    a.settings_release(); // a dialog took the button-up message
                    a.settings_refresh()
                });
            }
            0
        }
        WM_KEYDOWN if wp == VK_ESCAPE as usize => {
            PostMessageW(h, WM_CLOSE, 0, 0);
            0
        }
        WM_FIELD_DONE => {
            // shortcut: dropped when the app is busy (a dialog is open); the box then closes at the next click
            with_app(|a| a.settings_field_end(wp == 1, lp as HWND));
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
