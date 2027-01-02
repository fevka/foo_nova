//! Command palette (Ctrl+K): one box that finds commands, settings pages, themes, playlists, output devices,
//! albums and tracks, all from the keyboard. Exists only while it is open; the track list is built when the
//! first letter is typed and goes away with the palette.

use crate::app::{App, Hit, Mode, View, TOP};
use crate::draw::{NORMAL, SEMIBOLD};
use crate::fb::{self, PfcStr, Ptr, Script};
use crate::gfx::{Align, Rect};
use crate::lang::tr;
use crate::win::*;

/// wParam-less message: run App::later now that no app call is on the stack (dialogs, menus).
pub const WM_LATER: u32 = 0x8000 + 13;
const BOX_H: f32 = 48.0;
const ROW: f32 = 34.0;
const SHOWN: usize = 11;
const MAX_ROWS: usize = 60;

#[derive(Clone)]
pub enum Cmd {
    /// A Nova menu command (ui::id, services::id).
    Nova(u32),
    /// foobar2000 main menu path.
    Menu(&'static [&'static str]),
    View(View),
    Vis(u32),
    Section(usize),
    Theme(String),
    Playlist(usize),
    Order(usize),
    Device(crate::Guid, crate::Guid),
    Preset(usize),
    Profile(usize),
    /// Asks for a name: runs without the app borrowed.
    ProfileSave,
    /// playback_control command; 0 = stop.
    Transport(u32),
    PlayPause,
    Eq,
    StopAfter,
    Mute,
    DspOff,
    BigCover,
    Ab,
    LyricsSearch,
    /// Save this result of the lyrics search. Both may ask something: they run without the app borrowed.
    LyricsPick(usize),
    DeskLyrics,
    DeskLock,
    Queue,
    Radio,
    Album(usize),
    Track(Ptr),
    /// The Library's Radio tab.
    Stations,
    /// Plays a stream address: runs without the app borrowed.
    Station(String),
}

pub struct Entry {
    /// What the query is matched with: label and side text, folded.
    fold: String,
    /// A command's name in every built-in language, folded: "radyo" finds "Radio" in an English Nova too.
    alt: String,
    label: String,
    side: String,
    cmd: Cmd,
}
fn entry(label: String, side: &str, english: &str, cmd: Cmd) -> Entry {
    Entry { fold: fold(&format!("{label} {side} {english}")), alt: String::new(), label, side: side.to_string(), cmd }
}

impl Entry {
    /// Names in other languages come after everything that matches as shown, and only from the start of a word.
    fn rank(&self, words: &[String]) -> Option<u32> {
        let n = words.len() as u32;
        rank(&self.fold, words).or_else(|| rank(&self.alt, words).filter(|&r| r <= n).map(|r| r + 3 * n))
    }
}

#[derive(Default)]
pub struct Palette {
    pub text: String,
    cmds: Vec<Entry>,
    albums: Vec<Entry>,
    tracks: Option<Vec<Entry>>,
    /// (list: 0 commands, 1 albums, 2 tracks; index)
    rows: Vec<(u8, usize)>,
    sel: usize,
    /// First row on screen.
    top: usize,
}
impl Palette {
    fn get(&self, r: (u8, usize)) -> Option<&Entry> {
        match r.0 {
            0 => self.cmds.get(r.1),
            1 => self.albums.get(r.1),
            _ => self.tracks.as_ref()?.get(r.1),
        }
    }
    fn refresh(&mut self) {
        let words: Vec<String> = fold(&self.text).split_whitespace().map(String::from).collect();
        let find = crate::find::Words::new(&self.text);
        self.sel = 0;
        self.top = 0;
        self.rows = if words.is_empty() {
            (0..self.cmds.len().min(MAX_ROWS)).map(|i| (0, i)).collect()
        } else {
            let mut v: Vec<(u32, u8, usize)> = Vec::new();
            for (k, list, max) in [(0u8, Some(&self.cmds), 20), (1, Some(&self.albums), 15), (2, self.tracks.as_ref(), MAX_ROWS)] {
                let mut hits: Vec<(u32, u8, usize)> = list.into_iter().flatten().enumerate().filter_map(|(i, e)| e.rank(&words).map(|r| (r, k, i))).collect();
                hits.sort_unstable();
                v.extend(hits.into_iter().take(max));
            }
            if v.is_empty() {
                // nothing matches as typed: forgive a typo
                for (k, list) in [(0u8, Some(&self.cmds)), (1, Some(&self.albums)), (2, self.tracks.as_ref())] {
                    v.extend(list.into_iter().flatten().enumerate().filter(|(_, e)| find.near(&e.fold)).take(MAX_ROWS).map(|(i, _)| (0, k, i)));
                }
            }
            v.sort_unstable();
            v.into_iter().take(MAX_ROWS).map(|(_, k, i)| (k, i)).collect()
        };
    }
}

/// Lower case without accents, so "muzik" finds "Müzik" and "sigur ros" finds "Sigur Rós".
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ğ' => 'g',
            'ì'..='ï' | 'ı' | 'ī' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'ş' | 'š' | 'ș' => 's',
            'ţ' | 'ț' | 'ť' => 't',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        })
        .collect()
}
/// None unless every word occurs; lower is better: the start of the text, then the start of a word, then anywhere.
pub fn rank(hay: &str, words: &[String]) -> Option<u32> {
    let mut sum = 0;
    for w in words {
        let mut best = 3;
        for (i, _) in hay.match_indices(w.as_str()) {
            let r = if i == 0 { 0 } else if hay[..i].chars().next_back().is_some_and(char::is_alphanumeric) { 2 } else { 1 };
            best = best.min(r);
            if best < 2 {
                break;
            }
        }
        if best == 3 {
            return None;
        }
        sum += best;
    }
    Some(sum)
}

impl App {
    pub fn pal_rect(&self) -> Rect {
        let n = self.palette.as_ref().map_or(0, |p| p.rows.len().clamp(1, SHOWN));
        let (w, h) = (620.0f32.min(self.w - 32.0), BOX_H + n as f32 * ROW + 14.0);
        Rect::xywh((self.w - w) / 2.0, TOP + 12.0, w, h.min(self.h - TOP - 20.0))
    }
    fn pal_row(&self, line: usize) -> Rect {
        let r = self.pal_rect();
        let y = r.t + BOX_H + 6.0 + line as f32 * ROW;
        Rect::new(r.l + 6.0, y, r.r - 6.0, y + ROW)
    }
    /// The whole area the palette can take: it changes its height with the results.
    fn pal_invalidate(&self) {
        let r = self.pal_rect();
        self.invalidate(Rect::new(r.l - 4.0, r.t - 4.0, r.r + 4.0, r.t + BOX_H + SHOWN as f32 * ROW + 24.0));
    }
    pub fn pal_hit(&self, x: f32, y: f32) -> Hit {
        let Some(p) = &self.palette else { return Hit::None };
        (0..p.rows.len().saturating_sub(p.top).min(SHOWN)).find(|&l| self.pal_row(l).contains(x, y)).map_or(Hit::None, |l| Hit::Pal(p.top + l))
    }
    pub fn pal_toggle(&mut self) {
        if self.palette.is_some() {
            return self.pal_close();
        }
        if self.mode == Mode::Mini {
            return;
        }
        self.close_pop();
        unsafe { SetFocus(self.hwnd) };
        let mut p = Palette { cmds: self.pal_commands(), ..Default::default() };
        p.refresh();
        self.palette = Some(p);
        self.hover = Hit::None;
        self.pal_invalidate();
    }
    pub fn pal_close(&mut self) {
        if self.palette.is_some() {
            self.pal_invalidate();
            self.palette = None;
        }
    }
    /// A key while the palette is open (or the key that opens it). True: nobody else gets it.
    pub fn pal_key(&mut self, vk: u32, ctrl: bool, alt: bool) -> bool {
        if vk == 0x4B && ctrl && !alt {
            self.pal_toggle();
            return true;
        }
        let Some(p) = self.palette.as_mut() else { return false };
        let n = p.rows.len();
        match vk {
            VK_ESCAPE => self.pal_close(),
            0x0D => {
                let i = p.sel;
                self.pal_run(i);
            }
            0x26 | 0x28 | 0x21 | 0x22 | 0x09 if n > 0 => {
                p.sel = match vk {
                    0x26 => (p.sel + n - 1) % n,
                    0x21 => p.sel.saturating_sub(SHOWN),
                    0x22 => (p.sel + SHOWN).min(n - 1),
                    _ => (p.sel + 1) % n,
                };
                p.top = p.top.min(p.sel).max((p.sel + 1).saturating_sub(SHOWN));
                self.pal_invalidate();
            }
            0x08 => {
                if ctrl {
                    p.text.clear();
                } else {
                    p.text.pop();
                }
                self.pal_changed();
            }
            0x56 if ctrl => {
                let t = crate::services::clipboard_text(self.hwnd);
                p.text.extend(t.chars().filter(|c| !c.is_control()).take(100));
                self.pal_changed();
            }
            0xA6..=0xB7 => return false, // media keys stay media keys
            _ => {}
        }
        true
    }
    pub fn pal_char(&mut self, c: char) {
        if let Some(p) = self.palette.as_mut().filter(|p| !c.is_control() && p.text.len() < 200) {
            p.text.push(c);
            self.pal_changed();
        }
    }
    pub fn pal_wheel(&mut self, notches: f32) {
        if let Some(p) = self.palette.as_mut() {
            p.top = (p.top as f32 - notches * 3.0).clamp(0.0, p.rows.len().saturating_sub(SHOWN) as f32) as usize;
            self.pal_invalidate();
        }
    }
    fn pal_changed(&mut self) {
        if self.palette.as_ref().is_some_and(|p| p.tracks.is_none() && !p.text.trim().is_empty()) {
            let (albums, tracks) = self.pal_library();
            if let Some(p) = self.palette.as_mut() {
                (p.albums, p.tracks) = (albums, Some(tracks));
            }
        }
        if let Some(p) = self.palette.as_mut() {
            p.refresh();
        }
        self.pal_invalidate();
    }
    /// shortcut: formats every library track once per opening (about 0.1 s for 30,000); keep the list between
    /// openings if that shows on very large libraries
    fn pal_library(&mut self) -> (Vec<Entry>, Vec<Entry>) {
        self.build_library();
        let (mut albums, mut tracks) = (Vec::new(), Vec::new());
        let tf = Script::compile("$if2(%title%,%filename%)$char(9)[%artist%]");
        let mut s = PfcStr::new();
        for (i, a) in self.lib.albums.iter().take(self.lib.real).enumerate() {
            albums.push(entry(a.title.clone(), &a.artist, "", Cmd::Album(i)));
            for (_, h) in &a.tracks {
                if let Some(tf) = &tf {
                    tf.format(h, &mut s);
                    let (t, ar) = s.as_str().split_once('\t').unwrap_or((s.as_str(), ""));
                    tracks.push(entry(t.to_string(), ar, "", Cmd::Track(h.clone())));
                }
            }
        }
        (albums, tracks)
    }
    fn pal_commands(&self) -> Vec<Entry> {
        use crate::ui::id;
        let mut v = Vec::new();
        let mut add = |en: &str, side: &str, cmd: Cmd| {
            let alt = fold(&format!("{} {}", crate::lang::everywhere(en), crate::lang::everywhere(side)));
            v.push(Entry { alt, ..entry(tr(en).to_string(), tr(side), &format!("{en} {side}"), cmd) })
        };
        for (en, c) in [
            ("Play / pause", Cmd::PlayPause),
            ("Next", Cmd::Transport(fb::CMD_NEXT)),
            ("Previous", Cmd::Transport(fb::CMD_PREV)),
            ("Stop", Cmd::Transport(0)),
            ("Random track", Cmd::Transport(fb::CMD_RAND)),
            ("Radio: more like this track", Cmd::Radio),
            ("Stop after current", Cmd::StopAfter),
            ("Mute", Cmd::Mute),
            ("A-B repeat: set A, set B, clear", Cmd::Ab),
            ("Search lyrics online", Cmd::LyricsSearch),
        ] {
            add(en, "Playback", c);
        }
        for (en, c) in [
            ("Playlist", Cmd::View(View::Playlist)),
            ("Library", Cmd::View(View::Library)),
            ("Internet radio", Cmd::Stations),
            ("Queue", Cmd::Queue),
            ("TV mode", Cmd::Nova(id::TV)),
            ("Mini player", Cmd::Nova(id::MINI)),
            ("Full window", Cmd::Nova(id::FULL)),
            ("Hub", Cmd::Nova(id::HUB)),
        ] {
            add(en, "View", c);
        }
        add("Desktop lyrics", "View", Cmd::DeskLyrics);
        if self.desk_cfg.on {
            add(if self.desk_cfg.lock { "Unlock desktop lyrics" } else { "Lock desktop lyrics" }, "View", Cmd::DeskLock);
        }
        for (i, m) in crate::vis::MODES.iter().enumerate() {
            add(m, "Visualizer", Cmd::Vis(i as u32));
        }
        add("Equalizer", "Sound", Cmd::Eq);
        add("All DSPs off", "Sound", Cmd::DspOff);
        if self.np.valid {
            add("Enlarge the cover", "View", Cmd::BigCover);
        }
        for (i, s) in crate::settings::SECTIONS.iter().enumerate() {
            add(s, "Settings", Cmd::Section(i));
        }
        add("foobar2000 preferences", "Settings", Cmd::Menu(&["File", "Preferences"]));
        for s in &crate::card::SPANS {
            add(s.2, "Listening card", Cmd::Nova(s.0));
        }
        add("Language", "Settings", Cmd::Nova(id::LANG_MENU));
        add("Open remote in browser", "Streamer kit", Cmd::Nova(id::OPEN_REMOTE));
        add("Copy remote URL", "Streamer kit", Cmd::Nova(id::COPY_REMOTE));
        add("Copy OBS overlay URL", "Streamer kit", Cmd::Nova(id::OVERLAY_LIVE));
        // names of the user's own things are shown as they are
        let mut own = |name: String, side: &str, cmd: Cmd| v.push(Entry { alt: fold(&crate::lang::everywhere(side)), ..entry(name, tr(side), side, cmd) });
        for c in 0..crate::sleep::CHOICES {
            own(crate::sleep::label(c), "Sleep timer", Cmd::Nova(id::SLEEP0 + c as u32));
        }
        for (i, p) in self.profiles.iter().enumerate() {
            own(p.name.clone(), "Sound profile", Cmd::Profile(i));
        }
        own(tr("Save device and DSP as a profile…").to_string(), "Sound profile", Cmd::ProfileSave);
        for (n, o, d) in fb::output_devices().0 {
            own(n, "Output device", Cmd::Device(o, d));
        }
        for (i, n) in fb::dsp_presets().0.into_iter().enumerate() {
            own(n, "DSP preset", Cmd::Preset(i));
        }
        for (n, _) in crate::theme::all() {
            own(n.clone(), "Theme", Cmd::Theme(n));
        }
        if let Some(p) = &self.pls {
            for i in 0..p.order_count() {
                own(crate::draw::order_label_pub(&p.order_name(i)), "Playback order", Cmd::Order(i));
            }
            for i in 0..p.count() {
                own(p.name(i), "Playlist", Cmd::Playlist(i));
            }
        }
        v
    }
    pub fn pal_run(&mut self, i: usize) {
        let cmd = self.palette.as_ref().and_then(|p| p.get(*p.rows.get(i)?)).map(|e| e.cmd.clone());
        if let Some(c) = cmd {
            self.pal_close();
            self.run_later(c);
        }
    }
    /// Runs `c` from a message of its own, when no app call is on the stack.
    pub fn run_later(&mut self, c: Cmd) {
        self.later = Some(c);
        unsafe { PostMessageW(self.hwnd, WM_LATER, 0, 0) };
    }
    fn pal_exec(&mut self, c: Cmd) {
        match c {
            Cmd::Nova(_) | Cmd::Menu(_) | Cmd::ProfileSave | Cmd::LyricsSearch | Cmd::LyricsPick(_) | Cmd::Station(_) => {} // see run()
            Cmd::View(v) => {
                self.queue_show(false);
                self.set_mode(Mode::Full);
                self.set_view(v);
            }
            Cmd::Stations => {
                self.queue_show(false);
                self.set_mode(Mode::Full);
                self.set_view(View::Radio);
            }
            Cmd::Queue => {
                self.set_mode(Mode::Full);
                self.set_view(View::Playlist);
                self.queue_show(true);
            }
            Cmd::Vis(m) => {
                self.set_mode(Mode::Full);
                self.vis.mode = m;
                self.set_view(View::Visual);
                self.save_config();
                self.invalidate_all();
            }
            Cmd::DeskLyrics => self.desk_toggle(),
            Cmd::DeskLock => self.desk_lock_toggle(),
            Cmd::Section(i) => self.settings_section(i),
            Cmd::Theme(n) => {
                self.set_theme(&n);
                self.apply_theme();
                self.save_config();
                self.publish_web();
            }
            Cmd::Playlist(i) => {
                if let Some(p) = self.pls.as_ref().filter(|p| i < p.count()) {
                    p.set_active(i);
                }
                self.queue_show(false);
                self.set_view(View::Playlist);
            }
            Cmd::Order(i) => {
                if let Some(p) = &self.pls {
                    p.set_order(i);
                    self.order_name = p.order_name(i);
                }
                self.invalidate(self.bottom());
            }
            Cmd::Device(o, d) => fb::set_output_device(&o, &d),
            Cmd::Preset(i) => self.dsp_preset(i),
            Cmd::Profile(i) => self.profile_apply(i),
            Cmd::Transport(k) => {
                if let Some(pb) = &self.pb {
                    if k == 0 { pb.stop() } else { pb.start(k) }
                }
            }
            Cmd::PlayPause => self.play_pause(),
            Cmd::Eq => self.eq_open(),
            Cmd::StopAfter => {
                if let Some(pb) = &self.pb {
                    pb.set_stop_after_current(!pb.stop_after_current());
                }
            }
            Cmd::Mute => self.toggle_mute(),
            Cmd::DspOff => self.dsp_toggle(),
            Cmd::BigCover => {
                self.set_mode(Mode::Full);
                self.show_big_cover(true);
            }
            Cmd::Ab => self.ab_mark(self.pos),
            Cmd::Radio => self.radio(),
            Cmd::Album(i) => self.play_album(i, 0),
            Cmd::Track(h) => self.pal_play(&h),
        }
    }
    /// Plays `h` in the active playlist or the first other one that holds it, else its whole album from there.
    fn pal_play(&mut self, h: &Ptr) {
        if let Some(pls) = &self.pls {
            let order = std::iter::once(self.pl.playlist).chain(0..pls.count());
            for pl in order.filter(|&p| p < pls.count()) {
                if let Some(i) = pls.items(pl).iter().position(|r| r.handle.0 == h.0) {
                    pls.set_active(pl);
                    pls.play(pl, i);
                    return;
                }
            }
        }
        let at = self.lib.albums.iter().take(self.lib.real).enumerate().find_map(|(ai, a)| a.tracks.iter().position(|t| t.1 .0 == h.0).map(|t| (ai, t)));
        if let Some((ai, t)) = at {
            self.play_album(ai, t);
        }
    }
    /// Plays 50 random library tracks that share a genre (without one: the artist) with the playing track.
    /// Nothing playing: starts from a random album. Nothing alike in the library: any tracks.
    fn radio(&mut self) {
        let now = self.pb.as_ref().and_then(|p| p.now_playing()).map_or(std::ptr::null_mut(), |p| p.0);
        self.build_library();
        let lib = &self.lib.albums[..self.lib.real];
        let seed = crate::discord::now_ms();
        let Some(a) = lib.iter().find(|a| a.tracks.iter().any(|t| t.1 .0 == now)).or_else(|| lib.get(seed as usize % lib.len().max(1))) else { return };
        let others = |v: &mut dyn Iterator<Item = &crate::app::Album>| -> Vec<Ptr> { v.flat_map(|b| &b.tracks).map(|t| t.1.clone()).filter(|h| h.0 != now).collect() };
        let mut pool = others(&mut lib
            .iter()
            .filter(|b| if a.genres.is_empty() { a.artist == b.artist } else { a.genres.iter().any(|g| b.genres.iter().any(|x| x.eq_ignore_ascii_case(g))) }));
        if pool.is_empty() {
            pool = others(&mut lib.iter());
        }
        shuffle(&mut pool, seed);
        pool.truncate(50);
        if !pool.is_empty() {
            self.play_tracks(&pool, 0);
        }
    }

    pub fn pal_view(&mut self) {
        let t = self.theme();
        let a = self.accent;
        let r = self.pal_rect();
        let hover = self.hover;
        let rows: Vec<Rect> = (0..SHOWN).map(|l| self.pal_row(l)).collect();
        let Some(p) = &self.palette else { return };
        let g = &mut self.g;
        g.round(r.inset(-1.0, -1.0), 11.0, t.text.alpha(0.16));
        g.round(r, 10.0, t.bg.mix(t.text, if t.dark { 0.07 } else { 0.02 }));
        g.text("›", Rect::new(r.l + 18.0, r.t - 2.0, r.l + 40.0, r.t + BOX_H - 2.0), 22.0, SEMIBOLD, Align::Left, a);
        let tx = Rect::new(r.l + 46.0, r.t, r.r - 16.0, r.t + BOX_H);
        let w = if p.text.is_empty() { 0.0 } else { g.measure(&p.text, 15.0, NORMAL, 10_000.0, false).0 };
        if p.text.is_empty() {
            g.text(tr("Type a command, song, album, theme, device…"), tx, 15.0, NORMAL, Align::Left, t.faint);
        } else {
            // the end of a long text stays in view
            g.clip(tx);
            let off = (w - tx.w() + 6.0).max(0.0);
            g.text(&p.text, Rect::new(tx.l - off, tx.t, tx.l - off + w + 20.0, tx.b), 15.0, NORMAL, Align::Left, t.text);
            g.unclip();
        }
        let cx = tx.l + w.min(tx.w() - 6.0) + 1.5;
        g.line(cx, r.t + 15.0, cx, r.t + BOX_H - 15.0, a, 1.5);
        g.line(r.l + 1.0, r.t + BOX_H, r.r - 1.0, r.t + BOX_H, t.line.mix(t.text, 0.08), 1.0);
        if p.rows.is_empty() {
            g.text(tr("Nothing found"), rows[0].inset(14.0, 0.0), 12.5, NORMAL, Align::Left, t.faint);
        }
        for (l, &rr) in rows.iter().enumerate().take(p.rows.len().saturating_sub(p.top)) {
            let i = p.top + l;
            if rr.b > r.b {
                break;
            }
            let Some(e) = p.get(p.rows[i]) else { continue };
            let on = i == p.sel;
            if on || hover == Hit::Pal(i) {
                g.round(rr, 6.0, if on { a.alpha(0.18) } else { t.text.alpha(0.06) });
            }
            let side = match p.rows[i].0 {
                1 => format!("{}  ·  {}", e.side, tr("Album")),
                _ => e.side.clone(),
            };
            let mid = rr.l + rr.w() * 0.62;
            g.text(&e.label, Rect::new(rr.l + 14.0, rr.t, mid, rr.b), 13.0, if on { SEMIBOLD } else { NORMAL }, Align::Left, if on { t.text } else { t.text.mix(t.dim, 0.5) });
            g.text(&side, Rect::new(mid + 10.0, rr.t, rr.r - 12.0, rr.b), 11.5, NORMAL, Align::Right, t.faint);
        }
    }
}

/// Runs App::later; the app must not be borrowed. False: the app was busy, try again.
pub unsafe fn run_pending(h: HWND) -> bool {
    let Some(c) = crate::ui::with_app(|a| a.later.take()) else { return false };
    match c {
        None => {}
        Some(Cmd::Nova(id)) => crate::ui::run_command(id),
        Some(Cmd::Menu(p)) => {
            fb::run_menu_path(p);
        }
        Some(Cmd::ProfileSave) => crate::profile::save(h),
        Some(Cmd::LyricsSearch) => crate::lyrui::search_prompt(h),
        Some(Cmd::LyricsPick(i)) => crate::lyrui::pick(h, i),
        Some(Cmd::Station(url)) => crate::radio::play(h, &url),
        Some(c) => {
            crate::ui::with_app(|a| a.pal_exec(c));
        }
    }
    true
}

/// Fisher-Yates with a xorshift generator.
pub fn shuffle<T>(v: &mut [T], seed: u64) {
    let mut x = seed | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_ranks() {
        let w = |s: &str| fold(s).split_whitespace().map(String::from).collect::<Vec<_>>();
        let h = fold("İstanbul Müziği · Sigur Rós");
        assert_eq!(rank(&h, &w("istanbul")), Some(0));
        assert_eq!(rank(&h, &w("MUZIGI ros")), Some(2)); // two word starts
        assert_eq!(rank(&h, &w("tanbul")), Some(2)); // inside a word
        assert_eq!(rank(&h, &w("istanbul xyz")), None);
        let mut v: Vec<u32> = (0..50).collect();
        shuffle(&mut v, 12345);
        assert_ne!(v, (0..50).collect::<Vec<_>>());
        v.sort();
        assert_eq!(v, (0..50).collect::<Vec<_>>());
    }
    #[test]
    fn finds_commands_in_every_language() {
        let en = "Radio: more like this track";
        let e = Entry { alt: fold(&crate::lang::everywhere(en)), ..entry(en.into(), "Playback", "", Cmd::Radio) };
        let r = |q: &str| e.rank(&[fold(q)]);
        assert_eq!(r("radio"), Some(0));
        assert!(r("radyo").is_some_and(|r| r >= 3) && r("Радио").is_some());
        assert!(r("adyo").is_none() && r("xyz").is_none()); // not from the middle of a word
    }
}
