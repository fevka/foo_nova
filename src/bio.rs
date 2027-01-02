//! Artist information from Wikipedia (en.wikipedia.org REST summary: text under CC BY-SA, shown with
//! attribution and a link). Asked for only when the user opens the artist panel, in one background thread;
//! the answer is kept in profile\nova\bio (one .txt and one picture per artist) and asked again after 30 days.
//!
//! Cache file, UTF-8:
//!
//! ```text
//! NOVA-BIO 1
//! artist=<the name asked for>   two names can share a file name ("!!!" and "???"): another artist's file is not used
//! found=1            0: Wikipedia has no article about this artist (also kept, so it is not asked again)
//! title=<article title>
//! description=<short description>
//! url=<https://en.wikipedia.org/wiki/...>
//! image=<picture file name in the same folder, may be empty>
//!                    blank line, then the summary text to the end of the file
//! ```

use crate::lyrics::{enc, parse, Json};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

pub const WM_BIO_READY: u32 = 0x8000 + 11; // WM_APP + 11: a lookup finished (see DONE)
const MAGIC: &str = "NOVA-BIO 1";
const MAX_AGE: u64 = 30 * 24 * 3600;
const HOST: &str = "en.wikipedia.org";
static SEQ: AtomicU32 = AtomicU32::new(0);
/// Finished lookups: (number, Wikipedia was reached). The message carries nothing, so a repost keeps it.
static DONE: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Loading,
    Ready,
    NotFound,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Bio {
    pub artist: String,
    pub state: State,
    pub seq: u32,
    pub title: String,
    pub description: String,
    pub text: String,
    pub url: String,
    /// "file:<path>" of the picture, for the cover loader.
    pub image: Option<String>,
    /// Measured (width, height) of the text, and how far it is scrolled.
    pub height: Option<(f32, f32)>,
    pub scroll: f32,
}

impl Bio {
    fn empty(artist: &str, state: State) -> Bio {
        Bio { artist: artist.to_string(), state, seq: 0, title: String::new(), description: String::new(), text: String::new(), url: String::new(), image: None, height: None, scroll: 0.0 }
    }
}

pub fn dir() -> Option<PathBuf> {
    crate::ui::nova_dir("bio")
}

/// The artist to look up: the first name before "feat." and the like.
pub fn main_artist(artist: &str) -> String {
    let low = artist.to_lowercase();
    let cut = [" feat. ", " feat ", " ft. ", " featuring ", " (feat", " [feat"].iter().filter_map(|m| low.find(m)).min();
    // the cut is a byte index of the lowercased text: only used when lowercasing kept the lengths
    let s = match cut {
        Some(i) if low.len() == artist.len() => &artist[..i],
        _ => artist,
    };
    s.trim().to_string()
}

/// Cache file stem for an artist: lower case, only letters, digits and a few marks, at most 80 characters,
/// never a reserved Windows device name.
pub fn file_stem(artist: &str) -> String {
    let mut s: String = artist
        .trim()
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() || " -_()&'".contains(c) { c } else { '_' })
        .take(80)
        .collect();
    s = s.trim_matches([' ', '.']).to_string();
    if s.is_empty() || crate::backup::device_name(&s) {
        s.insert(0, '_');
    }
    s
}

/// The panel for `artist`: from the cache when it is fresh, otherwise Loading while a thread asks Wikipedia
/// and posts WM_BIO_READY to `hwnd`.
pub fn open(hwnd: *mut c_void, artist: &str) -> Bio {
    let artist = main_artist(artist);
    if artist.is_empty() {
        return Bio::empty(&artist, State::NotFound);
    }
    if let Some(b) = cached(&artist, true) {
        return b;
    }
    let seq = SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    let (name, hwnd) = (artist.clone(), hwnd as usize);
    let _ = std::thread::Builder::new().name("nova-bio".into()).stack_size(256 * 1024).spawn(move || {
        let reached = lookup(&name);
        if let Ok(mut d) = DONE.lock() {
            d.push((seq, reached));
        }
        unsafe { crate::win::PostMessageW(hwnd as _, WM_BIO_READY, 0, 0) };
    });
    Bio { seq, ..Bio::empty(&artist, State::Loading) }
}

/// After WM_BIO_READY: the panel from the cache when `cur`'s lookup is done, Failed when Wikipedia was not
/// reached; None while it is still running (the message was for an older lookup).
pub fn finished(cur: &Bio) -> Option<Bio> {
    let done = std::mem::take(&mut *DONE.lock().ok()?);
    let reached = done.iter().find(|d| d.0 == cur.seq)?.1;
    if cur.state != State::Loading {
        return None;
    }
    Some(if reached { cached(&cur.artist, false).unwrap_or_else(|| Bio::empty(&cur.artist, State::Failed)) } else { Bio::empty(&cur.artist, State::Failed) })
}

fn cached(artist: &str, fresh_only: bool) -> Option<Bio> {
    let d = dir()?;
    let p = d.join(format!("{}.txt", file_stem(artist)));
    let age = std::fs::metadata(&p).ok()?.modified().ok()?.elapsed().map_or(0, |e| e.as_secs());
    if fresh_only && age > MAX_AGE {
        return None;
    }
    let text = std::fs::read_to_string(&p).ok()?;
    let mut b = parse_cache(&text, artist)?;
    b.image = b.image.and_then(|name| {
        let f = d.join(name);
        f.is_file().then(|| format!("file:{}", f.display()))
    });
    Some(b)
}

/// A cache file's panel; `image` holds the bare file name. None when the file is not one.
pub fn parse_cache(text: &str, artist: &str) -> Option<Bio> {
    let (head, body) = text.split_once("\n\n").unwrap_or((text, ""));
    let mut lines = head.lines();
    if lines.next()?.trim() != MAGIC {
        return None;
    }
    let mut b = Bio::empty(artist, State::NotFound);
    for l in lines {
        match l.split_once('=') {
            Some(("artist", v)) if v != one(artist) => return None,
            Some(("found", v)) if v.trim() == "1" => b.state = State::Ready,
            Some(("title", v)) => b.title = v.to_string(),
            Some(("description", v)) => b.description = v.to_string(),
            Some(("url", v)) => b.url = v.to_string(),
            Some(("image", v)) if safe_name(v) => b.image = Some(v.to_string()),
            _ => {}
        }
    }
    b.text = body.trim().to_string();
    Some(b)
}

/// A header value on one line.
fn one(v: &str) -> String {
    v.replace(['\r', '\n'], " ")
}

/// A bare file name inside the bio folder (cache files can be edited by hand).
fn safe_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('.') && !n.chars().any(|c| c.is_control() || "/\\:\"<>|?*".contains(c))
}

/// What the summary API returned, when it is an article about a musician or a band.
#[derive(Debug, PartialEq)]
pub struct Summary {
    pub title: String,
    pub description: String,
    pub extract: String,
    pub url: String,
    pub thumb: String,
}

const ACT: [&str; 23] = [
    "band", "bands", "musician", "musicians", "singer", "singers", "rapper", "composer", "songwriter", "guitarist", "pianist", "drummer", "bassist", "vocalist",
    "violinist", "cellist", "saxophonist", "trumpeter", "dj", "jockey", "orchestra", "choir", "conductor",
];
/// These mean a musical act only next to one of STYLE ("vocal group", "record producer"; not "ethnic group").
const LOOSE: [&str; 10] = ["group", "duo", "trio", "quartet", "ensemble", "producer", "artist", "project", "act", "collective"];
const STYLE: [&str; 26] = [
    "music", "musical", "pop", "rock", "hip", "hop", "rap", "jazz", "metal", "punk", "techno", "folk", "vocal", "boy", "girl", "electronic", "record", "recording", "idol",
    "blues", "soul", "country", "classical", "string", "dance", "reggae",
];
/// A work, not its maker: "1989 studio album by American singer ...".
const WORK: [&str; 7] = ["album", "song", "single", "ep", "discography", "genre", "novel"];

fn has_word(text: &str, list: &[&str]) -> bool {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| list.contains(&w))
}
/// Does this short description (or the first sentence of the text) describe a musical act?
pub fn about_music(text: &str) -> bool {
    has_word(text, &ACT) || (has_word(text, &LOOSE) && has_word(text, &STYLE))
}

pub fn pick(json: &str) -> Option<Summary> {
    let j = parse(json)?;
    let s = |v: Option<&Json>| v.and_then(Json::str).unwrap_or("").to_string();
    if s(j.get("type")) != "standard" {
        return None; // disambiguation pages and the like
    }
    let description = s(j.get("description"));
    let extract = s(j.get("extract"));
    let first = extract.split(". ").next().unwrap_or("");
    if has_word(&description, &WORK) || !(about_music(&description) || about_music(first)) {
        return None; // an article about something else with the same name
    }
    let url = s(j.get("content_urls").and_then(|c| c.get("desktop")).and_then(|d| d.get("page")));
    Some(Summary { title: s(j.get("title")), description, extract, url, thumb: s(j.get("thumbnail").and_then(|t| t.get("source"))) })
}

/// Article titles to try, most likely first.
pub fn candidates(artist: &str) -> Vec<String> {
    let mut v = vec![artist.to_string()];
    for k in ["band", "musician", "singer", "rapper"] {
        v.push(format!("{artist} ({k})"));
    }
    v
}

fn title_path(title: &str) -> String {
    format!("/api/rest_v1/page/summary/{}", enc(&title.replace(' ', "_")))
}

/// Host and path of a Wikimedia picture URL, without the tracking query the API adds; None for any other address.
pub fn wikimedia(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, _) = rest.split_once('/')?;
    let path = rest[host.len()..].split('?').next()?;
    (["upload.wikimedia.org", "thumb.wikimedia.org"].contains(&host) && !path.contains("..")).then_some((host, path))
}

/// Asks Wikipedia and writes the cache; false when Wikipedia could not be reached.
fn lookup(artist: &str) -> bool {
    let mut found = None;
    for t in candidates(artist) {
        match crate::net::request("GET", HOST, &title_path(&t), "Accept: application/json\r\n", &[]) {
            None => return false,
            Some((200, body)) => {
                if let Some(s) = pick(&body) {
                    found = Some(s);
                    break;
                }
            }
            Some((404, _)) => {}     // no such page: the next title
            Some(_) => return false, // busy or refusing: nothing is cached, so it is asked again next time
        }
    }
    let Some(d) = dir() else { return true };
    let _ = std::fs::create_dir_all(&d);
    let stem = file_stem(artist);
    let text = match found {
        None => format!("{MAGIC}\nartist={}\nfound=0\n\n", one(artist)),
        Some(s) => {
            let image = save_picture(&s.thumb, &d, &stem).unwrap_or_default();
            format!("{MAGIC}\nartist={}\nfound=1\ntitle={}\ndescription={}\nurl={}\nimage={image}\n\n{}\n", one(artist), one(&s.title), one(&s.description), one(&s.url), s.extract.trim())
        }
    };
    let _ = crate::npfile::write_atomic(&d.join(format!("{stem}.txt")), text.as_bytes());
    true
}

fn save_picture(url: &str, d: &Path, stem: &str) -> Option<String> {
    let (host, path) = wikimedia(url)?;
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif") {
        return None;
    }
    let (status, bytes) = crate::net::request_bytes("GET", host, path, "", &[])?;
    if status != 200 || bytes.is_empty() {
        return None;
    }
    let name = format!("{stem}.{ext}");
    crate::npfile::write_atomic(&d.join(&name), &bytes).ok()?;
    Some(name)
}

// ---------- the panel in the side bar ----------

use crate::app::{App, Hit, Mode};
use crate::draw::{BOLD, NORMAL, SEMIBOLD};
use crate::gfx::{Align, Rect};
use crate::lang::tr;

const PIC: f32 = 64.0;

impl App {
    /// The artist info button at the end of the artist line; only with the setting on and a track playing.
    pub fn bio_chip(&self) -> Option<Rect> {
        let i = self.info_rect();
        (self.bio_on && self.np.valid && !self.np.artist.is_empty() && self.mode == Mode::Full).then(|| Rect::xywh(i.r - 24.0, i.t + 31.0, 24.0, 22.0))
    }
    /// The attribution line at the bottom of an article.
    pub fn bio_link(&self) -> Option<Rect> {
        self.bio.as_ref().filter(|b| b.state == State::Ready && !b.url.is_empty())?;
        let lr = self.lyrics_rect();
        (lr.h() >= 40.0).then(|| Rect::new(lr.l + 14.0, lr.b - 28.0, lr.r - 14.0, lr.b - 8.0))
    }
    fn bio_body(&self) -> Rect {
        let inner = self.lyrics_rect().inset(14.0, 10.0);
        Rect::new(inner.l, inner.t + PIC + 10.0, inner.r, inner.b - 24.0)
    }

    pub fn bio_toggle(&mut self) {
        self.bio = match self.bio {
            Some(_) => None,
            None => Some(open(self.hwnd, &self.np.artist)),
        };
        self.invalidate(self.lyrics_rect());
        self.invalidate(self.bio_chip().unwrap_or_default().inset(-6.0, -6.0));
    }
    pub fn bio_open_link(&self) {
        if let Some(b) = &self.bio {
            // the address comes from the network or a cache file: only ever a Wikipedia page
            if b.url.starts_with("https://en.wikipedia.org/") {
                crate::ui::open(self.hwnd, &b.url);
            }
        }
    }
    pub fn on_bio_ready(&mut self) {
        let Some(b) = self.bio.as_ref().and_then(finished) else { return };
        self.bio = Some(b);
        self.invalidate(self.lyrics_rect());
    }
    /// A new track by someone else closes the panel: it is never fetched without being asked for.
    pub fn bio_track_changed(&mut self) {
        if self.bio.as_ref().is_some_and(|b| b.artist != main_artist(&self.np.artist)) {
            self.bio = None;
        }
    }
    /// Wheel over the panel; false when the panel is not shown.
    pub fn bio_wheel(&mut self, notches: f32) -> bool {
        let body = self.bio_body();
        let Some(b) = self.bio.as_mut() else { return false };
        if let Some((_, th)) = b.height {
            b.scroll = (b.scroll - notches * 48.0).clamp(0.0, (th - body.h()).max(0.0));
            self.invalidate(self.lyrics_rect());
        }
        true
    }

    /// Draws the artist panel where the lyrics are; false when it is not shown.
    pub fn bio_view(&mut self, r: crate::gfx::Rect) -> bool {
        let Some(b) = self.bio.clone() else { return false };
        let t = self.theme();
        if r.h() < 40.0 {
            return true;
        }
        self.g.round(r, 12.0, t.panel);
        let inner = r.inset(14.0, 10.0);
        let msg = match b.state {
            State::Loading => Some("Loading artist info…"),
            State::NotFound => Some("Wikipedia has no article about this artist"),
            State::Failed => Some("Could not reach Wikipedia"),
            State::Ready => None,
        };
        if let Some(m) = msg {
            self.g.text(&b.artist, Rect::new(inner.l, inner.t, inner.r, inner.t + 24.0), 14.0, SEMIBOLD, Align::Center, t.text);
            self.g.text(tr(m), inner, 13.0, NORMAL, Align::Center, t.faint);
            return true;
        }
        // picture: square, cut from the middle of the photo
        let mut tx = inner.l;
        if let Some(key) = &b.image {
            let px = self.cover_px(PIC);
            if let Some(bmp) = self.cover(key, key, px) {
                let (w, h) = self.g.bitmap_size(&bmp);
                let s = w.min(h) as f32;
                let src = Rect::xywh((w as f32 - s) / 2.0, (h as f32 - s) / 4.0, s, s); // faces sit high in portraits
                self.g.image(&bmp, Rect::xywh(inner.l, inner.t, PIC, PIC), 1.0, Some(src));
            }
            tx += PIC + 12.0;
        }
        let head = if b.title.is_empty() { b.artist.clone() } else { b.title.clone() };
        self.g.text(&head, Rect::new(tx, inner.t + 8.0, inner.r, inner.t + 32.0), 15.0, BOLD, Align::Left, t.text);
        self.g.para(&b.description, Rect::new(tx, inner.t + 34.0, inner.r, inner.t + PIC), 12.0, NORMAL, Align::Left, t.dim);
        let body = self.bio_body();
        let th = match b.height {
            Some((w, th)) if w == body.w() => th,
            _ => {
                let th = self.g.measure(&b.text, 13.0, NORMAL, body.w(), true).1;
                if let Some(bb) = self.bio.as_mut() {
                    bb.height = Some((body.w(), th));
                    bb.scroll = bb.scroll.min((th - body.h()).max(0.0));
                }
                th
            }
        };
        let off = self.bio.as_ref().map_or(0.0, |b| b.scroll);
        if body.h() >= 16.0 {
            self.g.clip(body);
            self.g.para(&b.text, Rect::new(body.l, body.t - off, body.r, body.t - off + th.max(body.h())), 13.0, NORMAL, Align::Left, t.dim);
            self.g.unclip();
        }
        if let Some(l) = self.bio_link() {
            let hot = self.hover == Hit::BioLink;
            self.g.text(tr("From Wikipedia, CC BY-SA · open article"), l, 11.5, if hot { SEMIBOLD } else { NORMAL }, Align::Left, self.accent.alpha(if hot { 1.0 } else { 0.85 }));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_musicians_only() {
        let page = |ty: &str, desc: &str| {
            format!(
                r#"{{"type":"{ty}","title":"Queen (band)","description":"{desc}","extract":"Queen are a British rock band formed in London in 1970. More.","content_urls":{{"desktop":{{"page":"https://en.wikipedia.org/wiki/Queen_(band)"}}}},"thumbnail":{{"source":"https://upload.wikimedia.org/wikipedia/commons/thumb/a/b/Queen.jpg/320px-Queen.jpg","width":320}}}}"#
            )
        };
        let s = pick(&page("standard", "British rock band")).unwrap();
        assert_eq!(s.url, "https://en.wikipedia.org/wiki/Queen_(band)");
        assert!(s.thumb.ends_with("320px-Queen.jpg") && s.extract.starts_with("Queen are"));
        assert!(pick(&page("disambiguation", "Topics referred to by the same term")).is_none());
        let royal = r#"{"type":"standard","title":"Queen","description":"Female monarch","extract":"A queen regnant is a female monarch. She rules."}"#;
        assert!(pick(royal).is_none());
        assert!(pick("{oops").is_none());
        assert!(about_music("American singer-songwriter") && about_music("Icelandic DJ") && !about_music("Bandung city") && !about_music("Musical instrument maker"));
        assert!(about_music("South Korean girl group") && about_music("French electronic music duo") && !about_music("Ethnic group in Europe"));
        assert!(pick(&page("standard", "1989 studio album by American singer")).is_none());
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(main_artist("Daft Punk feat. Pharrell Williams"), "Daft Punk");
        assert_eq!(main_artist("Björk"), "Björk");
        assert_eq!(file_stem("AC/DC"), "ac_dc");
        assert_eq!(file_stem("Sigur Rós"), "sigur rós");
        assert_eq!(file_stem("..\\..\\x"), "______x"); // no dots or slashes survive: always a bare name
        assert_eq!(file_stem("CON"), "_con");
        assert_eq!(file_stem("com1"), "_com1");
        assert_eq!(file_stem("commodores"), "commodores");
        assert_eq!(file_stem("..."), "___");
        assert_eq!(file_stem(" "), "_");
        assert_eq!(title_path("Guns N' Roses"), "/api/rest_v1/page/summary/Guns_N%27_Roses");
        assert_eq!(candidates("Queen")[1], "Queen (band)");
        assert_eq!(wikimedia("https://upload.wikimedia.org/a/b.jpg"), Some(("upload.wikimedia.org", "/a/b.jpg")));
        assert_eq!(wikimedia("https://thumb.wikimedia.org/a/330px-b.jpg?utm_source=en.wikipedia.org&utm_campaign=api"), Some(("thumb.wikimedia.org", "/a/330px-b.jpg")));
        assert!(wikimedia("https://evil.example/a.jpg").is_none() && wikimedia("http://upload.wikimedia.org/a.jpg").is_none());
        assert!(wikimedia("https://upload.wikimedia.org.evil/a.jpg").is_none());
    }

    #[test]
    fn cache_file() {
        let b = parse_cache("NOVA-BIO 1\nfound=1\ntitle=Björk\ndescription=Icelandic singer\nurl=https://en.wikipedia.org/wiki/Bj%C3%B6rk\nimage=björk.jpg\n\nBjörk is an Icelandic singer.\n\nSecond paragraph.\n", "Björk").unwrap();
        assert_eq!(b.state, State::Ready);
        assert_eq!(b.image.as_deref(), Some("björk.jpg"));
        assert_eq!(b.text, "Björk is an Icelandic singer.\n\nSecond paragraph.");
        assert_eq!(parse_cache("NOVA-BIO 1\nfound=0\n\n", "x").unwrap().state, State::NotFound);
        assert!(parse_cache("NOVA-BIO 1\nfound=1\nimage=..\\..\\boot.ini\n\nx", "x").unwrap().image.is_none());
        assert!(parse_cache("something else", "x").is_none());
        assert!(parse_cache("NOVA-BIO 1\nartist=???\nfound=0\n\n", "!!!").is_none());
        assert!(parse_cache("NOVA-BIO 1\nartist=!!!\nfound=0\n\n", "!!!").is_some());
    }
}
