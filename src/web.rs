//! Nova's local web server: OBS overlay, phone remote, Beefweb-compatible API, chat-bot text, stream files.
//! Every thread blocks (accept, read, condvar), so an idle server costs no CPU. foobar2000 may only be
//! called from the main thread: requests that need the player are posted to the window (WM_WEB) and
//! answered through a channel by `App::on_web`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const WM_WEB: u32 = 0x8000 + 5; // WM_APP + 5

pub struct Req {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: String,
    pub reply: Sender<Resp>,
}
impl Req {
    pub fn q(&self, k: &str) -> Option<&str> {
        self.query.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

pub struct Resp {
    pub status: u16,
    pub ctype: &'static str,
    pub body: Vec<u8>,
    pub art: Option<String>, // serve the cover of this file instead of `body`
}
impl Resp {
    pub fn json(s: String) -> Resp {
        Resp { status: 200, ctype: "application/json; charset=utf-8", body: s.into_bytes(), art: None }
    }
    pub fn text(s: String) -> Resp {
        Resp { status: 200, ctype: "text/plain; charset=utf-8", body: s.into_bytes(), art: None }
    }
    pub fn code(status: u16) -> Resp {
        Resp { status, ctype: "text/plain", body: Vec::new(), art: None }
    }
}

struct Published {
    version: u64,
    path: String,
    line: String,
    cover: Option<Arc<Vec<u8>>>,
    cover_for: Option<String>,
}
static PUB: Mutex<Published> = Mutex::new(Published { version: 0, path: String::new(), line: String::new(), cover: None, cover_for: None });
static CHANGED: Condvar = Condvar::new();
static INBOX: Mutex<Vec<Req>> = Mutex::new(Vec::new());
static HWND: AtomicUsize = AtomicUsize::new(0);
static PORT: AtomicU16 = AtomicU16::new(0);
static WANT_PORT: AtomicU16 = AtomicU16::new(8880);
static LAN: AtomicBool = AtomicBool::new(false);
static GEN: AtomicU32 = AtomicU32::new(0);
static CONNS: AtomicUsize = AtomicUsize::new(0);
static KEY: Mutex<String> = Mutex::new(String::new());
static STREAM_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

static REMOTE_HTML: &str = include_str!("../assets/web/remote.html");
static OVERLAY_HTML: &str = include_str!("../assets/web/overlay.html");
static ICON_PNG: &[u8] = include_bytes!("../assets/logo.png");
static NOCOVER: &[u8] = include_bytes!("../assets/nocover.jpg");
const MANIFEST: &str = r##"{"name":"Nova Remote","short_name":"Nova","start_url":"/remote","display":"standalone","background_color":"#0E1014","theme_color":"#0E1014","icons":[{"src":"/icon.png","sizes":"128x128","type":"image/png"}]}"##;

pub fn start(hwnd: *mut std::ffi::c_void, port: u16, lan: bool, key: &str, stream_dir: Option<PathBuf>) {
    HWND.store(hwnd as usize, Ordering::Release);
    WANT_PORT.store(port, Ordering::Release);
    LAN.store(lan, Ordering::Release);
    *KEY.lock().unwrap() = key.to_string();
    *STREAM_DIR.lock().unwrap() = stream_dir;
    let gen = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    spawn("nova-web", move || listen(gen));
    spawn("nova-files", watch_files);
}

/// Switches between loopback-only and LAN listening (rebinds the socket).
pub fn set_lan(on: bool) {
    if LAN.swap(on, Ordering::AcqRel) == on {
        return;
    }
    let gen = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], PORT.load(Ordering::Acquire)).into(), Duration::from_millis(300)); // wakes accept()
    spawn("nova-web", move || listen(gen));
}

pub fn stop() {
    GEN.fetch_add(1, Ordering::AcqRel);
    HWND.store(0, Ordering::Release);
    let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], PORT.load(Ordering::Acquire)).into(), Duration::from_millis(300));
    PORT.store(0, Ordering::Release);
    CHANGED.notify_all();
}

pub fn port() -> u16 {
    PORT.load(Ordering::Acquire)
}

/// This PC's LAN address (UDP "connect" only picks a route, nothing is sent).
pub fn lan_ip() -> Option<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // TEST-NET address: never reached
    Some(s.local_addr().ok()?.ip())
}

/// Called by the UI thread whenever player state changes; wakes SSE clients and the file writer.
pub fn publish(path: &str, line: &str) {
    let mut p = PUB.lock().unwrap();
    if p.path != path {
        p.path = path.to_string();
    }
    if p.line != line {
        p.line = line.to_string();
    }
    p.version += 1;
    CHANGED.notify_all();
}

pub fn take_requests() -> Vec<Req> {
    std::mem::take(&mut *INBOX.lock().unwrap())
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).stack_size(128 * 1024).spawn(f);
}

fn listen(gen: u32) {
    let ip: IpAddr = if LAN.load(Ordering::Acquire) { [0, 0, 0, 0].into() } else { [127, 0, 0, 1].into() };
    let want = WANT_PORT.load(Ordering::Acquire);
    // the previous listener may still hold the port for a moment after a restart
    let mut l = None;
    for attempt in 0..30 {
        if let Ok(x) = TcpListener::bind((ip, want)) {
            l = Some(x);
            break;
        }
        if attempt < 20 {
            std::thread::sleep(Duration::from_millis(50));
        } else if let Ok(x) = TcpListener::bind((ip, want + (attempt - 19) as u16)) {
            l = Some(x); // another program owns the port: take the next free one
            break;
        }
    }
    let Some(l) = l else { return };
    PORT.store(l.local_addr().map_or(0, |a| a.port()), Ordering::Release);
    for s in l.incoming() {
        if GEN.load(Ordering::Acquire) != gen {
            return;
        }
        let Ok(s) = s else { continue };
        if CONNS.fetch_add(1, Ordering::AcqRel) >= 48 {
            CONNS.fetch_sub(1, Ordering::AcqRel);
            continue; // dropped: too many open connections
        }
        spawn("nova-conn", move || {
            serve(s);
            CONNS.fetch_sub(1, Ordering::AcqRel);
        });
    }
}

struct Http {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    headers: HashMap<String, String>,
    body: String,
}

fn read_request(s: &mut TcpStream) -> Option<Http> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 16 * 1024 {
            return None;
        }
    };
    let head = std::str::from_utf8(&buf[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let target = first.next()?;
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0).min(64 * 1024);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    let (p, q) = target.split_once('?').unwrap_or((target, ""));
    Some(Http { method, path: decode(p, false), query: parse_query(q), headers, body: String::from_utf8_lossy(&body).into_owned() })
}

pub fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|s| !s.is_empty()).map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (decode(k, true), decode(v, true))
    }).collect()
}

/// Percent-decoding that keeps a '%' that is not followed by two hex digits (raw `%title%` from lax clients).
pub fn decode(s: &str, plus: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i] {
            b'%' if i + 2 < b.len() => {
                match (hex(b[i + 1]), hex(b[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                        continue;
                    }
                    _ => out.push(b'%'),
                }
            }
            b'+' if plus => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn host_ok(host: &str) -> bool {
    // names other than loopback/IP literals are refused: stops DNS-rebinding pages from reaching the API
    let h = if host.starts_with('[') { host.split(']').next().unwrap_or("").trim_start_matches('[') } else { host.rsplit_once(':').map_or(host, |(h, _)| h) };
    h.eq_ignore_ascii_case("localhost") || h.parse::<IpAddr>().is_ok()
}

fn cookie(h: &Http, name: &str) -> Option<String> {
    h.headers.get("cookie")?.split(';').filter_map(|c| c.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
}

fn serve(mut s: TcpStream) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_nodelay(true);
    let peer = s.peer_addr().map(|a| a.ip()).ok();
    let Some(h) = read_request(&mut s) else { return };
    let host = h.headers.get("host").cloned().unwrap_or_default();
    if !host_ok(&host) {
        return write(&mut s, Resp::code(403), &[]);
    }
    let local = peer.is_some_and(|p| p.is_loopback());
    let key = KEY.lock().unwrap().clone();
    let given = h.query.iter().find(|(k, _)| k == "key").map(|(_, v)| v.clone()).or_else(|| cookie(&h, "nova_key"));
    if !local && (!LAN.load(Ordering::Acquire) || key.is_empty() || given.as_deref() != Some(key.as_str())) {
        return write(&mut s, Resp { status: 401, ctype: "text/plain; charset=utf-8", body: crate::lang::tr("Nova: access key required (copy the remote URL from the Nova menu).").into(), art: None }, &[]);
    }
    if h.method == "POST" {
        // a page on another site must not drive the player through the browser (CSRF)
        if let Some(o) = h.headers.get("origin") {
            let same = o.strip_prefix("http://").is_some_and(|rest| rest.eq_ignore_ascii_case(&host));
            if !same && o != "null" && !o.starts_with("file://") {
                return write(&mut s, Resp::code(403), &[]);
            }
        }
    }
    let mut set_cookie = if !local && h.path == "/remote" { format!("Set-Cookie: nova_key={key}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000\r\n") } else { String::new() };
    // local plugin pages (Stream Deck, OBS docks) run from file:// and need CORS for JSON POSTs and canvas artwork
    if let Some(o) = h.headers.get("origin").filter(|o| *o == "null" || o.starts_with("file://")) {
        set_cookie += &format!("Access-Control-Allow-Origin: {o}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: content-type\r\nAccess-Control-Max-Age: 86400\r\n");
    }
    let page = |html: &str| Resp { status: 200, ctype: "text/html; charset=utf-8", body: crate::lang::localize(html).into_bytes(), art: None };
    let resp = match (h.method.as_str(), h.path.as_str()) {
        ("OPTIONS", _) => Resp::code(204),
        ("GET", "/") => return write_raw(&mut s, "HTTP/1.1 302 Found\r\nLocation: /remote\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ("GET", "/remote") => page(REMOTE_HTML),
        ("GET", "/overlay") => page(OVERLAY_HTML),
        ("GET", "/manifest.webmanifest") => Resp { status: 200, ctype: "application/manifest+json", body: MANIFEST.into(), art: None },
        ("GET", "/icon.png") => Resp { status: 200, ctype: "image/png", body: ICON_PNG.to_vec(), art: None },
        ("GET", "/nocover.jpg") => Resp { status: 200, ctype: "image/jpeg", body: NOCOVER.to_vec(), art: None },
        ("GET", "/api/nowplaying") => Resp::text(PUB.lock().unwrap().line.clone()),
        ("GET", "/api/artwork/current") => match current_cover() {
            Some(b) => Resp { status: 200, ctype: mime(&b), body: b.to_vec(), art: None },
            None => Resp::code(404),
        },
        ("GET", "/api/query/updates") => return sse(s, h),
        (_, p) if p.starts_with("/api/") || p.starts_with("/nova/") => match ask(&h) {
            Some(Resp { art: Some(path), .. }) => match read_art(&path) {
                Some(b) => Resp { status: 200, ctype: mime(&b), body: b, art: None },
                None => Resp::code(404),
            },
            Some(r) => r,
            None => Resp::code(503),
        },
        _ => Resp::code(404),
    };
    write(&mut s, resp, set_cookie.as_bytes());
}

fn ask(h: &Http) -> Option<Resp> {
    let hwnd = HWND.load(Ordering::Acquire);
    if hwnd == 0 {
        return None;
    }
    let (tx, rx) = channel();
    INBOX.lock().unwrap().push(Req { method: h.method.clone(), path: h.path.clone(), query: h.query.clone(), body: h.body.clone(), reply: tx });
    unsafe { crate::win::PostMessageW(hwnd as _, WM_WEB, 0, 0) };
    rx.recv_timeout(Duration::from_secs(3)).ok()
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Service Unavailable",
    }
}

fn write(s: &mut TcpStream, r: Resp, extra: &[u8]) {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        r.status, reason(r.status), r.ctype, r.body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(extra);
    let _ = s.write_all(b"\r\n");
    let _ = s.write_all(&r.body);
}
fn write_raw(s: &mut TcpStream, text: &str) {
    let _ = s.write_all(text.as_bytes());
}

/// Server-sent events: the full /api/query answer after every state change, a comment every 20 s otherwise.
fn sse(mut s: TcpStream, mut h: Http) {
    h.method = "GET".into();
    h.path = "/api/query".into();
    if s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n").is_err() {
        return;
    }
    let mut seen = u64::MAX;
    loop {
        let v = {
            let g = PUB.lock().unwrap();
            let (g, _) = CHANGED.wait_timeout_while(g, Duration::from_secs(20), |p| p.version == seen && HWND.load(Ordering::Acquire) != 0).unwrap();
            g.version
        };
        if HWND.load(Ordering::Acquire) == 0 {
            return;
        }
        let msg = if v != seen {
            seen = v;
            match ask(&h) {
                Some(r) => format!("data: {}\n\n", String::from_utf8_lossy(&r.body)),
                None => continue,
            }
        } else {
            ": ping\n\n".to_string()
        };
        if s.write_all(msg.as_bytes()).is_err() {
            return;
        }
    }
}

fn mime(b: &[u8]) -> &'static str {
    match b {
        [0x89, b'P', ..] => "image/png",
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        [b'G', b'I', b'F', ..] => "image/gif",
        _ => "application/octet-stream",
    }
}

fn read_art(path: &str) -> Option<Vec<u8>> {
    if path.is_empty() {
        return None;
    }
    let p = Path::new(path);
    crate::img::embedded_art(p).or_else(|| crate::img::folder_art(p))
}

/// Cover bytes of the playing track, read once per track.
fn current_cover() -> Option<Arc<Vec<u8>>> {
    let path = {
        let p = PUB.lock().unwrap();
        if p.cover_for.as_deref() == Some(p.path.as_str()) {
            return p.cover.clone();
        }
        p.path.clone()
    };
    let cover = read_art(&path).map(Arc::new);
    let mut p = PUB.lock().unwrap();
    if p.path == path {
        p.cover = cover.clone();
        p.cover_for = Some(path);
    }
    cover
}

/// Keeps `nowplaying.txt` and `cover.jpg` in the stream folder current, for OBS text/image sources and bots.
fn watch_files() {
    let (mut seen, mut last_path, mut last_line) = (0u64, None::<String>, None::<String>);
    loop {
        let (path, line) = {
            let g = PUB.lock().unwrap();
            let g = CHANGED.wait_while(g, |p| p.version == seen && HWND.load(Ordering::Acquire) != 0).unwrap();
            seen = g.version;
            (g.path.clone(), g.line.clone())
        };
        if HWND.load(Ordering::Acquire) == 0 {
            return;
        }
        let Some(dir) = STREAM_DIR.lock().unwrap().clone() else { continue };
        let _ = std::fs::create_dir_all(&dir);
        if last_line.as_deref() != Some(line.as_str()) {
            let _ = std::fs::write(dir.join("nowplaying.txt"), line.as_bytes());
            last_line = Some(line);
        }
        if last_path.as_deref() != Some(path.as_str()) && !path.is_empty() {
            // shortcut: always named cover.jpg even when the bytes are PNG; OBS sniffs the content
            let bytes = current_cover();
            let _ = std::fs::write(dir.join("cover.jpg"), bytes.as_deref().map_or(NOCOVER, |b| b.as_slice()));
            last_path = Some(path);
        }
    }
}

/// JSON string literal.
pub fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Number after `"key":` in a flat JSON body. shortcut: not a JSON parser, enough for Beefweb's flat requests.
pub fn jnum(body: &str, key: &str) -> Option<f64> {
    let i = body.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = body[i..].trim_start().strip_prefix(':')?.trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c))).unwrap_or(rest.len());
    rest[..end].parse().ok()
}
pub fn jbool(body: &str, key: &str) -> Option<bool> {
    let i = body.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = body[i..].trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}
pub fn jstr(body: &str, key: &str) -> Option<String> {
    let i = body.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = body[i..].trim_start().strip_prefix(':')?.trim_start();
    if let Some(r) = rest.strip_prefix('"') {
        return Some(r[..r.find('"')?].to_string());
    }
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    Some(rest[..end].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn url_decoding() {
        assert_eq!(decode("%25title%25", true), "%title%");
        assert_eq!(decode("%title%", true), "%title%");
        assert_eq!(decode("a+b%20c%C3%BC", true), "a b cü");
        assert_eq!(decode("50%", false), "50%");
        let q = parse_query("player=true&trcolumns=%25artist%25,%25title%25&x");
        assert_eq!(q[1].1, "%artist%,%title%");
        assert_eq!(q[2], ("x".to_string(), String::new()));
    }
    #[test]
    fn hosts() {
        assert!(host_ok("localhost:8880") && host_ok("127.0.0.1:8880") && host_ok("[::1]:8880") && host_ok("192.168.1.20:8880"));
        assert!(!host_ok("evil.example:8880") && !host_ok(""));
    }
    #[test]
    fn json_fields() {
        let b = r#"{"volume": -12.5, "isMuted":false, "plref":"p2", "itemIndex":7}"#;
        assert_eq!(jnum(b, "volume"), Some(-12.5));
        assert_eq!(jbool(b, "isMuted"), Some(false));
        assert_eq!(jstr(b, "plref").as_deref(), Some("p2"));
        assert_eq!(jstr(b, "itemIndex").as_deref(), Some("7"));
        assert_eq!(js("a\"b\\\n"), r#""a\"b\\\n""#);
    }
    #[test]
    fn sniff() {
        assert_eq!(mime(&[0x89, b'P', b'N', b'G']), "image/png");
        assert_eq!(mime(&[0xFF, 0xD8, 0xFF]), "image/jpeg");
    }
}
