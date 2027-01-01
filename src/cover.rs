//! "Find cover online": on an explicit click only, asks MusicBrainz for the album's release and saves
//! its front cover from the Cover Art Archive as cover.jpg in the album's folder. One search at a time on
//! a background thread; MusicBrainz gets at most one request per second. Nothing is ever overwritten and
//! the audio files are never touched. Off by default (Settings > Services).

use crate::lang::tr;
use crate::lyrics::{enc, parse, same, Json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const WM_COVER_FOUND: u32 = 0x8000 + 31; // WM_APP + 31

static BUSY: AtomicBool = AtomicBool::new(false);
/// When MusicBrainz was last asked: their limit is one request per second.
static LAST_MB: Mutex<Option<Instant>> = Mutex::new(None);
/// The finished search for the window: album folder and outcome.
static DONE: Mutex<Option<(PathBuf, Outcome)>> = Mutex::new(None);

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Saved(PathBuf),
    Exists,
    NotFound,
    Offline,
    WriteFailed,
}

/// Starts a search; false when one is already running.
pub fn find(hwnd: *mut std::ffi::c_void, artist: &str, album: &str, dir: PathBuf) -> bool {
    if BUSY.swap(true, Ordering::AcqRel) {
        return false;
    }
    let (artist, album, hwnd) = (artist.to_string(), album.to_string(), hwnd as usize);
    let spawned = std::thread::Builder::new().name("nova-coverdl".into()).stack_size(256 * 1024).spawn(move || {
        let out = search(&artist, &album, &dir);
        if let Ok(mut d) = DONE.lock() {
            *d = Some((dir, out));
        }
        BUSY.store(false, Ordering::Release);
        unsafe { crate::win::PostMessageW(hwnd as _, WM_COVER_FOUND, 0, 0) };
    });
    if spawned.is_err() {
        BUSY.store(false, Ordering::Release);
    }
    spawned.is_ok()
}

fn search(artist: &str, album: &str, dir: &Path) -> Outcome {
    // named art already there (cover.jpg, folder.png...): never replaced
    if crate::img::folder_art(&dir.join("_"), false).is_some() {
        return Outcome::Exists;
    }
    if let Ok(mut last) = LAST_MB.lock() {
        if let Some(wait) = last.and_then(|t| Duration::from_millis(1100).checked_sub(t.elapsed())) {
            std::thread::sleep(wait);
        }
        *last = Some(Instant::now());
    }
    let q = |s: &str| s.replace(['"', '\\'], " ");
    let query = format!("release:\"{}\" AND artist:\"{}\"", q(album), q(artist));
    let path = format!("/ws/2/release/?query={}&fmt=json&limit=5", enc(&query));
    let Some((status, body)) = crate::net::request("GET", "musicbrainz.org", &path, "Accept: application/json\r\n", &[]) else { return Outcome::Offline };
    if status != 200 {
        return if status == 503 { Outcome::Offline } else { Outcome::NotFound }; // 503: rate limited
    }
    for id in pick(&body, artist, album) {
        let Some((status, img)) = crate::net::request_bytes("GET", "coverartarchive.org", &format!("/release/{id}/front-500"), "", &[]) else { return Outcome::Offline };
        if status != 200 {
            continue; // 404: this release has no front cover, try the next
        }
        let ext = if img.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "jpg"
        } else if img.starts_with(b"\x89PNG") {
            "png"
        } else {
            continue;
        };
        return save(&dir.join(format!("cover.{ext}")), &img);
    }
    Outcome::NotFound
}

/// Writes a new file only: an existing one is left as it is.
fn save(p: &Path, bytes: &[u8]) -> Outcome {
    use std::io::Write;
    let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(p) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Outcome::Exists,
        Err(_) => return Outcome::WriteFailed,
    };
    if f.write_all(bytes).is_err() {
        drop(f);
        let _ = std::fs::remove_file(p); // no half picture left behind
        return Outcome::WriteFailed;
    }
    Outcome::Saved(p.to_path_buf())
}

/// Release ids of a MusicBrainz search answer worth asking the Cover Art Archive for, best first (at
/// most 3): artist credit and title must match (case and punctuation aside); exact titles, then releases
/// known to have a front cover, then the search score order. Releases known to have none are left out.
pub fn pick(json: &str, artist: &str, album: &str) -> Vec<String> {
    let root = parse(json);
    let Some(Json::Arr(items)) = root.as_ref().and_then(|r| r.get("releases")) else { return Vec::new() };
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let mut out: Vec<(u8, u8, usize, String)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let (Some(id), Some(title)) = (it.get("id").and_then(Json::str), it.get("title").and_then(Json::str)) else { continue };
        let credit: String = match it.get("artist-credit") {
            Some(Json::Arr(c)) => c.iter().map(|a| format!("{}{}", a.get("name").and_then(Json::str).unwrap_or(""), a.get("joinphrase").and_then(Json::str).unwrap_or(""))).collect(),
            _ => String::new(),
        };
        if !same(title, album) || !same(&credit, artist) {
            continue;
        }
        let front = match it.get("cover-art-archive").and_then(|c| c.get("front")) {
            Some(Json::Bool(false)) => continue,
            Some(Json::Bool(true)) => 0,
            _ => 1,
        };
        let exact = (norm(title) != norm(album)) as u8;
        out.push((exact, front, i, id.to_string()));
    }
    out.sort();
    out.into_iter().take(3).map(|o| o.3).collect()
}

/// Status line text for a finished search.
pub fn message(o: &Outcome) -> String {
    match o {
        Outcome::Saved(p) => format!("{}{}", tr("Cover saved: "), p.display()),
        Outcome::Exists => tr("This album already has a cover file").to_string(),
        Outcome::NotFound => tr("No cover found online for this album").to_string(),
        Outcome::Offline => tr("Cover search failed: MusicBrainz or the Cover Art Archive could not be reached").to_string(),
        Outcome::WriteFailed => tr("Could not save the cover in the album's folder").to_string(),
    }
}

impl crate::app::App {
    /// The menu item is offered: the switch is on and no cover is shown for `key`.
    pub fn cover_findable(&self, key: &str) -> bool {
        self.svc.cover_on && !key.is_empty() && !self.has_cover(key)
    }
    /// Menu command: search for the cover of the album of track file `file`.
    pub fn cover_find(&mut self, artist: &str, album: &str, file: &str) {
        let dir = Path::new(file).parent().filter(|d| d.is_dir()).map(Path::to_path_buf);
        self.status = match dir {
            None => message(&Outcome::WriteFailed), // a stream or a missing folder
            Some(_) if artist.trim().is_empty() || album.trim().is_empty() => message(&Outcome::NotFound),
            Some(d) if find(self.hwnd, artist, album, d.clone()) => tr("Looking for a cover online…").to_string(),
            Some(_) => tr("A cover search is already running").to_string(),
        };
        self.invalidate_all();
    }
    pub fn on_cover_found(&mut self) {
        let Some((dir, out)) = DONE.lock().ok().and_then(|mut d| d.take()) else { return };
        self.status = message(&out);
        if matches!(out, Outcome::Saved(_)) {
            self.reload_covers(&dir.to_string_lossy());
        }
        self.invalidate_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_matching_releases_with_art_first() {
        let json = r#"{"created":"x","count":4,"releases":[
            {"id":"a","score":100,"title":"Other Album","artist-credit":[{"name":"Band"}]},
            {"id":"b","score":98,"title":"The Album (Deluxe)","artist-credit":[{"name":"Band","joinphrase":" & "},{"name":"Friend"}]},
            {"id":"c","score":97,"title":"The Album","artist-credit":[{"name":"Band"}],"cover-art-archive":{"front":false}},
            {"id":"d","score":90,"title":"The Album","artist-credit":[{"name":"Band"}]},
            {"id":"e","score":80,"title":"the album!","artist-credit":[{"name":"band"}],"cover-art-archive":{"front":true}}
        ]}"#;
        assert_eq!(pick(json, "Band", "The Album"), vec!["e", "d", "b"]);
        assert!(pick(json, "Someone Else", "The Album").is_empty());
        assert!(pick("not json", "Band", "The Album").is_empty());
        assert!(pick(r#"{"releases":[]}"#, "Band", "The Album").is_empty());
    }

    #[test]
    fn never_overwrites() {
        let dir = std::env::temp_dir().join(format!("nova-cover-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("cover.jpg");
        let _ = std::fs::remove_file(&p);
        assert_eq!(save(&p, b"one"), Outcome::Saved(p.clone()));
        assert_eq!(save(&p, b"two"), Outcome::Exists);
        assert_eq!(std::fs::read(&p).unwrap(), b"one");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
