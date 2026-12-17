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
        if let Some(dir) = dest.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if crate::npfile::write_atomic(&dest, text.as_bytes()).is_ok() {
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
fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let (a, b) = (norm(a), norm(b));
    if a.is_empty() || b.is_empty() {
        return a == b; // names made of punctuation only ("!!!"): an empty string is inside everything
    }
    a.contains(&b) || b.contains(&a)
}

fn enc(s: &str) -> String {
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
    Bool,
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}
impl Json {
    fn get(&self, k: &str) -> Option<&Json> {
        if let Json::Obj(v) = self { v.iter().find(|(n, _)| n == k).map(|(_, j)| j) } else { None }
    }
    fn str(&self) -> Option<&str> {
        if let Json::Str(s) = self { Some(s) } else { None }
    }
    fn num(&self) -> Option<f64> {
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
            Some(Json::Bool)
        }
        b'f' if b[*i..].starts_with(b"false") => {
            *i += 5;
            Some(Json::Bool)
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

// ---------- HTTPS GET through WinHTTP (system proxy, TLS and certificates) ----------

#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> *mut c_void;
    fn WinHttpSetTimeouts(h: *mut c_void, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpConnect(h: *mut c_void, server: *const u16, port: u16, reserved: u32) -> *mut c_void;
    fn WinHttpOpenRequest(h: *mut c_void, verb: *const u16, obj: *const u16, ver: *const u16, referrer: *const u16, accept: *const *const u16, flags: u32) -> *mut c_void;
    fn WinHttpSendRequest(h: *mut c_void, headers: *const u16, hlen: u32, opt: *const c_void, olen: u32, total: u32, ctx: usize) -> i32;
    fn WinHttpReceiveResponse(h: *mut c_void, reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(h: *mut c_void, level: u32, name: *const u16, buf: *mut c_void, len: *mut u32, index: *mut u32) -> i32;
    fn WinHttpReadData(h: *mut c_void, buf: *mut c_void, len: u32, read: *mut u32) -> i32;
    fn WinHttpCloseHandle(h: *mut c_void) -> i32;
}

struct H(*mut c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// Body of a 200 answer, at most 2 MB.
fn get(host: &str, path: &str) -> Option<String> {
    let w = |s: &str| crate::gfx::utf16(&format!("{s}\0"));
    unsafe {
        let agent = w(&format!("Nova/{} (https://github.com/fevka/foo_nova)", crate::VERSION));
        let s = H(WinHttpOpen(agent.as_ptr(), 4 /*automatic proxy*/, std::ptr::null(), std::ptr::null(), 0));
        if s.0.is_null() {
            return None;
        }
        WinHttpSetTimeouts(s.0, 5000, 5000, 5000, 10000);
        let c = H(WinHttpConnect(s.0, w(host).as_ptr(), 443, 0));
        let r = H(WinHttpOpenRequest(c.0, w("GET").as_ptr(), w(path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0x0080_0000 /*secure*/));
        if c.0.is_null() || r.0.is_null() || WinHttpSendRequest(r.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(r.0, std::ptr::null_mut()) == 0 {
            return None;
        }
        let (mut status, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, 19 | 0x2000_0000 /*status code as number*/, std::ptr::null(), &mut status as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut());
        if status != 200 {
            return None;
        }
        let mut body = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            let mut n = 0u32;
            if WinHttpReadData(r.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut n) == 0 {
                return None;
            }
            if n == 0 {
                break;
            }
            body.extend_from_slice(&buf[..n as usize]);
            if body.len() > 2 << 20 {
                return None;
            }
        }
        String::from_utf8(body).ok()
    }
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
