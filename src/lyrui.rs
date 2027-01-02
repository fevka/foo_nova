//! What the user does with the lyrics: click a line to go there, scroll ahead with the wheel, the words of the
//! current line colouring as they are sung, and the right-click menu (search by hand, offset, remove).

use crate::app::{App, Hit, Mode, PopKind, LYRIC_H};
use crate::gfx::{utf16, Rect};
use crate::lang::tr;
use crate::lrc;
use crate::lyrics::{CHOSEN, MARK};
use crate::win::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// One-shot: the next word starts before the normal timer comes round.
pub const TIMER_WORD: usize = 45;
/// One-shot: back to the current line after scrolling by hand.
pub const TIMER_BACK: usize = 46;
const BACK_MS: u32 = 4000;
const STEP_MS: i64 = 500;

/// Where synced lines are drawn, shown inside `area`: a line is `h` high plus `th` for each row of its
/// translation. Everything that needs to know where a line is asks here.
pub struct Rows {
    pub area: Rect,
    n: usize,
    h: f32,
    th: f32,
    /// Lyrics::extra: translation rows before line i; empty: none at all.
    extra: Rc<[u32]>,
    top: f32,
}
impl Rows {
    /// Top of line i below the first line's.
    fn y(&self, i: usize) -> f32 {
        i as f32 * self.h + self.extra.get(i).map_or(0.0, |n| *n as f32 * self.th)
    }
    /// Middle of line `b` (-1: the place before the first one), also between two lines.
    fn mid(&self, b: f32) -> f32 {
        if b < 0.0 {
            return -self.h / 2.0;
        }
        let m = |i: usize| (self.y(i) + self.y(i + 1)) / 2.0;
        let i = b as usize;
        m(i) + if b.fract() > 0.0 { (m(i + 1) - m(i)) * b.fract() } else { 0.0 }
    }
    pub fn row(&self, i: usize) -> Rect {
        Rect::new(self.area.l, self.top + self.y(i), self.area.r, self.top + self.y(i + 1))
    }
    /// The line's own part of its row and that of the translation, which sits closer to it than to the next line.
    pub fn parts(&self, i: usize) -> (Rect, Option<Rect>) {
        let r = self.row(i);
        let main = Rect { b: r.t + self.h, ..r };
        let up = self.h * 0.18;
        (main, (r.b > main.b + 0.5).then(|| Rect { t: main.b - up, b: r.b - up, ..r }))
    }
    /// All of line i is inside the area.
    pub fn whole(&self, i: usize) -> bool {
        let r = self.row(i);
        r.t >= self.area.t - 0.5 && r.b <= self.area.b + 0.5
    }
    /// Index of the first line that can be on screen.
    pub fn first(&self) -> usize {
        self.find(self.area.t)
    }
    /// The first line that ends below y; the number of lines when none does.
    fn find(&self, y: f32) -> usize {
        let (mut a, mut b) = (0, self.n);
        while a < b {
            let m = (a + b) / 2;
            if self.top + self.y(m + 1) <= y { a = m + 1 } else { b = m }
        }
        a
    }
    fn at(&self, y: f32) -> Option<usize> {
        (y >= self.top).then(|| self.find(y)).filter(|i| *i < self.n)
    }
}

fn is_blank(t: &str) -> bool {
    t.trim().is_empty()
}
fn read(p: &Path) -> Option<String> {
    std::fs::read(p).ok().map(|b| crate::app::decode_text(&b))
}

impl crate::app::Lyrics {
    /// How early a line lights up, in seconds: the 250 ms timer is late by half of that on average. Word-timed
    /// tracks wake up exactly in time.
    pub fn lead(&self) -> f64 {
        if self.words.is_empty() { 0.15 } else { 0.05 }
    }
}

impl App {
    /// The translation of line i, if there is one and it is wanted.
    pub fn lyric_trans(&self, i: usize) -> Option<&str> {
        self.lyrics.trans.get(i).map(String::as_str).filter(|t| self.lyrics_trans && !t.is_empty())
    }
    /// Counts the translation rows above each line: after loading, and when the switch changes.
    pub fn lyric_heights(&mut self) {
        let mut n = 0;
        self.lyrics.extra = if self.lyrics_trans && !self.lyrics.trans.is_empty() {
            std::iter::once(0).chain(self.lyrics.trans.iter().map(|t| { n += t.lines().count() as u32; n })).collect()
        } else {
            Default::default()
        };
    }

    // ---------- files ----------
    /// Where Nova keeps the lyrics of the playing track.
    pub fn lyrics_file(&self) -> Option<PathBuf> {
        let prof = crate::fb::profile_path()?;
        (!self.np.path.is_empty()).then(|| Path::new(&prof).join("lyrics").join(format!("{}.lrc", self.lrc_name())))
    }
    /// The file the lyrics come from, and its text. A blank one (lyrics removed by hand) counts only when there
    /// is no other.
    pub fn find_lrc(&self) -> Option<(PathBuf, String)> {
        let own = self.lyrics_file();
        // picked by hand in Nova: wins over a file next to the music, which Nova never touches
        if let Some(f) = own.as_ref().and_then(|p| Some((p.clone(), read(p)?))).filter(|f| f.1.contains(CHOSEN)) {
            return Some(f);
        }
        let p = Path::new(&self.np.path);
        let mut cands = vec![p.with_extension("lrc"), p.parent()?.join(format!("{}.lrc", self.lrc_name()))];
        if let Some(own) = own {
            // plain text, as other lyrics plugins save it
            let txt = own.with_file_name(format!("{}.txt", self.lrc_name()));
            cands.extend([own, txt]);
        }
        let mut blank = None;
        for c in cands {
            match read(&c) {
                Some(t) if is_blank(&t) => blank = Some((c, t)),
                Some(t) => return Some((c, t)),
                None => {}
            }
        }
        blank
    }
    /// Reads the lyrics again after Nova changed the file; a search's results stay.
    fn lyrics_reload(&mut self) {
        let found = std::mem::take(&mut self.lyrics.found);
        self.lyrics.path.clear();
        self.refresh_now_playing(); // reads the tags too
        if self.lyrics.path.is_empty() {
            self.load_lyrics(""); // stopped: the last track is still shown
        }
        self.lyrics.found = found;
        self.tvwin_dirty();
    }

    // ---------- lines ----------
    /// Rows of the synced lines in the side panel or TV mode.
    pub fn lyric_rows(&self) -> Option<Rows> {
        if !self.lyrics.synced {
            return None;
        }
        let cur = self.lyrics.current.map_or(-1.0, |c| c as f32);
        let rows = |area: Rect, h: f32, th: f32| Rows { area, n: self.lyrics.lines.len(), h, th, extra: self.lyrics.extra.clone(), top: 0.0 };
        match self.mode {
            Mode::Full => {
                let r = self.lyrics_rect();
                let area = r.inset(14.0, 10.0);
                let base = self.lyrics.browse.unwrap_or(cur);
                (r.h() >= 40.0 && self.bio.is_none()).then(|| {
                    let r = rows(area, LYRIC_H, 17.0);
                    Rows { top: area.cy() - r.mid(base), ..r }
                })
            }
            Mode::Tv => {
                let big = crate::tv::big(self.h);
                let (y, h) = (self.h * 0.10 + big * 3.3, big * 0.85); // below title, artist and album
                let n = ((self.seek_rect().t - self.h * 0.03 - y) / h).floor().max(3.0);
                let before = (n / 3.0).floor().max(1.0);
                let l = crate::tv::disc(self.w, self.h).r + self.w * 0.05;
                let r = rows(Rect::new(l, y, self.w * 0.92, y + n * h), h, big * 0.5);
                Some(Rows { top: y + before * h - if cur < 0.0 { -h } else { r.y(cur as usize) }, ..r })
            }
            Mode::Mini => None,
        }
    }
    /// The line under the mouse, when a click can go there.
    pub fn lyric_hit(&self, x: f32, y: f32) -> Option<usize> {
        let r = self.lyric_rows().filter(|r| r.area.contains(x, y))?;
        let i = r.at(y).filter(|&i| self.mode == Mode::Full || r.whole(i))?;
        (self.playing && self.pb.as_ref().is_some_and(|p| p.can_seek())).then_some(i)
    }
    pub fn lyric_seek(&mut self, i: usize) {
        if let (Some(l), Some(pb)) = (self.lyrics.lines.get(i), &self.pb) {
            pb.seek(l.0);
            self.pos = l.0;
            self.lyric_back();
            self.update_lyric_line(true);
        }
    }
    /// Wheel over the synced lines; the wheel over them has stopped for a while: lyric_back.
    pub fn lyric_wheel(&mut self, notches: f32) {
        let last = self.lyrics.lines.len().saturating_sub(1) as f32;
        let from = self.lyrics.browse.unwrap_or(self.lyrics.current.map_or(0.0, |c| c as f32));
        self.lyrics.browse = Some((from - notches * 2.0).clamp(0.0, last));
        unsafe { SetTimer(self.hwnd, TIMER_BACK, BACK_MS, std::ptr::null()) };
        self.invalidate(self.lyrics_rect());
    }
    pub fn lyric_back(&mut self) {
        unsafe { KillTimer(self.hwnd, TIMER_BACK) };
        if self.lyrics.browse.take().is_some() {
            self.invalidate(self.lyrics_rect());
            self.hover_again();
        }
    }
    /// The lines moved under a resting mouse: the highlight belongs to the line that is there now.
    pub fn hover_again(&mut self) {
        if !matches!(self.hover, Hit::Lyric(_)) {
            return;
        }
        let mut p = POINT::default();
        unsafe {
            GetCursorPos(&mut p);
            ScreenToClient(self.hwnd, &mut p);
        }
        let s = self.g.scale();
        self.hover = self.hit(p.x as f32 / s, p.y as f32 / s);
    }

    // ---------- words ----------
    /// After every position update of a word-timed track: repaints the current line when its next word has
    /// started, and wakes up for the one after that if the normal timer would come too late.
    pub fn lyric_words(&mut self) {
        // only the desktop lyrics are on screen: no timer of the window moves the lines on
        let desk = self.desk.as_ref().is_some_and(|d| !d.covered);
        let alone = desk && self.tvwin.is_none() && unsafe { IsIconic(self.hwnd) != 0 };
        if self.lyrics.words.is_empty() && !alone {
            return;
        }
        let t = self.pos + self.lyrics.lead();
        let cur = self.lyrics.current;
        let n = cur.and_then(|i| Some(lrc::sung(self.lyrics.words.get(i)?, self.lyrics.lines.get(i)?.1.len(), t))).unwrap_or(0);
        if n != std::mem::replace(&mut self.lyrics.sung, n) {
            let row = |a: &App| Some(a.lyric_rows()?.row(cur?));
            if let Some(r) = row(self) {
                self.invalidate_part(r);
            }
            if let Some(Some(r)) = self.as_tvwin(|a| row(a)) {
                self.tvwin_dirty_part(r);
            }
        }
        let panel = self.mode == Mode::Tv || (self.mode == Mode::Full && self.bio.is_none());
        let seen = desk || self.tvwin.is_some() || (panel && unsafe { IsIconic(self.hwnd) == 0 });
        if !seen || !self.playing || self.paused {
            return;
        }
        if let Some(next) = lrc::next_change(&self.lyrics.lines, &self.lyrics.words, cur, t) {
            let ms = ((next - t) * 1000.0).ceil() as u32;
            if alone || ms < self.timer {
                unsafe { SetTimer(self.hwnd, TIMER_WORD, ms, std::ptr::null()) };
            }
        }
    }
    pub fn lyric_timer(&mut self) {
        unsafe { KillTimer(self.hwnd, TIMER_WORD) };
        let Some(pb) = &self.pb else { return };
        // the normal timer compares with the position it saw itself: give that one back
        let old = std::mem::replace(&mut self.pos, pb.position());
        self.update_lyric_line(false);
        self.pos = old;
    }

    // ---------- search by hand ----------
    fn lyrics_search(&mut self, artist: &str, title: &str) {
        if title.trim().is_empty() {
            return;
        }
        self.status = tr("Searching for lyrics…").to_string();
        crate::lyrics::search(self.hwnd, artist, title, self.np.length, &self.np.path);
        self.invalidate_all();
    }
    /// The search has answered.
    pub fn lyrics_found(&mut self, path: String, found: Option<Vec<crate::lyrics::Found>>) {
        self.status = match &found {
            None => tr("LRCLIB could not be reached").to_string(),
            Some(f) if f.is_empty() => tr("No lyrics found").to_string(),
            _ => String::new(),
        };
        if let Some(f) = found.filter(|f| !f.is_empty() && path == self.np.path) {
            self.lyrics.found = f;
            if self.mode == Mode::Full {
                self.open_pop(PopKind::Lyrics);
            }
        }
        self.invalidate_all();
    }
    /// Rows of the result list: "title — artist · album", at the right the length and whether it is synced.
    pub fn lyrics_pop_rows(&self) -> Vec<(String, bool)> {
        let row = |f: &crate::lyrics::Found| {
            let name = [&f.title, &f.artist, &f.album].into_iter().filter(|s| !s.is_empty()).map(|s| s.replace('\t', " ")).collect::<Vec<_>>().join("  ·  ");
            let kind = tr(if f.synced { "Synced" } else { "Not synced" });
            (format!("{name}\t{kind}  ·  {}", crate::app::fmt_time(f.secs)), f.used)
        };
        self.lyrics.found.iter().map(row).collect()
    }
}

/// Asks what to search for. Call with the app not borrowed, as all of the functions below.
pub fn search_prompt(h: HWND) {
    let Some((artist, title)) = crate::ui::with_app(|a| (a.np.artist.clone(), a.np.title.clone())) else { return };
    let hint = tr("What you enter here is sent to LRCLIB (lrclib.net).");
    if let Some(v) = crate::dialog::prompt(h, tr("Search lyrics online"), &[(tr("Artist"), &artist), (tr("Title"), &title)], hint, tr("Search")) {
        crate::ui::with_app(|a| a.lyrics_search(&v[0], &v[1]));
    }
}

/// Saves result `i` as the playing track's lyrics.
pub fn pick(h: HWND, i: usize) {
    let Some(Some((dest, track, text))) = crate::ui::with_app(|a| Some((a.lyrics_file()?, a.np.path.clone(), a.lyrics.found.get(i)?.text.clone()))) else { return };
    // a file Nova did not write is the user's own work
    let theirs = read(&dest).is_some_and(|t| !is_blank(&t) && !t.contains(MARK));
    if theirs && !crate::dialog::confirm(h, &format!("{}\n\n{}", tr("Replace this lyrics file? Nova did not write it."), dest.display()), true) {
        return;
    }
    if save(h, &dest, &format!("{CHOSEN}\n{text}")) {
        crate::ui::with_app(|a| {
            if a.np.path == track {
                a.lyrics.found.iter_mut().enumerate().for_each(|(k, f)| f.used = k == i);
                a.lyrics_reload();
            }
        });
    }
}

fn save(h: HWND, dest: &Path, text: &str) -> bool {
    if let Some(dir) = dest.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let ok = crate::npfile::write_atomic(dest, text.as_bytes()).is_ok();
    if !ok {
        crate::dialog::tell(h, tr("Could not write the file."));
    }
    ok
}

/// Deletes the saved lyrics. An empty .lrc stays in their place, so they are not downloaded again.
fn remove(h: HWND, file: &Path, lrc: &Path) {
    if !crate::dialog::confirm(h, &format!("{}\n\n{}", tr("Delete the saved lyrics of this track?"), file.display()), true) {
        return;
    }
    if file != lrc && std::fs::remove_file(file).is_err() {
        return crate::dialog::tell(h, tr("Could not write the file."));
    }
    if save(h, lrc, "") {
        crate::ui::with_app(|a| a.lyrics_reload());
    }
}

/// The right-click menu of the lyrics box.
pub unsafe fn menu(h: HWND, x: i32, y: i32) {
    loop {
        let Some((file, lrc, synced, offset, title, trans, desk)) = crate::ui::with_app(|a| (a.lyrics.file.clone(), a.lyrics_file(), a.lyrics.synced, a.lyrics.offset, !is_blank(&a.np.title), a.lyrics_trans, a.desk_cfg.clone())) else { return };
        let Some(lrc) = lrc else { return };
        let shift = synced && file.as_ref() == Some(&lrc);
        let m = CreatePopupMenu();
        let item = |id: usize, label: &str, on: bool| {
            AppendMenuW(m, MF_STRING | if on { 0 } else { MF_GRAYED }, id, utf16(&format!("{label}\0")).as_ptr());
        };
        item(1, &format!("{}…", tr("Search lyrics online")), true);
        item(2, tr("Use another result"), title);
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        // the tab column shows where the lyrics stand now
        let now = if shift && offset != 0 { format!("\t{:+.1} s", -offset as f64 / 1000.0) } else { String::new() };
        item(3, &format!("{}{now}", tr("Lyrics 0.5 s earlier")), shift);
        item(4, tr("Lyrics 0.5 s later"), shift);
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        item(5, &format!("{}…", tr("Remove these lyrics")), file.is_some());
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        let check = |id: usize, label: &str, on: bool| AppendMenuW(m, if on { MF_CHECKED } else { 0 }, id, utf16(&format!("{label}\0")).as_ptr());
        check(6, tr("Show translated lines"), trans);
        check(7, tr("Desktop lyrics"), desk.on);
        if desk.on {
            check(8, tr("Lock desktop lyrics"), desk.lock);
        }
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null());
        DestroyMenu(m);
        match id {
            1 => search_prompt(h),
            2 => {
                crate::ui::with_app(|a| {
                    if a.lyrics.found.is_empty() {
                        let (artist, title) = (a.np.artist.clone(), a.np.title.clone());
                        a.lyrics_search(&artist, &title);
                    } else {
                        a.open_pop(PopKind::Lyrics);
                    }
                });
            }
            3 | 4 => {
                let to = offset + if id == 3 { STEP_MS } else { -STEP_MS };
                let Some(t) = read(&lrc) else { return };
                if !save(h, &lrc, &lrc::with_offset(&t, to)) {
                    return;
                }
                crate::ui::with_app(|a| a.lyrics_reload());
                continue; // the menu comes back at the same place: several steps are several clicks
            }
            5 => {
                if let Some(f) = &file {
                    remove(h, f, &lrc);
                }
            }
            6 => {
                crate::ui::with_app(|a| {
                    a.lyrics_trans = !a.lyrics_trans;
                    a.lyric_heights();
                    a.desk_sync();
                    a.save_config();
                    a.invalidate_all();
                });
            }
            7 => {
                crate::ui::with_app(|a| a.desk_toggle());
            }
            8 => {
                crate::ui::with_app(|a| a.desk_lock_toggle());
            }
            _ => {}
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_different_heights() {
        // three lines, the middle one with two rows of translation
        let r = |extra: &[u32]| Rows { area: Rect::new(0.0, 0.0, 100.0, 90.0), n: 3, h: 30.0, th: 10.0, extra: extra.into(), top: 0.0 };
        let (plain, two) = (r(&[]), r(&[0, 0, 2, 2]));
        assert_eq!([plain.mid(-1.0), plain.mid(0.0), plain.mid(1.5)], [-15.0, 15.0, 60.0]);
        assert_eq!([two.mid(0.0), two.mid(1.0), two.mid(2.0), two.mid(0.5)], [15.0, 55.0, 95.0, 35.0]);
        assert_eq!([two.at(-1.0), two.at(29.0), two.at(30.0), two.at(79.0), two.at(80.0), two.at(110.0)], [None, Some(0), Some(1), Some(1), Some(2), None]);
        assert!(two.parts(0).1.is_none() && two.parts(1).1.is_some_and(|t| t.h() == 20.0));
        assert!(two.whole(1) && !two.whole(2) && plain.whole(2));
        assert_eq!(Rows { top: -35.0, ..r(&[0, 0, 2, 2]) }.first(), 1);
    }
}
