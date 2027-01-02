//! Nova's local web server: OBS overlay, phone remote, Beefweb-compatible API, chat-bot text, stream files.
//! Every thread blocks (accept, read, condvar), so an idle server costs no CPU. foobar2000 may only be
//! called from the main thread: requests that need the player are posted to the window (WM_WEB) and
//! answered through a channel by `App::on_web`.

use crate::guest::{allowed, who, Who};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const WM_WEB: u32 = 0x8000 + 5; // WM_APP + 5
/// How long a connection waits for the main thread; older requests are dropped unanswered by `App::on_web`.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(3);

pub struct Req {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: String,
    /// IP address of the client.
    pub from: String,
    pub reply: Sender<Resp>,
    pub at: Instant,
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
static GEN: AtomicU32 = AtomicU32::new(0); // listener generation: start, stop and LAN rebinds
static RUN: AtomicU32 = AtomicU32::new(0); // server run: start and stop only; file writer and SSE threads end with theirs
static RUNNING: AtomicBool = AtomicBool::new(false);
static CONNS: AtomicUsize = AtomicUsize::new(0);
static KEY: Mutex<String> = Mutex::new(String::new());
/// The guests' key; empty while they are not welcome.
static GUEST: Mutex<String> = Mutex::new(String::new());
/// Open guest pages, and how many may be: the rest of the connections stay free for the owner and the overlay.
static GUESTS: AtomicUsize = AtomicUsize::new(0);
const GUESTS_MAX: usize = 32;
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
    RUNNING.store(true, Ordering::Release);
    let gen = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let run = new_run();
    spawn("nova-web", move || listen(gen));
    spawn("nova-files", move || watch_files(run));
}

/// Ends the threads of the previous run. Bumped and notified under the PUB lock, so a waiter
/// cannot miss it between testing its predicate and going to sleep.
fn new_run() -> u32 {
    let _g = PUB.lock().unwrap();
    let run = RUN.fetch_add(1, Ordering::AcqRel) + 1;
    CHANGED.notify_all();
    run
}

/// Switches between loopback-only and LAN listening (rebinds the socket). Only stored while the server is off.
pub fn set_lan(on: bool) {
    if LAN.swap(on, Ordering::AcqRel) == on || !RUNNING.load(Ordering::Acquire) {
        return;
    }
    wake(); // guest pages end with network access
    let gen = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], PORT.load(Ordering::Acquire)).into(), Duration::from_millis(300)); // wakes accept()
    spawn("nova-web", move || listen(gen));
}

fn wake() {
    let _g = PUB.lock().unwrap();
    CHANGED.notify_all();
}
/// Sets the guests' key ("": no guests). Pages opened with another one end now.
pub fn set_guest(key: &str) {
    *GUEST.lock().unwrap() = key.to_string();
    wake();
}
/// A guest's page is open somewhere.
pub fn guests() -> bool {
    GUESTS.load(Ordering::Acquire) > 0
}

pub fn stop() {
    RUNNING.store(false, Ordering::Release);
    GEN.fetch_add(1, Ordering::AcqRel);
    HWND.store(0, Ordering::Release);
    let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], PORT.load(Ordering::Acquire)).into(), Duration::from_millis(300));
    PORT.store(0, Ordering::Release);
    new_run();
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

/// The phone remote's address on the LAN, with the key that lets it in.
pub fn lan_remote_url(ip: IpAddr, port: u16, key: &str) -> String {
    format!("http://{ip}:{port}/remote?key={key}")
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

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new().name(name.into()).stack_size(128 * 1024).spawn(f).is_ok()
}

/// Binds `port` unless something already answers there. Windows lets one program listen on 127.0.0.1 and
/// another on 0.0.0.0 with the same port, so a successful bind alone does not mean the port was free.
fn bind_free(ip: IpAddr, port: u16) -> Option<TcpListener> {
    if TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(100)).is_ok() {
        return None;
    }
    TcpListener::bind((ip, port)).ok()
}

fn listen(gen: u32) {
    let ip: IpAddr = if LAN.load(Ordering::Acquire) { [0, 0, 0, 0].into() } else { [127, 0, 0, 1].into() };
    let want = WANT_PORT.load(Ordering::Acquire);
    // the previous listener may still hold the port for a moment after a restart
    let mut l = None;
    for attempt in 0..30 {
        if let Some(x) = bind_free(ip, want) {
            l = Some(x);
            break;
        }
        if attempt < 20 {
            std::thread::sleep(Duration::from_millis(50));
        } else if let Some(x) = want.checked_add(attempt - 19).and_then(|p| bind_free(ip, p)) {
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
        if !spawn("nova-conn", move || {
            let peer = s.peer_addr().map(|a| a.ip()).ok();
            serve(s, peer);
            CONNS.fetch_sub(1, Ordering::AcqRel);
        }) {
            CONNS.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

struct Http {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    headers: HashMap<String, String>,
    body: String,
    from: String,
}

fn read_request(s: &mut TcpStream) -> Option<Http> {
    // one deadline for head and body: a client trickling bytes cannot hold the connection slot open
    let deadline = Instant::now() + Duration::from_secs(5);
    let read = |s: &mut TcpStream, chunk: &mut [u8]| -> Option<usize> {
        let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
        s.set_read_timeout(Some(left)).ok()?;
        s.read(chunk).ok()
    };
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        let n = read(s, &mut chunk)?;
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
        let n = read(s, &mut chunk)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    let (p, q) = target.split_once('?').unwrap_or((target, ""));
    Some(Http { method, path: decode(p, false), query: parse_query(q), headers, body: String::from_utf8_lossy(&body).into_owned(), from: String::new() })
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

/// False for requests a page on another site makes through the visitor's browser (CSRF, and reading
/// through `<img>`/`<script>` GETs such as /nova/request?q=...). Local plugin pages (Stream Deck, OBS
/// docks) run from file:// and send Origin "null" or "file://".
fn origin_ok(method: &str, path: &str, host: &str, hd: &HashMap<String, String>) -> bool {
    let get = |k: &str| hd.get(k).map(String::as_str);
    match get("origin") {
        // shortcut: a sandboxed iframe on any site also sends Origin null (Chrome's local-network prompt covers Chrome); pair plugins with a token if that has to be closed
        Some(o) if o == "null" || o.starts_with("file://") => return true,
        Some(o) if !o.strip_prefix("http://").is_some_and(|rest| rest.eq_ignore_ascii_case(host)) => return false,
        _ => {}
    }
    if !matches!(get("sec-fetch-site"), Some("cross-site" | "same-site")) {
        return true; // same-origin, typed/bookmarked, or not a browser
    }
    if method != "GET" {
        return false;
    }
    // links to the pages may come from anywhere; pictures have no side effects, stay opaque to a foreign
    // page, and a file:// page's plain <img> sends no Origin, so it cannot be told from a website's
    (get("sec-fetch-mode") == Some("navigate") && matches!(path, "/" | "/remote" | "/overlay"))
        || path.starts_with("/api/artwork/")
        || matches!(path, "/icon.png" | "/nocover.jpg")
}

fn cookie(h: &Http, name: &str) -> Option<String> {
    h.headers.get("cookie")?.split(';').filter_map(|c| c.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
}

fn serve(mut s: TcpStream, peer: Option<IpAddr>) {
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_nodelay(true);
    let Some(mut h) = read_request(&mut s) else { return };
    h.from = peer.map_or(String::new(), |p| p.to_string());
    let host = h.headers.get("host").cloned().unwrap_or_default();
    if !host_ok(&host) {
        return write(&mut s, Resp::code(403), &[]);
    }
    let local = peer.is_some_and(|p| p.is_loopback());
    let key = KEY.lock().unwrap().clone();
    let guest = GUEST.lock().unwrap().clone();
    let asked = h.query.iter().find(|(k, _)| k == "key").map(|(_, v)| v.as_str());
    let who = who(local, LAN.load(Ordering::Acquire), &key, &guest, asked, cookie(&h, "nova_key").as_deref(), cookie(&h, "nova_guest").as_deref());
    let Some(who) = who else {
        return write(&mut s, Resp { status: 401, ctype: "text/plain; charset=utf-8", body: crate::lang::tr("Nova: access key required (copy the remote URL from the Nova menu).").into(), art: None }, &[]);
    };
    if (who == Who::Guest && !allowed(&h.method, &h.path)) || !origin_ok(&h.method, &h.path, &host, &h.headers) {
        return write(&mut s, Resp::code(403), &[]);
    }
    let (name, value) = if who == Who::Guest { ("nova_guest", &guest) } else { ("nova_key", &key) };
    let mut set_cookie = if !local && h.path == "/remote" { format!("Set-Cookie: {name}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000\r\n") } else { String::new() };
    // local plugin pages (Stream Deck, OBS docks) run from file:// and need CORS for JSON POSTs and canvas artwork
    if let Some(o) = h.headers.get("origin").filter(|o| *o == "null" || o.starts_with("file://")) {
        set_cookie += &format!("Access-Control-Allow-Origin: {o}\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: content-type\r\nAccess-Control-Max-Age: 86400\r\n");
    }
    let page = |html: &str| Resp { status: 200, ctype: "text/html; charset=utf-8", body: crate::lang::localize(html).into_bytes(), art: None };
    let resp = match (h.method.as_str(), h.path.as_str()) {
        ("OPTIONS", _) => Resp::code(204),
        ("GET", "/") => return write_raw(&mut s, "HTTP/1.1 302 Found\r\nLocation: /remote\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        ("GET", "/remote") if who == Who::Guest => page(&REMOTE_HTML.replacen("<body>", "<body class=\"guest\">", 1)),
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
        ("GET", "/api/query/updates") => return sse(s, h, "/api/query", &set_cookie, None),
        ("GET", "/guest/updates") => {
            if GUESTS.fetch_add(1, Ordering::AcqRel) < GUESTS_MAX {
                sse(s, h, "/guest/state", &set_cookie, (who == Who::Guest).then_some(guest));
            } else {
                write(&mut s, Resp::code(503), &[]);
            }
            GUESTS.fetch_sub(1, Ordering::AcqRel);
            return;
        }
        (_, p) if p.starts_with("/api/") || p.starts_with("/nova/") || p.starts_with("/guest/") => match ask(&h) {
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
    INBOX.lock().unwrap().push(Req { method: h.method.clone(), path: h.path.clone(), query: h.query.clone(), body: h.body.clone(), from: h.from.clone(), reply: tx, at: Instant::now() });
    unsafe { crate::win::PostMessageW(hwnd as _, WM_WEB, 0, 0) };
    rx.recv_timeout(ASK_TIMEOUT).ok()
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
    let mut out = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        r.status, reason(r.status), r.ctype, r.body.len()
    )
    .into_bytes();
    out.reserve(extra.len() + 2 + r.body.len());
    out.extend_from_slice(extra);
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(&r.body);
    let _ = s.write_all(&out); // one send: no small packets with TCP_NODELAY
}
fn write_raw(s: &mut TcpStream, text: &str) {
    let _ = s.write_all(text.as_bytes());
}

/// Server-sent events: the full answer of `path` after every state change, a comment every 20 s otherwise.
/// `guest`: the key a guest came in with; the stream ends when it is no longer the one.
fn sse(mut s: TcpStream, mut h: Http, path: &str, extra: &str, guest: Option<String>) {
    h.method = "GET".into();
    h.path = path.into();
    let run = RUN.load(Ordering::Acquire);
    let over = || RUN.load(Ordering::Acquire) != run || guest.as_ref().is_some_and(|k| *GUEST.lock().unwrap() != *k || !LAN.load(Ordering::Acquire));
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: keep-alive\r\n{extra}\r\n");
    if s.write_all(head.as_bytes()).is_err() {
        return;
    }
    let mut seen = u64::MAX;
    loop {
        let v = {
            let g = PUB.lock().unwrap();
            let (g, _) = CHANGED.wait_timeout_while(g, Duration::from_secs(20), |p| p.version == seen && !over()).unwrap();
            g.version
        };
        if over() {
            return;
        }
        let msg = if v != seen {
            match ask(&h) {
                Some(r) => {
                    seen = v;
                    format!("data: {}\n\n", String::from_utf8_lossy(&r.body))
                }
                None => {
                    std::thread::sleep(Duration::from_millis(250)); // the player is busy: ask again
                    continue;
                }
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
        [b'B', b'M', ..] => "image/bmp",
        _ => "application/octet-stream",
    }
}

fn read_art(path: &str) -> Option<Vec<u8>> {
    if path.is_empty() {
        return None;
    }
    let p = Path::new(path);
    // named covers only: "any picture in the folder" could put a personal photo on stream
    crate::img::embedded_art(p).or_else(|| crate::img::folder_art(p, false))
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
fn watch_files(run: u32) {
    let (mut seen, mut last_path, mut last_line) = (0u64, None::<String>, None::<String>);
    loop {
        let (path, line) = {
            let g = PUB.lock().unwrap();
            let g = CHANGED.wait_while(g, |p| p.version == seen && RUN.load(Ordering::Acquire) == run).unwrap();
            seen = g.version;
            (g.path.clone(), g.line.clone())
        };
        if RUN.load(Ordering::Acquire) != run {
            return;
        }
        let Some(dir) = STREAM_DIR.lock().unwrap().clone() else { continue };
        let _ = std::fs::create_dir_all(&dir);
        // atomic, so OBS never shows half a file; a failed write (file held open) is retried at the next change
        if last_line.as_deref() != Some(line.as_str()) && crate::npfile::write_atomic(&dir.join("nowplaying.txt"), line.as_bytes()).is_ok() {
            last_line = Some(line);
        }
        if last_path.as_deref() != Some(path.as_str()) && !path.is_empty() {
            // shortcut: always named cover.jpg even when the bytes are PNG; OBS sniffs the content
            let bytes = current_cover();
            if crate::npfile::write_atomic(&dir.join("cover.jpg"), bytes.as_deref().map_or(NOCOVER, |b| b.as_slice())).is_ok() {
                last_path = Some(path);
            }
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
    fn origins() {
        let host = "localhost:8880";
        let ok = |method: &str, path: &str, hd: &[(&str, &str)]| origin_ok(method, path, host, &hd.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
        // the pages themselves, curl, and the phone (no Sec-Fetch headers on plain-http LAN addresses)
        assert!(ok("GET", "/api/player", &[("sec-fetch-site", "same-origin")]));
        assert!(ok("GET", "/api/player", &[]));
        assert!(ok("POST", "/api/player/next", &[("origin", "http://LOCALHOST:8880")]));
        // Stream Deck / OBS dock pages from file://
        assert!(ok("GET", "/api/query", &[("origin", "null"), ("sec-fetch-site", "cross-site")]));
        assert!(ok("POST", "/api/player/next", &[("origin", "file://"), ("sec-fetch-site", "cross-site")]));
        assert!(ok("GET", "/api/artwork/current", &[("sec-fetch-site", "cross-site"), ("sec-fetch-mode", "no-cors")]));
        // other sites
        assert!(!ok("GET", "/api/player", &[("origin", "https://evil.example")]));
        assert!(!ok("POST", "/api/player/next", &[("origin", "http://localhost:3000"), ("sec-fetch-site", "same-site")]));
        assert!(!ok("GET", "/nova/request", &[("sec-fetch-site", "cross-site"), ("sec-fetch-mode", "no-cors")]));
        assert!(!ok("GET", "/nova/request", &[("sec-fetch-site", "cross-site"), ("sec-fetch-mode", "navigate")]));
        assert!(!ok("POST", "/api/player/next", &[("sec-fetch-site", "same-site")]));
        // a link to the remote from anywhere
        assert!(ok("GET", "/remote", &[("sec-fetch-site", "cross-site"), ("sec-fetch-mode", "navigate")]));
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
    fn a_port_in_use_is_not_shared() {
        let other = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = other.local_addr().unwrap().port();
        assert!(bind_free([0, 0, 0, 0].into(), port).is_none()); // a plain bind would succeed
    }
    /// Real requests over a socket, served as if they came from another device; the test answers for the player.
    #[test]
    fn guests_over_http() {
        let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = l.local_addr().unwrap();
        spawn("test-web", move || {
            for s in l.incoming().flatten() {
                spawn("test-conn", move || serve(s, Some([192, 0, 2, 7].into())));
            }
        });
        spawn("test-player", || loop {
            for r in take_requests() {
                let _ = r.reply.send(Resp::text(format!("{} {} from {}", r.method, r.path, r.from)));
            }
            std::thread::sleep(Duration::from_millis(2));
        });
        *KEY.lock().unwrap() = "FULLKEY".into();
        LAN.store(true, Ordering::Release);
        HWND.store(1, Ordering::Release); // no such window: posting to it does nothing
        set_guest("GUEST1");
        let open = |method: &str, path: &str, cookies: &str| {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nCookie: {cookies}\r\nContent-Length: 3\r\n\r\nq=x").as_bytes()).unwrap();
            s
        };
        let get = |method: &str, path: &str, cookies: &str| {
            let mut t = String::new();
            open(method, path, cookies).read_to_string(&mut t).unwrap();
            (t[9..12].parse::<u16>().unwrap(), t)
        };
        const G: &str = "nova_guest=GUEST1";
        // the link gives a guest's cookie and page, and nowhere the full key
        let (code, page) = get("GET", "/remote?key=GUEST1", "");
        assert!(code == 200 && page.contains("Set-Cookie: nova_guest=GUEST1;") && page.contains("<body class=\"guest\">") && !page.contains("FULLKEY") && !page.contains("nova_key"));
        let (code, page) = get("GET", "/remote?key=FULLKEY", "");
        assert!(code == 200 && page.contains("Set-Cookie: nova_key=FULLKEY;") && page.contains("<body>") && !page.contains("GUEST1"));
        // what a guest may do, encoded or not
        assert_eq!(get("GET", "/guest/search?q=x", G).0, 200);
        assert_eq!(get("GET", "/%72emote", G).0, 200);
        assert!(get("POST", "/guest/request", G).1.ends_with("POST /guest/request from 192.0.2.7"));
        // and may not
        for (m, p) in [
            ("GET", "/api/player"), ("GET", "/api/query?player=true&trcolumns=%25path%25"), ("GET", "/api/query/updates?player=true&trcolumns=%25path%25"), ("GET", "/%61pi/player"), ("GET", "/api//player"),
            ("GET", "//api/player"), ("GET", "/guest/%2e%2e/api/player"), ("GET", "/guest/../api/player"), ("GET", "/api/artwork/current/../../player"), ("GET", "/api/artwork/p0/0"), ("get", "/remote"),
            ("GET", "/guest/search/"), ("GET", "/guest/state"), ("GET", "/GUEST/search"), ("POST", "/api/player/next"), ("post", "/guest/request"), ("OPTIONS", "/guest/request"), ("GET", "/guest/request"),
            ("POST", "/api/playqueue/add"), ("GET", "/api/nova/history"), ("GET", "/nova/requests"), ("POST", "/nova/requests/approve?id=1"), ("GET", "/nova/request?q=x"), ("GET", "/overlay"),
        ] {
            let (code, text) = get(m, p, G);
            assert!(code == 403 && text.ends_with("\r\n\r\n"), "{m} {p}: {text}");
        }
        // a key in the wrong cookie, or none
        for c in ["", "nova_key=GUEST1", "nova_guest=FULLKEY", "nova_guest=", "nova_key="] {
            assert_eq!(get("GET", "/api/player", c).0, 401, "{c}");
            assert_eq!(get("GET", "/guest/search?q=x", c).0, 401, "{c}");
        }
        assert_eq!(get("GET", "/api/player", "nova_key=FULLKEY").0, 200);
        // a new guest link ends open pages at once, and the old cookie
        let ends = |change: &dyn Fn()| {
            let mut s = open("GET", "/guest/updates?player=true&trcolumns=%25path%25", "nova_guest=GUEST1");
            let (mut t, mut b) = (Vec::new(), [0u8; 512]);
            while !String::from_utf8_lossy(&t).contains("data: GET /guest/state from 192.0.2.7\n\n") {
                let n = s.read(&mut b).unwrap();
                assert!(n > 0);
                t.extend_from_slice(&b[..n]);
            }
            assert!(guests());
            let at = Instant::now();
            change();
            s.read_to_end(&mut t).unwrap();
            assert!(at.elapsed() < Duration::from_secs(2));
            assert_eq!(get("GET", "/guest/search?q=x", G).0, 401);
        };
        ends(&|| set_guest("GUEST2"));
        assert_eq!(get("GET", "/guest/search?q=x", "nova_guest=GUEST2").0, 200);
        set_guest("GUEST1");
        ends(&|| set_guest("")); // guests switched off
        set_guest("GUEST1");
        ends(&|| {
            LAN.store(false, Ordering::Release);
            wake();
        });
        HWND.store(0, Ordering::Release);
        set_guest("");
    }
    #[test]
    fn sniff() {
        assert_eq!(mime(&[0x89, b'P', b'N', b'G']), "image/png");
        assert_eq!(mime(&[0xFF, 0xD8, 0xFF]), "image/jpeg");
    }
}
