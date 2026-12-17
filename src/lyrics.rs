//! Missing lyrics from LRCLIB (lrclib.net, free, no key): one background request per track
//! that has none, saved as an .lrc in profile\lyrics so it is never asked for again.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Mutex;

pub const WM_LYRICS_READY: u32 = 0x8000 + 8; // WM_APP + 8

/// Tracks asked for this session (in flight, found or not found): each is asked once.
static ASKED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Starts a lookup for a track without lyrics; posts WM_LYRICS_READY to `hwnd` when a file was saved.
pub fn fetch(hwnd: *mut c_void, artist: &str, title: &str, secs: f64, dest: PathBuf) {
    if artist.trim().is_empty() || title.trim().is_empty() {
        return;
    }
    let key = format!("{artist}\u{1}{title}").to_lowercase();
    if !ASKED.lock().map_or(false, |mut s| s.get_or_insert_with(HashSet::new).insert(key)) {
        return;
    }
    let (artist, title, hwnd) = (artist.to_string(), title.to_string(), hwnd as usize);
    let _ = std::thread::Builder::new().name("nova-lyrics".into()).stack_size(256 * 1024).spawn(move || {
        let path = format!("/api/search?artist_name={}&track_name={}", enc(&artist), enc(&title));
        let Some(body) = get("lrclib.net", &path) else { return };
        let Some(text) = pick(&body, secs) else { return };
        if let Some(dir) = dest.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if crate::npfile::write_atomic(&dest, text.as_bytes()).is_ok() {
            unsafe { crate::win::PostMessageW(hwnd as _, WM_LYRICS_READY, 0, 0) };
        }
    });
}

/// Best entry of a /api/search answer: synced lyrics whose length is within 3 s of the track,
/// else the closest synced ones, else plain text. Instrumentals and empty answers give None.
pub fn pick(json: &str, secs: f64) -> Option<String> {
    let Json::Arr(items) = parse(json)? else { return None };
    let mut best: Option<(u8, f64, String)> = None;
    for it in &items {
        let dur = it.get("duration").and_then(Json::num).unwrap_or(0.0);
        let diff = if secs > 0.0 && dur > 0.0 { (dur - secs).abs() } else { 0.0 };
        let synced = it.get("syncedLyrics").and_then(Json::str).filter(|s| !s.trim().is_empty());
        let plain = it.get("plainLyrics").and_then(Json::str).filter(|s| !s.trim().is_empty());
        let (rank, text) = match (synced, plain) {
            (Some(s), _) if diff <= 3.0 => (0, s),
            (Some(s), _) => (1, s),
            (None, Some(p)) => (2, p),
            _ => continue,
        };
        if best.as_ref().map_or(true, |b| (rank, diff) < (b.0, b.1)) {
            best = Some((rank, diff, text.to_string()));
        }
    }
    best.map(|b| b.2)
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
            {"id":1,"duration":200.0,"instrumental":false,"plainLyrics":"plain a","syncedLyrics":null},
            {"id":2,"duration":250,"plainLyrics":"p","syncedLyrics":"[00:01.00]far"},
            {"id":3,"duration":201.5,"plainLyrics":"p","syncedLyrics":"[00:01.00]héllo 🎵\nline"}
        ]"#;
        assert_eq!(pick(j, 200.0).as_deref(), Some("[00:01.00]héllo 🎵\nline"));
        assert_eq!(pick(r#"[{"duration":1,"plainLyrics":"only plain","syncedLyrics":""}]"#, 200.0).as_deref(), Some("only plain"));
        assert_eq!(pick("[]", 200.0), None);
        assert_eq!(pick(r#"[{"instrumental":true,"plainLyrics":null,"syncedLyrics":null}]"#, 1.0), None);
        assert!(pick("[{", 1.0).is_none()); // broken JSON
        assert!(matches!(parse(r#"{"a":[1,-2.5e1,true,null,"x\"y"]}"#), Some(Json::Obj(_))));
        assert_eq!(enc("Guns N' Roses & Ş"), "Guns%20N%27%20Roses%20%26%20%C5%9E");
    }
}
