//! Nova application state, input and foobar2000 event handling.
//! Everything runs on the main thread; painting lives in draw.rs.

use crate::fb::{self, Bits, BitsKind, PfcStr, Playback, Playlists, Ptr, Script, Spectrum};
use crate::gfx::{Color, Com, Gfx, Rect};
use crate::img;
use crate::library::LibTarget;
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
/// The "Disc 2" line inside an album group.
pub const DISC_H: f32 = 26.0;
pub const GROUP_GAP: f32 = 10.0;
pub const TILE: f32 = 176.0;
pub const TILE_TEXT: f32 = 48.0;
pub const TILE_GAP: f32 = 22.0;
pub const TIMER_ID: usize = 1;
/// One-shot: the hint of the hovered button appears after a short rest.
pub const TIMER_TIP: usize = 2;
/// One-shot: the Media Library changed; rebuild the album grid once the burst of notifications is over.
pub const TIMER_LIB: usize = 3;
/// The search text changed: filter once typing pauses, a pass formats every row of the playlist.
pub const TIMER_SEARCH: usize = 4;
/// Posted by the search box: wParam 1 = Enter (play the first match), 0 = Esc (clear and leave).
pub const WM_SEARCH_KEY: u32 = 0x8000 + 10;
pub const LYRIC_H: f32 = 30.0;
/// Length of the colour change between two covers.
const FADE_MS: f32 = 700.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Playlist,
    Library,
    /// Internet radio (radio.rs).
    Radio,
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
    /// The scrollbar of an open list.
    PopBar,
    Time,
    /// Library header: a tab chip (index into LibTab::ALL), the sort chip.
    LibTab(u32),
    LibSort,
    /// Row of a Library group list (index into gvisible).
    Group(usize),
    /// Radio view: a section chip, the language button, a station and its favourite star.
    RadioTab(usize),
    RadioLang,
    Radio(usize),
    RadioStar(usize),
    /// A star of a playlist line / of the now-playing panel (1..=5).
    Rate(usize, u8),
    NpRate(u8),
    /// The person button next to the playing artist: opens / closes the artist panel. The panel's Wikipedia link.
    NpArtist,
    BioLink,
    QueueRow(usize),
    QueueClear,
    QueueSave,
    /// A custom column's name above the playlist rows (index into App::cols).
    ColHead(usize),
    /// The signal path icon next to the format line.
    Signal,
    /// A row of the command palette.
    Pal(usize),
    /// A synced lyric line: a click goes there.
    Lyric(usize),
}
impl Hit {
    pub fn clickable(self) -> bool {
        !matches!(self, Hit::None | Hit::Line(_) | Hit::Album(_) | Hit::Group(_) | Hit::Radio(_) | Hit::Scrollbar | Hit::PopBar | Hit::QueueRow(_))
    }
}

pub const POP_ROW: f32 = 30.0;
pub const POP_SEP: f32 = 9.0;

#[derive(Clone, Copy, PartialEq)]
pub enum PopKind {
    Order,
    Device,
    Playlists,
    LibSort,
    Sleep,
    Deleted,
    /// Source, ReplayGain, DSPs and output of the playing track (read only).
    Signal,
    /// Results of a lyrics search.
    Lyrics,
    /// The language of the radio stations.
    RadioLang,
}

pub struct Pop {
    pub kind: PopKind,
    /// (label, checked); an empty label is a separator
    pub items: Vec<(String, bool)>,
    /// Output device list only: what each row does.
    pub devs: Vec<crate::profile::Act>,
    /// Playlist selector only: what each row does, and the row of the playing playlist.
    pub acts: Vec<crate::folders::Act>,
    pub playing: Option<usize>,
    pub rect: Rect,
    /// A list taller than the window scrolls with the wheel.
    pub scroll: f32,
    pub content: f32,
    /// Height of the part above the rows that does not scroll (the selector's find line).
    pub head: f32,
}
impl Pop {
    pub fn max_scroll(&self) -> f32 {
        (self.content + self.head - self.rect.h()).max(0.0)
    }
    /// Where the scrollbar thumb may move: (top, track height, thumb height).
    fn track(&self) -> (f32, f32, f32) {
        let view = self.rect.h() - self.head;
        (self.rect.t + self.head + 6.0, view - 12.0, ((view - 12.0) * view / self.content).max(24.0))
    }
    /// The scrollbar thumb; None when everything fits.
    pub fn thumb(&self) -> Option<Rect> {
        let (t, track, th) = self.track();
        (self.max_scroll() > 0.0).then(|| Rect::xywh(self.rect.r - 8.0, t + (track - th) * self.scroll / self.max_scroll(), 5.0, th))
    }
    /// Scrolls so that the thumb's top is at `y`.
    fn drag_to(&mut self, y: f32) {
        let (t, track, th) = self.track();
        self.scroll = ((y - t) / (track - th).max(1.0)).clamp(0.0, 1.0) * self.max_scroll();
    }
    /// Row rect of item `i`.
    pub fn row(&self, i: usize) -> Rect {
        let y = self.rect.t + self.head + 6.0 - self.scroll + self.items[..i].iter().map(|(s, _)| if s.is_empty() { POP_SEP } else { POP_ROW }).sum::<f32>();
        Rect::new(self.rect.l + 6.0, y, self.rect.r - 6.0, y + if self.items[i].0.is_empty() { POP_SEP } else { POP_ROW })
    }
    pub fn item_at(&self, y: f32) -> Option<usize> {
        (0..self.items.len()).find(|&i| y >= self.rect.t + self.head && !self.items[i].0.is_empty() && { let r = self.row(i); y >= r.t && y < r.b })
    }
}

pub enum Popup {
    MainMenu(i32, i32),
    RowMenu(i32, i32),
    ThemeMenu(i32, i32),
    TabMenu(i32, i32, usize),
    /// Right-click on a playlist folder in the selector.
    FolderMenu(i32, i32, usize),
    /// The "+" next to the playlist selector: add files, folders, playlists.
    AddMenu(i32, i32),
    /// Library right-click on an album, a track of the album page or a group.
    LibMenu(i32, i32, crate::library::LibTarget),
    /// Right-click on a station of the Radio tab.
    RadioMenu(i32, i32, crate::radio::Station),
    /// Right-click shortcuts to settings.
    Quick(i32, i32, crate::quick::What),
    LyricsMenu(i32, i32),
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Seek,
    Volume,
    Scroll(f32),
    /// The thumb of an open list, held this far below its top.
    PopScroll(f32),
    /// Pressed on a playlist row at y0: becomes a reorder drag once the mouse has moved. `click`: the row
    /// was already selected, so the click that would reduce the selection to it waits for mouse-up.
    Rows { y0: f32, line: usize, click: bool, active: bool },
    /// Pressed on queue row `row` at y0: a reorder drag once the mouse has moved.
    Queue { y0: f32, row: usize, active: bool },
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
    pub lyric: bool, // current synced lyric line
    pub next: bool,  // "Next up"
    pub by: bool,    // who requested the playing track
}
impl Default for Overlay {
    fn default() -> Self {
        Overlay { style: 0, pos: 0, cover: true, progress: true, album: true, time: false, hide: 0, scale: 100, lyric: false, next: false, by: false }
    }
}
pub const OV_STYLES: [&str; 5] = ["card", "bar", "minimal", "vinyl", "glass"];
const OV_POS: [&str; 4] = ["bl", "br", "tl", "tr"];
impl Overlay {
    /// Compact cfg form: style,pos,cover,progress,album,time,hide,scale,lyric,next,by
    pub fn save(&self) -> String {
        format!(
            "{},{},{},{},{},{},{},{},{},{},{}",
            self.style, self.pos, self.cover as u8, self.progress as u8, self.album as u8, self.time as u8, self.hide, self.scale, self.lyric as u8, self.next as u8, self.by as u8
        )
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
            lyric: g(8, 0) == 1,
            next: g(9, 0) == 1,
            by: g(10, 0) == 1,
        }
    }
    pub fn json(&self) -> String {
        format!(
            "{{\"style\":\"{}\",\"pos\":\"{}\",\"cover\":{},\"progress\":{},\"album\":{},\"time\":{},\"hide\":{},\"scale\":{},\"lyric\":{},\"next\":{},\"by\":{}}}",
            OV_STYLES[self.style as usize], OV_POS[self.pos as usize], self.cover as u8, self.progress as u8, self.album as u8, self.time as u8, self.hide, self.scale, self.lyric as u8, self.next as u8, self.by as u8
        )
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::Overlay;
    #[test]
    fn overlay_cfg_roundtrip() {
        let o = Overlay { style: 4, pos: 3, cover: false, progress: true, album: false, time: true, hide: 20, scale: 125, lyric: true, next: false, by: true };
        assert_eq!(Overlay::parse(&o.save()), o);
        assert_eq!(Overlay::parse("4,3,0,1,0,1,20,125"), Overlay { lyric: false, by: false, ..o }); // cfg from before the extras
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
    /// Stars, 0 = not rated.
    pub rating: u8,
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
    pub rating: u8,
    /// Disc number, 0 = none.
    pub disc: u32,
    /// Values of the custom columns, in App::cols order (empty without columns).
    pub extra: Vec<String>,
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
    Disc(usize),   // "Disc n" above this row, its first track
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
    /// Per playlist: it is an autoplaylist (a smart playlist the core keeps filled).
    pub auto: Vec<bool>,
    pub playing_row: Option<usize>,
    /// Item count of the playlist when the rows were built.
    pub total: usize,
    /// Length of the playback queue: rows only ask the core for their queue position when it is not empty.
    pub queue_n: usize,
    /// Reorder drag: the dragged rows go before this row.
    pub drop_row: Option<usize>,
}

pub struct Album {
    pub artist: String,
    pub title: String,
    pub year: String,
    pub path: String,
    pub tracks: Vec<(String, Ptr)>,
    pub genres: Vec<String>,
    /// Newest %added% of its tracks; empty without a component that knows it.
    pub added: String,
}

#[derive(Default)]
pub struct LibView {
    pub built: bool,
    /// The library's albums, by artist / year / title; while a top-list tab is open, that list follows as one more album.
    pub albums: Vec<Album>,
    /// Number of real albums.
    pub real: usize,
    pub tab: crate::library::LibTab,
    /// Album order: index into library::SORTS.
    pub sort: u32,
    /// Group list of `groups_of`, the rows the search leaves, and the group the grid is drilled into.
    pub groups: Vec<crate::library::GroupRow>,
    pub groups_of: Option<crate::library::LibTab>,
    pub gvisible: Vec<usize>,
    pub tree: crate::ftree::Tree,
    pub group: Option<usize>,
    pub group_scroll: f32,
    /// Selected item of what is on screen: album tile, group row or album page track.
    pub sel: Option<usize>,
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
    /// Unsynced lyrics as one paragraph, and its measured (width, height): measured once per track and width.
    pub text: String,
    pub height: Option<(f32, f32)>,
    /// Unsynced lyrics scrolled by hand: the offset stays until the next track.
    pub manual: Option<f32>,
    /// Synced lyrics scrolled by hand: the line in the middle, until a few seconds after the last turn.
    pub browse: Option<f32>,
    /// Word times per line (empty without any), and how much of the current line is sung, in bytes.
    pub words: Vec<crate::lrc::Words>,
    pub sung: usize,
    /// Translation per line (empty without any), and how many of its rows come before line i (see lyrui::Rows).
    pub trans: Vec<String>,
    pub extra: std::rc::Rc<[u32]>,
    /// The file in profile\lyrics they come from, if they do, and its [offset:].
    pub file: Option<std::path::PathBuf>,
    pub offset: i64,
    /// Results of the last search for this track.
    pub found: Vec<crate::lyrics::Found>,
}

pub struct CoverSlot {
    bmp: Option<Com>,
    pub pending: bool,
    used: u64,
    bytes: usize,
    accent: Option<img::Pal>,
    /// Decodes that could not become a bitmap (no render target yet); retried from the next paint.
    retry: u8,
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
    pub row_tf: Option<Script>,
    /// Custom playlist columns (cols.rs); their patterns are part of row_tf.
    pub cols: Vec<crate::cols::Col>,
    np_tf: Option<Script>,
    lib_tf: Option<Script>,
    pub np: NowPlaying,
    pub playing: bool,
    pub paused: bool,
    pub pos: f64,
    pub vol_db: f32,
    pub covers: HashMap<(String, u32), CoverSlot>,
    tick: u64,
    jobs: Sender<img::Job>,
    done: Receiver<img::Done>,
    pub pl: PlView,
    pub lib: LibView,
    pub view: View,
    pub lyrics: Lyrics,
    pub(crate) spec: Option<Spectrum>,
    bank: crate::bank::Bank,
    pub(crate) levels: [[f32; crate::bank::BANDS]; 2], // filter-bank band heights 0..1, left and right
    pub vis: crate::vis::Vis,
    pub lib_mode: u32, // 0 large grid, 1 small grid, 2 list
    pub web_on: bool,
    pub bars: Vec<f32>,
    pub show_spectrum: bool,
    pub timer: u32, // interval in ms, 0 = off
    pre_mute: f32,
    nova_pl: Option<usize>, // the "Nova" playlist play_album made
    edit_font_scale: f32,
    typed: String, // type-to-find text
    typed_at: u64,
    clip: Vec<Ptr>, // own cut/copy list, used when the core has no clipboard commands
    pub tip: Option<Hit>,
    pub time_left: bool, // right of the seekbar: remaining time (else the track length)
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
    pub cover_pal: [Color; 3],
    /// Colour change after a track change: start tick and the accent it started from.
    fade: Option<(u64, Color)>,
    /// Path of the cover the colours came from, and of the one before while the change runs.
    fade_path: String,
    pub fade_prev: String,
    pub tv: crate::tv::Tv,
    pub ab: crate::abloop::Ab,
    pub health: crate::health::Health,
    /// Start times of the tracks a cue sheet next to the playing file names, drawn on the seek bar.
    pub cue: Vec<f64>,
    pub lang: String, // auto, en, tr or a .lang file
    pub mode: Mode,
    restore: Option<(RECT, bool)>, // full-mode window rect + maximized, while in Mini/Tv
    pub tf_cache: HashMap<String, Script>,
    /// End of each requester's wait, and the time of the last request search (GetTickCount64).
    pub req_until: HashMap<String, u64>,
    pub req_searched: u64,
    pub requests_on: bool,
    pub safe_mode: bool,
    /// Stream-safe mode is skipping the playing track: nothing about it leaves the player.
    pub hidden: bool,
    pub web_lan: bool,
    pub web_key: String,
    /// Guests of the phone remote are welcome, and their key (guest.rs).
    pub web_guest: bool,
    pub web_guest_key: String,
    pub guest_searched: u64,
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
    pub lyrics_trans: bool,  // show the translation a two-language file has
    pub bio_on: bool,        // artist info from Wikipedia (off by default)
    /// The artist panel shown in place of the lyrics; None: lyrics.
    pub bio: Option<crate::bio::Bio>,
    pub hub_top: bool,  // false: above the taskbar (default), true: hangs from the top edge
    pub ov: Overlay,
    pub req_cooldown_s: u64,
    pub settings: Option<Box<crate::settings::Settings>>,
    pub eq: Option<Box<crate::eq::Eq>>,
    /// TV mode in its own window, and the screen it goes to (device name; empty: the main window's screen).
    pub tvwin: Option<Box<crate::tvwin::TvWin>>,
    pub tv_screen: String,
    /// The floating lyrics window and its settings.
    pub desk: Option<Box<crate::desklyr::Desk>>,
    pub desk_cfg: crate::desklyr::Cfg,
    /// Equalizer values, kept here while it is switched off.
    pub eq_values: crate::eq::Values,
    pub theme_image: Option<String>, // "file:<path>" of the theme's background picture
    pub rename: Option<(usize, HWND, String)>, // playlist being renamed, its inline edit, the name it had
    pub np_dir: String,       // folder for nowplaying.json; empty = off
    pub np_file_last: String, // last written content, to skip identical writes
    pub stats: crate::stats::Stats,
    pub queue: crate::queue::QueueView,
    pub sel: crate::folders::Selector,
    pub sleep: crate::sleep::Sleep,
    pub endless: crate::endless::Endless,
    pub tray: bool, // an icon in the notification area; X hides the window
    /// Taskbar thumbnail buttons and progress; made when Explorer reports the button.
    pub taskbar: Option<crate::taskbar::Taskbar>,
    /// Signal path icon next to the format line, where it was last drawn.
    pub sig_btn: Rect,
    pub wave: crate::wave::Wave,
    /// Keyboard focus: index into a11y::STOPS, None until Tab is used.
    pub kfocus: Option<usize>,
    pub palette: Option<crate::palette::Palette>,
    /// A command waiting for its WM_LATER message.
    pub later: Option<crate::palette::Cmd>,
    pub profiles: Vec<crate::profile::Profile>,
    /// The DSP chain while all DSPs are switched off.
    pub dsp_off: Option<crate::profile::Chain>,
    /// The playing cover fills the window.
    pub big_cover: bool,
    pub radio: crate::radio::Radio,
    pub svc: crate::services::Svc, // scrobbling, update check, crash notice
    pub stream: crate::stream::Stream, // request moderation, history, next up, Discord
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
            row_tf: Script::compile(crate::cols::ROW_BASE),
            cols: Vec::new(),
            np_tf: Script::compile(
                "$if($strstr(%path%,'://'),[$meta(title)],$if2(%title%,%filename%))\t[%artist%]\t$if2(%album%,$if($strstr(%path%,'://'),,$directory(%path%)))\t$if2(%album artist%,[%artist%])\t[%date%]\t[%codec%]\t[%__bitspersample%]\t[%samplerate%]\t[%bitrate%]\t[%channels%]\t[%length_seconds_fp%]\t%path%\t[%rating%]\t[%lyrics%][%unsyncedlyrics%]",
            ),
            lib_tf: Script::compile(
                "$if2(%album artist%,[%artist%])\t$if2(%album%,$directory(%path%))\t[%date%]\t$num(%discnumber%,2)$num(%tracknumber%,3)%path%\t%path%\t$meta_sep(genre,';')\t[%added%]",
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
            bank: Default::default(),
            levels: [[0.0; crate::bank::BANDS]; 2],
            vis: crate::vis::Vis::default(),
            lib_mode: 0,
            web_on: false,
            bars: vec![0.0; SPEC_BARS],
            show_spectrum: true,
            timer: 0,
            pre_mute: -20.0, // until a real level is known: never full volume
            nova_pl: None,
            edit_font_scale: 0.0,
            typed: String::new(),
            typed_at: 0,
            clip: Vec::new(),
            tip: None,
            time_left: true,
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
            cover_pal: [Color::hex(0xA77BFF); 3],
            fade: None,
            fade_path: String::new(),
            fade_prev: String::new(),
            tv: Default::default(),
            ab: Default::default(),
            health: Default::default(),
            cue: Vec::new(),
            lang: "auto".into(),
            mode: Mode::Full,
            restore: None,
            tf_cache: HashMap::new(),
            req_until: HashMap::new(),
            req_searched: 0,
            requests_on: false,
            safe_mode: false,
            hidden: false,
            web_lan: false,
            web_key: String::new(),
            web_guest: false,
            web_guest_key: String::new(),
            guest_searched: 0,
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
            lyrics_trans: true,
            bio_on: false,
            bio: None,
            ov: Overlay::default(),
            req_cooldown_s: 120,
            settings: None,
            eq: None,
            tvwin: None,
            tv_screen: String::new(),
            desk: None,
            desk_cfg: Default::default(),
            eq_values: [0; crate::eq::BANDS],
            theme_image: None,
            rename: None,
            np_dir: String::new(),
            np_file_last: String::new(),
            stats: crate::stats::Stats::detect(),
            queue: Default::default(),
            sel: Default::default(),
            sleep: Default::default(),
            endless: Default::default(),
            tray: false,
            taskbar: None,
            sig_btn: Rect::default(),
            wave: Default::default(),
            kfocus: None,
            palette: None,
            later: None,
            profiles: Vec::new(),
            dsp_off: None,
            big_cover: false,
            radio: Default::default(),
            svc: Default::default(),
            stream: Default::default(),
        };
        a.svc.defaults = crate::backup::public_cfg(&a.config_text()); // nothing loaded yet: these are the defaults
        a.load_config();
        a.folders_load();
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
        if self.hidden {
            return;
        }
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
        let head = if self.view == View::Library { crate::library::HEAD } else if self.col_head() { 48.0 + crate::cols::HEAD_H } else { 48.0 };
        Rect::new(m.l + 8.0, m.t + head, m.r - 14.0, m.b)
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
        Rect::new(s.l + 24.0, c.b + 14.0, s.r - 24.0, self.np_stars().map_or(c.b + 118.0, |r| r.b + 6.0))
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
            Hit::ViewTab(View::Playlist) => Rect::xywh(62.0, 13.0, 106.0, 32.0),
            Hit::ViewTab(View::Library) => Rect::xywh(170.0, 13.0, 98.0, 32.0),
            Hit::ViewTab(View::Radio) => Rect::xywh(270.0, 13.0, 78.0, 32.0),
            Hit::ViewTab(View::Visual) => Rect::xywh(350.0, 13.0, 100.0, 32.0),
            Hit::LibMode(i) => self.lib_mode_rect(i),
            Hit::VisMode(i) => self.vis_chip(i),
            Hit::NpArtist => self.bio_chip().unwrap_or_default(),
            Hit::QueueClear | Hit::QueueSave => self.queue_btn(hit == Hit::QueueSave),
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
        self.wave_seek_rect(Rect::new(s + 64.0, self.h - 26.0, self.w - 84.0, self.h - 14.0))
    }
    /// The time right of the seekbar; a click switches between remaining time and track length.
    pub fn time_rect(&self) -> Rect {
        let s = self.seek_rect();
        Rect::new(s.r + 10.0, s.t - 6.0, s.r + 70.0, s.b + 6.0)
    }
    pub fn spectrum_rect(&self) -> Rect {
        Rect::new(20.0, self.h - BOTTOM + 16.0, self.side_w() - 20.0, self.h - 16.0)
    }
    pub fn search_rect(&self) -> Rect {
        Rect::new((self.w - 330.0 - CAPTION_W).max(468.0), 12.0, self.w - 62.0 - CAPTION_W, 46.0)
    }

    // ---------- invalidation ----------
    pub fn invalidate(&self, r: Rect) {
        if self.mode != Mode::Full {
            return self.invalidate_all(); // small (Mini) or rarely updated (Tv): repaint everything
        }
        self.invalidate_part(r);
    }
    /// Only `r`, in every mode.
    pub fn invalidate_part(&self, r: Rect) {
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
        self.tvwin_dirty();
    }

    // ---------- foobar events ----------
    pub fn on_events(&mut self, flags: u32) {
        use crate::ui::ev::*;
        if flags & (NEW_TRACK | EDITED | DYN | STOP | PAUSE | SEEK) != 0 {
            self.tvwin_dirty();
        }
        if flags & PLAYLIST != 0 {
            self.pl.dirty = true; // first: the handlers below then work on fresh rows
            self.invalidate(self.main());
        }
        if flags & (NEW_TRACK | EDITED | DYN) != 0 {
            self.refresh_now_playing();
        }
        if flags & NEW_TRACK != 0 {
            self.ab = Default::default();
            self.vis.loud.reset(); // integrated loudness and peaks belong to one track
        }
        if flags & (NEW_TRACK | STOP) != 0 && self.pop.as_ref().is_some_and(|p| matches!(p.kind, PopKind::Signal | PopKind::Lyrics)) {
            self.close_pop(); // it describes the previous track
        }
        if flags & (NEW_TRACK | STOP | PLAYLIST) != 0 {
            self.sel_refresh(false);
        }
        if flags & (NEW_TRACK | STOP | PAUSE) != 0 {
            self.refresh_state();
            self.update_playing_row(flags & NEW_TRACK != 0);
        }
        if flags & SEEK != 0 {
            self.pos = self.pb.as_ref().map_or(0.0, |p| p.position());
            self.taskbar_sync();
            self.update_lyric_line(true);
            self.invalidate(self.bottom());
        }
        if flags & VOLUME != 0 {
            self.vol_db = self.pb.as_ref().map_or(0.0, |p| p.volume());
            if self.drag != Drag::Volume {
                self.pre_mute = unmute_level(self.vol_db, self.pre_mute); // a drag to zero must not leave its last faint step
            }
            self.invalidate(self.bottom());
        }
        if flags & (PLAYLIST | ORDER) != 0 {
            let o = self.pls.as_ref().map(|p| p.order_name(p.order())).unwrap_or_default();
            if o != self.order_name {
                self.order_name = o;
                self.invalidate(self.bottom());
            }
        }
        if flags & SELECTION != 0 && !self.pl.dirty {
            self.refresh_selection();
        }
        if flags & ENSURE != 0 {
            self.sync_playlist();
            self.show_index(crate::ui::ensure_item());
        }
        if flags & QUEUE != 0 {
            self.pl.queue_n = self.pls.as_ref().map_or(0, |p| p.queue_count());
            self.invalidate(self.list());
            if self.queue.open {
                self.queue_refresh();
            }
        }
        if flags & STOP != 0 {
            self.wave_flush(false);
        }
        self.sleep_events(flags);
        if flags & LIBRARY != 0 {
            self.lib.built = false;
            if self.view == View::Library {
                // a library scan reports in many small batches: rebuild once, after they stop
                // shortcut: any change re-formats the whole library; patch single albums if large libraries lag
                unsafe { SetTimer(self.hwnd, TIMER_LIB, 500, std::ptr::null()) };
            }
        }
        if flags & (NEW_TRACK | STOP) != 0 {
            self.hidden = flags & NEW_TRACK != 0 && self.safe_mode && self.no_stream_tag();
            if let (true, Some(pb)) = (self.hidden, &self.pb) {
                pb.start(fb::CMD_NEXT); // streamer safe mode: tracks tagged NOSTREAM are skipped
            }
        }
        self.stream_events(flags);
        if flags & (NEW_TRACK | STOP | PAUSE) != 0 {
            self.desk_events();
        }
        if self.hidden {
            return; // the next track's event brings everything below up to date
        }
        if flags & (NEW_TRACK | STOP | PAUSE | SEEK | VOLUME | EDITED | DYN | PLAYLIST) != 0 {
            self.publish_web();
        }
        self.hub_events(flags);
        self.np_file_update();
        self.scrobble_events(flags);
        self.endless_events(flags);
        if self.tray && flags & (NEW_TRACK | EDITED | DYN | STOP) != 0 {
            self.tray_sync();
        }
    }

    fn no_stream_tag(&mut self) -> bool {
        let pb = self.pb.as_ref().map(|p| p as *const Playback);
        let mut s = PfcStr::new();
        if let (Some(pb), Some(tf)) = (pb, self.script("[%nostream%]")) {
            unsafe { (*pb).format(tf, &mut s) };
        }
        !s.as_str().is_empty()
    }

    /// Rows of the signal path popover ("label\tvalue"; an empty string is a separator). Read once
    /// when it opens: the playing file's format and gain tags, the core's ReplayGain mode, the
    /// DSP chain and the output device.
    fn signal_rows(&mut self) -> Vec<(String, bool)> {
        use crate::lang::tr;
        let pb = self.pb.as_ref().map(|p| p as *const Playback);
        let mut s = PfcStr::new();
        if let (Some(pb), Some(tf)) = (pb, self.script("[%codec%]\t[%__bitspersample%]\t[%samplerate%]\t[%channels%]\t[%bitrate%]\t[%replaygain_track_gain%]\t[%replaygain_album_gain%]")) {
            unsafe { (*pb).format(tf, &mut s) };
        }
        let f: Vec<&str> = s.as_str().split('\t').collect();
        let get = |i: usize| f.get(i).copied().unwrap_or("");
        let mut src: Vec<String> = Vec::new();
        if !get(0).is_empty() {
            src.push(get(0).to_string());
        }
        if !get(1).is_empty() {
            src.push(format!("{}-bit", get(1)));
        }
        if let Ok(sr) = get(2).parse::<f32>() {
            src.push(format!("{} kHz", (sr / 100.0).round() / 10.0));
        }
        if !get(3).is_empty() {
            src.push(get(3).to_string());
        }
        if !get(4).is_empty() {
            src.push(format!("{} kbps", get(4)));
        }
        let row = |label: &str, value: &str| (format!("{}\t{value}", tr(label)), false);
        let sep = || (String::new(), false);
        let mut rows = vec![row("Source", &src.join(" · "))];
        let gains: Vec<String> = [("Track", get(5)), ("Album", get(6))].iter().filter(|(_, v)| !v.is_empty()).map(|(l, v)| format!("{} {v}", tr(l))).collect();
        rows.push(row("Gain tags", &if gains.is_empty() { tr("Not scanned").to_string() } else { gains.join(" · ") }));
        if let Some((source, processing)) = fb::replaygain_mode() {
            let mode = match (source, processing) {
                (_, 0) | (0, _) => tr("Off").to_string(),
                (s, p) => {
                    let s = match s {
                        1 => "Track gain",
                        2 => "Album gain",
                        _ => "By playback order",
                    };
                    let p = match p {
                        1 => "apply gain",
                        2 => "apply gain, prevent clipping",
                        _ => "prevent clipping only",
                    };
                    format!("{} · {}", tr(s), tr(p))
                }
            };
            rows.push(row("ReplayGain", &mode));
        }
        if let Some(names) = fb::dsp_chain_names() {
            rows.push(sep());
            if names.is_empty() {
                rows.push(row("DSP", tr("None")));
            }
            for (i, n) in names.iter().enumerate() {
                rows.push(row(if i == 0 { "DSP" } else { "" }, n));
            }
        }
        let (devs, cur) = fb::output_devices();
        if let Some(name) = cur.and_then(|i| devs.get(i)).map(|d| d.0.clone()) {
            rows.push(sep());
            rows.push(row("Output", &name));
            // the device list names exclusive-mode entries; nothing else tells
            if name.to_lowercase().contains("exclusive") {
                rows.push(row("", tr("Exclusive mode: the Windows mixer is bypassed")));
            }
        }
        rows
    }

    fn refresh_all(&mut self) {
        self.vol_db = self.pb.as_ref().map_or(0.0, |p| p.volume());
        self.pre_mute = unmute_level(self.vol_db, self.pre_mute);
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
        self.taskbar_sync();
        self.invalidate(self.bottom());
    }

    /// Explorer made (or remade) the taskbar button: add the thumbnail buttons.
    pub fn taskbar_created(&mut self) {
        self.taskbar = None; // drop the old icons first
        self.taskbar = crate::taskbar::Taskbar::new(self.hwnd, self.playing && !self.paused);
        self.taskbar_sync();
        self.update_timer();
    }
    fn taskbar_sync(&mut self) {
        let (playing, paused, pos, len) = (self.playing, self.paused, self.pos, self.np.length);
        if let Some(tb) = self.taskbar.as_mut() {
            tb.update(playing, paused, pos, len);
        }
    }
    /// A thumbnail toolbar button under the taskbar preview.
    pub fn thumb_click(&mut self, id: u32) {
        use crate::taskbar::*;
        match id {
            ID_PREV => self.pb.as_ref().map_or((), |p| p.start(fb::CMD_PREV)),
            ID_NEXT => self.pb.as_ref().map_or((), |p| p.start(fb::CMD_NEXT)),
            ID_PLAY => self.play_pause(),
            _ => {}
        }
    }

    /// The main window is minimized or in the notification area.
    pub fn away(&self) -> bool {
        unsafe { IsIconic(self.hwnd) != 0 || IsWindowVisible(self.hwnd) == 0 }
    }
    pub fn update_timer(&mut self) {
        let tv = self.tvwin.is_some();
        let small = self.away();
        let iconic = small && !tv; // the TV window goes on while the main one is minimized
        let run = self.playing && !self.paused;
        // 30 fps only while bars are on screen; position, seekbar and lyrics are fine at 4 per second;
        // minimized, only the taskbar progress moves, once a second
        let fast = self.fade.is_some() || (!small && self.mode == Mode::Full && (self.show_spectrum || self.view == View::Visual));
        let want = if !run || (iconic && self.taskbar.is_none() && self.ab.b.is_none()) {
            0
        } else if iconic {
            if self.ab.b.is_some() { 250 } else { 1000 }
        } else if fast {
            33
        } else if self.mode == Mode::Tv || tv {
            self.tv.interval()
        } else {
            250
        };
        if !run || (self.mode != Mode::Tv && !tv) {
            self.tv.pause();
        }
        if !self.playing || (self.mode != Mode::Tv && !tv) {
            self.tv.rest();
        }
        if want != self.timer {
            self.timer = want;
            unsafe {
                if want > 0 {
                    SetTimer(self.hwnd, TIMER_ID, want, std::ptr::null());
                } else {
                    KillTimer(self.hwnd, TIMER_ID);
                }
            }
        }
    }

    pub fn on_timer_id(&mut self, id: usize) {
        match id {
            TIMER_ID => self.on_timer(),
            crate::sleep::TIMER_SLEEP => self.sleep_timer(),
            crate::lyrui::TIMER_WORD => self.lyric_timer(),
            crate::lyrui::TIMER_BACK => self.lyric_back(),
            TIMER_TIP => {
                unsafe { KillTimer(self.hwnd, TIMER_TIP) };
                if self.mode == Mode::Full && self.tip_text(self.hover).is_some() {
                    self.tip = Some(self.hover);
                    self.invalidate(self.tip_rect(self.hover));
                }
            }
            TIMER_LIB => {
                unsafe { KillTimer(self.hwnd, TIMER_LIB) };
                if self.view == View::Library && !self.lib.built {
                    self.reload_library();
                }
            }
            _ => {}
        }
    }

    // ---------- button hints ----------
    /// English hint of a button (translated when drawn); None for everything that explains itself.
    pub fn tip_text(&self, h: Hit) -> Option<&'static str> {
        Some(match h {
            Hit::Menu => "Menu",
            Hit::Theme => "Theme",
            Hit::WinMin => "Minimize",
            Hit::WinMax => "Maximize / restore",
            Hit::WinClose => "Close",
            Hit::Prev => "Previous",
            Hit::Play => "Play / pause",
            Hit::Next => "Next",
            Hit::Stop => "Stop",
            Hit::Order => "Playback order",
            Hit::Eq => "Equalizer",
            Hit::Device => "Output device",
            Hit::Mute => "Mute",
            Hit::NewPl => "Add files, folders, playlists",
            Hit::LibMode(0) => "Large grid",
            Hit::LibMode(1) => "Small grid",
            Hit::LibMode(_) => "List",
            Hit::Time => "Remaining time / track length",
            Hit::NpArtist => "Artist info",
            Hit::Signal => "Signal path",
            _ => return None,
        })
    }
    /// Where the hint of `h` is drawn: under buttons of the top half, above those of the bottom half.
    pub fn tip_rect(&self, h: Hit) -> Rect {
        let b = match h {
            Hit::NewPl => self.new_tab_rect(),
            Hit::Time => self.time_rect(),
            Hit::Signal => self.sig_btn,
            _ => self.btn(h),
        };
        const W: f32 = 240.0;
        let l = (b.cx() - W / 2.0).clamp(4.0, (self.w - W - 4.0).max(4.0));
        let t = if b.cy() > self.h / 2.0 { b.t - 32.0 } else { b.b + 8.0 };
        Rect::xywh(l, t, W, 24.0)
    }
    fn hide_tip(&mut self) {
        unsafe { KillTimer(self.hwnd, TIMER_TIP) };
        if let Some(t) = self.tip.take() {
            self.invalidate(self.tip_rect(t));
        }
    }

    pub fn refresh_now_playing(&mut self) {
        let (Some(pb), Some(tf)) = (&self.pb, &self.np_tf) else { return };
        let mut s = PfcStr::new();
        if !pb.format(tf, &mut s) || !pb.is_playing() {
            return; // keep showing the last track after stop
        }
        let f: Vec<&str> = s.as_str().splitn(14, '\t').collect();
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
        let handle = pb.now_playing().unwrap_or(Ptr::null());
        let mut np = NowPlaying {
            title: get(0),
            artist: get(1),
            album: get(2),
            album_artist: get(3),
            year: get(4),
            tech: tech.join(" · "),
            length: get(10).parse().unwrap_or(0.0),
            path: fb::track_path(&handle),
            valid: true,
            rating: crate::stats::stars(&get(12)),
        };
        if np.path.contains("://") {
            // a stream's address says nothing: the station's name as the title, or under the song it announces
            let name = self.radio_name(&np.path);
            if np.title.is_empty() {
                np.title = name;
            } else if np.album.is_empty() {
                np.album = name;
            }
        }
        let changed = np.path != self.np.path;
        let tag_lyrics = get(13);
        self.stats.probe(&handle);
        self.np = np;
        self.bio_track_changed();
        if changed || self.lyrics.path != self.np.path {
            self.load_lyrics(&tag_lyrics);
            self.cue = crate::cue::marks(&self.pb.as_ref().and_then(|p| p.now_playing()).and_then(|h| fb::track_file(&h)));
        }
        self.wave_track();
        self.acc_notify(crate::a11y::EVENT_VALUE, crate::a11y::CHILD_NOW);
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
        self.request_cover(&path, &path, 8, true);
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
        if let Some(s) = self.covers.get(&k) {
            // a cover that is still cached brings its colour back with it
            if let (true, Some(a)) = (accent, s.accent) {
                self.set_cover_accent(a);
            }
            return;
        }
        self.covers.insert(k, CoverSlot { bmp: None, pending: true, used: self.tick, bytes: 0, accent: None, retry: 0 });
        let _ = self.jobs.send(img::Job { key: key.to_string(), path: path.to_string(), size, accent });
    }
    fn set_cover_accent(&mut self, a: img::Pal) {
        self.cover_pal = a.map(|c| Color { r: c[0], g: c[1], b: c[2], a: 1.0 });
        self.cover_accent = self.cover_pal[0];
        let goal = self.theme.accent.unwrap_or(self.cover_accent);
        if self.fade_path == self.np.path {
            // another size of the same cover: nothing to fade
            if self.fade.is_none() {
                self.accent = goal;
            }
            return;
        }
        self.fade_prev = std::mem::replace(&mut self.fade_path, self.np.path.clone());
        if self.timer > 0 && self.timer <= 250 && !self.fade_prev.is_empty() {
            self.fade = Some((unsafe { GetTickCount64() }, self.accent));
            self.update_timer();
        } else {
            self.fade = None;
            self.accent = goal;
        }
    }
    /// Progress (0..1) of the colour change after a track change; None when there is none.
    pub fn fade_k(&self) -> Option<f32> {
        let (since, _) = self.fade?;
        Some((unsafe { GetTickCount64() }.saturating_sub(since) as f32 / FADE_MS).min(1.0))
    }
    fn fade_tick(&mut self) {
        let (Some(k), Some((_, from))) = (self.fade_k(), self.fade) else { return };
        self.accent = from.mix(self.theme.accent.unwrap_or(self.cover_accent), k);
        if k >= 1.0 {
            self.fade = None;
            self.fade_prev.clear();
            self.update_timer();
        }
        self.invalidate_all();
    }
    /// The playing cover over the whole window; a click or Esc closes it.
    pub fn show_big_cover(&mut self, on: bool) {
        self.close_pop();
        self.big_cover = on && self.mode == Mode::Full;
        unsafe { ShowWindow(self.edit, if self.big_cover { SW_HIDE } else { SW_SHOW }) };
        self.hover = Hit::None;
        self.invalidate_all();
    }
    /// Cached cover bitmap; schedules a decode if missing.
    pub fn cover(&mut self, key: &str, path: &str, size: u32) -> Option<Com> {
        self.tick += 1;
        let k = (key.to_string(), size);
        let accent = key == self.np.path; // the playing track's cover always carries its colour
        if let Some(s) = self.covers.get_mut(&k) {
            s.used = self.tick;
            if s.pending || s.retry == 0 || s.retry > 2 {
                return s.bmp.clone();
            }
            // decoded while there was no render target: we are painting now, so there is one
            s.pending = true;
            let _ = self.jobs.send(img::Job { key: key.to_string(), path: path.to_string(), size, accent });
            return None;
        }
        self.request_cover(key, path, size, accent);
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
            let id = (d.key, d.size);
            // the TV window waits for the same picture on its own render target
            if let Some(w) = self.tvwin.as_mut().filter(|w| w.covers.get(&id).is_some_and(|s| s.pending)) {
                let bmp = d.img.as_ref().and_then(|i| w.gfx().bitmap(i.w, i.h, &i.px));
                let s = w.covers.get_mut(&id).unwrap();
                s.retry = if d.img.is_some() && bmp.is_none() { s.retry + 1 } else { 0 };
                (s.bmp, s.pending) = (bmp, false);
            }
            let bmp = d.img.as_ref().filter(|_| self.covers.contains_key(&id)).and_then(|i| self.g.bitmap(i.w, i.h, &i.px));
            let accent = d.img.as_ref().and_then(|i| i.accent);
            if let Some(a) = accent {
                if id.0 == self.np.path {
                    self.set_cover_accent(a);
                    self.publish_web(); // overlays follow the cover colour
                }
            }
            let lost = d.img.is_some() && bmp.is_none();
            let bytes = d.img.as_ref().filter(|_| !lost).map_or(0, |i| i.px.len());
            if let Some(s) = self.covers.get_mut(&id) {
                s.bmp = bmp;
                s.bytes = bytes;
                s.pending = false;
                s.accent = accent.or(s.accent);
                s.retry = if lost { s.retry + 1 } else { 0 };
            }
        }
        if any {
            self.evict_covers();
            self.invalidate_all();
        }
    }
    /// A decoded cover is cached for `key` (a folder, or a track path for the now-playing cover).
    pub fn has_cover(&self, key: &str) -> bool {
        self.covers.iter().any(|((k, _), s)| k == key && s.bmp.is_some())
    }
    /// Forgets the covers of a folder and its tracks, so the next paint reads them again.
    pub fn reload_covers(&mut self, dir: &str) {
        self.covers.retain(|(k, _), _| !k.starts_with(dir));
        if let Some(w) = self.tvwin.as_mut() {
            w.covers.retain(|(k, _), _| !k.starts_with(dir));
        }
        self.invalidate_all();
    }
    fn evict_covers(&mut self) {
        // well above what one screen shows at 4K (under 60 MB), or covers in view would be decoded over and over
        const MAX_BYTES: usize = 128 << 20;
        const MAX: usize = 400;
        if self.covers.len() <= MAX && self.covers.values().map(|s| s.bytes).sum::<usize>() <= MAX_BYTES {
            return;
        }
        let v = self.covers.iter().filter(|(_, s)| !s.pending).map(|(k, s)| (s.used, s.bytes, k.clone())).collect();
        for k in lru_excess(v, MAX, MAX_BYTES) {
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
        self.pl.auto = fb::autoplaylists(pls.count());
        let playing = pls.playing_location().filter(|(p, _)| *p == active).map(|(_, i)| i);
        let items = if active < pls.count() { pls.items(active) } else { Vec::new() };
        self.pl.focus = pls.focus(active);
        let mut s = PfcStr::new();
        let find = crate::find::Words::new(&self.search);
        let mut near = Vec::new(); // rows that match but for a typo, in case nothing else does
        let mut rows = Vec::with_capacity(items.len());
        let index_count = items.len();
        for (index, it) in items.into_iter().enumerate() {
            if let Some(tf) = &self.row_tf {
                tf.format(&it.handle, &mut s);
            }
            let f: Vec<&str> = s.as_str().splitn(crate::cols::BASE_FIELDS + self.cols.len(), '\t').collect();
            let get = |i: usize| f.get(i).copied().unwrap_or("").to_string();
            let row = PlRow {
                rating: crate::stats::stars(f.get(9).copied().unwrap_or("")),
                disc: disc_no(f.get(10).copied().unwrap_or("")),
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
                extra: (0..self.cols.len()).map(|i| get(crate::cols::BASE_FIELDS + i)).map(|v| if v == "?" { String::new() } else { v }).collect(), // "?" is foobar2000 for "no such tag"
            };
            if !find.is_empty() {
                let hay = crate::palette::fold(&format!("{} {} {} {}", row.title, row.artist, row.album, row.album_artist));
                if !find.hit(&hay) {
                    if rows.is_empty() && find.near(&hay) {
                        near.push(row);
                    }
                    continue;
                }
            }
            rows.push(row);
        }
        if rows.is_empty() {
            rows = near;
        }
        self.pl.playing_row = playing.and_then(|i| rows.binary_search_by_key(&i, |r| r.index).ok());
        self.pl.total = index_count;
        self.pl.queue_n = pls.queue_count();
        if let Some(r) = rows.first() {
            self.stats.probe(&r.handle);
        }
        self.pl.anchor = self.pl.anchor.filter(|&a| a < rows.len()); // a stale anchor would index past the rows
        self.pl.drop_row = None;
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
            let mut discs = disc_starts(rows[g.first..g.first + g.count].iter().map(|r| r.disc)).into_iter().map(|i| g.first + i).peekable();
            for r in g.first..g.first + g.count {
                if discs.next_if_eq(&r).is_some() {
                    lines.push(Line { kind: LineKind::Disc(r), y, h: DISC_H });
                    y += DISC_H;
                }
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
            View::Playlist if self.queue.open => self.queue_height(),
            View::Playlist => self.pl.height,
            View::Library if self.lib.open.is_some() => ALBUM_HEAD + self.lib.rows.len() as f32 * ALBUM_ROW + 16.0,
            View::Library if self.lib_group_list() => self.lib.gvisible.len() as f32 * crate::library::GROUP_ROW + 16.0,
            View::Library => self.lib_rows() as f32 * self.lib_row_h() + self.lib_geom().2,
            View::Radio => self.radio.rows.len() as f32 * crate::library::GROUP_ROW + 16.0,
            View::Visual => 0.0,
        }
    }
    pub fn scroll(&self) -> f32 {
        match self.view {
            View::Playlist if self.queue.open => self.queue.scroll,
            View::Playlist => self.pl.scroll,
            View::Library => self.lib.scroll,
            View::Radio => self.radio.scroll,
            View::Visual => 0.0,
        }
    }
    fn set_scroll(&mut self, v: f32) {
        let max = (self.content_h() - self.list().h()).max(0.0);
        let v = v.clamp(0.0, max);
        match self.view {
            View::Playlist if self.queue.open => self.queue.scroll = v,
            View::Playlist => self.pl.scroll = v,
            View::Library => self.lib.scroll = v,
            View::Radio => self.radio.scroll = v,
            View::Visual => {}
        }
    }
    pub(crate) fn clamp_scroll(&mut self) {
        self.set_scroll(self.scroll());
    }

    /// Line index under a y (list coordinates already offset by scroll).
    fn line_at(&self, y: f32) -> Option<usize> {
        let lines = &self.pl.lines;
        let i = lines.partition_point(|l| l.y + l.h <= y);
        lines.get(i).filter(|l| y >= l.y).map(|_| i)
    }

    /// Rebuilds the rows when they no longer describe the active playlist. Input handlers call this first:
    /// rows are otherwise rebuilt only when painting, and a click must never index with stale rows.
    fn sync_playlist(&mut self) {
        let stale = self.pls.as_ref().is_some_and(|p| {
            let a = p.active();
            a != self.pl.playlist || p.item_count(a) != self.pl.total
        });
        if self.pl.dirty || stale {
            self.rebuild_playlist();
        }
    }

    /// Selection or focus changed in the core: update the flags, keep the formatted rows.
    fn refresh_selection(&mut self) {
        let Some(pls) = &self.pls else { return };
        let pl = self.pl.playlist;
        let sel = pls.selection(pl);
        if pls.active() != pl || sel.len() != self.pl.total {
            self.pl.dirty = true;
        } else {
            for r in &mut self.pl.rows {
                r.selected = sel.get(r.index).copied().unwrap_or(false);
            }
            self.pl.focus = pls.focus(pl);
        }
        self.invalidate(self.list());
    }

    /// Play state changed: only the playing marker moves. On a new track the list follows it,
    /// unless the user is dragging something.
    fn update_playing_row(&mut self, follow: bool) {
        let follow = follow && self.view == View::Playlist && self.mode == Mode::Full && self.drag == Drag::None;
        if self.pl.dirty {
            if !follow {
                return; // the next paint rebuilds everything anyway
            }
            self.rebuild_playlist();
        } else if let Some(pls) = &self.pls {
            let pl = self.pl.playlist;
            let playing = pls.playing_location().filter(|(p, _)| *p == pl).map(|(_, i)| i);
            self.pl.playing_row = playing.and_then(|i| self.pl.rows.binary_search_by_key(&i, |r| r.index).ok());
        }
        if let (true, Some(r)) = (follow, self.pl.playing_row) {
            self.ensure_row_visible(r);
        }
        self.invalidate(self.main());
    }

    /// Scrolls to playlist item `index` if the search filter shows it.
    fn show_index(&mut self, index: usize) {
        if let Ok(r) = self.pl.rows.binary_search_by_key(&index, |r| r.index) {
            self.ensure_row_visible(r);
            self.invalidate(self.main());
        }
    }

    /// Activates the playlist that is playing and scrolls to the playing track.
    pub fn jump_to_playing(&mut self) {
        let Some((pl, i)) = self.pls.as_ref().and_then(|p| p.playing_location()) else { return };
        self.set_view(View::Playlist);
        if let Some(p) = &self.pls {
            p.set_active(pl);
        }
        self.rebuild_playlist();
        self.show_index(i);
        self.invalidate(self.main());
    }

    /// Index in `lines` of row `row` (lines are headers, disc lines and rows in row order).
    pub fn line_of_row(&self, row: usize) -> Option<usize> {
        let groups = &self.pl.groups;
        let i = self.pl.lines.partition_point(|l| match l.kind {
            LineKind::Row(r) => r < row,
            LineKind::Disc(r) => r <= row,
            LineKind::Header(g) => groups.get(g).is_some_and(|g| g.first <= row),
        });
        self.pl.lines.get(i).filter(|l| matches!(l.kind, LineKind::Row(r) if r == row)).map(|_| i)
    }

    pub fn ensure_row_visible(&mut self, row: usize) {
        if let Some(l) = self.line_of_row(row).map(|i| &self.pl.lines[i]) {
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
        Rect::xywh(m.r - 20.0 - (3 - i) as f32 * 34.0, m.t + 48.0, 30.0, 26.0)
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
        Rect::xywh(m.l + 16.0, m.t + 46.0, 150.0, 30.0)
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
        let tf = Script::compile(self.lib_row_format(ai));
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
    pub(crate) fn close_album(&mut self) {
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
            let f: Vec<&str> = s.as_str().splitn(7, '\t').collect();
            let get = |i: usize| f.get(i).copied().unwrap_or("").to_string();
            if get(4).starts_with("http") {
                continue; // a radio station of the Radio playlist is no album
            }
            let key = format!("{}\u{1}{}", get(0).to_lowercase(), get(1).to_lowercase());
            let idx = *map.entry(key).or_insert_with(|| {
                albums.push(Album {
                    artist: get(0),
                    title: get(1),
                    year: get(2),
                    path: get(4).strip_prefix("file://").map(str::to_string).unwrap_or(get(4)),
                    tracks: Vec::new(),
                    genres: Vec::new(),
                    added: String::new(),
                });
                albums.len() - 1
            });
            let a = &mut albums[idx];
            for g in f.get(5).copied().unwrap_or("").split(';').map(str::trim).filter(|g| !g.is_empty()) {
                if !a.genres.iter().any(|x| x == g) {
                    a.genres.push(g.to_string());
                }
            }
            if let Some(added) = f.get(6).filter(|d| **d > a.added.as_str()) {
                a.added = added.to_string();
            }
            a.tracks.push((get(3), h));
        }
        for a in &mut albums {
            a.tracks.sort_by(|x, y| x.0.cmp(&y.0));
        }
        albums.sort_by(|a, b| {
            (a.artist.to_lowercase(), &a.year, a.title.to_lowercase()).cmp(&(b.artist.to_lowercase(), &b.year, b.title.to_lowercase()))
        });
        let group = self.lib_group_key();
        self.lib.albums = albums;
        self.lib_rebuilt(group);
        self.filter_library();
    }
    /// The Media Library changed: rebuild the albums, keep the scroll position and the open album.
    fn reload_library(&mut self) {
        let open = self.lib.open.and_then(|i| self.lib.albums.get(i)).map(|a| (a.artist.clone(), a.title.clone()));
        let (scroll, back) = (self.lib.scroll, self.lib.back_scroll);
        self.lib.built = false;
        self.build_library();
        if let Some(i) = open.and_then(|(artist, title)| self.lib.albums.iter().position(|a| a.artist == artist && a.title == title)) {
            self.open_album(i);
            self.lib.back_scroll = back;
        }
        self.lib.scroll = scroll;
        self.clamp_scroll();
        self.invalidate(self.main());
    }
    fn filter_library(&mut self) {
        self.lib_refilter(); // a new search shows the matching albums or groups
    }
    pub fn play_album(&mut self, i: usize, start: usize) {
        let Some(a) = self.lib.albums.get(i) else { return };
        let handles: Vec<Ptr> = a.tracks.iter().map(|(_, h)| h.clone()).collect();
        self.play_tracks(&handles, start);
    }
    /// Plays `handles` from track `start` in the "Nova" playlist.
    pub fn play_tracks(&mut self, handles: &[Ptr], start: usize) {
        let Some(pls) = &self.pls else { return };
        // the playlist Nova made itself wins over another one that happens to be called "Nova"
        let pl = self.nova_pl.filter(|&i| i < pls.count() && pls.name(i) == "Nova").unwrap_or_else(|| pls.find_or_create("Nova"));
        self.nova_pl = Some(pl);
        pls.undo_backup(pl); // Ctrl+Z brings back what the playlist held
        pls.remove(pl, &Bits::new(BitsKind::All(true)));
        pls.insert(pl, 0, &handles);
        pls.set_active(pl);
        pls.play(pl, start);
        self.pl.dirty = true;
    }

    // ---------- lyrics ----------
    pub fn load_lyrics(&mut self, tag: &str) {
        self.lyrics = Lyrics { path: self.np.path.clone(), ..Default::default() };
        let saved = self.find_lrc();
        let blank = saved.as_ref().is_some_and(|f| f.1.trim().is_empty()); // removed by hand: not downloaded again
        let text = saved.filter(|_| !blank).map(|f| (Some(f.0), f.1)).or_else(|| (!tag.trim().is_empty()).then(|| (None, tag.to_string())));
        let own = self.lyrics_file();
        if let Some((file, t)) = text {
            let l = crate::lrc::parse(&t);
            if !l.synced {
                self.lyrics.text = l.lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join("\n");
            }
            self.lyrics.file = file.filter(|f| own.as_ref().is_some_and(|o| o.parent() == f.parent()));
            (self.lyrics.synced, self.lyrics.lines, self.lyrics.words, self.lyrics.offset) = (l.synced, l.lines, l.words, l.offset);
            self.lyrics.trans = l.trans;
            self.lyric_heights();
        } else if self.lyrics_online && !blank {
            if let Some(dest) = own {
                crate::lyrics::fetch(self.hwnd, &self.np.artist, &self.np.title, self.np.length, dest);
            }
        }
        self.update_lyric_line(true);
    }
    /// LRCLIB answered for the playing track: show it unless the track has lyrics already.
    pub fn on_lyrics_ready(&mut self) {
        if let Some((path, found)) = crate::lyrics::take_found() {
            self.lyrics_found(path, found);
        }
        if self.lyrics.lines.is_empty() {
            self.load_lyrics("");
        }
    }
    pub fn lrc_name(&self) -> String {
        let safe = |s: &str| s.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect::<String>();
        format!("{} - {}", safe(&self.np.artist), safe(&self.np.title))
    }
    /// Recomputes the current synced line; invalidates the lyrics area when it changes.
    pub fn update_lyric_line(&mut self, force: bool) {
        if !self.lyrics.synced {
            let sec = self.pos as i64;
            if force || (!self.lyrics.lines.is_empty() && self.lyrics.current != Some(sec as usize)) {
                self.lyrics.current = Some(sec.max(0) as usize); // unsynced: holds the last painted second
                // the text only moves by itself when it is taller than its box and was not scrolled by hand
                let still = self.lyrics.manual.is_some() || self.lyrics.height.is_some_and(|(_, th)| th <= self.lyrics_rect().h() - 20.0);
                if force || !still {
                    self.invalidate(self.lyrics_rect());
                }
            }
            return;
        }
        let t = self.pos + self.lyrics.lead();
        let cur = self.lyrics.lines.partition_point(|(ts, _)| *ts <= t).checked_sub(1);
        if cur != self.lyrics.current || force {
            let moved = cur != self.lyrics.current;
            self.lyrics.current = cur;
            self.invalidate(self.lyrics_rect());
            self.tvwin_dirty();
            if moved {
                self.hover_again();
            }
            if moved && self.web_on && (self.ov.lyric || crate::web::guests()) {
                self.publish_web(); // the overlay and the guests' page show the line
            }
        }
        self.lyric_words();
        self.desk_sync();
    }

    /// Scroll offset of unsynced lyrics of height `th` in a box `inner_h` high: set by hand, else it
    /// follows the song position.
    pub fn lyrics_offset(&self, th: f32, inner_h: f32) -> f32 {
        let max = (th - inner_h).max(0.0);
        match self.lyrics.manual {
            Some(m) => m.min(max),
            None if self.np.length > 0.0 => max * (self.pos / self.np.length).clamp(0.0, 1.0) as f32,
            None => 0.0,
        }
    }

    // ---------- timer: position, lyrics, spectrum ----------
    pub fn on_timer(&mut self) {
        self.update_timer(); // the spectrum may have been switched from the settings window
        let Some(pb) = &self.pb else { return };
        let old = self.pos;
        self.pos = pb.position();
        self.ab_tick();
        let small = self.away();
        if small && self.tvwin.is_none() {
            self.taskbar_sync(); // nothing else is on screen
            if self.desk.is_some() {
                self.update_lyric_line(false); // but the desktop lyrics
            }
            return;
        }
        if old.floor() != self.pos.floor() {
            self.tvwin_dirty();
            self.taskbar_sync();
        }
        if old.floor() != self.pos.floor() || self.seek_moved(old) {
            self.invalidate(Rect::new(self.side_w(), self.h - 34.0, self.w, self.h));
        }
        if old.floor() != self.pos.floor() {
            self.np_file_update();
        }
        self.fade_tick();
        if self.mode == Mode::Tv || self.tvwin.is_some() {
            self.tv_tick();
        }
        self.update_lyric_line(false);
        self.wave_sample();
        let bars = !small && self.show_spectrum && self.mode == Mode::Full;
        let vis = !small && self.view == View::Visual && self.mode == Mode::Full;
        let back = self.tv.visual() && (self.mode == Mode::Tv || self.tvwin.is_some());
        // the filter bank runs only while something shows its bands
        let fed = (bars || back || (vis && self.vis.uses_bands())) && self.feed_bank();
        if back && fed {
            self.tv_visual();
        }
        if bars && fed {
            self.update_spectrum();
        }
        if vis {
            self.update_visual(fed);
        }
    }
    fn seek_moved(&self, old: f64) -> bool {
        if self.np.length <= 0.0 {
            return false;
        }
        let w = (self.seek_rect().w() * self.g.scale()) as f64;
        ((old / self.np.length) * w).floor() != ((self.pos / self.np.length) * w).floor()
    }
    /// Runs the audio played since the last tick through the filter bank; false when nothing new played.
    fn feed_bank(&mut self) -> bool {
        if self.spec.is_none() {
            self.spec = Spectrum::new();
        }
        let Some(sp) = self.spec.as_mut() else { return false };
        let Some((d, ch, sr)) = sp.pcm_new() else { return false };
        self.bank.feed(d, ch, sr);
        self.levels = self.bank.levels();
        true
    }
    fn update_spectrum(&mut self) {
        const B: usize = crate::bank::BANDS;
        let mut changed = false;
        for b in 0..SPEC_BARS {
            // each bar takes the loudest of its bands, both channels
            let (i0, i1) = (b * B / SPEC_BARS, ((b + 1) * B / SPEC_BARS).max(b * B / SPEC_BARS + 1));
            let nv = (i0..i1).fold(0.0f32, |m, i| m.max(self.levels[0][i]).max(self.levels[1][i]));
            if (nv - self.bars[b]).abs() > 0.002 {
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
        if self.palette.is_some() {
            return self.pal_hit(x, y);
        }
        if self.big_cover {
            return Hit::None;
        }
        if self.mode != Mode::Full {
            for h in [Hit::Prev, Hit::Play, Hit::Next, Hit::ModeFull] {
                if self.btn(h).contains(x, y) {
                    return h;
                }
            }
            if self.mode == Mode::Mini && self.seek_rect().inset(0.0, -6.0).contains(x, y) {
                return Hit::Seek;
            }
            return self.lyric_hit(x, y).map_or(Hit::None, Hit::Lyric);
        }
        if let Some(p) = &self.pop {
            if p.rect.contains(x, y) {
                if p.max_scroll() > 0.0 && x >= p.rect.r - 14.0 && y >= p.rect.t + p.head {
                    return Hit::PopBar;
                }
                return p.item_at(y).map_or(Hit::None, Hit::PopItem);
            }
        }
        for h in [Hit::Menu, Hit::Theme, Hit::WinMin, Hit::WinMax, Hit::WinClose, Hit::ViewTab(View::Playlist), Hit::ViewTab(View::Library), Hit::ViewTab(View::Radio), Hit::ViewTab(View::Visual), Hit::Prev, Hit::Play, Hit::Next, Hit::Stop, Hit::Order, Hit::Eq, Hit::Device, Hit::Mute] {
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
        if self.time_rect().contains(x, y) {
            return Hit::Time;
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
            if let Some(h) = [Hit::QueueClear, Hit::QueueSave].into_iter().find(|&h| self.btn(h).contains(x, y)) {
                return h;
            }
            if let Some(h) = self.col_hit(x, y) {
                return h;
            }
        }
        if self.view == View::Visual {
            if let Some(i) = (0..crate::vis::MODES.len() as u32).find(|&i| self.vis_chip(i).contains(x, y)) {
                return Hit::VisMode(i);
            }
        }
        if self.view == View::Library {
            if let Some(h) = self.lib_head_hit(x, y) {
                return h;
            }
        }
        if self.view == View::Radio {
            if let Some(h) = self.radio_head_hit(x, y) {
                return h;
            }
        }
        if self.np.valid && self.sig_btn.w() > 0.0 && self.side().contains(x, y) && self.sig_btn.inset(-4.0, -4.0).contains(x, y) {
            return Hit::Signal;
        }
        if let Some(r) = self.np_stars().filter(|r| self.stats.can_rate() && r.contains(x, y)) {
            return Hit::NpRate(crate::stats::star_at(r, x));
        }
        if self.bio_chip().is_some_and(|r| r.inset(-4.0, -4.0).contains(x, y)) {
            return Hit::NpArtist;
        }
        if self.bio_link().is_some_and(|r| r.contains(x, y)) {
            return Hit::BioLink;
        }
        if let Some(i) = self.lyric_hit(x, y) {
            return Hit::Lyric(i);
        }
        if self.scrollbar().inset(-4.0, 0.0).contains(x, y) && self.content_h() > self.list().h() {
            return Hit::Scrollbar;
        }
        let l = self.list();
        if l.contains(x, y) && m.contains(x, y) {
            match self.view {
                View::Playlist if self.queue.open => {
                    if let Some(i) = self.queue_row_at(y) {
                        return Hit::QueueRow(i);
                    }
                }
                View::Playlist => {
                    if let Some(i) = self.line_at(y - l.t + self.pl.scroll) {
                        return self.rate_hit(i, x).unwrap_or(Hit::Line(i));
                    }
                }
                View::Library if self.lib_group_list() => {
                    if let Some(i) = self.group_at(y) {
                        return Hit::Group(i);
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
                View::Radio => {
                    if let Some(h) = self.radio_hit(x, y) {
                        return h;
                    }
                }
                View::Visual => {}
            }
        }
        if (self.radio_off() || (self.view == View::Library && self.lib.albums.is_empty())) && self.lib_setup_rect().contains(x, y) {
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
            Drag::PopScroll(grab) => {
                if let Some(p) = self.pop.as_mut() {
                    p.drag_to(y - grab);
                    let r = p.rect;
                    self.invalidate(r);
                }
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
            Drag::Rows { y0, line, click, active } => {
                // shortcut: no reordering in a filtered list, hidden rows have no place in the visible order
                if (!active && (y - y0).abs() < 5.0) || !self.search.is_empty() {
                    return;
                }
                self.drag = Drag::Rows { y0, line, click, active: true };
                // shortcut: dragging past an edge scrolls only while the mouse moves; a timer would make it continuous
                let l = self.list();
                if y < l.t + 12.0 {
                    self.set_scroll(self.pl.scroll - ROW_H);
                } else if y > l.b - 12.0 {
                    self.set_scroll(self.pl.scroll + ROW_H);
                }
                self.pl.drop_row = Some(self.drop_row_at(y));
                self.invalidate(self.main());
                return;
            }
            Drag::Queue { y0, row, active } => {
                if active || (y - y0).abs() >= 5.0 {
                    self.drag = Drag::Queue { y0, row, active: true };
                    self.queue.drop = Some(self.queue_drop_at(y));
                    self.invalidate(self.main());
                }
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
            if self.tip.is_some() || self.tip_text(old).is_some() {
                self.hide_tip(); // not for every row the mouse crosses
            }
            if self.mode == Mode::Full && self.tip_text(h).is_some() {
                unsafe { SetTimer(self.hwnd, TIMER_TIP, 500, std::ptr::null()) };
            }
        }
    }
    /// Row before which a drop at window y lands (rows.len(): after the last one).
    fn drop_row_at(&self, y: f32) -> usize {
        let ly = y - self.list().t + self.pl.scroll;
        let i = self.pl.lines.partition_point(|l| l.y + l.h * 0.5 <= ly);
        self.pl.lines[i..].iter().find_map(|l| if let LineKind::Row(r) = l.kind { Some(r) } else { None }).unwrap_or(self.pl.rows.len())
    }
    /// Moves the selected rows before row `at`, as one undoable step.
    fn move_selected(&mut self, at: usize) {
        let Some(pls) = &self.pls else { return };
        let pl = self.pl.playlist;
        if !self.search.is_empty() || self.pl.rows.len() != pls.item_count(pl) {
            return;
        }
        let sel: Vec<bool> = self.pl.rows.iter().map(|r| r.selected).collect();
        let order = reorder_order(&sel, at);
        if order.iter().enumerate().any(|(i, &o)| i != o) {
            pls.undo_backup(pl);
            pls.reorder_items(pl, &order);
            self.pl.dirty = true;
        }
    }
    /// Where files dropped at (x, y) go: the active playlist, before the row under the mouse or at the end.
    pub fn drop_target(&mut self, x: f32, y: f32) -> (usize, usize) {
        self.sync_playlist();
        let at = match self.hit(x, y) {
            Hit::Line(i) | Hit::Rate(i, _) if self.mode == Mode::Full => match self.pl.lines.get(i).map(|l| l.kind) {
                Some(LineKind::Row(r) | LineKind::Disc(r)) => self.pl.rows.get(r),
                Some(LineKind::Header(g)) => self.pl.groups.get(g).and_then(|g| self.pl.rows.get(g.first)),
                None => None,
            }
            .map(|r| r.index),
            _ => None,
        };
        (self.pl.playlist, at.unwrap_or(usize::MAX))
    }
    pub fn open_pop(&mut self, kind: PopKind) {
        let mut items: Vec<(String, bool)> = Vec::new();
        let (mut devs, mut acts) = (Vec::new(), Vec::new());
        match kind {
            PopKind::Order => {
                if let Some(p) = &self.pls {
                    let cur = p.order();
                    items = (0..p.order_count()).map(|i| (crate::draw::order_label_pub(&p.order_name(i)), i == cur)).collect();
                }
                items.push((String::new(), false)); // separator
                let sac = self.pb.as_ref().is_some_and(|p| p.stop_after_current());
                items.push((crate::lang::tr("Stop after current").to_string(), sac));
                items.push((crate::lang::tr("Endless play").to_string(), self.endless.on));
                items.push((String::new(), false));
                items.push((format!("{}…", crate::lang::tr("Sleep timer")), self.sleep.choice != 0));
            }
            PopKind::Sleep => {
                // the choices in two blocks (minutes, tracks), then the fade switch
                for c in 0..crate::sleep::CHOICES {
                    if c == 6 {
                        items.push((String::new(), false));
                    }
                    items.push((crate::sleep::label(c), c == self.sleep.choice));
                }
                items.push((String::new(), false));
                items.push((crate::lang::tr("Fade out over the last 10 s").to_string(), self.sleep.fade));
            }
            PopKind::Playlists => (items, acts) = self.sel_rows(),
            PopKind::Deleted => (items, acts) = self.deleted_rows(),
            PopKind::LibSort => {
                let n = if self.stats.added { 4 } else { 3 };
                items = (0..n).map(|i| (crate::lang::tr(crate::library::SORTS[i]).to_string(), i as u32 == self.lib.sort)).collect();
            }
            PopKind::RadioLang => items = self.radio_lang_rows(),
            PopKind::Signal => items = self.signal_rows(),
            PopKind::Lyrics => items = self.lyrics_pop_rows(),
            PopKind::Device => {
                (items, devs) = self.device_rows();
            }
        }
        if items.is_empty() {
            return;
        }
        let h = items.iter().map(|(s, _)| if s.is_empty() { POP_SEP } else { POP_ROW }).sum::<f32>() + 12.0;
        let head = if kind == PopKind::Playlists { POP_ROW + 8.0 } else { 0.0 };
        let rect = if matches!(kind, PopKind::Playlists | PopKind::Deleted) {
            // drops down from the selector; a list longer than the window scrolls with the wheel
            let b = self.pl.tabs.get(self.pl.playlist).map_or(Rect::xywh(self.main().l + 16.0, self.main().t + 10.0, 200.0, 30.0), |t| t.1);
            let w = 380.0f32.max(b.w());
            Rect::new(b.l, b.b + 6.0, b.l + w, (b.b + 6.0 + head + h).min(self.h - BOTTOM - 6.0))
        } else if kind == PopKind::LibSort {
            let b = self.lib_sort_rect();
            Rect::new(b.l, b.b + 6.0, b.l + 200.0, b.b + 6.0 + h)
        } else if kind == PopKind::RadioLang {
            let b = self.radio_lang_rect();
            Rect::new(b.r - 220.0, b.b + 6.0, b.r, (b.b + 6.0 + h).min(self.h - BOTTOM - 6.0))
        } else if kind == PopKind::Signal {
            // drops down from the icon, over the lyrics
            let (b, w) = (self.sig_btn, 450.0f32);
            let l = (b.cx() - w / 2.0).clamp(8.0, (self.w - w - 8.0).max(8.0));
            Rect::new(l, b.b + 8.0, l + w, (b.b + 8.0 + h).min(self.h - BOTTOM - 6.0))
        } else if kind == PopKind::Lyrics {
            // over the lyrics box, higher up when the list is longer than that
            let (b, floor) = (self.lyrics_rect(), self.h - BOTTOM - 6.0);
            let t = b.t.min(floor - h).max(TOP + 6.0);
            Rect::new(b.l, t, (b.l + 640.0).min(self.w - 8.0), (t + h).min(floor))
        } else {
            let order = kind != PopKind::Device; // the sleep list opens from the order list, above the same button
            let b = self.btn(if order { Hit::Order } else { Hit::Device });
            let w = if order { 230.0 } else { 420.0 };
            let l = if order { b.l } else { b.r - w }.clamp(8.0, (self.w - w - 8.0).max(8.0));
            Rect::new(l, (b.t - 8.0 - h).max(TOP), l + w, b.t - 8.0)
        };
        let playing = self.sel_playing(&acts);
        let mut pop = Pop { kind, items, devs, acts, playing, rect, scroll: 0.0, content: h, head };
        if let Some(cur) = pop.items.iter().position(|i| i.1) {
            pop.scroll = (pop.row(cur).cy() - rect.cy()).clamp(0.0, pop.max_scroll()); // open on the current item
        }
        self.pop = Some(pop);
        self.invalidate(rect.inset(-2.0, -2.0));
        self.invalidate(self.bottom());
    }
    pub fn close_pop(&mut self) {
        if let Some(p) = self.pop.take() {
            self.invalidate(p.rect.inset(-2.0, -2.0));
            self.invalidate(self.bottom());
            if p.kind == PopKind::Signal {
                self.invalidate_hit(Hit::Signal);
            }
        }
    }
    fn pop_pick(&mut self, i: usize) {
        let Some(p) = self.pop.as_ref() else { return };
        // order list: the orders, separator, stop after current, endless play, separator, sleep timer
        let (kind, n_orders) = (p.kind, p.items.len().saturating_sub(5));
        match kind {
            PopKind::Order if i < n_orders => {
                if let Some(pls) = &self.pls {
                    pls.set_order(i);
                    self.order_name = pls.order_name(i);
                }
            }
            PopKind::Order if i == n_orders + 1 => {
                if let Some(pb) = &self.pb {
                    pb.set_stop_after_current(!pb.stop_after_current());
                }
            }
            PopKind::Order if i == n_orders + 2 => self.endless_toggle(),
            PopKind::Order => {
                self.close_pop();
                return self.open_pop(PopKind::Sleep);
            }
            // rows 0..=5 and 7..=12 are the choices, the last row is the fade switch
            PopKind::Sleep if i + 1 == p.items.len() => self.sleep_toggle_fade(),
            PopKind::Sleep => self.sleep_set(if i > 6 { i - 1 } else { i }),
            PopKind::Device => {
                if let Some(a) = p.devs.get(i).copied() {
                    self.device_pick(a);
                }
            }
            PopKind::Signal => {}
            PopKind::RadioLang => self.radio_lang_pick(i),
            PopKind::Lyrics => self.run_later(crate::palette::Cmd::LyricsPick(i)), // saving may ask something
            PopKind::LibSort => {
                self.lib.sort = i as u32;
                self.lib.sel = None;
                self.lib_refilter();
                self.save_config();
                self.invalidate(self.main());
            }
            PopKind::Playlists | PopKind::Deleted => {
                if let Some(&a) = p.acts.get(i) {
                    self.sel_pick(a);
                }
                return;
            }
        }
        self.close_pop();
    }
    fn invalidate_hit(&self, h: Hit) {
        match h {
            Hit::Line(i) => {
                // only this row: moving over the list repaints two rows, not the whole list
                if let Some(ln) = self.pl.lines.get(i) {
                    let l = self.list();
                    let y = l.t + ln.y - self.pl.scroll;
                    let r = Rect::new(l.l - 4.0, y.max(l.t), l.r, (y + ln.h).min(l.b));
                    if r.b > r.t {
                        self.invalidate(r);
                    }
                }
            }
            Hit::Rate(i, _) => self.invalidate_hit(Hit::Line(i)),
            Hit::NpRate(_) => self.invalidate(self.np_stars().unwrap_or_default()),
            Hit::NpArtist => self.invalidate(self.bio_chip().unwrap_or_default().inset(-6.0, -6.0)),
            Hit::BioLink => self.invalidate(self.lyrics_rect()),
            Hit::Lyric(i) => {
                if let Some(r) = self.lyric_rows() {
                    self.invalidate_part(r.row(i));
                }
            }
            Hit::Signal => self.invalidate(self.sig_btn.inset(-6.0, -6.0)),
            Hit::Group(i) => self.invalidate(self.group_row_rect(i)),
            Hit::Radio(i) | Hit::RadioStar(i) => self.invalidate(self.radio_row_rect(i)),
            Hit::RadioTab(_) | Hit::RadioLang => self.invalidate(Rect::new(self.main().l, self.main().t, self.main().r, self.list().t)),
            Hit::LibTab(_) | Hit::LibSort => self.invalidate(Rect::new(self.main().l, self.main().t, self.main().r, self.main().t + crate::library::HEAD)),
            Hit::Album(_) | Hit::Scrollbar | Hit::PlTab(_) | Hit::NewPl | Hit::LibSetup | Hit::LibBack | Hit::AlbumPlay | Hit::AlbumTrack(_) | Hit::QueueRow(_) | Hit::QueueClear | Hit::QueueSave | Hit::ColHead(_) => self.invalidate(self.main()),
            Hit::None | Hit::Cover => {}
            Hit::Pal(_) => self.invalidate(self.pal_rect()),
            Hit::Seek | Hit::Volume | Hit::Spectrum | Hit::Time => self.invalidate(self.bottom()),
            Hit::PopItem(_) | Hit::PopBar => {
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

    /// Volume up or down by `d` dB; under -60 dB it is off.
    pub fn nudge_volume(&mut self, d: f32) {
        let from = if self.vol_db <= -99.0 && d > 0.0 { -60.0 } else { self.vol_db };
        let db = (from + d).min(0.0);
        let db = if db < -60.0 { -100.0 } else { db };
        if let Some(pb) = &self.pb {
            pb.set_volume(db);
        }
        self.vol_db = db; // key repeat adds up without waiting for the core's callback
        self.invalidate(self.bottom());
    }
    /// Mute remembers the volume and gives it back.
    pub fn toggle_mute(&mut self) {
        let Some(pb) = &self.pb else { return };
        if self.vol_db <= -99.0 {
            pb.set_volume(self.pre_mute);
        } else {
            self.pre_mute = self.vol_db;
            pb.set_volume(-100.0);
        }
    }
    pub fn seek_by(&mut self, secs: f64) {
        let Some(pb) = &self.pb else { return };
        if pb.is_playing() && pb.can_seek() {
            let t = (pb.position() + secs).max(0.0);
            pb.seek(if self.np.length > 0.0 { t.min(self.np.length) } else { t });
        }
    }

    /// Mouse down. Returns a popup to show outside of the app borrow.
    pub fn on_down(&mut self, x: f32, y: f32, ctrl: bool, shift: bool) -> Option<Popup> {
        self.sync_playlist();
        self.hide_tip();
        let h = self.hit(x, y);
        let now = unsafe { GetTickCount64() };
        let dbl = self.last_click.1 == h && now - self.last_click.0 < unsafe { GetDoubleClickTime() } as u64;
        self.last_click = (now, h);
        if self.palette.is_none() && self.big_cover {
            self.show_big_cover(false);
            return None;
        }
        if self.palette.is_some() {
            match h {
                Hit::Pal(i) => self.pal_run(i),
                _ if !self.pal_rect().contains(x, y) => self.pal_close(),
                _ => {}
            }
            return None;
        }
        if self.pop.as_ref().is_some_and(|p| p.rect.contains(x, y) && y < p.rect.t + p.head) {
            return None; // the find line: typing already goes there
        }
        // a click outside an open popover only closes it
        if let (Hit::PopBar, Some(p)) = (h, self.pop.as_mut()) {
            let th = p.thumb().unwrap_or_default();
            // beside the thumb: it jumps there first
            let grab = if y >= th.t && y < th.b { y - th.t } else { th.h() / 2.0 };
            p.drag_to(y - grab);
            let r = p.rect;
            self.drag = Drag::PopScroll(grab);
            unsafe { SetCapture(self.hwnd) };
            self.invalidate(r);
            return None;
        }
        if self.pop.is_some() && !matches!(h, Hit::PopItem(_)) {
            let was = self.pop.as_ref().map(|p| p.kind);
            self.close_pop();
            if let (Hit::PlTab(i), true, false) = (h, dbl, self.queue.open) {
                self.pl_start_rename(i); // the first click of the double-click opened the list
                return None;
            }
            if matches!((h, was), (Hit::Order, Some(PopKind::Order | PopKind::Sleep)) | (Hit::Device, Some(PopKind::Device)) | (Hit::PlTab(_), Some(PopKind::Playlists | PopKind::Deleted)) | (Hit::LibSort, Some(PopKind::LibSort)) | (Hit::RadioLang, Some(PopKind::RadioLang)) | (Hit::Signal, Some(PopKind::Signal))) || !h.clickable() {
                return None;
            }
        }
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
            Hit::VisMode(i) => self.vis_set(i),
            Hit::PlTab(i) if dbl && !self.queue.open => self.pl_start_rename(i),
            Hit::PlTab(_) => {
                self.sel.find.clear();
                self.open_pop(PopKind::Playlists);
            }
            Hit::ColHead(i) => self.col_sort(i),
            Hit::NewPl => {
                let r = self.new_tab_rect();
                return Some(Popup::AddMenu(r.l as i32, r.b as i32));
            }
            Hit::Time => {
                self.time_left = !self.time_left;
                self.save_config();
                self.invalidate(self.bottom());
            }
            Hit::Prev => pb.map_or((), |p| p.start(fb::CMD_PREV)),
            Hit::Next => pb.map_or((), |p| p.start(fb::CMD_NEXT)),
            Hit::Stop => pb.map_or((), |p| p.stop()),
            Hit::Play => self.play_pause(),
            Hit::Order => self.open_pop(PopKind::Order),
            Hit::Device => self.open_pop(PopKind::Device),
            Hit::Signal => self.open_pop(PopKind::Signal),
            Hit::Eq => self.eq_open(),
            Hit::PopItem(i) => self.pop_pick(i),
            Hit::Pal(_) | Hit::PopBar => {} // handled above
            Hit::Mute => self.toggle_mute(),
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
                self.update_timer();
                self.save_config();
                self.invalidate(self.bottom());
            }
            Hit::Cover if dbl && self.np.valid => self.show_big_cover(true),
            Hit::Cover => self.jump_to_playing(),
            Hit::Scrollbar => {
                let (thumb_h, track) = self.thumb_metrics();
                let max = (self.content_h() - self.list().h()).max(1.0);
                let thumb_t = self.scrollbar().t + (track - thumb_h) * self.scroll() / max;
                let grab = if y >= thumb_t && y <= thumb_t + thumb_h { y - thumb_t } else { thumb_h / 2.0 };
                self.drag = Drag::Scroll(grab);
                unsafe { SetCapture(self.hwnd) };
                self.on_move(x, y);
            }
            Hit::Line(i) => {
                let selected = match self.pl.lines.get(i).map(|l| l.kind) {
                    Some(LineKind::Row(r)) => self.pl.rows.get(r).map(|r| r.selected),
                    _ => None,
                };
                match selected {
                    // a plain press on a row may become a reorder drag
                    Some(was) if !ctrl && !shift && !dbl => {
                        if !was {
                            self.click_line(i, false, false, false);
                        }
                        self.drag = Drag::Rows { y0: y, line: i, click: was, active: false };
                        unsafe { SetCapture(self.hwnd) };
                    }
                    _ => self.click_line(i, ctrl, shift, dbl),
                }
            }
            Hit::Group(i) if self.tree_click(i, x) => {}
            // one click selects, the second opens / drills in / plays
            Hit::Album(i) | Hit::Group(i) | Hit::AlbumTrack(i) => {
                if dbl {
                    self.lib_activate(i);
                } else {
                    self.lib.sel = Some(i);
                    self.invalidate(self.main());
                }
            }
            Hit::LibBack => self.lib_back(),
            Hit::LibTab(i) => self.lib_set_tab(crate::library::LibTab::ALL[(i as usize).min(crate::library::LibTab::ALL.len() - 1)]),
            Hit::LibSort => self.open_pop(PopKind::LibSort),
            Hit::Rate(line, n) => self.rate_line(line, n),
            Hit::NpRate(n) => self.rate_playing(n),
            Hit::NpArtist => self.bio_toggle(),
            Hit::BioLink => self.bio_open_link(),
            Hit::Lyric(i) => self.lyric_seek(i),
            Hit::AlbumPlay => {
                if let Some(ai) = self.lib.open {
                    self.play_album(ai, 0);
                }
            }
            Hit::LibSetup if self.radio_off() => self.radio_set(true),
            Hit::LibSetup => fb::library_preferences(),
            Hit::RadioTab(i) => self.radio_section(i),
            Hit::RadioLang => self.open_pop(PopKind::RadioLang),
            Hit::Radio(i) if dbl => self.radio_play(i),
            Hit::Radio(i) => {
                self.radio.sel = Some(i);
                self.invalidate(self.main());
            }
            Hit::RadioStar(i) => {
                if let Some(s) = self.radio.rows.get(i).cloned() {
                    self.radio_star(&s);
                }
            }
            Hit::QueueClear => self.queue_clear(),
            Hit::QueueSave => self.queue_to_playlist(),
            Hit::QueueRow(i) => {
                self.queue_select(i);
                if dbl {
                    self.queue_play(i);
                } else {
                    self.drag = Drag::Queue { y0: y, row: i, active: false };
                    unsafe { SetCapture(self.hwnd) };
                }
            }
            Hit::None => {
                if dbl && self.mode == Mode::Tv {
                    self.set_mode(Mode::Full);
                }
            }
        }
        None
    }

    pub fn set_mode(&mut self, m: Mode) {
        if m == Mode::Tv && self.mode != Mode::Tv {
            if self.tvwin.is_some() {
                return self.tvwin_close(); // F11 again
            }
            if let Some(s) = self.tv_target() {
                return self.tvwin_open(&s);
            }
        }
        if m == self.mode {
            if m == Mode::Full {
                self.tvwin_close();
            }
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
            self.big_cover = false;
            ShowWindow(self.edit, if m == Mode::Full { SW_SHOW } else { SW_HIDE });
            // WM_SIZE from SetWindowPos arrived while the app was borrowed and was skipped
            let mut rc = RECT::default();
            GetClientRect(h, &mut rc);
            if rc.right > 0 && rc.bottom > 0 {
                self.on_resize(rc.right as u32, rc.bottom as u32);
            }
        }
        self.bars.iter_mut().for_each(|b| *b = 0.0);
        self.update_timer();
        self.full_redraw = true;
        self.invalidate_all();
    }

    pub fn on_up(&mut self) {
        if let Drag::Rows { line, click, active, .. } = self.drag {
            self.drag = Drag::None;
            unsafe { ReleaseCapture() };
            match self.pl.drop_row.take() {
                Some(at) if active => self.move_selected(at),
                _ if click && !active => self.click_line(line, false, false, false),
                _ => {}
            }
            self.invalidate(self.main());
            return;
        }
        if let Drag::Queue { row, active, .. } = self.drag {
            self.drag = Drag::None;
            unsafe { ReleaseCapture() };
            if let (Some(at), true) = (self.queue.drop.take(), active) {
                self.queue_move(row, at);
            }
            self.invalidate(self.main());
            return;
        }
        if self.drag == Drag::Volume {
            self.pre_mute = unmute_level(self.vol_db, self.pre_mute);
        }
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
        if self.drag != Drag::None || self.seek_preview.is_some() {
            // the seek preview, the scrollbar thumb and the drop line were drawn for a drag that is gone
            self.invalidate(self.bottom());
            self.invalidate(self.main());
        }
        self.drag = Drag::None;
        self.seek_preview = None;
        self.pl.drop_row = None;
        self.queue.drop = None;
    }

    /// Middle click on a row: add it to the playback queue.
    pub fn on_middle(&mut self, x: f32, y: f32) {
        self.sync_playlist();
        let Hit::Line(i) = self.hit(x, y) else { return };
        let Some(LineKind::Row(r)) = self.pl.lines.get(i).map(|l| l.kind) else { return };
        if let (Some(row), Some(pls)) = (self.pl.rows.get(r), &self.pls) {
            pls.queue_add(self.pl.playlist, row.index);
        }
    }

    /// Queue the selected rows (Some(true)), take them out (Some(false)), or toggle: out when all are queued.
    pub fn queue_selected(&mut self, add: Option<bool>) {
        let Some(pls) = &self.pls else { return };
        let pl = self.pl.playlist;
        let found: Vec<(usize, Option<usize>)> =
            self.pl.rows.iter().filter(|r| r.selected).map(|r| (r.index, pls.queue_find(&r.handle, pl, r.index))).collect();
        if found.is_empty() {
            return;
        }
        if add.unwrap_or_else(|| found.iter().any(|f| f.1.is_none())) {
            for (index, _) in found.iter().filter(|f| f.1.is_none()) {
                pls.queue_add(pl, *index);
            }
        } else {
            let mut mask = vec![false; pls.queue_count()];
            for q in found.iter().filter_map(|f| f.1) {
                if let Some(m) = mask.get_mut(q) {
                    *m = true;
                }
            }
            pls.queue_remove(&Bits::new(BitsKind::Set(mask)));
        }
        self.pl.queue_n = pls.queue_count();
        self.invalidate(self.list());
    }

    /// With a search active, rows the filter hides can still be selected in foobar2000: drop them, so
    /// commands that act on "the selection" only touch tracks the user sees.
    pub fn commit_visible_selection(&mut self) {
        let Some(pls) = &self.pls else { return };
        if self.search.is_empty() {
            return;
        }
        let mut sel = vec![false; self.pl.total];
        for r in self.pl.rows.iter().filter(|r| r.selected) {
            if let Some(s) = sel.get_mut(r.index) {
                *s = true;
            }
        }
        pls.set_selection(self.pl.playlist, &Bits::new(BitsKind::All(true)), &Bits::new(BitsKind::Set(sel)));
    }

    pub fn vis_set(&mut self, i: u32) {
        self.vis.clear();
        self.vis.mode = i;
        self.save_config();
        self.invalidate(self.main());
    }
    pub fn on_right_up(&mut self, x: f32, y: f32) -> Option<Popup> {
        self.sync_playlist();
        self.hide_tip();
        let s = self.g.scale();
        let mut p = POINT { x: (x * s) as i32, y: (y * s) as i32 };
        unsafe { ClientToScreen(self.hwnd, &mut p) };
        if self.palette.is_some() || self.big_cover {
            return None;
        }
        // right-click on a playlist or folder in the list: its menu (rename, duplicate, sort, delete...)
        let act = match (self.hit(x, y), &self.pop) {
            (Hit::PlTab(_), _) if self.queue.open => Some(crate::folders::Act::None),
            (Hit::PlTab(i), _) => Some(crate::folders::Act::List(i, false)),
            (Hit::PopItem(i), Some(p)) => p.acts.get(i).copied(),
            _ => None,
        };
        if let Some(act) = act {
            self.close_pop();
            return crate::folders::popup(act, p.x, p.y, self.pls.as_ref().map_or(0, |p| p.count()));
        }
        let over_pop = self.pop.as_ref().is_some_and(|p| p.rect.contains(x, y));
        if self.mode == Mode::Full && self.np.valid && self.bio.is_none() && !over_pop && self.lyrics_rect().contains(x, y) {
            self.close_pop();
            return Some(Popup::LyricsMenu(p.x, p.y));
        }
        if let Some(what) = self.quick_at(x, y) {
            return Some(Popup::Quick(p.x, p.y, what));
        }
        match self.hit(x, y) {
            Hit::Album(vi) => {
                if let Some(&ai) = self.lib.visible.get(vi) {
                    self.lib.sel = Some(vi);
                    self.invalidate(self.main());
                    return Some(Popup::LibMenu(p.x, p.y, LibTarget::Album(ai)));
                }
            }
            Hit::AlbumTrack(i) => {
                if let Some(ai) = self.lib.open {
                    self.lib.sel = Some(i);
                    self.invalidate(self.main());
                    return Some(Popup::LibMenu(p.x, p.y, LibTarget::Track(ai, i)));
                }
            }
            Hit::Radio(i) | Hit::RadioStar(i) => {
                if let Some(s) = self.radio.rows.get(i).cloned() {
                    self.radio.sel = Some(i);
                    self.invalidate(self.main());
                    return Some(Popup::RadioMenu(p.x, p.y, s));
                }
            }
            Hit::Group(vi) => {
                if let Some(&g) = self.lib.gvisible.get(vi) {
                    self.lib.sel = Some(vi);
                    self.invalidate(self.main());
                    return Some(Popup::LibMenu(p.x, p.y, LibTarget::Group(g)));
                }
            }
            Hit::Seek => {
                let r = self.seek_rect();
                self.ab_mark(((x - r.l) / r.w()).clamp(0.0, 1.0) as f64 * self.np.length);
            }
            _ => {}
        }
        if let Hit::Line(i) = self.hit(x, y) {
            if let Some(LineKind::Row(r)) = self.pl.lines.get(i).map(|l| l.kind) {
                if !self.pl.rows.get(r).is_some_and(|r| r.selected) {
                    self.click_line(i, false, false, false);
                }
                self.commit_visible_selection(); // foobar2000's menu acts on the whole selection
                return Some(Popup::RowMenu(p.x, p.y));
            }
        }
        None
    }

    fn click_line(&mut self, i: usize, ctrl: bool, shift: bool, dbl: bool) {
        let Some(pls) = &self.pls else { return };
        let pl = self.pl.playlist;
        let n = pls.item_count(pl);
        // every index below goes through get(): the rows can be one playlist change behind
        let rows = match self.pl.lines.get(i).map(|l| l.kind) {
            Some(LineKind::Header(g)) => match self.pl.groups.get(g) {
                Some(g) => g.first..g.first + g.count,
                None => return,
            },
            Some(LineKind::Row(r)) => r..r + 1,
            Some(LineKind::Disc(r)) => r..r + self.pl.lines[i + 1..].iter().take_while(|l| matches!(l.kind, LineKind::Row(_))).count(),
            None => return,
        };
        let (first, last) = (rows.start, rows.end.saturating_sub(1));
        let Some((first_index, first_selected)) = self.pl.rows.get(first).map(|r| (r.index, r.selected)) else { return };
        if dbl {
            pls.play(pl, first_index);
            return;
        }
        let mut sel = vec![false; n];
        if ctrl && !shift {
            for r in &self.pl.rows {
                if let Some(s) = sel.get_mut(r.index) {
                    *s = r.selected;
                }
            }
        }
        let (range, on) = if shift {
            let a = self.pl.anchor.unwrap_or(first);
            (a.min(first)..(a.max(last) + 1).min(self.pl.rows.len()), true)
        } else {
            self.pl.anchor = Some(first);
            (rows, !(ctrl && first_selected))
        };
        for r in range {
            if let Some(s) = self.pl.rows.get(r).and_then(|r| sel.get_mut(r.index)) {
                *s = on;
            }
        }
        // focus and selection are shown at once: key repeat must not wait for the core's callback
        for r in &mut self.pl.rows {
            r.selected = sel.get(r.index).copied().unwrap_or(false);
        }
        self.pl.focus = first_index;
        pls.set_selection(pl, &Bits::new(BitsKind::All(true)), &Bits::new(BitsKind::Set(sel)));
        pls.set_focus(pl, first_index);
        self.invalidate(self.list());
    }

    /// Focuses and selects row `r` (Shift: extends from the anchor) and scrolls it into view.
    fn select_row(&mut self, r: usize, shift: bool) {
        if let Some(li) = self.line_of_row(r) {
            self.click_line(li, false, shift, false);
            self.acc_notify(crate::a11y::EVENT_FOCUS, crate::a11y::CHILD_ROW);
            self.ensure_row_visible(r);
            self.invalidate(self.main());
        }
    }

    /// Type-to-find: jumps to the first row whose title or artist starts with the letters typed within a second.
    pub fn on_char(&mut self, c: char) {
        if self.view != View::Playlist || self.mode != Mode::Full || c.is_control() || self.queue.open {
            return;
        }
        let now = unsafe { GetTickCount64() };
        if now.saturating_sub(self.typed_at) > 1000 {
            self.typed.clear();
        }
        if self.typed.is_empty() && c == ' ' {
            return;
        }
        self.typed_at = now;
        self.typed.extend(c.to_lowercase());
        self.sync_playlist();
        let t = &self.typed;
        if let Some(r) = self.pl.rows.iter().position(|r| starts_with_ci(&r.title, t) || starts_with_ci(&r.artist, t)) {
            self.select_row(r, false);
        }
    }
    fn typing(&self) -> bool {
        !self.typed.is_empty() && unsafe { GetTickCount64() }.saturating_sub(self.typed_at) <= 1000
    }

    /// Ctrl+C / Ctrl+X / Ctrl+V on the playlist: foobar2000's own Edit menu commands (its clipboard also
    /// works with Explorer and other playlists).
    fn clipboard(&mut self, vk: u32) {
        self.commit_visible_selection();
        let name = match vk {
            0x43 => "Copy",
            0x58 => "Cut",
            _ => "Paste",
        };
        if fb::run_menu_path(&["Edit", name]) {
            self.clip.clear();
            return;
        }
        // shortcut: this foobar2000 has no such Edit command: Nova keeps the tracks itself, so they only
        // paste inside Nova; use ole_interaction if sharing with other programs matters
        let Some(pls) = &self.pls else { return };
        let pl = self.pl.playlist;
        if vk == 0x56 {
            if !self.clip.is_empty() {
                let n = pls.item_count(pl);
                let at = if self.pl.focus < n { self.pl.focus + 1 } else { n };
                pls.undo_backup(pl);
                pls.insert(pl, at, &self.clip);
            }
            return;
        }
        self.clip = self.pl.rows.iter().filter(|r| r.selected).map(|r| r.handle.clone()).collect();
        if vk == 0x58 {
            self.remove_selected();
        }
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
        let notches = delta as f32 / 120.0;
        if self.palette.is_some() {
            return self.pal_wheel(notches);
        }
        if self.big_cover {
            return;
        }
        if let Some(p) = self.pop.as_mut().filter(|p| p.rect.contains(x, y)) {
            p.scroll = (p.scroll - notches * POP_ROW * 2.0).clamp(0.0, p.max_scroll());
            let r = p.rect;
            self.invalidate(r);
            self.on_move(x, y);
            return;
        }
        if self.mode != Mode::Full {
            return;
        }
        if self.btn(Hit::Volume).inset(-30.0, -20.0).contains(x, y) {
            self.nudge_volume(notches * 2.0);
            return;
        }
        if self.seek_rect().inset(0.0, -10.0).contains(x, y) {
            self.seek_by(notches as f64 * 5.0);
            return;
        }
        let lr = self.lyrics_rect();
        if lr.contains(x, y) && self.bio_wheel(notches) {
            return;
        }
        if lr.contains(x, y) {
            // unsynced lyrics scroll by hand; from then on they stop following the song position
            if let (false, Some((_, th))) = (self.lyrics.synced, self.lyrics.height) {
                let inner_h = lr.h() - 20.0;
                let off = self.lyrics_offset(th, inner_h) - notches * 48.0;
                self.lyrics.manual = Some(off.clamp(0.0, (th - inner_h).max(0.0)));
                self.invalidate(lr);
            } else if self.lyrics.synced {
                self.lyric_wheel(notches);
                self.on_move(x, y); // another line is under the mouse now
            }
            return;
        }
        if self.main().contains(x, y) {
            let step = match self.view {
                View::Playlist => ROW_H * 3.0,
                View::Library => (self.lib_row_h() * 0.5).max(60.0),
                View::Radio => crate::library::GROUP_ROW * 3.0,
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
        self.sync_playlist();
        // list keys only act where the list is on screen (not in Library, Visuals, Mini or TV)
        let list = self.view == View::Playlist && self.mode == Mode::Full;
        if list && self.queue.open && self.pop.is_none() && !ctrl && self.queue_key(vk, unsafe { GetKeyState(0x12) } < 0) {
            return true;
        }
        let list = list && !self.queue.open; // the playlist's own keys rest while the queue covers it
        match vk {
            VK_ESCAPE if self.big_cover => self.show_big_cover(false),
            VK_ESCAPE if self.pop.is_some() => self.close_pop(),
            VK_ESCAPE | 0x08 if self.view == View::Library && (self.lib.open.is_some() || self.lib.group.is_some()) => self.lib_back(), // Esc / Backspace
            _ if self.view == View::Library && self.mode == Mode::Full && !ctrl && self.lib_key(vk) => {}
            _ if self.view == View::Radio && self.mode == Mode::Full && self.pop.is_none() && !ctrl && self.radio_key(vk) => {}
            VK_ESCAPE if self.mode != Mode::Full => self.set_mode(Mode::Full),
            VK_F11 => self.set_mode(if self.mode == Mode::Tv { Mode::Full } else { Mode::Tv }),
            0x71 if list => self.pl_start_rename(self.pl.playlist), // F2
            0x5A | 0x59 if ctrl && self.mode == Mode::Full => {
                self.pl_undo(vk == 0x59 || shift); // Ctrl+Z, Ctrl+Y / Ctrl+Shift+Z
            }
            0x26 | 0x28 if ctrl => self.nudge_volume(if vk == 0x26 { 1.0 } else { -1.0 }), // Ctrl+Up / Ctrl+Down
            0xBB | 0x6B if !self.typing() => self.nudge_volume(1.0),                      // + (main and numpad)
            0xBD | 0x6D if !self.typing() => self.nudge_volume(-1.0),                     // -
            0x26 | 0x28 if self.mode == Mode::Tv => {
                if let Some(pb) = &self.pb {
                    pb.start(if vk == 0x26 { fb::CMD_PREV } else { fb::CMD_NEXT });
                }
            }
            0x20 if list && self.typing() => return false, // a space inside type-to-find text
            0x20 => self.play_pause(),
            // left/right: seek 5 s, with Shift 30 s
            0x25 | 0x27 => self.seek_by(if vk == 0x25 { -1.0 } else { 1.0 } * if shift { 30.0 } else { 5.0 }),
            // up, down, page up, page down, home, end: move focus and selection
            0x26 | 0x28 | 0x21 | 0x22 | 0x24 | 0x23 if list && !self.pl.rows.is_empty() => {
                let last = self.pl.rows.len() - 1;
                let page = ((self.list().h() / ROW_H) as usize).max(1);
                let next = match (vk, self.pl.rows.binary_search_by_key(&self.pl.focus, |r| r.index)) {
                    (0x24, _) => 0,
                    (0x23, _) => last,
                    (_, Err(_)) => 0, // nothing focused yet (or the filter hides it)
                    (0x26, Ok(cur)) => cur.saturating_sub(1),
                    (0x28, Ok(cur)) => cur + 1,
                    (0x21, Ok(cur)) => cur.saturating_sub(page),
                    (_, Ok(cur)) => cur + page,
                };
                self.select_row(next.min(last), shift);
            }
            0x24 | 0x23 if self.mode == Mode::Full => {
                self.set_scroll(if vk == 0x24 { 0.0 } else { f32::MAX });
                self.invalidate(self.main());
            }
            0x0D if list => {
                // enter: play the focused row, else the first selected one
                let focus = self.pl.focus;
                let row = self.pl.rows.binary_search_by_key(&focus, |r| r.index).ok().map(|_| focus);
                let row = row.or_else(|| self.pl.rows.iter().find(|r| r.selected).map(|r| r.index));
                if let (Some(i), Some(pls)) = (row, &self.pls) {
                    pls.play(self.pl.playlist, i);
                }
            }
            0x2E if list => self.remove_selected(), // delete
            0x41 if ctrl && list => {
                // select all: with a search active, all rows the search shows
                if let Some(pls) = &self.pls {
                    let mut sel = vec![false; self.pl.total];
                    for r in &mut self.pl.rows {
                        r.selected = true;
                        if let Some(s) = sel.get_mut(r.index) {
                            *s = true;
                        }
                    }
                    pls.set_selection(self.pl.playlist, &Bits::new(BitsKind::All(true)), &Bits::new(BitsKind::Set(sel)));
                    self.invalidate(self.list());
                }
            }
            0x43 | 0x58 | 0x56 if ctrl && list => self.clipboard(vk), // Ctrl+C, Ctrl+X, Ctrl+V
            0x42 if ctrl => self.ab_mark(self.pos), // Ctrl+B
            0x51 if list && !ctrl && !self.typing() => self.queue_selected(None), // Q
            0x46 if ctrl && self.mode == Mode::Full => unsafe {
                SetFocus(self.edit);
            },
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

    /// Enter in the search box: play the first match.
    pub fn play_first_match(&mut self) {
        if self.view == View::Radio {
            return self.radio_play(0);
        }
        if self.view == View::Library && self.lib_tree() {
            return self.tree_play_found();
        }
        if self.view == View::Library {
            if let Some(&ai) = self.lib.visible.first() {
                self.play_album(ai, 0);
            }
            return;
        }
        self.sync_playlist();
        if let (Some(r), Some(pls)) = (self.pl.rows.first(), &self.pls) {
            pls.play(self.pl.playlist, r.index);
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
            self.update_timer();
            self.save_config();
            self.invalidate_all();
        }
        if v == View::Radio {
            self.radio_refresh(); // what was searched meanwhile; a second click on the tab asks again after a failure
            self.invalidate(self.main());
        }
    }

    pub fn on_search(&mut self, text: String) {
        if text == self.search {
            return;
        }
        self.search = text;
        self.pl.dirty = true;
        self.pl.anchor = None; // row numbers mean other tracks under another filter
        self.typed.clear();
        self.pl.scroll = 0.0;
        self.lib.scroll = 0.0;
        if self.lib.built {
            self.filter_library();
        }
        self.radio_refresh();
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
        unsafe {
            let old = SetWindowLongPtrW(self.edit, GWLP_WNDPROC, search_proc as *const () as isize);
            SEARCH_PROC.store(old, std::sync::atomic::Ordering::Release);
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
            if !self.edit_font.is_null() && self.edit_font_scale == s {
                return; // resizing does not change the font, only another DPI does
            }
            let old = self.edit_font;
            let face = crate::gfx::utf16("Segoe UI Variable Text\0");
            self.edit_font = CreateFontW(-fh, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
            self.edit_font_scale = s;
            SendMessageW(self.edit, WM_SETFONT, self.edit_font as usize, 1);
            if !old.is_null() {
                DeleteObject(old);
            }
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
            if let Some(e) = &self.eq {
                crate::dialog::frame(e.hwnd, &t);
                InvalidateRect(e.hwnd, std::ptr::null(), 0);
            }
        }
        self.desk_sync(); // the accent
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
        self.apply_config(&text);
    }
    /// Applies nova.cfg text over the current values (keys it does not hold stay as they are).
    pub fn apply_config(&mut self, text: &str) {
        self.stream.load_cfg(text);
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
                Some(("lib_view", v)) => self.lib_load_cfg(v),
                Some(("radio_view", v)) => self.radio_load_cfg(v),
                Some(("vis_mode", v)) => self.vis.mode = v.parse().unwrap_or(0).min(crate::vis::MODES.len() as u32 - 1),
                Some(("web_on", v)) => self.web_on = v == "1",
                Some(("spectrum", v)) => self.show_spectrum = v == "1",
                Some(("theme", v)) => self.theme_name = crate::theme::canonical(v).to_string(),
                Some(("lang", v)) => self.lang = v.to_string(),
                Some(("web_lan", v)) => self.web_lan = v == "1",
                Some(("web_key", v)) => self.web_key = v.to_string(),
                Some(("web_guest", v)) => self.web_guest = v == "1",
                Some(("web_guest_key", v)) => self.web_guest_key = v.to_string(),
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
                Some(("desk_lyrics", v)) => self.desk_cfg = crate::desklyr::Cfg::parse(v),
                Some(("lyrics_trans", v)) => self.lyrics_trans = v == "1",
                Some(("artist_bio", v)) => self.bio_on = v == "1",
                Some(("overlay", v)) => self.ov = Overlay::parse(v),
                Some(("req_cooldown", v)) => self.req_cooldown_s = v.parse().unwrap_or(120).clamp(5, 3600),
                Some(("np_json", v)) => self.np_dir = v.to_string(),
                Some(("time_left", v)) => self.time_left = v == "1",
                Some(("waveform", v)) => self.wave.on = v == "1",
                Some(("sleep_fade", v)) => self.sleep.fade = v == "1",
                Some(("endless", v)) => self.endless.on = v == "1",
                Some(("tray", v)) => self.tray = v == "1",
                Some(("eq", v)) => self.eq_values = crate::eq::from_cfg(v),
                Some(("tv_screen", v)) => self.tv_screen = v.to_string(),
                Some(("tv_vinyl", v)) => self.tv.vinyl = v == "1",
                // up to 0.1.11 a switch: the cover's colours or the cover
                Some(("tv_colors", v)) => self.tv.set_back(if v == "1" { crate::tv::COLORS } else { crate::tv::COVER }),
                Some(("tv_back", v)) => self.tv.set_back(v.parse().unwrap_or(crate::tv::COLORS)),
                Some(("profiles", v)) => self.profiles = crate::profile::from_cfg(v),
                Some(("dsp_off", v)) => self.dsp_off = crate::profile::chain_from(v),
                Some(("columns", v)) => self.cols_set(crate::cols::load(v)),
                Some((k, v)) => self.svc.load(k, v),
                _ => {}
            }
        }
        if !self.bio_on {
            self.bio = None;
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
            let _ = crate::npfile::write_atomic(&p, self.config_text().as_bytes()); // a crash mid-write keeps the old cfg
        }
    }
    /// The whole nova.cfg as text.
    pub fn config_text(&self) -> String {
        {
            format!(
                "dark={}\nview={}\nspectrum={}\ntheme={}\nweb_lan={}\nweb_key={}\nweb_port={}\nrequests={}\nsafe_mode={}\nnp_format={}\nhub={}\nhub_pop={}\nhub_fullscreen_hide={}\nhub_style={}\nhub_size={}\nhub_top={}\nhub_layer={}\nhub_mode={}\nhub_align={}\nclose_min={}\noverlay={}\nlang={}\nlib_mode={}\nvis_mode={}\nweb_on={}\nreq_cooldown={}\nnp_json={}\nlyrics_online={}\ntime_left={}\nwaveform={}\nsleep_fade={}\n{}{}",
                self.dark as u8,
                match self.view {
                    View::Library => "library",
                    View::Visual => "visual",
                    // not "radio": a start of the player must not ask the internet for stations
                    View::Playlist | View::Radio => "playlist",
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
                format_args!("{}\nlib_view={}\nradio_view={}", self.lib_mode, self.lib_cfg(), self.radio_cfg()), // own line, the format string above stays as it is
                self.vis.mode,
                self.web_on as u8,
                self.req_cooldown_s,
                self.np_dir,
                self.lyrics_online as u8,
                self.time_left as u8,
                self.wave.on as u8,
                self.sleep.fade as u8,
                self.svc.save(),
                self.window_cfg()
            ) + &self.stream.cfg()
                + &format!("columns={}\n", crate::cols::save(&self.cols))
                + &format!("tv_screen={}\n", self.tv_screen)
                + &format!("tv_vinyl={}\ntv_back={}\neq={}\n", self.tv.vinyl as u8, self.tv.back, crate::eq::to_cfg(&self.eq_values))
                + &format!("profiles={}\n", crate::profile::to_cfg(&self.profiles))
                + &self.dsp_off.as_ref().map(|c| format!("dsp_off={}\n", crate::profile::chain_to(c))).unwrap_or_default()
                + &format!("artist_bio={}\n", self.bio_on as u8)
                + &format!("web_guest={}\nweb_guest_key={}\n", self.web_guest as u8, self.web_guest_key)
                + &format!("lyrics_trans={}\ndesk_lyrics={}\n", self.lyrics_trans as u8, self.desk_cfg.save())
                + &format!("endless={}\n", self.endless.on as u8)
                + &format!("tray={}\n", self.tray as u8)
        }
    }
    fn window_cfg(&self) -> String {
        let mut r = RECT::default();
        unsafe {
            if let (Mode::Mini | Mode::Tv, Some((r, max))) = (self.mode, self.restore) {
                return format!("window={},{},{},{},{}\n", r.left, r.top, r.right - r.left, r.bottom - r.top, max as u8);
            }
            // The restored rect, also while minimised or maximised. Physical pixels, as the window is
            // created: foobar2000 also saves from its own, system-DPI thread (on exit), where Windows
            // would hand back scaled coordinates.
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let ok = crate::win::with_pmv2(|| {
                GetWindowPlacement(self.hwnd, &mut wp) != 0 && GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi) != 0
            });
            if !ok {
                crate::win::with_pmv2(|| GetWindowRect(self.hwnd, &mut r));
                if IsIconic(self.hwnd) != 0 || r.right <= r.left {
                    return String::new();
                }
                return format!("window={},{},{},{},{}\n", r.left, r.top, r.right - r.left, r.bottom - r.top, (IsZoomed(self.hwnd) != 0) as u8);
            }
            // rcNormalPosition is in workspace coordinates: off by a taskbar on the top or left edge
            let (dx, dy) = (mi.rcWork.left - mi.rcMonitor.left, mi.rcWork.top - mi.rcMonitor.top);
            let n = wp.rcNormalPosition;
            let max = IsZoomed(self.hwnd) != 0 || (IsIconic(self.hwnd) != 0 && wp.flags & 2 != 0); // WPF_RESTORETOMAXIMIZED
            format!("window={},{},{},{},{}\n", n.left + dx, n.top + dy, n.right - n.left, n.bottom - n.top, max as u8)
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

static SEARCH_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// The search box: Enter, Esc and Tab go to the main window, without the default beep.
unsafe extern "system" fn search_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_KEYDOWN if wp == 0x09 && GetKeyState(VK_CONTROL) >= 0 => {
            PostMessageW(GetParent(h), WM_SEARCH_KEY, 2 + (GetKeyState(VK_SHIFT) < 0) as usize, 0);
            return 0;
        }
        // Ctrl+K opens the command palette from here too
        WM_KEYDOWN if wp == 0x4B && GetKeyState(VK_CONTROL) < 0 && GetKeyState(0x12) >= 0 => {
            PostMessageW(GetParent(h), WM_SEARCH_KEY, 4, 0);
            return 0;
        }
        WM_CHAR if wp == 0x09 || wp == 0x0B => return 0,
        WM_KEYDOWN if wp == 0x0D || wp == VK_ESCAPE as usize => {
            PostMessageW(GetParent(h), WM_SEARCH_KEY, (wp == 0x0D) as usize, 0);
            return 0;
        }
        WM_CHAR if wp == 0x0D || wp == 0x1B => return 0,
        _ => {}
    }
    CallWindowProcW(SEARCH_PROC.load(std::sync::atomic::Ordering::Acquire), h, msg, wp, lp)
}

/// The level unmuting goes back to: the newest volume `db` if it can be heard, else the one known before.
fn unmute_level(db: f32, before: f32) -> f32 {
    if db > -50.0 { db } else { before }
}

/// Least recently used covers to drop so that at most `max_n` covers and `max_bytes` stay; `v`: (used, bytes, key).
fn lru_excess<K>(mut v: Vec<(u64, usize, K)>, max_n: usize, max_bytes: usize) -> Vec<K> {
    v.sort_by_key(|c| c.0);
    let (mut n, mut bytes) = (v.len(), v.iter().map(|c| c.1).sum::<usize>());
    v.into_iter()
        .take_while(|c| {
            let over = n > max_n || bytes > max_bytes;
            if over {
                n -= 1;
                bytes -= c.1;
            }
            over
        })
        .map(|c| c.2)
        .collect()
}

/// `hay` starts with `needle` (already lower case), ignoring case; no allocation.
pub fn starts_with_ci(hay: &str, needle: &str) -> bool {
    let mut h = hay.chars().flat_map(char::to_lowercase);
    !needle.is_empty() && needle.chars().all(|c| h.next() == Some(c))
}

/// "2", "2/3" -> 2; 0 when there is no number.
fn disc_no(s: &str) -> u32 {
    s.trim().split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0)
}
/// Where the "Disc n" lines go in an album group: its tracks that start a disc, none for a single disc.
/// A track without a number counts to the disc before it.
fn disc_starts(discs: impl Iterator<Item = u32>) -> Vec<usize> {
    let (mut v, mut cur) = (Vec::new(), 0);
    for (i, d) in discs.enumerate() {
        if d != 0 && d != cur {
            v.push(i);
            cur = d;
        }
    }
    if v.len() < 2 {
        v.clear();
    }
    v
}

/// Order for playlist_reorder_items that moves the selected items, in their order, before item `at`:
/// `order[i]` is the old index of the item that ends up at i.
pub fn reorder_order(sel: &[bool], at: usize) -> Vec<usize> {
    let at = at.min(sel.len());
    let mut o = Vec::with_capacity(sel.len());
    o.extend((0..at).filter(|&i| !sel[i]));
    o.extend((0..sel.len()).filter(|&i| sel[i]));
    o.extend((at..sel.len()).filter(|&i| !sel[i]));
    o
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unmuting_never_jumps_to_full_volume() {
        let mut level = -20.0; // nothing known yet
        for (db, want) in [(-100.0, -20.0), (-31.5, -31.5), (-80.0, -31.5), (-100.0, -31.5), (0.0, 0.0)] {
            level = unmute_level(db, level);
            assert_eq!(level, want);
        }
    }
    #[test]
    fn cover_cache_limits() {
        let v = || vec![(3, 50, "c"), (1, 50, "a"), (2, 10, "b")];
        assert_eq!(lru_excess(v(), 10, 200), Vec::<&str>::new());
        assert_eq!(lru_excess(v(), 10, 60), ["a"]); // the oldest goes first, and no more than needed
        assert_eq!(lru_excess(v(), 1, 200), ["a", "b"]);
    }

    #[test]
    fn type_to_find_prefix() {
        assert!(starts_with_ci("İstanbul", "i\u{307}st"));
        assert!(starts_with_ci("Pink Floyd", "pink f"));
        assert!(!starts_with_ci("Pink", "pink f"));
        assert!(!starts_with_ci("Pink", ""));
    }

    #[test]
    fn drag_reorder() {
        // move b and d (1, 3) before a
        assert_eq!(reorder_order(&[false, true, false, true], 0), vec![1, 3, 0, 2]);
        // to the end, past the length
        assert_eq!(reorder_order(&[false, true, false, true], 9), vec![0, 2, 1, 3]);
        // dropped inside its own block: nothing moves
        assert_eq!(reorder_order(&[false, true, true, false], 2), vec![0, 1, 2, 3]);
        assert_eq!(reorder_order(&[], 3), Vec::<usize>::new());
    }

    #[test]
    fn disc_lines() {
        let at = |d: &[u32]| disc_starts(d.iter().copied());
        assert_eq!(at(&[1, 1, 2, 2, 3]), [0, 2, 4]);
        assert!(at(&[1, 1, 1]).is_empty() && at(&[0, 0]).is_empty() && at(&[0, 2, 2]).is_empty() && at(&[]).is_empty());
        assert_eq!(at(&[0, 1, 0, 2]), [1, 3]);
        assert_eq!(at(&[1, 2, 1]), [0, 1, 2]); // shuffled
        assert_eq!([disc_no("2"), disc_no("02/3"), disc_no(""), disc_no("A")], [2, 2, 0, 0]);
    }

    #[test]
    fn popover_scrolls() {
        let items = (0..40).map(|i| (format!("p{i}"), false)).collect::<Vec<_>>();
        let mut p = Pop { kind: PopKind::Playlists, items, devs: Vec::new(), acts: Vec::new(), playing: None, rect: Rect::new(0.0, 100.0, 200.0, 400.0), scroll: 0.0, content: 40.0 * POP_ROW + 12.0, head: 0.0 };
        assert_eq!(p.item_at(100.0 + 6.0 + POP_ROW * 2.5), Some(2));
        p.scroll = p.max_scroll();
        assert_eq!(p.max_scroll(), 40.0 * POP_ROW + 12.0 - 300.0);
        // the thumb ends at the end, and dragging it to where it is changes nothing
        let t = p.thumb().unwrap();
        assert!((t.b - (p.rect.b - 6.0)).abs() < 0.01);
        p.scroll = 0.0;
        p.drag_to(t.t);
        assert!((p.scroll - p.max_scroll()).abs() < 0.01);
        p.drag_to(-1e6);
        assert_eq!(p.scroll, 0.0);
        p.scroll = p.max_scroll();
        assert_eq!(p.item_at(400.0 - 6.0 - POP_ROW * 0.5), Some(39));
        p.head = 30.0; // a fixed line on top: the rows scroll under it
        assert_eq!(p.item_at(120.0), None);
        p.scroll = p.max_scroll();
        assert_eq!(p.item_at(400.0 - 6.0 - POP_ROW * 0.5), Some(39));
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
