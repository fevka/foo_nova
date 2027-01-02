//! Missing lyrics from LRCLIB (lrclib.net, free, no key): one background request per track
//! that has none, saved as an .lrc in profile\lyrics so it is never asked for again.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

pub const WM_LYRICS_READY: u32 = 0x8000 + 8; // WM_APP + 8

/// Tracks asked for this session (in flight, found or not found): each is asked once.
static ASKED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Number of the newest lookup: an older one still waiting out its delay gives up.
static SEQ: AtomicU32 = AtomicU32::new(0);

/// First line of the files Nova writes: those it may replace without asking. CHOSEN: picked by hand, see find_lrc.
pub const MARK: &str = "[re:Nova";
pub const CHOSEN: &str = "[re:Nova chosen]";

/// One result of a search by hand.
pub struct Found {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub secs: f64,
    pub synced: bool,
    pub text: String,
    /// Shown now.
    pub used: bool,
}
type Answer = (String, Option<Vec<Found>>);
/// The finished search for the window: the track it was for and the results (None: no connection).
static FOUND: Mutex<Option<Answer>> = Mutex::new(None);
static SEARCH: AtomicU32 = AtomicU32::new(0);
pub fn take_found() -> Option<Answer> {
    FOUND.lock().ok()?.take()
}

/// A search the user asked for: runs whatever the download switch says. A newer one replaces it.
pub fn search(hwnd: *mut c_void, artist: &str, title: &str, secs: f64, track: &str) {
    let seq = SEARCH.fetch_add(1, Ordering::AcqRel) + 1;
    let mut path = format!("/api/search?track_name={}", enc(title.trim()));
    if !artist.trim().is_empty() {
        path += &format!("&artist_name={}", enc(artist.trim()));
    }
    let (track, hwnd) = (track.to_string(), hwnd as usize);
    let _ = std::thread::Builder::new().name("nova-lyrics".into()).stack_size(256 * 1024).spawn(move || {
        let found = get("lrclib.net", &path).and_then(|b| results(&b, secs));
        if SEARCH.load(Ordering::Acquire) != seq {
            return;
        }
        if let Ok(mut f) = FOUND.lock() {
            *f = Some((track, found));
        }
        unsafe { crate::win::PostMessageW(hwnd as _, WM_LYRICS_READY, 0, 0) };
    });
}

/// Everything with a text in a /api/search answer: synced first, then the closest length.
fn results(json: &str, secs: f64) -> Option<Vec<Found>> {
    let Json::Arr(items) = parse(json)? else { return None };
    let mut v: Vec<Found> = items
        .iter()
        .filter_map(|it| {
            let s = |k: &str| it.get(k).and_then(Json::str).unwrap_or("").trim().to_string();
            let (synced, plain) = (s("syncedLyrics"), s("plainLyrics"));
            let (synced, text) = if synced.is_empty() { (false, plain) } else { (true, synced) };
            let secs = it.get("duration").and_then(Json::num).unwrap_or(0.0);
            (!text.is_empty()).then(|| Found { title: s("trackName"), artist: s("artistName"), album: s("albumName"), secs, synced, text, used: false })
        })
        .collect();
    v.sort_by(|a, b| b.synced.cmp(&a.synced).then((a.secs - secs).abs().total_cmp(&(b.secs - secs).abs())));
    Some(v)
}

/// Starts a lookup for a track without lyrics; posts WM_LYRICS_READY to `hwnd` when a file was saved.
pub fn fetch(hwnd: *mut c_void, artist: &str, title: &str, secs: f64, dest: PathBuf) {
    if artist.trim().is_empty() || title.trim().is_empty() {
        return;
    }
    let key = format!("{artist}\u{1}{title}").to_lowercase();
    if !ASKED.lock().map_or(false, |mut s| s.get_or_insert_with(HashSet::new).insert(key.clone())) {
        return;
    }
    let seq = SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    let (artist, title, hwnd) = (artist.to_string(), title.to_string(), hwnd as usize);
    let _ = std::thread::Builder::new().name("nova-lyrics".into()).stack_size(256 * 1024).spawn(move || {
        // not answered (skipped past, or the request failed): forget the track so it is asked again later
        let forget = || {
            if let Ok(mut s) = ASKED.lock() {
                s.as_mut().map(|s| s.remove(&key));
            }
        };
        // skipping through tracks must not send a request per track
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if SEQ.load(Ordering::Acquire) != seq {
            return forget();
        }
        let path = format!("/api/search?artist_name={}&track_name={}", enc(&artist), enc(&title));
        let Some(body) = get("lrclib.net", &path) else { return forget() };
        let Some(text) = pick(&body, &artist, &title, secs) else { return }; // a definite "no lyrics" stays cached
        if dest.exists() {
            return; // the user chose or removed the lyrics in the meantime
        }
        if let Some(dir) = dest.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if crate::npfile::write_atomic(&dest, format!("{MARK}]\n{text}").as_bytes()).is_ok() {
            unsafe { crate::win::PostMessageW(hwnd as _, WM_LYRICS_READY, 0, 0) };
        }
    });
}

/// Best entry of a /api/search answer. The search is fuzzy, so an entry counts only when its artist
/// and track name match the request and its length is within 5 s of the track (when both are known);
/// synced lyrics win over plain text, then the closest length. Instrumentals and empty answers give None.
pub fn pick(json: &str, artist: &str, title: &str, secs: f64) -> Option<String> {
    let Json::Arr(items) = parse(json)? else { return None };
    let name = |it: &Json, k: &str, want: &str| it.get(k).and_then(Json::str).is_some_and(|got| same(got, want));
    let mut best: Option<(u8, f64, &str)> = None;
    for it in &items {
        if !name(it, "artistName", artist) || !name(it, "trackName", title) {
            continue;
        }
        let dur = it.get("duration").and_then(Json::num).unwrap_or(0.0);
        let diff = if secs > 0.0 && dur > 0.0 { (dur - secs).abs() } else { 0.0 };
        if diff > 5.0 {
            continue; // another cut of the song: its timestamps would drift
        }
        let synced = it.get("syncedLyrics").and_then(Json::str).filter(|s| !s.trim().is_empty());
        let plain = it.get("plainLyrics").and_then(Json::str).filter(|s| !s.trim().is_empty());
        let (rank, text) = match (synced, plain) {
            (Some(s), _) => (0, s),
            (None, Some(p)) => (1, p),
            _ => continue,
        };
        if best.as_ref().map_or(true, |b| (rank, diff) < (b.0, b.1)) {
            best = Some((rank, diff, text));
        }
    }
    best.map(|b| b.2.to_string())
}

/// Same name apart from case, punctuation and extras such as "(Remastered)" or "feat. X".
pub(crate) fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return a == b; // names made of punctuation only ("!!!"): an empty string is inside everything
    }
    a.contains(&b) || b.contains(&a)
}

pub(crate) fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

// ---------- the JSON this needs: values, no streaming ----------

#[derive(Debug)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}
impl Json {
    pub fn get(&self, k: &str) -> Option<&Json> {
        if let Json::Obj(v) = self { v.iter().find(|(n, _)| n == k).map(|(_, j)| j) } else { None }
    }
    pub fn str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s) } else { None }
    }
    pub(crate) fn num(&self) -> Option<f64> {
        if let Json::Num(n) = self { Some(*n) } else { None }
    }
}

pub fn parse(s: &str) -> Option<Json> {
    let b = s.as_bytes();
    let mut i = 0;
    let v = value(b, &mut i, 0)?;
    ws(b, &mut i);
    (i == b.len()).then_some(v)
}
fn ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
}
fn value(b: &[u8], i: &mut usize, depth: u32) -> Option<Json> {
    if depth > 32 {
        return None; // untrusted input: no unbounded recursion
    }
    ws(b, i);
    match *b.get(*i)? {
        b'{' => {
            *i += 1;
            let mut v = Vec::new();
            ws(b, i);
            if b.get(*i) == Some(&b'}') {
                *i += 1;
                return Some(Json::Obj(v));
            }
            loop {
                ws(b, i);
                let k = string(b, i)?;
                ws(b, i);
                (b.get(*i) == Some(&b':')).then_some(())?;
                *i += 1;
                v.push((k, value(b, i, depth + 1)?));
                ws(b, i);
                match b.get(*i)? {
                    b',' => *i += 1,
                    b'}' => {
                        *i += 1;
                        return Some(Json::Obj(v));
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            *i += 1;
            let mut v = Vec::new();
            ws(b, i);
            if b.get(*i) == Some(&b']') {
                *i += 1;
                return Some(Json::Arr(v));
            }
            loop {
                v.push(value(b, i, depth + 1)?);
                ws(b, i);
                match b.get(*i)? {
                    b',' => *i += 1,
                    b']' => {
                        *i += 1;
                        return Some(Json::Arr(v));
                    }
                    _ => return None,
                }
            }
        }
        b'"' => string(b, i).map(Json::Str),
        b't' if b[*i..].starts_with(b"true") => {
            *i += 4;
            Some(Json::Bool(true))
        }
        b'f' if b[*i..].starts_with(b"false") => {
            *i += 5;
            Some(Json::Bool(false))
        }
        b'n' if b[*i..].starts_with(b"null") => {
            *i += 4;
            Some(Json::Null)
        }
        _ => {
            let st = *i;
            while *i < b.len() && matches!(b[*i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                *i += 1;
            }
            std::str::from_utf8(&b[st..*i]).ok()?.parse().ok().map(Json::Num)
        }
    }
}
fn string(b: &[u8], i: &mut usize) -> Option<String> {
    (b.get(*i) == Some(&b'"')).then_some(())?;
    *i += 1;
    let mut out: Vec<u8> = Vec::new();
    loop {
        let c = *b.get(*i)?;
        *i += 1;
        match c {
            b'"' => return String::from_utf8(out).ok(),
            b'\\' => {
                let e = *b.get(*i)?;
                *i += 1;
                let ch = match e {
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'b' => '\u{8}',
                    b'f' => '\u{c}',
                    b'u' => {
                        let hex = |i: &mut usize| -> Option<u32> {
                            let h = std::str::from_utf8(b.get(*i..*i + 4)?).ok()?;
                            *i += 4;
                            u32::from_str_radix(h, 16).ok()
                        };
                        let mut cp = hex(i)?;
                        if (0xD800..0xDC00).contains(&cp) && b.get(*i..*i + 2) == Some(b"\\u") {
                            *i += 2;
                            let lo = hex(i)?;
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF);
                        }
                        char::from_u32(cp).unwrap_or('\u{FFFD}')
                    }
                    other => other as char,
                };
                let mut buf = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            }
            _ => out.push(c),
        }
    }
}

/// Body of a 200 answer.
fn get(host: &str, path: &str) -> Option<String> {
    crate::net::request("GET", host, path, "", &[]).filter(|r| r.0 == 200).map(|r| r.1)
}

#[cfg(test)]
mod tests {
    use super::{enc, parse, pick, Json};

    #[test]
    fn picks_synced_with_matching_length() {
        let j = r#"[
            {"id":1,"artistName":"Björk","trackName":"Jóga","duration":200.0,"instrumental":false,"plainLyrics":"plain a","syncedLyrics":null},
            {"id":2,"artistName":"Björk","trackName":"Jóga","duration":203,"plainLyrics":"p","syncedLyrics":"[00:01.00]far"},
            {"id":3,"artistName":"BJÖRK","trackName":"Jóga (Remastered)","duration":201.5,"plainLyrics":"p","syncedLyrics":"[00:01.00]héllo 🎵\nline"}
        ]"#;
        let p = |j: &str, secs: f64| pick(j, "björk", "Jóga", secs);
        assert_eq!(p(j, 200.0).as_deref(), Some("[00:01.00]héllo 🎵\nline")); // synced before plain, then the closest length
        assert_eq!(p(r#"[{"artistName":"Björk","trackName":"Jóga","duration":199,"plainLyrics":"only plain","syncedLyrics":""}]"#, 200.0).as_deref(), Some("only plain"));
        assert_eq!(p(r#"[{"artistName":"Björk","trackName":"Jóga","duration":0,"plainLyrics":"no length","syncedLyrics":null}]"#, 200.0).as_deref(), Some("no length"));
        assert_eq!(p("[]", 200.0), None);
        assert_eq!(p(r#"[{"artistName":"Björk","trackName":"Jóga","instrumental":true,"plainLyrics":null,"syncedLyrics":null}]"#, 1.0), None);
        assert!(p("[{", 1.0).is_none()); // broken JSON
    }

    #[test]
    fn lists_results() {
        let j = r#"[{"trackName":"A","artistName":"X","albumName":"L","duration":100,"plainLyrics":"p","syncedLyrics":null},
            {"trackName":"B","duration":150,"syncedLyrics":"[00:01.00]s"},
            {"trackName":"C","duration":101,"plainLyrics":"p","syncedLyrics":"[00:01.00]t"},
            {"trackName":"D","instrumental":true,"plainLyrics":null,"syncedLyrics":null}]"#;
        let v = super::results(j, 100.0).unwrap();
        assert_eq!(v.iter().map(|f| (f.title.as_str(), f.synced)).collect::<Vec<_>>(), [("C", true), ("B", true), ("A", false)]);
        assert_eq!((v[2].album.as_str(), v[2].text.as_str()), ("L", "p"));
        assert!(super::results("<html>", 1.0).is_none() && super::results("[]", 1.0).is_some_and(|v| v.is_empty()));
    }

    #[test]
    fn rejects_other_songs() {
        let one = |artist: &str, track: &str, dur: f64| format!(r#"[{{"artistName":"{artist}","trackName":"{track}","duration":{dur},"plainLyrics":"p","syncedLyrics":"[00:01.00]s"}}]"#);
        let p = |j: String| pick(&j, "Queen", "Under Pressure", 248.0);
        assert!(p(one("Queen & David Bowie", "Under Pressure - Remastered 2011", 248.0)).is_some());
        assert_eq!(p(one("Some Cover Band", "Under Pressure", 248.0)), None); // wrong artist
        assert_eq!(p(one("Queen", "Bohemian Rhapsody", 248.0)), None); // wrong track
        assert_eq!(p(one("Queen", "Under Pressure", 254.0)), None); // wrong length (live cut)
        assert!(p(one("Queen", "Under Pressure", 252.5)).is_some());
        assert_eq!(p(r#"[{"plainLyrics":"p"}]"#.into()), None); // no names: cannot be confirmed
        assert!(super::same("!!!", "!!!") && !super::same("!!!", "Queen"));
        assert!(matches!(parse(r#"{"a":[1,-2.5e1,true,null,"x\"y"]}"#), Some(Json::Obj(_))));
        assert_eq!(enc("Guns N' Roses & Ş"), "Guns%20N%27%20Roses%20%26%20%C5%9E");
    }
}
