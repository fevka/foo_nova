//! Nova application state, input and foobar2000 event handling.
//! Everything runs on the main thread; painting lives in draw.rs.

use crate::fb::{self, Bits, BitsKind, PfcStr, Playback, Playlists, Ptr, Script, Spectrum};
use crate::gfx::{Color, Com, Gfx, Rect};
use crate::img;
pub use crate::theme::Theme;
use crate::win::*;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};

pub const TOP: f32 = 56.0;
/// Width of the minimise / maximise / close group at the right of the top bar.
pub const CAPTION_W: f32 = 128.0;
pub const BOTTOM: f32 = 96.0;
pub const HEADER_H: f32 = 76.0;
pub const ROW_H: f32 = 30.0;
pub const GROUP_GAP: f32 = 10.0;
pub const TILE: f32 = 176.0;
pub const TILE_TEXT: f32 = 48.0;
pub const TILE_GAP: f32 = 22.0;
pub const TIMER_ID: usize = 1;
pub const LYRIC_H: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Playlist,
    Library,
    Visual,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    None,
    Menu,
    ViewTab(View),
    PlTab(usize),
    NewPl,
    Theme,
    WinMin,
    WinMax,
    WinClose,
    Prev,
    Play,
    Next,
    Stop,
    Order,
    Seek,
    Volume,
    Mute,
    Spectrum,
    Line(usize),
    Album(usize),
    Scrollbar,
    LibSetup,
    Cover,
    ModeFull,
    LibMode(u32),
    VisMode(u32),
    LibBack,
    AlbumPlay,
    AlbumTrack(usize),
    Eq,
    Device,
    PopItem(usize),
}
impl Hit {
    pub fn clickable(self) -> bool {
        !matches!(self, Hit::None | Hit::Line(_) | Hit::Album(_) | Hit::Scrollbar)
    }
}

pub const POP_ROW: f32 = 30.0;
pub const POP_SEP: f32 = 9.0;

#[derive(Clone, Copy, PartialEq)]
pub enum PopKind {
    Order,
    Device,
    Playlists,
}

pub struct Pop {
    pub kind: PopKind,
    /// (label, checked); an empty label is a separator
    pub items: Vec<(String, bool)>,
    pub devs: Vec<(crate::Guid, crate::Guid)>,
    pub rect: Rect,
}
impl Pop {
    /// Row rect of item `i`.
    pub fn row(&self, i: usize) -> Rect {
        let y = self.rect.t + 6.0 + self.items[..i].iter().map(|(s, _)| if s.is_empty() { POP_SEP } else { POP_ROW }).sum::<f32>();
        Rect::new(self.rect.l + 6.0, y, self.rect.r - 6.0, y + if self.items[i].0.is_empty() { POP_SEP } else { POP_ROW })
    }
    pub fn item_at(&self, y: f32) -> Option<usize> {
        (0..self.items.len()).find(|&i| !self.items[i].0.is_empty() && { let r = self.row(i); y >= r.t && y < r.b })
    }
}

pub enum Popup {
    MainMenu(i32, i32),
    RowMenu(i32, i32),
    ThemeMenu(i32, i32),
    TabMenu(i32, i32, usize),
    /// Library right-click: album index, and the track on the album page.
    LibMenu(i32, i32, usize, Option<usize>),
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Seek,
    Volume,
    Scroll(f32),
}

/// Window layouts: the full player, a small always-on-top player, and a full-screen "10-foot" view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Full,
    Mini,
    Tv,
}
pub const MINI_W: f32 = 440.0;
pub const MINI_H: f32 = 148.0;

/// Look of the web overlay (Ayarlar > Overlay); sent to the page inside /api/player so OBS updates live.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Overlay {
    pub style: u32, // 0 kart, 1 alt bant, 2 minimal, 3 vinil, 4 cam
    pub pos: u32,   // 0 sol alt, 1 sağ alt, 2 sol üst, 3 sağ üst
    pub cover: bool,
    pub progress: bool,
    pub album: bool,
    pub time: bool,
    pub hide: u32,  // seconds after a track change; 0 = stays
    pub scale: u32, // percent
}
impl Default for Overlay {
    fn default() -> Self {
        Overlay { style: 0, pos: 0, cover: true, progress: true, album: true, time: false, hide: 0, scale: 100 }
    }
}
pub const OV_STYLES: [&str; 5] = ["card", "bar", "minimal", "vinyl", "glass"];
const OV_POS: [&str; 4] = ["bl", "br", "tl", "tr"];
impl Overlay {
    /// Compact cfg form: style,pos,cover,progress,album,time,hide,scale
    pub fn save(&self) -> String {
        format!("{},{},{},{},{},{},{},{}", self.style, self.pos, self.cover as u8, self.progress as u8, self.album as u8, self.time as u8, self.hide, self.scale)
    }
    pub fn parse(s: &str) -> Overlay {
        let v: Vec<u32> = s.split(',').map(|x| x.trim().parse().unwrap_or(u32::MAX)).collect();
        let d = Overlay::default();
        let g = |i: usize, def: u32| v.get(i).copied().filter(|x| *x != u32::MAX).unwrap_or(def);
        Overlay {
            style: g(0, d.style).min(4),
            pos: g(1, d.pos).min(3),
            cover: g(2, 1) == 1,
            progress: g(3, 1) == 1,
            album: g(4, 1) == 1,
            time: g(5, 0) == 1,
            hide: g(6, 0).min(600),
            scale: g(7, 100).clamp(50, 200),
        }
    }
    pub fn json(&self) -> String {
        format!(
            "{{\"style\":\"{}\",\"pos\":\"{}\",\"cover\":{},\"progress\":{},\"album\":{},\"time\":{},\"hide\":{},\"scale\":{}}}",
            OV_STYLES[self.style as usize], OV_POS[self.pos as usize], self.cover as u8, self.progress as u8, self.album as u8, self.time as u8, self.hide, self.scale
        )
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::Overlay;
    #[test]
    fn overlay_cfg_roundtrip() {
        let o = Overlay { style: 4, pos: 3, cover: false, progress: true, album: false, time: true, hide: 20, scale: 125 };
        assert_eq!(Overlay::parse(&o.save()), o);
        assert_eq!(Overlay::parse(""), Overlay::default());
        assert_eq!(Overlay::parse("9,9,1,1,1,1,9999,5").style, 4);
        assert!(o.json().contains("\"style\":\"glass\",\"pos\":\"tr\""));
    }
}

#[derive(Default, Clone)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub year: String,
    pub tech: String,
    pub length: f64,
    pub path: String,
    pub valid: bool,
}

pub struct PlRow {
    pub handle: Ptr,
    pub index: usize,
    pub selected: bool,
    pub key: String,
    pub album_artist: String,
    pub album: String,
    pub year: String,
    pub track: String,
    pub title: String,
    pub artist: String,
    pub length: String,
    pub secs: f64,
    pub path: String,
}

pub struct Group {
    pub first: usize, // index into rows
    pub count: usize,
    pub secs: f64,
}

#[derive(Clone, Copy)]
pub enum LineKind {
    Header(usize), // group
    Row(usize),    // row
}
pub struct Line {
    pub kind: LineKind,
    pub y: f32,
    pub h: f32,
}

#[derive(Default)]
pub struct PlView {
    pub dirty: bool,
    pub playlist: usize,
    pub rows: Vec<PlRow>,
    pub groups: Vec<Group>,
    pub lines: Vec<Line>,
    pub height: f32,
    pub scroll: f32,
    pub anchor: Option<usize>,
    pub focus: usize,
    pub tabs: Vec<(String, Rect)>,
    pub playing_row: Option<usize>,
}

pub struct Album {
    pub artist: String,
    pub title: String,
    pub year: String,
    pub path: String,
    pub tracks: Vec<(String, Ptr)>,
}

#[derive(Default)]
pub struct LibView {
    pub built: bool,
    pub albums: Vec<Album>,
    pub visible: Vec<usize>,
    pub scroll: f32,
    pub item_count: usize,
    /// Album page: the open album, its rows (number, title, length, path) and the grid's scroll to go back to.
    pub open: Option<usize>,
    pub rows: Vec<(String, String, String, String)>,
    pub back_scroll: f32,
}

pub const ALBUM_HEAD: f32 = 196.0;
pub const ALBUM_ROW: f32 = 36.0;

#[derive(Default)]
pub struct Lyrics {
    pub path: String,
    pub synced: bool,
    pub lines: Vec<(f64, String)>,
    pub current: Option<usize>,
}

struct CoverSlot {
    bmp: Option<Com>,
    pending: bool,
    used: u64,
}

pub struct App {
    pub hwnd: HWND,
    pub g: Gfx,
    pub w: f32,
    pub h: f32,
    pub dark: bool,
    pub accent: Color,
    pub pb: Option<Playback>,
    pub pls: Option<Playlists>,
    row_tf: Option<Script>,
    np_tf: Option<Script>,
    lib_tf: Option<Script>,
    pub np: NowPlaying,
    pub playing: bool,
    pub paused: bool,
    pub pos: f64,
    pub vol_db: f32,
    covers: HashMap<(String, u32), CoverSlot>,
    tick: u64,
    jobs: Sender<img::Job>,
    done: Receiver<img::Done>,
    pub pl: PlView,
    pub lib: LibView,
    pub view: View,
    pub lyrics: Lyrics,
    pub(crate) spec: Option<Spectrum>,
    pub vis: crate::vis::Vis,
    pub lib_mode: u32, // 0 large grid, 1 small grid, 2 list
    pub web_on: bool,
    pub bars: Vec<f32>,
    pub show_spectrum: bool,
    spec_ref: f32,
    timer: bool,
    pub hover: Hit,
    drag: Drag,
    pub seek_preview: Option<f64>,
    pub search: String,
    pub edit: HWND,
    edit_font: HGDIOBJ,
    pub edit_brush: HGDIOBJ,
    pub status: String,
    pub order_name: String,
    /// Nova-drawn list popover above a bottom-bar button (playback order, output device).
    pub pop: Option<Pop>,
    pub full_redraw: bool,
    last_click: (u64, Hit),
    pub theme: Theme,
    pub theme_name: String,
    pub cover_accent: Color,
    pub lang: String, // auto, en, tr or a .lang file
    pub mode: Mode,
    restore: Option<(RECT, bool)>, // full-mode window rect + maximized, while in Mini/Tv
    pub tf_cache: HashMap<String, Script>,
    pub req_last: HashMap<String, u64>,
    pub requests_on: bool,
    pub safe_mode: bool,
    pub web_lan: bool,
    pub web_key: String,
    pub web_port: u16,
    pub np_format: String,
    pub hub: Option<Box<crate::hub::Hub>>,
    pub hub_on: bool,
    pub hub_pop: bool,
    pub hub_fullscreen_hide: bool,
    pub hub_style: u32, // 0 tema, 1 cam (acrylic), 2 siyah, 3 beyaz
    pub hub_size: u32,  // 0 S, 1 M, 2 L
    pub hub_layer: u32, // 0 always on top, 1 normal, 2 below other windows
    pub hub_mode: u32,  // 0 Ada, 1 Kompakt, 2 Kontrol
    pub hub_align: u32, // 0 left, 1 centre, 2 right
    pub close_min: bool, // hub on: X minimises instead of quitting
    pub lyrics_online: bool, // fetch missing lyrics from LRCLIB
    pub hub_top: bool,  // false: above the taskbar (default), true: hangs from the top edge
    pub ov: Overlay,
    pub req_cooldown_s: u64,
    pub settings: Option<Box<crate::settings::Settings>>,
    pub theme_image: Option<String>, // "file:<path>" of the theme's background picture
    pub rename: Option<(usize, HWND)>, // playlist being renamed + its inline edit
    pub np_dir: String,       // folder for nowplaying.json; empty = off
    pub np_file_last: String, // last written content, to skip identical writes
}

pub const SPEC_BARS: usize = 40;

impl App {
    pub fn new(hwnd: HWND, g: Gfx) -> App {
        let (jobs, done) = img::start(hwnd);
        let mut a = App {
            hwnd,
            g,
            w: 0.0,
            h: 0.0,
            dark: true,
            accent: Color::hex(0xA77BFF), // logo violet until a cover gives its own colour
            pb: Playback::get(),
            pls: Playlists::get(),
            row_tf: Script::compile(
                "$if2(%album artist%,[%artist%])\t$if2(%album%,$directory(%path%))\t[%date%]\t$if($greater(%totaldiscs%,1),%discnumber%.)[$num(%tracknumber%,2)]\t$if2(%title%,%filename%)\t[%artist%]\t%length%\t%length_seconds_fp%\t%path%",
            ),
            np_tf: Script::compile(
                "$if2(%title%,%filename%)\t[%artist%]\t$if2(%album%,$directory(%path%))\t$if2(%album artist%,[%artist%])\t[%date%]\t[%codec%]\t[%__bitspersample%]\t[%samplerate%]\t[%bitrate%]\t[%channels%]\t[%length_seconds_fp%]\t%path%\t[%lyrics%][%unsyncedlyrics%]",
            ),
            lib_tf: Script::compile(
                "$if2(%album artist%,[%artist%])\t$if2(%album%,$directory(%path%))\t[%date%]\t$num(%discnumber%,2)$num(%tracknumber%,3)%path%\t%path%",
            ),
            np: NowPlaying::default(),
            playing: false,
            paused: false,
            pos: 0.0,
            vol_db: 0.0,
            covers: HashMap::new(),
            tick: 0,
            jobs,
            done,
            pl: PlView { dirty: true, ..Default::default() },
            lib: LibView::default(),
            view: View::Playlist,
            lyrics: Lyrics::default(),
            spec: None,
            vis: crate::vis::Vis::default(),
            lib_mode: 0,
            web_on: false,
            bars: vec![0.0; SPEC_BARS],
            show_spectrum: true,
            spec_ref: -200.0,
            timer: false,
            hover: Hit::None,
            drag: Drag::None,
            seek_preview: None,
            search: String::new(),
            edit: std::ptr::null_mut(),
            edit_font: std::ptr::null_mut(),
            edit_brush: std::ptr::null_mut(),
            status: String::new(),
            order_name: String::new(),
            pop: None,
            full_redraw: true,
            last_click: (0, Hit::None),
            theme: crate::theme::builtins()[0].1,
            theme_name: crate::theme::DEFAULT.into(),
            cover_accent: Color::hex(0xA77BFF),
            lang: "auto".into(),
            mode: Mode::Full,
            restore: None,
            tf_cache: HashMap::new(),
            req_last: HashMap::new(),
            requests_on: false,
            safe_mode: false,
            web_lan: false,
            web_key: String::new(),
            web_port: 8880,
            np_format: "[%artist% - ]$if2(%title%,%filename%)".into(),
            hub: None,
            hub_on: false,
            hub_pop: true,
            hub_fullscreen_hide: true,
            hub_style: 0,
            hub_size: 1,
            hub_top: false,
            hub_layer: 2,
            hub_mode: 0,
            hub_align: 1,
            close_min: true,
            lyrics_online: true,
            ov: Overlay::default(),
            req_cooldown_s: 120,
            settings: None,
            theme_image: None,
            rename: None,
            np_dir: String::new(),
            np_file_last: String::new(),
        };
        a.load_config();
        crate::lang::set(&a.lang);
        a.set_theme(&a.theme_name.clone());
        a.refresh_all();
        a
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }
    pub fn set_theme(&mut self, name: &str) {
        self.theme = crate::theme::find(name);
        self.theme_name = name.to_string();
        self.theme_image = crate::theme::image_of(name).map(|p| format!("file:{}", p.display()));
        self.dark = self.theme.dark;
        self.accent = self.theme.accent.unwrap_or(self.cover_accent);
    }

    /// Pushes the current state to web clients and the stream files.
    pub fn publish_web(&mut self) {
        let playing = self.pb.as_ref().is_some_and(|p| p.is_playing());
        let mut line = PfcStr::new();
        if playing {
            let spec = self.np_format.clone();
            let pb = self.pb.as_ref().map(|p| p as *const Playback);
            if let (Some(pb), Some(tf)) = (pb, self.script(&spec)) {
                unsafe { (*pb).format(tf, &mut line) };
            }
        }
        crate::web::publish(&self.np.path, if playing { line.as_str() } else { "" });
    }
    pub fn side_w(&self) -> f32 {
        (self.w * 0.28).clamp(280.0, 420.0)
    }

    // ---------- layout ----------
    pub fn side(&self) -> Rect {
        Rect::new(0.0, TOP, self.side_w(), self.h - BOTTOM)
    }
    pub fn main(&self) -> Rect {
        Rect::new(self.side_w(), TOP, self.w, self.h - BOTTOM)
    }
    pub fn list(&self) -> Rect {
        let m = self.main();
        Rect::new(m.l + 8.0, m.t + 48.0, m.r - 14.0, m.b)
    }
    pub fn scrollbar(&self) -> Rect {
        let l = self.list();
        Rect::new(l.r + 3.0, l.t + 4.0, l.r + 9.0, l.b - 4.0)
    }
    pub fn cover_rect(&self) -> Rect {
        let s = self.side();
        let size = (s.w() - 48.0).min((s.h() - 150.0) * 0.5).max(80.0);
        Rect::xywh(s.l + (s.w() - size) / 2.0, s.t + 20.0, size, size)
    }
    pub fn info_rect(&self) -> Rect {
        let c = self.cover_rect();
        let s = self.side();
        Rect::new(s.l + 24.0, c.b + 14.0, s.r - 24.0, c.b + 118.0)
    }
    pub fn lyrics_rect(&self) -> Rect {
        let s = self.side();
        let i = self.info_rect();
        Rect::new(s.l + 16.0, i.b + 4.0, s.r - 16.0, s.b - 12.0)
    }
    pub fn bottom(&self) -> Rect {
        Rect::new(0.0, self.h - BOTTOM, self.w, self.h)
    }
    pub fn controls_cx(&self) -> f32 {
        let s = self.side_w();
        (s + (self.w - s - 220.0) / 2.0).max(s + 200.0)
    }
    pub fn ctrl_y(&self) -> f32 {
        self.h - BOTTOM + 34.0
    }
    pub fn btn(&self, hit: Hit) -> Rect {
        match self.mode {
            Mode::Mini => {
                let (x0, x1) = (self.h + 18.0, self.w - 16.0);
                let (cx, cy) = ((x0 + x1) / 2.0, self.h - 50.0);
                return match hit {
                    Hit::Prev => Rect::xywh(cx - 66.0, cy - 16.0, 32.0, 32.0),
                    Hit::Play => Rect::xywh(cx - 21.0, cy - 21.0, 42.0, 42.0),
                    Hit::Next => Rect::xywh(cx + 34.0, cy - 16.0, 32.0, 32.0),
                    Hit::ModeFull => Rect::xywh(self.w - 34.0, 8.0, 26.0, 26.0),
                    _ => Rect::default(),
                };
            }
            Mode::Tv => return if hit == Hit::ModeFull { Rect::xywh(self.w - 60.0, 22.0, 38.0, 38.0) } else { Rect::default() },
            Mode::Full => {}
        }
        let (cx, cy) = (self.controls_cx(), self.ctrl_y());
        match hit {
            Hit::Prev => Rect::xywh(cx - 74.0, cy - 18.0, 36.0, 36.0),
            Hit::Play => Rect::xywh(cx - 24.0, cy - 24.0, 48.0, 48.0),
            Hit::Next => Rect::xywh(cx + 38.0, cy - 18.0, 36.0, 36.0),
            Hit::Stop => Rect::xywh(cx + 88.0, cy - 15.0, 30.0, 30.0),
            Hit::Order => Rect::xywh((cx - 214.0).max(self.side_w() + 12.0), cy - 14.0, 104.0, 28.0),
            Hit::Mute => Rect::xywh(self.w - 196.0, cy - 14.0, 28.0, 28.0),
            Hit::Device => Rect::xywh(self.w - 236.0, cy - 14.0, 28.0, 28.0),
            Hit::Eq => Rect::xywh(self.w - 270.0, cy - 14.0, 28.0, 28.0),
            Hit::Volume => Rect::new(self.w - 164.0, cy - 10.0, self.w - 28.0, cy + 10.0),
            Hit::Menu => Rect::xywh(14.0, 12.0, 34.0, 34.0),
            Hit::Theme => Rect::xywh(self.w - 50.0 - CAPTION_W, 12.0, 34.0, 34.0),
            // window buttons: the Windows title bar is folded into the top bar
            Hit::WinMin => Rect::xywh(self.w - CAPTION_W + 4.0, 11.0, 36.0, 36.0),
            Hit::WinMax => Rect::xywh(self.w - CAPTION_W + 44.0, 11.0, 36.0, 36.0),
            Hit::WinClose => Rect::xywh(self.w - CAPTION_W + 84.0, 11.0, 36.0, 36.0),
            Hit::ViewTab(View::Playlist) => Rect::xywh(62.0, 13.0, 124.0, 32.0),
            Hit::ViewTab(View::Library) => Rect::xywh(190.0, 13.0, 110.0, 32.0),
            Hit::ViewTab(View::Visual) => Rect::xywh(304.0, 13.0, 100.0, 32.0),
            Hit::LibMode(i) => self.lib_mode_rect(i),
            Hit::VisMode(i) => self.vis_chip(i),
            _ => Rect::default(),
        }
    }
    pub fn seek_rect(&self) -> Rect {
        match self.mode {
            Mode::Mini => return Rect::new(self.h + 18.0, self.h - 18.0, self.w - 16.0, self.h - 10.0),
            Mode::Tv => return Rect::new(self.w * 0.08, self.h * 0.9 - 3.0, self.w * 0.92, self.h * 0.9 + 3.0),
            Mode::Full => {}
        }
        let s = self.side_w();
        Rect::new(s + 64.0, self.h - 26.0, self.w - 84.0, self.h - 14.0)
    }
    pub fn spectrum_rect(&self) -> Rect {
        Rect::new(20.0, self.h - BOTTOM + 16.0, self.side_w() - 20.0, self.h - 16.0)
    }
    pub fn search_rect(&self) -> Rect {
        Rect::new((self.w - 330.0 - CAPTION_W).max(420.0), 12.0, self.w - 62.0 - CAPTION_W, 46.0)
    }

    // ---------- invalidation ----------
    pub fn invalidate(&self, r: Rect) {
        if self.mode != Mode::Full {
            return self.invalidate_all(); // small (Mini) or rarely updated (Tv): repaint everything
        }
        let s = self.g.scale();
        let rc = RECT {
            left: (r.l * s).floor() as i32 - 1,
            top: (r.t * s).floor() as i32 - 1,
            right: (r.r * s).ceil() as i32 + 1,
            bottom: (r.b * s).ceil() as i32 + 1,
        };
        unsafe { InvalidateRect(self.hwnd, &rc, 0) };
    }
    pub fn invalidate_all(&self) {
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }

    // ---------- foobar events ----------
    pub fn on_events(&mut self, flags: u32) {
        use crate::ui::ev::*;
        if flags & (NEW_TRACK | EDITED | DYN) != 0 {
            self.refresh_now_playing();
        }
        if flags & (NEW_TRACK | STOP | PAUSE) != 0 {
            self.refresh_state();
            self.pl.dirty = true; // playing marker moved
        }
        if flags & SEEK != 0 {
            self.pos = self.pb.as_ref().map_or(0.0, |p| p.position());
            self.update_lyric_line(true);
            self.invalidate(self.bottom());
        }
        if flags & VOLUME != 0 {
            self.vol_db = self.pb.as_ref().map_or(0.0, |p| p.volume());
            self.invalidate(self.bottom());
        }
        if flags & PLAYLIST != 0 {
            self.pl.dirty = true;
            let o = self.pls.as_ref().map(|p| p.order_name(p.order())).unwrap_or_default();
            if o != self.order_name {
                self.order_name = o;
                self.invalidate(self.bottom());
            }
            self.invalidate(self.main());
        }
        if flags & NEW_TRACK != 0 && self.safe_mode && self.no_stream_tag() {
            if let Some(pb) = &self.pb {
                pb.start(fb::CMD_NEXT); // streamer safe mode: tracks tagged NOSTREAM are skipped
            }
        }
        if flags & (NEW_TRACK | STOP | PAUSE | SEEK | VOLUME | EDITED | DYN | PLAYLIST) != 0 {
            self.publish_web();
        }
        self.hub_events(flags);
        self.np_file_update();
    }

    fn no_stream_tag(&mut self) -> bool {
        let pb = self.pb.as_ref().map(|p| p as *const Playback);
        let mut s = PfcStr::new();
        if let (Some(pb), Some(tf)) = (pb, self.script("[%nostream%]")) {
            unsafe { (*pb).format(tf, &mut s) };
        }
        !s.as_str().is_empty()
    }

    fn refresh_all(&mut self) {
        self.vol_db = self.pb.as_ref().map_or(0.0, |p| p.volume());
        self.order_name = self.pls.as_ref().map(|p| p.order_name(p.order())).unwrap_or_default();
        self.refresh_now_playing();
        self.refresh_state();
    }

    fn refresh_state(&mut self) {
        let (playing, paused) = self.pb.as_ref().map_or((false, false), |p| (p.is_playing(), p.is_paused()));
        self.playing = playing;
        self.paused = paused;
        self.pos = if playing { self.pb.as_ref().map_or(0.0, |p| p.position()) } else { 0.0 };
        if !playing {
            self.bars.iter_mut().for_each(|b| *b = 0.0);
            self.vis.clear();
        }
        self.update_timer();
        self.invalidate(self.bottom());
    }

    pub fn update_timer(&mut self) {
        let want = self.playing && !self.paused && !unsafe { IsIconic(self.hwnd) != 0 };
        if want != self.timer {
            self.timer = want;
            unsafe {
                if want {
                    SetTimer(self.hwnd, TIMER_ID, 33, std::ptr::null());
                } else {
                    KillTimer(self.hwnd, TIMER_ID);
                }
            }
        }
    }

    fn refresh_now_playing(&mut self) {
        let (Some(pb), Some(tf)) = (&self.pb, &self.np_tf) else { return };
        let mut s = PfcStr::new();
        if !pb.format(tf, &mut s) || !pb.is_playing() {
            return; // keep showing the last track after stop
        }
        let f: Vec<&str> = s.as_str().splitn(13, '\t').collect();
        let get = |i: usize| f.get(i).copied().unwrap_or("").to_string();
        let mut tech = Vec::new();
        if !get(5).is_empty() {
            tech.push(get(5));
        }
        if !get(6).is_empty() {
            tech.push(format!("{}-bit", get(6)));
        }
        if let Ok(sr) = get(7).parse::<f32>() {
            tech.push(format!("{} kHz", (sr / 100.0).round() / 10.0));
        }
        if !get(8).is_empty() {
            tech.push(format!("{} kbps", get(8)));
        }
        let np = NowPlaying {
            title: get(0),
            artist: get(1),
            album: get(2),
            album_artist: get(3),
            year: get(4),
            tech: tech.join(" · "),
            length: get(10).parse().unwrap_or(0.0),
            path: fb::track_path(&pb.now_playing().unwrap_or(Ptr::null())),
            valid: true,
        };
        let changed = np.path != self.np.path;
        let tag_lyrics = get(12);
        self.np = np;
        if changed || self.lyrics.path != self.np.path {
            self.load_lyrics(&tag_lyrics);
        }
        let title = if self.np.artist.is_empty() {
            format!("{}  ·  foobar2000", self.np.title)
        } else {
            format!("{} — {}  ·  foobar2000", self.np.title, self.np.artist)
        };
        let t = crate::gfx::utf16(&(title + "\0"));
        unsafe { SetWindowTextW(self.hwnd, t.as_ptr()) };
        // accent comes with the big cover
        let path = self.np.path.clone();
        let px = self.cover_px(self.cover_rect().w());
        self.request_cover(&path, &path, px, true);
        self.request_cover(&path, &path, 8, false);
        self.invalidate_all();
    }

    // ---------- covers ----------
    /// Pixel bucket for a DIP size, so nearby sizes share one decode.
    pub fn cover_px(&self, dips: f32) -> u32 {
        let px = (dips * self.g.scale()).ceil() as u32;
        [64u32, 128, 192, 256, 384, 512, 768, 1024].into_iter().find(|&b| b >= px).unwrap_or(1024)
    }
    pub(crate) fn request_cover_pub(&mut self, key: &str, path: &str, size: u32) {
        self.request_cover(key, path, size, false);
    }
    fn request_cover(&mut self, key: &str, path: &str, size: u32, accent: bool) {
        if path.is_empty() {
            return;
        }
        let k = (key.to_string(), size);
        if self.covers.contains_key(&k) {
            return;
        }
        self.covers.insert(k, CoverSlot { bmp: None, pending: true, used: self.tick });
        let _ = self.jobs.send(img::Job { key: key.to_string(), path: path.to_string(), size, accent });
    }
    /// Cached cover bitmap; schedules a decode if missing.
    pub fn cover(&mut self, key: &str, path: &str, size: u32) -> Option<Com> {
        self.tick += 1;
        let k = (key.to_string(), size);
        if let Some(s) = self.covers.get_mut(&k) {
            s.used = self.tick;
            return s.bmp.clone();
        }
        self.request_cover(key, path, size, false);
        None
    }
    pub fn on_covers_ready(&mut self) {
        let mut any = false;
        while let Ok(d) = self.done.try_recv() {
            if d.key.starts_with(crate::hub::COVER_KEY) {
                self.covers.remove(&(d.key.clone(), d.size));
                self.hub_take_cover(&d.key, d.img.map(|i| (i.w, i.h, i.px)));
                continue;
            }
            any = true;
            let bmp = d.img.as_ref().and_then(|i| self.g.bitmap(i.w, i.h, &i.px));
            if let Some(a) = d.img.as_ref().and_then(|i| i.accent) {
                if d.key == self.np.path {
                    self.cover_accent = Color { r: a[0], g: a[1], b: a[2], a: 1.0 };
                    self.accent = self.theme.accent.unwrap_or(self.cover_accent);
                    self.publish_web(); // overlays follow the cover colour
                }
            }
            if let Some(s) = self.covers.get_mut(&(d.key, d.size)) {
                s.bmp = bmp;
                s.pending = false;
            }
        }
        if any {
            self.evict_covers();
            self.invalidate_all();
        }
    }
    fn evict_covers(&mut self) {
        const MAX: usize = 400;
        if self.covers.len() <= MAX {
            return;
        }
        let mut v: Vec<_> = self.covers.iter().filter(|(_, s)| !s.pending).map(|(k, s)| (s.used, k.clone())).collect();
        v.sort_by_key(|(u, _)| *u);
        for (_, k) in v.into_iter().take(self.covers.len() - MAX) {
            self.covers.remove(&k);
        }
    }
    pub fn device_lost(&mut self) {
        self.covers.clear();
        self.full_redraw = true;
        self.invalidate_all();
    }

    // ---------- playlist model ----------
    pub fn rebuild_playlist(&mut self) {
        let Some(pls) = &self.pls else { return };
        self.pl.dirty = false;
        let active = pls.active();
        if active != self.pl.playlist {
            self.pl.scroll = 0.0;
            self.pl.anchor = None;
        }
        self.pl.playlist = active;
        self.pl.tabs = (0..pls.count()).map(|i| (pls.name(i), Rect::default())).collect();
        let playing = pls.playing_location().filter(|(p, _)| *p == active).map(|(_, i)| i);
        let items = if active < pls.count() { pls.items(active) } else { Vec::new() };
        self.pl.focus = pls.focus(active);
        let mut s = PfcStr::new();
        let needle = self.search.to_lowercase();
        let mut rows = Vec::with_capacity(items.len());
        for (index, it) in items.into_iter().enumerate() {
            if let Some(tf) = &self.row_tf {
                tf.format(&it.handle, &mut s);
            }
            let f: Vec<&str> = s.as_str().splitn(9, '\t').collect();
            let get = |i: usize| f.get(i).copied().unwrap_or("").to_string();
            let row = PlRow {
                handle: it.handle,
                index,
                selected: it.selected,
                key: format!("{}\u{1}{}", get(0).to_lowercase(), get(1).to_lowercase()),
                album_artist: get(0),
                album: get(1),
                year: get(2),
                track: get(3),
                title: get(4),
                artist: get(5),
                length: get(6),
                secs: get(7).parse().unwrap_or(0.0),
                path: get(8).strip_prefix("file://").map(str::to_string).unwrap_or(get(8)),
            };
            if !needle.is_empty()
                && ![&row.title, &row.artist, &row.album, &row.album_artist]
                    .iter()
                    .any(|t| t.to_lowercase().contains(&needle))
            {
                continue;
            }
            rows.push(row);
        }
        self.pl.playing_row = playing.and_then(|i| rows.iter().position(|r| r.index == i));
        // groups and lines
        let mut groups: Vec<Group> = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            match groups.last_mut() {
                Some(g) if rows[g.first].key == r.key => {
                    g.count += 1;
                    g.secs += r.secs;
                }
                _ => groups.push(Group { first: i, count: 1, secs: r.secs }),
            }
        }
        let mut lines = Vec::with_capacity(rows.len() + groups.len());
        let mut y = 0.0;
        for (gi, g) in groups.iter().enumerate() {
            if gi > 0 {
                y += GROUP_GAP;
            }
            lines.push(Line { kind: LineKind::Header(gi), y, h: HEADER_H });
            y += HEADER_H;
            for r in g.first..g.first + g.count {
                lines.push(Line { kind: LineKind::Row(r), y, h: ROW_H });
                y += ROW_H;
            }
        }
        self.pl.rows = rows;
        self.pl.groups = groups;
        self.pl.lines = lines;
        self.pl.height = y + 24.0;
        self.clamp_scroll();
    }

    pub fn content_h(&self) -> f32 {
        match self.view {
            View::Playlist => self.pl.height,
            View::Library if self.lib.open.is_some() => ALBUM_HEAD + self.lib.rows.len() as f32 * ALBUM_ROW + 16.0,
            View::Library => self.lib_rows() as f32 * self.lib_row_h() + self.lib_geom().2,
            View::Visual => 0.0,
        }
    }
    pub fn scroll(&self) -> f32 {
        match self.view {
            View::Playlist => self.pl.scroll,
            View::Library => self.lib.scroll,
            View::Visual => 0.0,
        }
    }
    fn set_scroll(&mut self, v: f32) {
        let max = (self.content_h() - self.list().h()).max(0.0);
        let v = v.clamp(0.0, max);
        match self.view {
            View::Playlist => self.pl.scroll = v,
            View::Library => self.lib.scroll = v,
            View::Visual => {}
        }
    }
    fn clamp_scroll(&mut self) {
        self.set_scroll(self.scroll());
    }

    /// Line index under a y (list coordinates already offset by scroll).
    fn line_at(&self, y: f32) -> Option<usize> {
        let lines = &self.pl.lines;
        let i = lines.partition_point(|l| l.y + l.h <= y);
        lines.get(i).filter(|l| y >= l.y).map(|_| i)
    }

    pub fn ensure_row_visible(&mut self, row: usize) {
        if let Some(l) = self.pl.lines.iter().find(|l| matches!(l.kind, LineKind::Row(r) if r == row)) {
            let h = self.list().h();
            if l.y < self.pl.scroll {
                self.pl.scroll = (l.y - HEADER_H).max(0.0);
            } else if l.y + l.h > self.pl.scroll + h {
                self.pl.scroll = l.y + l.h - h + 8.0;
            }
            self.clamp_scroll();
        }
    }

    // ---------- library model ----------
    /// (cover size, caption height, gap) of the library layout: large grid, small grid, list.
    pub fn lib_geom(&self) -> (f32, f32, f32) {
        match self.lib_mode {
            1 => (112.0, 40.0, 16.0),
            2 => (44.0, 0.0, 8.0),
            _ => (TILE, TILE_TEXT, TILE_GAP),
        }
    }
    pub fn lib_row_h(&self) -> f32 {
        let (t, x, g) = self.lib_geom();
        t + x + g
    }
    pub fn lib_mode_rect(&self, i: u32) -> Rect {
        let m = self.main();
        Rect::xywh(m.r - 20.0 - (3 - i) as f32 * 34.0, m.t + 12.0, 30.0, 26.0)
    }
    pub fn lib_cols(&self) -> usize {
        if self.lib_mode == 2 {
            return 1;
        }
        let (t, _, g) = self.lib_geom();
        ((self.list().w() - g) / (t + g)).floor().max(1.0) as usize
    }
    pub fn lib_rows(&self) -> usize {
        self.lib.visible.len().div_ceil(self.lib_cols())
    }
    pub fn lib_back_rect(&self) -> Rect {
        let m = self.main();
        Rect::xywh(m.l + 16.0, m.t + 10.0, 130.0, 30.0)
    }
    pub fn album_cover_rect(&self) -> Rect {
        let l = self.list();
        Rect::xywh(l.l + 24.0, l.t + 12.0 - self.lib.scroll, 160.0, 160.0)
    }
    pub fn album_play_rect(&self) -> Rect {
        let c = self.album_cover_rect();
        Rect::xywh(c.r + 22.0, c.b - 38.0, 104.0, 36.0)
    }
    pub fn album_row_rect(&self, i: usize) -> Rect {
        let l = self.list();
        Rect::xywh(l.l + 16.0, l.t + ALBUM_HEAD + i as f32 * ALBUM_ROW - self.lib.scroll, l.w() - 40.0, ALBUM_ROW - 2.0)
    }
    /// Double-click on an album opens its page: cover, details, Play and the track list.
    pub fn open_album(&mut self, ai: usize) {
        let Some(a) = self.lib.albums.get(ai) else { return };
        let tf = Script::compile("[%tracknumber%]\t%title%\t[%length%]");
        let mut s = PfcStr::new();
        self.lib.rows = a
            .tracks
            .iter()
            .map(|(_, h)| {
                if let Some(tf) = &tf {
                    tf.format(h, &mut s);
                }
                let f: Vec<&str> = s.as_str().splitn(3, '\t').collect();
                let get = |i: usize| f.get(i).copied().unwrap_or("").to_string();
                (get(0), get(1), get(2), fb::track_path(h))
            })
            .collect();
        self.lib.back_scroll = self.lib.scroll;
        self.lib.open = Some(ai);
        self.lib.scroll = 0.0;
        self.invalidate(self.main());
    }
    fn close_album(&mut self) {
        if self.lib.open.take().is_some() {
            self.lib.scroll = self.lib.back_scroll;
            self.clamp_scroll();
            self.invalidate(self.main());
        }
    }
    pub fn tile_rect(&self, i: usize) -> Rect {
        let l = self.list();
        let (t, x, g) = self.lib_geom();
        if self.lib_mode == 2 {
            return Rect::xywh(l.l + 16.0, l.t + g * 0.5 + i as f32 * (t + g) - self.lib.scroll, l.w() - 40.0, t);
        }
        let cols = self.lib_cols();
        let used = cols as f32 * (t + g) - g;
        let x0 = l.l + (l.w() - used) / 2.0;
        let (c, r) = (i % cols, i / cols);
        Rect::xywh(x0 + c as f32 * (t + g), l.t + g * 0.5 + r as f32 * (t + x + g) - self.lib.scroll, t, t + x)
    }
    pub fn build_library(&mut self) {
        let mut items = fb::library_items();
        if items.is_empty() {
            // no media library configured: show the albums of all playlists instead
            if let Some(pls) = &self.pls {
                let mut seen = std::collections::HashSet::new();
                for p in 0..pls.count() {
                    items.extend(pls.items(p).into_iter().map(|r| r.handle).filter(|h| seen.insert(h.0 as usize)));
                }
            }
        }
        if self.lib.built && items.len() == self.lib.item_count {
            return;
        }
        self.lib.item_count = items.len();
        self.lib.built = true;
        let mut map: HashMap<String, usize> = HashMap::new();
        let mut albums: Vec<Album> = Vec::new();
        let mut s = PfcStr::new();
        for h in items {
            if let Some(tf) = &self.lib_tf {
                tf.format(&h, &mut s);
            }
            let f: Vec<&str> = s.as_str().splitn(5, '\t').collect();
            let get = |i: usize| f.get(i).copied().unwrap_or("").to_string();
            let key = format!("{}\u{1}{}", get(0).to_lowercase(), get(1).to_lowercase());
            let idx = *map.entry(key).or_insert_with(|| {
                albums.push(Album {
                    artist: get(0),
                    title: get(1),
                    year: get(2),
                    path: get(4).strip_prefix("file://").map(str::to_string).unwrap_or(get(4)),
                    tracks: Vec::new(),
                });
                albums.len() - 1
            });
            albums[idx].tracks.push((get(3), h));
        }
        for a in &mut albums {
            a.tracks.sort_by(|x, y| x.0.cmp(&y.0));
        }
        albums.sort_by(|a, b| {
            (a.artist.to_lowercase(), &a.year, a.title.to_lowercase()).cmp(&(b.artist.to_lowercase(), &b.year, b.title.to_lowercase()))
        });
        self.lib.albums = albums;
        self.filter_library();
    }
    fn filter_library(&mut self) {
        self.lib.open = None; // a new search shows the matching albums
        let n = self.search.to_lowercase();
        self.lib.visible = (0..self.lib.albums.len())
            .filter(|&i| {
                let a = &self.lib.albums[i];
                n.is_empty() || a.title.to_lowercase().contains(&n) || a.artist.to_lowercase().contains(&n)
            })
            .collect();
        self.clamp_scroll();
    }
    pub fn play_album(&mut self, i: usize, start: usize) {
        let Some(pls) = &self.pls else { return };
        let Some(a) = self.lib.albums.get(i) else { return };
        let handles: Vec<Ptr> = a.tracks.iter().map(|(_, h)| h.clone()).collect();
        let pl = pls.find_or_create("Nova");
        pls.remove(pl, &Bits::new(BitsKind::All(true)));
        pls.insert(pl, 0, &handles);
        pls.set_active(pl);
        pls.play(pl, start);
        self.pl.dirty = true;
    }

    // ---------- lyrics ----------
    fn load_lyrics(&mut self, tag: &str) {
        self.lyrics = Lyrics { path: self.np.path.clone(), ..Default::default() };
        let text = self.find_lrc().or_else(|| (!tag.trim().is_empty()).then(|| tag.to_string()));
        if let Some(t) = text {
            let (synced, lines) = parse_lrc(&t);
            self.lyrics.synced = synced;
            self.lyrics.lines = lines;
        } else if self.lyrics_online && !self.np.path.is_empty() {
            if let Some(prof) = fb::profile_path() {
                let dest = std::path::Path::new(&prof).join("lyrics").join(format!("{}.lrc", self.lrc_name()));
                crate::lyrics::fetch(self.hwnd, &self.np.artist, &self.np.title, self.np.length, dest);
            }
        }
        self.update_lyric_line(true);
    }
    /// LRCLIB answered for the playing track: show it unless the track has lyrics already.
    pub fn on_lyrics_ready(&mut self) {
        if self.lyrics.lines.is_empty() {
            self.load_lyrics("");
        }
    }
    fn lrc_name(&self) -> String {
        let safe = |s: &str| s.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect::<String>();
        format!("{} - {}", safe(&self.np.artist), safe(&self.np.title))
    }
    fn find_lrc(&self) -> Option<String> {
        let p = std::path::Path::new(&self.np.path);
        let dir = p.parent()?;
        let name = self.lrc_name();
        let at = format!("{name}.lrc");
        let mut cands = vec![p.with_extension("lrc"), dir.join(&at)];
        if let Some(prof) = fb::profile_path() {
            let lib = std::path::Path::new(&prof).join("lyrics");
            cands.push(lib.join(&at));
            cands.push(lib.join(format!("{name}.txt"))); // plain text, as other lyrics plugins save it
        }
        cands.into_iter().find_map(|c| std::fs::read(c).ok()).map(|b| decode_text(&b))
    }
    /// Recomputes the current synced line; invalidates the lyrics area when it changes.
    pub fn update_lyric_line(&mut self, force: bool) {
        if !self.lyrics.synced {
            let sec = self.pos as i64;
            if force || (!self.lyrics.lines.is_empty() && self.lyrics.current != Some(sec as usize)) {
                self.lyrics.current = Some(sec.max(0) as usize); // unsynced: holds the last painted second
                self.invalidate(self.lyrics_rect());
            }
            return;
        }
        let t = self.pos + 0.15;
        let cur = self.lyrics.lines.partition_point(|(ts, _)| *ts <= t).checked_sub(1);
        if cur != self.lyrics.current || force {
            self.lyrics.current = cur;
            self.invalidate(self.lyrics_rect());
        }
    }

    // ---------- timer: position, lyrics, spectrum ----------
    pub fn on_timer(&mut self) {
        let Some(pb) = &self.pb else { return };
        let old = self.pos;
        self.pos = pb.position();
        if old.floor() != self.pos.floor() || self.seek_moved(old) {
            self.invalidate(Rect::new(self.side_w(), self.h - 34.0, self.w, self.h));
        }
        if old.floor() != self.pos.floor() {
            self.np_file_update();
        }
        self.update_lyric_line(false);
        if self.show_spectrum && self.mode == Mode::Full {
            self.update_spectrum();
        }
        if self.view == View::Visual && self.mode == Mode::Full {
            self.update_visual();
        }
    }
    fn seek_moved(&self, old: f64) -> bool {
        if self.np.length <= 0.0 {
            return false;
        }
        let w = (self.seek_rect().w() * self.g.scale()) as f64;
        ((old / self.np.length) * w).floor() != ((self.pos / self.np.length) * w).floor()
    }
    fn update_spectrum(&mut self) {
        if self.spec.is_none() {
            self.spec = Spectrum::new();
        }
        let Some(sp) = self.spec.as_mut() else { return };
        let Some((data, sr)) = sp.read(1024) else { return };
        let n = data.len();
        // log-spaced bands, ~40 Hz .. ~16 kHz (fft bin = i * srate / 1024)
        let mut changed = false;
        let mut dbs = [0.0f32; SPEC_BARS];
        for (b, out) in dbs.iter_mut().enumerate() {
            let (i0, i1, tilt) = crate::vis::band_bins(b, SPEC_BARS, sr, n);
            let m = data[i0..i1].iter().fold(0.0f64, |a, &v| a.max(v)) as f32;
            *out = 20.0 * m.max(1e-9).log10() + tilt;
        }
        // auto gain: the loudest band sits near the top whatever the core's scale; the reference falls ~2 dB/s
        let frame_max = dbs.iter().fold(f32::MIN, |a, &v| a.max(v));
        self.spec_ref = frame_max.max(self.spec_ref - 0.07);
        for (b, db) in dbs.into_iter().enumerate() {
            let old = self.bars[b];
            let nv = crate::vis::bar_step(old, crate::vis::bar_level(db, self.spec_ref));
            if (nv - old).abs() > 0.002 {
                changed = true;
            }
            self.bars[b] = nv;
        }
        if changed {
            self.invalidate(self.spectrum_rect());
        }
    }

    // ---------- input ----------
    pub fn hit(&self, x: f32, y: f32) -> Hit {
        if self.mode != Mode::Full {
            for h in [Hit::Prev, Hit::Play, Hit::Next, Hit::ModeFull] {
                if self.btn(h).contains(x, y) {
                    return h;
                }
            }
            if self.mode == Mode::Mini && self.seek_rect().inset(0.0, -6.0).contains(x, y) {
                return Hit::Seek;
            }
            return Hit::None;
        }
        if let Some(p) = &self.pop {
            if p.rect.contains(x, y) {
                return p.item_at(y).map_or(Hit::None, Hit::PopItem);
            }
        }
        for h in [Hit::Menu, Hit::Theme, Hit::WinMin, Hit::WinMax, Hit::WinClose, Hit::ViewTab(View::Playlist), Hit::ViewTab(View::Library), Hit::ViewTab(View::Visual), Hit::Prev, Hit::Play, Hit::Next, Hit::Stop, Hit::Order, Hit::Eq, Hit::Device, Hit::Mute] {
            if self.btn(h).contains(x, y) {
                return h;
            }
        }
        if self.btn(Hit::Volume).inset(-4.0, -8.0).contains(x, y) {
            return Hit::Volume;
        }
        if self.seek_rect().inset(0.0, -8.0).contains(x, y) {
            return Hit::Seek;
        }
        if self.spectrum_rect().contains(x, y) {
            return Hit::Spectrum;
        }
        if self.cover_rect().contains(x, y) {
            return Hit::Cover;
        }
        let m = self.main();
        if self.view == View::Playlist {
            if let Some(i) = self.pl.tabs.iter().position(|(_, r)| r.contains(x, y)) {
                return Hit::PlTab(i);
            }
            if self.new_tab_rect().contains(x, y) {
                return Hit::NewPl;
            }
        }
        if self.view == View::Visual {
            if let Some(i) = (0..crate::vis::MODES.len() as u32).find(|&i| self.vis_chip(i).contains(x, y)) {
                return Hit::VisMode(i);
            }
        }
        if self.view == View::Library && self.lib.open.is_some() && self.lib_back_rect().contains(x, y) {
            return Hit::LibBack;
        }
        if self.view == View::Library && self.lib.open.is_none() && !self.lib.albums.is_empty() {
            if let Some(i) = (0..3).find(|&i| self.lib_mode_rect(i).contains(x, y)) {
                return Hit::LibMode(i);
            }
        }
        if self.scrollbar().inset(-4.0, 0.0).contains(x, y) && self.content_h() > self.list().h() {
            return Hit::Scrollbar;
        }
        let l = self.list();
        if l.contains(x, y) && m.contains(x, y) {
            match self.view {
                View::Playlist => {
                    if let Some(i) = self.line_at(y - l.t + self.pl.scroll) {
                        return Hit::Line(i);
                    }
                }
                View::Library if self.lib.open.is_some() => {
                    if self.album_play_rect().contains(x, y) {
                        return Hit::AlbumPlay;
                    }
                    if let Some(i) = (0..self.lib.rows.len()).find(|&i| self.album_row_rect(i).contains(x, y)) {
                        return Hit::AlbumTrack(i);
                    }
                }
                View::Library => {
                    if self.lib.albums.is_empty() {
                        return if self.lib_setup_rect().contains(x, y) { Hit::LibSetup } else { Hit::None };
                    }
                    let cols = self.lib_cols();
                    let row_h = self.lib_row_h();
                    let first = ((self.lib.scroll / row_h) as usize) * cols;
                    for vi in first..(first + cols * ((l.h() / row_h) as usize + 2)).min(self.lib.visible.len()) {
                        if self.tile_rect(vi).contains(x, y) {
                            return Hit::Album(vi);
                        }
                    }
                }
                View::Visual => {}
            }
        }
        if self.view == View::Library && self.lib.albums.is_empty() && self.lib_setup_rect().contains(x, y) {
            return Hit::LibSetup;
        }
        Hit::None
    }
    pub fn new_tab_rect(&self) -> Rect {
        // tabs that did not fit keep an empty rect
        let x = self.pl.tabs.iter().find(|(_, r)| r.w() > 0.0).map_or(self.main().l + 16.0, |(_, r)| r.r + 6.0);
        Rect::xywh(x, self.main().t + 10.0, 30.0, 30.0)
    }
    pub fn lib_setup_rect(&self) -> Rect {
        let l = self.list();
        Rect::xywh(l.cx() - 110.0, l.cy() + 20.0, 220.0, 40.0)
    }

    pub fn on_move(&mut self, x: f32, y: f32) {
        match self.drag {
            Drag::Seek => {
                let r = self.seek_rect();
                let t = ((x - r.l) / r.w()).clamp(0.0, 1.0) as f64;
                self.seek_preview = Some(t * self.np.length);
                self.invalidate(self.bottom());
                return;
            }
            Drag::Volume => {
                self.set_volume_x(x);
                return;
            }
            Drag::Scroll(grab) => {
                let sb = self.scrollbar();
                let (thumb_h, track) = self.thumb_metrics();
                let t = ((y - grab - sb.t) / (track - thumb_h).max(1.0)).clamp(0.0, 1.0);
                self.set_scroll(t * (self.content_h() - self.list().h()));
                self.invalidate(self.main());
                return;
            }
            Drag::None => {}
        }
        let h = self.hit(x, y);
        if h != self.hover {
            let old = self.hover;
            self.hover = h;
            self.invalidate_hit(old);
            self.invalidate_hit(h);
        }
    }
    fn open_pop(&mut self, kind: PopKind) {
        let mut items: Vec<(String, bool)> = Vec::new();
        let mut devs = Vec::new();
        match kind {
            PopKind::Order => {
                if let Some(p) = &self.pls {
                    let cur = p.order();
                    items = (0..p.order_count()).map(|i| (crate::draw::order_label_pub(&p.order_name(i)), i == cur)).collect();
                }
                items.push((String::new(), false)); // separator
                let sac = self.pb.as_ref().is_some_and(|p| p.stop_after_current());
                items.push((crate::lang::tr("Stop after current").to_string(), sac));
            }
            PopKind::Playlists => {
                if let Some(p) = &self.pls {
                    for i in 0..p.count() {
                        items.push((format!("{}\t{}", p.name(i), p.item_count(i)), i == self.pl.playlist));
                    }
                }
                items.push((String::new(), false));
                items.push((format!("+  {}", crate::lang::tr("New playlist")), false));
            }
            PopKind::Device => {
                let (list, cur) = fb::output_devices();
                for (i, (name, o, d)) in list.into_iter().enumerate() {
                    items.push((name, Some(i) == cur));
                    devs.push((o, d));
                }
            }
        }
        if items.is_empty() {
            return;
        }
        let h = items.iter().map(|(s, _)| if s.is_empty() { POP_SEP } else { POP_ROW }).sum::<f32>() + 12.0;
        let rect = if kind == PopKind::Playlists {
            // drops down from the selector; shortcut: no scrolling, a very long list is cut at the bottom bar
            let b = self.pl.tabs.get(self.pl.playlist).map_or(Rect::xywh(self.main().l + 16.0, self.main().t + 10.0, 200.0, 30.0), |t| t.1);
            let w = 380.0f32.max(b.w());
            Rect::new(b.l, b.b + 6.0, b.l + w, (b.b + 6.0 + h).min(self.h - BOTTOM - 6.0))
        } else {
            let b = self.btn(if kind == PopKind::Order { Hit::Order } else { Hit::Device });
            let w = if kind == PopKind::Order { 230.0 } else { 420.0 };
            let l = if kind == PopKind::Order { b.l } else { b.r - w }.clamp(8.0, (self.w - w - 8.0).max(8.0));
            Rect::new(l, (b.t - 8.0 - h).max(TOP), l + w, b.t - 8.0)
        };
        self.pop = Some(Pop { kind, items, devs, rect });
        self.invalidate(rect.inset(-2.0, -2.0));
        self.invalidate(self.bottom());
    }
    pub fn close_pop(&mut self) {
        if let Some(p) = self.pop.take() {
            self.invalidate(p.rect.inset(-2.0, -2.0));
            self.invalidate(self.bottom());
        }
    }
    fn pop_pick(&mut self, i: usize) {
        let Some(p) = self.pop.as_ref() else { return };
        let (kind, n_orders) = (p.kind, p.items.len().saturating_sub(2));
        match kind {
            PopKind::Order if i < n_orders => {
                if let Some(pls) = &self.pls {
                    pls.set_order(i);
                    self.order_name = pls.order_name(i);
                }
            }
            PopKind::Order => {
                if let Some(pb) = &self.pb {
                    pb.set_stop_after_current(!pb.stop_after_current());
                }
            }
            PopKind::Device => {
                if let Some((o, d)) = p.devs.get(i).copied() {
                    fb::set_output_device(&o, &d);
                }
            }
            PopKind::Playlists => {
                let n = p.items.len().saturating_sub(2);
                self.close_pop();
                if i < n {
                    if let Some(pls) = &self.pls {
                        pls.set_active(i);
                    }
                } else {
                    self.pl_new();
                }
                return;
            }
        }
        self.close_pop();
    }
    fn invalidate_hit(&self, h: Hit) {
        match h {
            Hit::Line(_) | Hit::Album(_) | Hit::Scrollbar | Hit::PlTab(_) | Hit::NewPl | Hit::LibSetup | Hit::LibBack | Hit::AlbumPlay | Hit::AlbumTrack(_) => self.invalidate(self.main()),
            Hit::None | Hit::Cover => {}
            Hit::Seek | Hit::Volume | Hit::Spectrum => self.invalidate(self.bottom()),
            Hit::PopItem(_) => {
                if let Some(p) = &self.pop {
                    self.invalidate(p.rect);
                }
            }
            other => self.invalidate(self.btn(other).inset(-6.0, -6.0)),
        }
    }
    pub fn thumb_metrics(&self) -> (f32, f32) {
        let track = self.scrollbar().h();
        let ratio = (self.list().h() / self.content_h().max(1.0)).min(1.0);
        ((track * ratio).max(36.0), track)
    }

    fn set_volume_x(&mut self, x: f32) {
        let r = self.btn(Hit::Volume);
        let t = ((x - r.l) / r.w()).clamp(0.0, 1.0);
        let db = if t <= 0.001 { -100.0 } else { 40.0 * t.log10() };
        if let Some(pb) = &self.pb {
            pb.set_volume(db);
        }
        self.vol_db = db;
        self.invalidate(self.bottom());
    }

    /// Mouse down. Returns a popup to show outside of the app borrow.
    pub fn on_down(&mut self, x: f32, y: f32, ctrl: bool, shift: bool) -> Option<Popup> {
        let h = self.hit(x, y);
        // a click outside an open popover only closes it
        if self.pop.is_some() && !matches!(h, Hit::PopItem(_)) {
            let was = self.pop.as_ref().map(|p| p.kind);
            self.close_pop();
            if matches!((h, was), (Hit::Order, Some(PopKind::Order)) | (Hit::Device, Some(PopKind::Device)) | (Hit::PlTab(_), Some(PopKind::Playlists))) || !h.clickable() {
                return None;
            }
        }
        let now = unsafe { GetTickCount64() };
        let dbl = self.last_click.1 == h && now - self.last_click.0 < unsafe { GetDoubleClickTime() } as u64;
        self.last_click = (now, h);
        let pb = self.pb.as_ref();
        match h {
            Hit::Menu => {
                let r = self.btn(Hit::Menu);
                return Some(Popup::MainMenu(r.l as i32, r.b as i32));
            }
            Hit::Theme => {
                let r = self.btn(Hit::Theme);
                return Some(Popup::ThemeMenu(r.r as i32, r.b as i32));
            }
            Hit::ModeFull => self.set_mode(Mode::Full),
            Hit::WinMin => unsafe {
                ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::WinMax => unsafe {
                ShowWindow(self.hwnd, if IsZoomed(self.hwnd) != 0 { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Hit::WinClose => unsafe {
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            },
            Hit::ViewTab(v) => self.set_view(v),
            Hit::LibMode(i) => {
                self.lib_mode = i;
                self.lib.scroll = 0.0;
                self.save_config();
                self.invalidate(self.main());
            }
            Hit::VisMode(i) => {
                self.vis.clear();
                self.vis.mode = i;
                self.save_config();
                self.invalidate(self.main());
            }
            Hit::PlTab(i) if dbl => self.pl_start_rename(i),
            Hit::PlTab(_) => self.open_pop(PopKind::Playlists),
            Hit::NewPl => self.pl_new(),
            Hit::Prev => pb.map_or((), |p| p.start(fb::CMD_PREV)),
            Hit::Next => pb.map_or((), |p| p.start(fb::CMD_NEXT)),
            Hit::Stop => pb.map_or((), |p| p.stop()),
            Hit::Play => self.play_pause(),
            Hit::Order => self.open_pop(PopKind::Order),
            Hit::Device => self.open_pop(PopKind::Device),
            Hit::Eq => {
                fb::run_menu_path(&["View", "DSP", "Equalizer"]);
            }
            Hit::PopItem(i) => self.pop_pick(i),
            Hit::Mute => {
                let db = if self.vol_db <= -99.0 { 0.0 } else { -100.0 };
                if let Some(p) = pb {
                    p.set_volume(db)
                }
            }
            Hit::Volume => {
                self.drag = Drag::Volume;
                unsafe { SetCapture(self.hwnd) };
                self.set_volume_x(x);
            }
            Hit::Seek => {
                if self.playing && pb.is_some_and(|p| p.can_seek()) {
                    self.drag = Drag::Seek;
                    unsafe { SetCapture(self.hwnd) };
                    self.on_move(x, y);
                }
            }
            Hit::Spectrum => {
                self.show_spectrum = !self.show_spectrum;
                self.bars.iter_mut().for_each(|b| *b = 0.0);
                self.save_config();
                self.invalidate(self.bottom());
            }
            Hit::Cover => {
                // jump to the playing track in the playlist
                if let Some((pl, i)) = self.pls.as_ref().and_then(|p| p.playing_location()) {
                    self.set_view(View::Playlist);
                    if let Some(p) = &self.pls {
                        p.set_active(pl);
                    }
                    self.rebuild_playlist();
                    if let Some(r) = self.pl.rows.iter().position(|r| r.index == i) {
                        self.ensure_row_visible(r);
                    }
                    self.invalidate(self.main());
                }
            }
            Hit::Scrollbar => {
                let (thumb_h, track) = self.thumb_metrics();
                let max = (self.content_h() - self.list().h()).max(1.0);
                let thumb_t = self.scrollbar().t + (track - thumb_h) * self.scroll() / max;
                let grab = if y >= thumb_t && y <= thumb_t + thumb_h { y - thumb_t } else { thumb_h / 2.0 };
                self.drag = Drag::Scroll(grab);
                unsafe { SetCapture(self.hwnd) };
                self.on_move(x, y);
            }
            Hit::Line(i) => self.click_line(i, ctrl, shift, dbl),
            Hit::Album(vi) => {
                if dbl {
                    if let Some(&ai) = self.lib.visible.get(vi) {
                        self.open_album(ai);
                    }
                }
            }
            Hit::LibBack => self.close_album(),
            Hit::AlbumPlay => {
                if let Some(ai) = self.lib.open {
                    self.play_album(ai, 0);
                }
            }
            Hit::AlbumTrack(i) => {
                if let (true, Some(ai)) = (dbl, self.lib.open) {
                    self.play_album(ai, i);
                }
            }
            Hit::LibSetup => fb::library_preferences(),
            Hit::None => {
                if dbl && self.mode == Mode::Tv {
                    self.set_mode(Mode::Full);
                }
            }
        }
        None
    }

    pub fn set_mode(&mut self, m: Mode) {
        if m == self.mode {
            return;
        }
        let h = self.hwnd;
        unsafe {
            if self.mode == Mode::Full {
                let max = IsZoomed(h) != 0;
                if max {
                    ShowWindow(h, SW_RESTORE);
                }
                let mut r = RECT::default();
                GetWindowRect(h, &mut r);
                self.restore = Some((r, max));
            }
            self.mode = m;
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
            let corner: u32 = if m == Mode::Mini { 2 } else if m == Mode::Tv { 1 } else { 0 };
            DwmSetWindowAttribute(h, 33 /*DWMWA_WINDOW_CORNER_PREFERENCE*/, &corner as *const u32 as *const _, 4);
            match m {
                Mode::Full => {
                    SetWindowLongPtrW(h, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VISIBLE) as isize);
                    let (r, max) = self.restore.take().unwrap_or((RECT { left: 80, top: 80, right: 1360, bottom: 880 }, false));
                    SetWindowPos(h, HWND_NOTOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
                    if max {
                        ShowWindow(h, SW_MAXIMIZE);
                    }
                }
                Mode::Mini => {
                    SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN | WS_VISIBLE) as isize);
                    let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
                    let (w, hh) = ((MINI_W * s) as i32, (MINI_H * s) as i32);
                    let wa = mi.rcWork;
                    SetWindowPos(h, HWND_TOPMOST, wa.right - w - 24, wa.bottom - hh - 24, w, hh, SWP_FRAMECHANGED);
                }
                Mode::Tv => {
                    SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP | WS_CLIPCHILDREN | WS_VISIBLE) as isize);
                    let r = mi.rcMonitor;
                    SetWindowPos(h, HWND_NOTOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
                }
            }
            if m != Mode::Full && GetFocus() == self.edit {
                SetFocus(h);
            }
            ShowWindow(self.edit, if m == Mode::Full { SW_SHOW } else { SW_HIDE });
            // WM_SIZE from SetWindowPos arrived while the app was borrowed and was skipped
            let mut rc = RECT::default();
            GetClientRect(h, &mut rc);
            if rc.right > 0 && rc.bottom > 0 {
                self.on_resize(rc.right as u32, rc.bottom as u32);
            }
        }
        self.bars.iter_mut().for_each(|b| *b = 0.0);
        self.full_redraw = true;
        self.invalidate_all();
    }

    pub fn on_up(&mut self) {
        if self.drag == Drag::Seek {
            if let (Some(pb), Some(t)) = (&self.pb, self.seek_preview) {
                pb.seek(t);
                self.pos = t;
            }
            self.seek_preview = None;
        }
        if self.drag != Drag::None {
            self.drag = Drag::None;
            unsafe { ReleaseCapture() };
            self.invalidate(self.bottom());
        }
    }
    pub fn on_capture_lost(&mut self) {
        self.drag = Drag::None;
        self.seek_preview = None;
    }

    pub fn on_right_up(&mut self, x: f32, y: f32) -> Option<Popup> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) };
        // right-click on a playlist in the list: its menu (rename, duplicate, sort, delete...)
        if let (Hit::PlTab(i), _) | (Hit::PopItem(i), Some(PopKind::Playlists)) = (self.hit(x, y), self.pop.as_ref().map(|p| p.kind)) {
            let n = self.pls.as_ref().map_or(0, |p| p.count());
            self.close_pop();
            if i < n {
                return Some(Popup::TabMenu(p.x, p.y, i));
            }
            return None;
        }
        match self.hit(x, y) {
            Hit::Album(vi) => {
                if let Some(&ai) = self.lib.visible.get(vi) {
                    return Some(Popup::LibMenu(p.x, p.y, ai, None));
                }
            }
            Hit::AlbumTrack(i) => {
                if let Some(ai) = self.lib.open {
                    return Some(Popup::LibMenu(p.x, p.y, ai, Some(i)));
                }
            }
            _ => {}
        }
        if let Hit::Line(i) = self.hit(x, y) {
            if let LineKind::Row(r) = self.pl.lines[i].kind {
                if !self.pl.rows[r].selected {
                    self.click_line(i, false, false, false);
                }
                let mut p = POINT::default();
                unsafe { GetCursorPos(&mut p) };
                return Some(Popup::RowMenu(p.x, p.y));
            }
        }
        None
    }

    fn click_line(&mut self, i: usize, ctrl: bool, shift: bool, dbl: bool) {
        let Some(pls) = &self.pls else { return };
        let pl = self.pl.playlist;
        let n = pls.item_count(pl);
        let rows: Vec<usize> = match self.pl.lines[i].kind {
            LineKind::Header(g) => {
                let g = &self.pl.groups[g];
                (g.first..g.first + g.count).collect()
            }
            LineKind::Row(r) => vec![r],
        };
        let first = rows[0];
        if dbl {
            pls.play(pl, self.pl.rows[first].index);
            return;
        }
        let mut sel: Vec<bool> = self.pl.rows.iter().fold(vec![false; n], |mut v, r| {
            if r.index < n && (ctrl || shift) {
                v[r.index] = r.selected;
            }
            v
        });
        if shift {
            let a = self.pl.anchor.unwrap_or(first);
            let (lo, hi) = (a.min(first), a.max(*rows.last().unwrap()));
            sel.iter_mut().for_each(|s| *s = false);
            for r in lo..=hi {
                sel[self.pl.rows[r].index] = true;
            }
        } else if ctrl {
            let on = !self.pl.rows[first].selected;
            for &r in &rows {
                sel[self.pl.rows[r].index] = on;
            }
            self.pl.anchor = Some(first);
        } else {
            for &r in &rows {
                sel[self.pl.rows[r].index] = true;
            }
            self.pl.anchor = Some(first);
        }
        pls.set_selection(pl, &Bits::new(BitsKind::All(true)), &Bits::new(BitsKind::Set(sel)));
        pls.set_focus(pl, self.pl.rows[first].index);
    }

    pub fn play_pause(&mut self) {
        let Some(pb) = &self.pb else { return };
        if pb.is_playing() {
            pb.pause(!pb.is_paused());
        } else {
            // play the focused/selected item of the active playlist, else default
            let sel = self.pl.rows.iter().find(|r| r.selected).map(|r| r.index);
            match (sel, &self.pls) {
                (Some(i), Some(pls)) => {
                    pls.play(self.pl.playlist, i);
                }
                _ => pb.start(fb::CMD_PLAY),
            }
        }
    }

    pub fn on_wheel(&mut self, x: f32, y: f32, delta: i16) {
        if self.btn(Hit::Volume).inset(-30.0, -20.0).contains(x, y) {
            let db = (self.vol_db + delta as f32 / 120.0 * 2.0).clamp(-100.0, 0.0);
            if let Some(pb) = &self.pb {
                pb.set_volume(if db < -60.0 && delta < 0 { -100.0 } else { db });
            }
            return;
        }
        if self.main().contains(x, y) {
            let step = match self.view {
                View::Playlist => ROW_H * 3.0,
                View::Library => (self.lib_row_h() * 0.5).max(60.0),
                View::Visual => 0.0,
            };
            self.set_scroll(self.scroll() - delta as f32 / 120.0 * step);
            self.on_move(x, y);
            self.invalidate(self.main());
        }
    }

    /// Returns true when handled.
    pub fn on_key(&mut self, vk: u32) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT) } < 0;
        match vk {
            VK_ESCAPE if self.pop.is_some() => self.close_pop(),
            VK_ESCAPE | 0x08 if self.view == View::Library && self.lib.open.is_some() => self.close_album(), // Esc / Backspace
            VK_ESCAPE if self.mode != Mode::Full => self.set_mode(Mode::Full),
            VK_F11 => self.set_mode(if self.mode == Mode::Tv { Mode::Full } else { Mode::Tv }),
            0x71 if self.mode == Mode::Full && self.view == View::Playlist => self.pl_start_rename(self.pl.playlist), // F2
            0x5A | 0x59 if ctrl && self.mode == Mode::Full => {
                self.pl_undo(vk == 0x59 || shift); // Ctrl+Z, Ctrl+Y / Ctrl+Shift+Z
            }
            0x26 | 0x28 if self.mode == Mode::Tv => {
                if let Some(pb) = &self.pb {
                    pb.start(if vk == 0x26 { fb::CMD_PREV } else { fb::CMD_NEXT });
                }
            }
            0x20 => self.play_pause(), // space
            0x25 | 0x27 if self.playing => {
                // left/right: seek 5 s
                if let Some(pb) = &self.pb {
                    let d = if vk == 0x25 { -5.0 } else { 5.0 };
                    pb.seek((pb.position() + d).max(0.0));
                }
            }
            0x26 | 0x28 if self.view == View::Playlist && !self.pl.rows.is_empty() => {
                let cur = self.pl.rows.iter().position(|r| r.index == self.pl.focus).unwrap_or(0);
                let next = if vk == 0x26 { cur.saturating_sub(1) } else { (cur + 1).min(self.pl.rows.len() - 1) };
                if let Some(li) = self.pl.lines.iter().position(|l| matches!(l.kind, LineKind::Row(r) if r == next)) {
                    self.click_line(li, false, shift, false);
                    self.ensure_row_visible(next);
                }
            }
            0x0D => {
                // enter: play focused
                if let Some(pls) = &self.pls {
                    pls.play(self.pl.playlist, self.pl.focus);
                }
            }
            0x2E => self.remove_selected(), // delete
            0x41 if ctrl => {
                if let Some(pls) = &self.pls {
                    let all = Bits::new(BitsKind::All(true));
                    pls.set_selection(self.pl.playlist, &all, &all);
                }
            }
            0x46 if ctrl => unsafe {
                SetFocus(self.edit);
            },
            0x24 => {
                self.set_scroll(0.0);
                self.invalidate(self.main());
            }
            0x23 => {
                self.set_scroll(f32::MAX);
                self.invalidate(self.main());
            }
            _ => return false,
        }
        true
    }

    pub fn remove_selected(&mut self) {
        if let Some(pls) = &self.pls {
            let n = pls.item_count(self.pl.playlist);
            let mut m = vec![false; n];
            for r in self.pl.rows.iter().filter(|r| r.selected && r.index < n) {
                m[r.index] = true;
            }
            pls.undo_backup(self.pl.playlist); // so Ctrl+Z brings the rows back
            pls.remove(self.pl.playlist, &Bits::new(BitsKind::Set(m)));
        }
    }

    pub fn play_focused(&mut self) {
        if let Some(r) = self.pl.rows.iter().find(|r| r.selected) {
            if let Some(pls) = &self.pls {
                pls.play(self.pl.playlist, r.index);
            }
        }
    }

    pub fn set_view(&mut self, v: View) {
        if self.view != v {
            self.view = v;
            if v == View::Library {
                self.build_library();
            }
            self.save_config();
            self.invalidate_all();
        }
    }

    pub fn on_search(&mut self, text: String) {
        if text == self.search {
            return;
        }
        self.search = text;
        self.pl.dirty = true;
        self.pl.scroll = 0.0;
        self.lib.scroll = 0.0;
        if self.lib.built {
            self.filter_library();
        }
        self.invalidate(self.main());
    }

    pub fn on_resize(&mut self, wpx: u32, hpx: u32) {
        self.g.resize(wpx, hpx);
        let s = self.g.scale();
        self.w = wpx as f32 / s;
        self.h = hpx as f32 / s;
        self.clamp_scroll();
        self.layout_edit();
        self.invalidate_all();
    }

    // ---------- search box (native EDIT, styled) ----------
    pub fn create_edit(&mut self) {
        unsafe {
            let cls = crate::gfx::utf16("EDIT\0");
            self.edit = CreateWindowExW(
                0, cls.as_ptr(), std::ptr::null(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL,
                0, 0, 10, 10, self.hwnd, 100 as *mut _, GetModuleHandleW(std::ptr::null()), std::ptr::null_mut(),
            );
        }
        self.retext_edit();
        self.apply_theme();
        self.layout_edit();
    }
    /// The search box's grey hint, in the active language.
    pub fn retext_edit(&self) {
        if self.edit.is_null() {
            return;
        }
        let cue = crate::gfx::utf16(&format!("{}\0", crate::lang::tr("Search: song, artist, album")));
        unsafe { SendMessageW(self.edit, EM_SETCUEBANNER, 1, cue.as_ptr() as isize) };
    }
    pub fn edit_font_handle(&self) -> HGDIOBJ {
        self.edit_font
    }
    pub fn layout_edit(&mut self) {
        if self.edit.is_null() {
            return;
        }
        let s = self.g.scale();
        let r = self.search_rect();
        let fh = (15.0 * s) as i32;
        let inner_h = fh + (4.0 * s) as i32;
        let y = ((r.cy()) * s) as i32 - inner_h / 2;
        unsafe {
            MoveWindow(self.edit, ((r.l + 36.0) * s) as i32, y, ((r.w() - 48.0) * s) as i32, inner_h, 1);
            if !self.edit_font.is_null() {
                DeleteObject(self.edit_font);
            }
            let face = crate::gfx::utf16("Segoe UI Variable Text\0");
            self.edit_font = CreateFontW(-fh, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
            SendMessageW(self.edit, WM_SETFONT, self.edit_font as usize, 1);
        }
    }
    pub fn apply_theme(&mut self) {
        let t = self.theme();
        let bg = t.bg.mix(t.text, if self.dark { 0.07 } else { 0.03 });
        unsafe {
            if !self.edit_brush.is_null() {
                DeleteObject(self.edit_brush);
            }
            self.edit_brush = CreateSolidBrush(colorref(bg));
            let v: u32 = self.dark as u32;
            DwmSetWindowAttribute(self.hwnd, 20, &v as *const u32 as *const _, 4); // immersive dark title bar
            crate::win::menus_follow_theme(self.dark);
            InvalidateRect(self.edit, std::ptr::null(), 1);
        }
        self.invalidate_all();
    }
    pub fn edit_colors(&self) -> (u32, u32) {
        let t = self.theme();
        (colorref(t.text), colorref(t.bg.mix(t.text, if self.dark { 0.07 } else { 0.03 })))
    }

    // ---------- config ----------
    fn cfg_path() -> Option<std::path::PathBuf> {
        fb::profile_path().map(|p| std::path::Path::new(&p).join("nova.cfg"))
    }
    fn load_config(&mut self) {
        let Some(text) = Self::cfg_path().and_then(|p| std::fs::read_to_string(p).ok()) else { return };
        for line in text.lines() {
            match line.split_once('=') {
                Some(("dark", v)) => self.dark = v == "1",
                Some(("view", v)) => {
                    self.view = match v {
                        "library" => View::Library,
                        "visual" => View::Visual,
                        _ => View::Playlist,
                    }
                }
                Some(("lib_mode", v)) => self.lib_mode = v.parse().unwrap_or(0).min(2),
                Some(("vis_mode", v)) => self.vis.mode = v.parse().unwrap_or(0).min(crate::vis::MODES.len() as u32 - 1),
                Some(("web_on", v)) => self.web_on = v == "1",
                Some(("spectrum", v)) => self.show_spectrum = v == "1",
                Some(("theme", v)) => self.theme_name = crate::theme::canonical(v).to_string(),
                Some(("lang", v)) => self.lang = v.to_string(),
                Some(("web_lan", v)) => self.web_lan = v == "1",
                Some(("web_key", v)) => self.web_key = v.to_string(),
                Some(("web_port", v)) => self.web_port = v.parse().unwrap_or(8880),
                Some(("requests", v)) => self.requests_on = v == "1",
                Some(("safe_mode", v)) => self.safe_mode = v == "1",
                Some(("np_format", v)) => self.np_format = v.to_string(),
                Some(("hub", v)) => self.hub_on = v == "1",
                Some(("hub_pop", v)) => self.hub_pop = v == "1",
                Some(("hub_fullscreen_hide", v)) => self.hub_fullscreen_hide = v == "1",
                Some(("hub_style", v)) => self.hub_style = v.parse().unwrap_or(0).min(3),
                Some(("hub_size", v)) => self.hub_size = v.parse().unwrap_or(1).min(2),
                Some(("hub_top", v)) => self.hub_top = v == "1",
                Some(("hub_layer", v)) => self.hub_layer = v.parse().unwrap_or(2).min(2),
                Some(("hub_mode", v)) => self.hub_mode = v.parse().unwrap_or(0).min(2),
                Some(("hub_align", v)) => self.hub_align = v.parse().unwrap_or(1).min(2),
                Some(("close_min", v)) => self.close_min = v == "1",
                Some(("lyrics_online", v)) => self.lyrics_online = v == "1",
                Some(("overlay", v)) => self.ov = Overlay::parse(v),
                Some(("req_cooldown", v)) => self.req_cooldown_s = v.parse().unwrap_or(120).clamp(5, 3600),
                Some(("np_json", v)) => self.np_dir = v.to_string(),
                _ => {}
            }
        }
        // configs from before themes existed only knew dark/light
        if !text.contains("theme=") && !self.dark {
            self.theme_name = "Light".into();
        }
        if self.view == View::Library {
            self.build_library();
        }
    }
    pub fn save_config(&self) {
        if let Some(p) = Self::cfg_path() {
            let s = format!(
                "dark={}\nview={}\nspectrum={}\ntheme={}\nweb_lan={}\nweb_key={}\nweb_port={}\nrequests={}\nsafe_mode={}\nnp_format={}\nhub={}\nhub_pop={}\nhub_fullscreen_hide={}\nhub_style={}\nhub_size={}\nhub_top={}\nhub_layer={}\nhub_mode={}\nhub_align={}\nclose_min={}\noverlay={}\nlang={}\nlib_mode={}\nvis_mode={}\nweb_on={}\nreq_cooldown={}\nnp_json={}\nlyrics_online={}\n{}",
                self.dark as u8,
                match self.view {
                    View::Library => "library",
                    View::Visual => "visual",
                    View::Playlist => "playlist",
                },
                self.show_spectrum as u8,
                self.theme_name,
                self.web_lan as u8,
                self.web_key,
                self.web_port,
                self.requests_on as u8,
                self.safe_mode as u8,
                self.np_format,
                self.hub_on as u8,
                self.hub_pop as u8,
                self.hub_fullscreen_hide as u8,
                self.hub_style,
                self.hub_size,
                self.hub_top as u8,
                self.hub_layer,
                self.hub_mode,
                self.hub_align,
                self.close_min as u8,
                self.ov.save(),
                self.lang,
                self.lib_mode,
                self.vis.mode,
                self.web_on as u8,
                self.req_cooldown_s,
                self.np_dir,
                self.lyrics_online as u8,
                self.window_cfg()
            );
            let _ = crate::npfile::write_atomic(&p, s.as_bytes()); // a crash mid-write keeps the old cfg
        }
    }
    fn window_cfg(&self) -> String {
        let mut r = RECT::default();
        unsafe {
            if let (Mode::Mini | Mode::Tv, Some((r, max))) = (self.mode, self.restore) {
                return format!("window={},{},{},{},{}\n", r.left, r.top, r.right - r.left, r.bottom - r.top, max as u8);
            }
            if IsIconic(self.hwnd) != 0 {
                return String::new();
            }
            // physical pixels, as the window is created: foobar2000 also saves from its own,
            // system-DPI thread (on exit), where Windows would hand back scaled coordinates
            crate::win::with_pmv2(|| GetWindowRect(self.hwnd, &mut r));
            format!("window={},{},{},{},{}\n", r.left, r.top, r.right - r.left, r.bottom - r.top, (IsZoomed(self.hwnd) != 0) as u8)
        }
    }
    /// Saved window rect (x, y, w, h, maximized).
    pub fn saved_window() -> Option<(i32, i32, i32, i32, bool)> {
        let text = std::fs::read_to_string(Self::cfg_path()?).ok()?;
        let v = text.lines().find_map(|l| l.strip_prefix("window="))?;
        let n: Vec<i32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
        (n.len() == 5 && n[2] > 200 && n[3] > 200).then(|| (n[0], n[1], n[2], n[3], n[4] == 1))
    }
}

pub fn colorref(c: Color) -> u32 {
    rgb((c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8)
}

pub fn fmt_time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// UTF-8 (with or without BOM), UTF-16 LE BOM, else the system ANSI code page.
pub fn decode_text(b: &[u8]) -> String {
    if let Some(r) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(r).into_owned();
    }
    if let Some(r) = b.strip_prefix(&[0xFF, 0xFE]) {
        let u: Vec<u16> = r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_string();
    }
    unsafe {
        let n = MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, std::ptr::null_mut(), 0);
        let mut w = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, w.as_mut_ptr(), n);
        String::from_utf16_lossy(&w)
    }
}

/// LRC: "[mm:ss.xx]text" (several tags per line allowed), "[offset:+/-ms]".
/// Returns (synced, lines); unsynced text yields one entry per line with time 0.
pub fn parse_lrc(text: &str) -> (bool, Vec<(f64, String)>) {
    let mut out = Vec::new();
    let mut offset = 0.0;
    let mut plain = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = stripped[end + 1..].trim_start();
            if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse::<f64>().unwrap_or(0.0) / 1000.0;
            } else if let Some((m, s)) = tag.split_once(':') {
                if let (Ok(m), Ok(s)) = (m.trim().parse::<f64>(), s.trim().replace(':', ".").parse::<f64>()) {
                    times.push(m * 60.0 + s);
                }
            }
        }
        if times.is_empty() {
            if !raw.trim_start().starts_with('[') {
                plain.push(raw.trim().to_string());
            }
        } else {
            for t in times {
                out.push((t, rest.to_string()));
            }
        }
    }
    if out.is_empty() {
        while plain.last().is_some_and(|l| l.is_empty()) {
            plain.pop();
        }
        return (false, plain.into_iter().map(|l| (0.0, l)).collect());
    }
    for l in &mut out {
        l.0 = (l.0 - offset).max(0.0);
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    (true, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_parse() {
        let (synced, l) = parse_lrc("[ti:x]\n[offset:500]\n[00:01.50][00:10.00]Hello\n[00:05.25] World\n");
        assert!(synced);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0], (1.0, "Hello".to_string()));
        assert_eq!(l[1].1, "World");
        assert!((l[2].0 - 9.5).abs() < 1e-9);
        let (s2, p) = parse_lrc("line one\nline two\n\n");
        assert!(!s2);
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn time_format() {
        assert_eq!(fmt_time(65.9), "1:05");
        assert_eq!(fmt_time(3725.0), "1:02:05");
    }

    #[test]
    fn text_decoding() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFabc"), "abc");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'a', 0, b'b', 0]), "ab");
    }
}
