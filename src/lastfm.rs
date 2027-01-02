//! Last.fm: signed API calls and the connection to the user's account (Settings > Services). Off by default.
//! Nova has no API key of its own: the user makes one at last.fm/api/account/create and pastes key and shared
//! secret. Connecting follows last.fm/api/desktopauth: auth.getToken, the user allows it in the browser,
//! auth.getSession. What is sent when, and the offline queue, are in scrobble.rs (shared with ListenBrainz).
//! Everything goes in the body of a POST, so keys never end up in an address or a log.

use crate::app::App;
use crate::lang::tr;
use crate::lyrics::{enc, parse, Json};
use crate::scrobble::{Sent, Track};
use crate::services::id;
use crate::ui::with_app;
use std::sync::Mutex;

pub const WM_LASTFM: u32 = 0x8000 + 42; // WM_APP + 42: see EVENTS
const HOST: &str = "ws.audioscrobbler.com";

#[derive(Default, PartialEq)]
pub enum Step {
    #[default]
    Idle,
    /// A request of the sign-in is on its way.
    Busy,
    /// The browser is open; holds the token waiting for the user's yes.
    Allow(String),
}

/// The account settings and how far the sign-in is. No Debug: it holds secrets.
#[derive(Default)]
pub struct LastFm {
    pub on: bool,
    pub key: String,
    pub secret: String,
    pub session: String,
    pub user: String,
    pub step: Step,
    /// What went wrong last (English, for tr).
    note: &'static str,
}

/// What a signed call needs.
#[derive(Clone)]
pub struct Keys {
    key: String,
    secret: String,
    session: String,
}

/// The keys the sender thread uses; None while switched off or not connected.
static KEYS: Mutex<Option<Keys>> = Mutex::new(None);

enum Event {
    /// Answer of auth.getToken for this API key.
    Token(String, Result<String, u32>),
    /// Answer of auth.getSession for this API key and token: (user name, session key).
    Session(String, String, Result<(String, String), u32>),
    /// Last.fm no longer accepts this session key (error 9).
    Expired(String),
    Loved(bool),
}
/// Results waiting for the window.
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());

fn tell_app(e: Event) {
    if let Ok(mut v) = EVENTS.lock() {
        v.push(e);
    }
    let h = crate::ui::hwnd();
    if !h.is_null() {
        unsafe { crate::win::PostMessageW(h, WM_LASTFM, 0, 0) };
    }
}

/// API key or shared secret: 32 hexadecimal digits; anything else gives an empty string.
pub fn clean_key(s: &str) -> String {
    let s = s.trim();
    if s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()) { s.to_ascii_lowercase() } else { String::new() }
}
/// Session keys, tokens and user names: letters, digits, dash and underscore.
pub fn clean_word(s: &str) -> String {
    if (2..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { s.to_string() } else { String::new() }
}

// ---------- signed requests ----------

/// MD5 (RFC 1321): Last.fm signs requests with it.
fn md5(data: &[u8]) -> String {
    const S: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut h = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut m = data.to_vec();
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&(data.len() as u64).wrapping_mul(8).to_le_bytes());
    for block in m.chunks_exact(64) {
        let x: Vec<u32> = block.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let k = (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32; // the RFC's table T
            let sum = a.wrapping_add(f).wrapping_add(k).wrapping_add(x[g]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(S[i / 16][i % 4]));
        }
        for (v, n) in h.iter_mut().zip([a, b, c, d]) {
            *v = v.wrapping_add(n);
        }
    }
    h.iter().flat_map(|v| v.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
}

/// The form body: parameters in name order, their signature (name + value of each, then the secret), and
/// `format`, which is not part of the signature.
fn form(mut params: Vec<(&str, String)>, secret: &str) -> String {
    params.sort();
    let text: String = params.iter().map(|(k, v)| format!("{k}{v}")).collect();
    let body: String = params.iter().map(|(k, v)| format!("{k}={}&", enc(v))).collect();
    format!("{body}api_sig={}&format=json", md5(format!("{text}{secret}").as_bytes()))
}

/// The JSON of a good answer, else Last.fm's error number; 0 when it was not reached or not understood.
fn answer(r: Option<(u32, String)>) -> Result<Json, u32> {
    let (status, body) = r.ok_or(0u32)?;
    let j = parse(&body).ok_or(0u32)?;
    match j.get("error").and_then(Json::num) {
        Some(code) => Err(code as u32),
        None if status == 200 => Ok(j),
        None => Err(0),
    }
}

/// shortcut: always POST, also for auth.getToken / getSession, which the docs show as GET; the API takes both
fn call(method: &str, mut params: Vec<(&str, String)>, key: &str, secret: &str) -> Result<Json, u32> {
    params.push(("method", method.to_string()));
    params.push(("api_key", key.to_string()));
    answer(crate::net::request("POST", HOST, "/2.0/", "Content-Type: application/x-www-form-urlencoded\r\n", form(params, secret).as_bytes()))
}

/// What a listen's answer means for the queue.
fn outcome(r: &Result<Json, u32>) -> Sent {
    match r {
        Ok(j) => {
            let code = j.get("scrobbles").and_then(|s| s.get("scrobble")).and_then(|s| s.get("ignoredMessage")).and_then(|m| m.get("code"));
            // 5: today's limit is used up. The other reasons (too old, filtered artist...) are final.
            let full = code.is_some_and(|c| c.str() == Some("5") || c.num() == Some(5.0));
            if full { Sent::Later } else { Sent::Ok }
        }
        // not reached, busy (8, 11, 16), too many requests (29), or something about the account or the keys
        // the user can put right (4, 9, 10, 13, 14, 17, 26): the listen waits
        Err(0 | 4 | 8 | 9 | 10 | 11 | 13 | 14 | 16 | 17 | 26 | 29) => Sent::Later,
        Err(_) => Sent::Rejected,
    }
}

fn track_params(t: &Track, at: Option<u64>) -> Vec<(&'static str, String)> {
    let mut p = vec![("artist", t.artist.clone()), ("track", t.title.clone())];
    if !t.album.is_empty() {
        p.push(("album", t.album.clone()));
    }
    if t.secs >= 1.0 {
        p.push(("duration", format!("{:.0}", t.secs)));
    }
    if let Some(ts) = at {
        p.push(("timestamp", ts.to_string()));
    }
    p
}

/// A call for the connected account from the sender thread. An ended session stops all later ones.
fn account_call(method: &str, mut params: Vec<(&str, String)>) -> Result<Json, u32> {
    let Some(k) = KEYS.lock().ok().and_then(|k| k.clone()) else { return Err(0) };
    params.push(("sk", k.session.clone()));
    let r = call(method, params, &k.key, &k.secret);
    if matches!(r, Err(9)) {
        if let Ok(mut now) = KEYS.lock() {
            if now.as_ref().is_some_and(|n| n.session == k.session) {
                *now = None;
            }
        }
        tell_app(Event::Expired(k.session));
    }
    r
}

/// Now playing (`at` None) or a finished listen with its start time.
pub fn submit(t: &Track, at: Option<u64>) -> Sent {
    outcome(&account_call(if at.is_some() { "track.scrobble" } else { "track.updateNowPlaying" }, track_params(t, at)))
}
pub fn love(t: &Track) {
    let r = account_call("track.love", vec![("artist", t.artist.clone()), ("track", t.title.clone())]);
    tell_app(Event::Loved(r.is_ok()));
}

pub fn set_keys(k: Option<Keys>) {
    if let Ok(mut now) = KEYS.lock() {
        *now = k;
    }
}

// ---------- the account in Settings ----------

const UNREACHED: &str = "Last.fm could not be reached. Try again later.";

fn why(code: u32) -> &'static str {
    match code {
        4 | 10 | 13 | 26 => "Last.fm did not accept the API key or the shared secret.",
        14 => "Not allowed yet: allow Nova in the browser first, then press Finish.",
        _ => UNREACHED,
    }
}

fn spawn(f: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new().name("nova-lastfm".into()).stack_size(256 * 1024).spawn(f).is_ok()
}

fn word(j: &Json, path: &[&str]) -> Option<String> {
    let v = path.iter().try_fold(j, |j, k| j.get(k))?;
    v.str().map(clean_word).filter(|s| !s.is_empty())
}

impl LastFm {
    pub fn connected(&self) -> bool {
        !self.session.is_empty() && !self.key.is_empty() && !self.secret.is_empty()
    }
    /// For the sender: only while switched on and connected.
    pub fn keys(&self) -> Option<Keys> {
        (self.on && self.connected()).then(|| Keys { key: self.key.clone(), secret: self.secret.clone(), session: self.session.clone() })
    }
    /// The account row: its text and its buttons (label, command), the main one first.
    pub fn row(&self) -> (String, Vec<(&'static str, u32)>) {
        let remove = ("Remove keys", id::LFM_REMOVE);
        let (text, buttons) = if self.key.is_empty() {
            ("Create your own API key at last.fm/api/account/create, copy it, then paste it here.", vec![("Paste API key", id::LFM_KEY)])
        } else if self.secret.is_empty() {
            ("API key saved. Now copy the shared secret from the same page and paste it.", vec![("Paste shared secret", id::LFM_SECRET), remove])
        } else if self.connected() {
            return (tr("Connected as {name}.").replace("{name}", &self.user), vec![("Disconnect", id::LFM_DISCONNECT), remove]);
        } else {
            match self.step {
                Step::Busy => ("Contacting Last.fm…", vec![]),
                Step::Allow(_) => ("Allow Nova in the browser, then come back and press Finish.", vec![("Finish", id::LFM_FINISH), remove]),
                Step::Idle => ("Keys saved; they are never shown. Connect opens last.fm in your browser.", vec![("Connect", id::LFM_CONNECT), remove]),
            }
        };
        (tr(if self.note.is_empty() { text } else { self.note }).to_string(), buttons)
    }
}

/// A button of the account row; the app must not be borrowed (dialog).
pub fn run(cmd: u32) {
    let Some(h) = with_app(|a| a.settings_hwnd()) else { return };
    let pasted = if matches!(cmd, id::LFM_KEY | id::LFM_SECRET) { clean_key(&crate::services::clipboard_text(h)) } else { String::new() };
    if matches!(cmd, id::LFM_KEY | id::LFM_SECRET) && pasted.is_empty() {
        crate::dialog::tell(h, tr("The clipboard does not hold a Last.fm key (32 letters and digits). Copy it from your Last.fm API account page first."));
        return;
    }
    with_app(|a| {
        let l = &mut a.svc.lastfm;
        l.note = "";
        match cmd {
            id::LFM_KEY => l.key = pasted,
            id::LFM_SECRET => l.secret = pasted,
            id::LFM_CONNECT => {
                let (key, secret) = (l.key.clone(), l.secret.clone());
                l.step = Step::Busy;
                let ok = spawn(move || {
                    let r = call("auth.getToken", vec![], &key, &secret).and_then(|j| word(&j, &["token"]).ok_or(0));
                    tell_app(Event::Token(key, r));
                });
                if !ok {
                    l.step = Step::Idle;
                }
            }
            id::LFM_FINISH => {
                let Step::Allow(token) = std::mem::replace(&mut l.step, Step::Busy) else {
                    l.step = Step::Idle;
                    return;
                };
                let (key, secret, t) = (l.key.clone(), l.secret.clone(), token.clone());
                let ok = spawn(move || {
                    let r = call("auth.getSession", vec![("token", t.clone())], &key, &secret)
                        .and_then(|j| word(&j, &["session", "name"]).zip(word(&j, &["session", "key"])).ok_or(0));
                    tell_app(Event::Session(key, t, r));
                });
                if !ok {
                    l.step = Step::Allow(token);
                }
            }
            id::LFM_DISCONNECT => (l.session, l.user, l.step) = Default::default(),
            _ => *l = LastFm { on: l.on, ..Default::default() },
        }
        a.scrobble_configure();
        a.save_config();
    });
}

impl App {
    /// After WM_LASTFM.
    pub fn on_lastfm(&mut self) {
        let events = EVENTS.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default();
        for e in events {
            let l = &mut self.svc.lastfm;
            let waiting = l.step == Step::Busy;
            match e {
                // an answer to keys that were removed or replaced meanwhile is ignored
                Event::Token(key, r) if waiting && key == l.key => match r {
                    Ok(t) => {
                        let url = format!("https://www.last.fm/api/auth/?api_key={key}&token={t}");
                        l.step = Step::Allow(t);
                        crate::ui::open(self.settings_hwnd(), &url);
                    }
                    Err(c) => (l.step, l.note) = (Step::Idle, why(c)),
                },
                Event::Session(key, token, r) if waiting && key == l.key => match r {
                    Ok((user, session)) => {
                        (l.user, l.session, l.step) = (user, session, Step::Idle);
                        self.scrobble_configure();
                        self.save_config();
                    }
                    Err(15) => (l.step, l.note) = (Step::Idle, ""), // the token is too old: start again with Connect
                    Err(c) => (l.step, l.note) = (Step::Allow(token), why(c)),
                },
                Event::Expired(session) if session == l.session => {
                    (l.session, l.user) = Default::default();
                    l.note = "Last.fm has ended the connection. Connect again in the settings.";
                    self.status = tr(l.note).to_string();
                    self.scrobble_configure();
                    self.save_config();
                }
                Event::Loved(ok) => self.status = tr(if ok { "Loved on Last.fm" } else { UNREACHED }).to_string(),
                _ => {}
            }
        }
        self.invalidate(crate::gfx::Rect::new(0.0, 0.0, self.w, crate::app::TOP));
        self.settings_refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_rfc1321() {
        for (s, h) in [
            ("", "d41d8cd98f00b204e9800998ecf8427e"),
            ("a", "0cc175b9c0f1b6a831c399e269772661"),
            ("abc", "900150983cd24fb0d6963f7d28e17f72"),
            ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            ("abcdefghijklmnopqrstuvwxyz", "c3fcd3d76192e4007dfb496cca67e13b"),
            ("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", "d174ab98d277d9f5a5611c2c9f419d9f"),
            ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "57edf4a22be3c955ac49da2e2107b67a"),
        ] {
            assert_eq!(md5(s.as_bytes()), h, "{s:?}");
        }
    }

    #[test]
    fn signed_form() {
        let t = Track { artist: "Sigur Rós".into(), title: "A & B".into(), album: String::new(), secs: 268.4 };
        let mut p = track_params(&t, Some(1_700_000_000));
        p.push(("sk", "sess".into()));
        p.push(("method", "track.scrobble".into()));
        p.push(("api_key", "k".into()));
        let sig = md5("api_keykartistSigur Rósduration268methodtrack.scrobblesksesstimestamp1700000000trackA & Bsecret".as_bytes());
        assert_eq!(
            form(p, "secret"),
            format!("api_key=k&artist=Sigur%20R%C3%B3s&duration=268&method=track.scrobble&sk=sess&timestamp=1700000000&track=A%20%26%20B&api_sig={sig}&format=json")
        );
        assert!(!track_params(&Track { secs: 0.0, ..t }, None).iter().any(|p| ["timestamp", "duration", "album"].contains(&p.0)));
    }

    #[test]
    fn answers() {
        let a = |status, body: &str| answer(Some((status, body.to_string())));
        let out = |status, body: &str| outcome(&a(status, body));
        let listen = |code: &str| format!(r##"{{"scrobbles":{{"scrobble":{{"artist":{{"corrected":"0","#text":"x"}},"ignoredMessage":{{"code":{code},"#text":""}}}},"@attr":{{"ignored":0,"accepted":1}}}}}}"##);
        assert!(out(200, &listen("\"0\"")) == Sent::Ok && out(200, &listen("\"3\"")) == Sent::Ok);
        assert!(out(200, &listen("\"5\"")) == Sent::Later && out(200, &listen("5")) == Sent::Later);
        for c in [9, 11, 16, 29, 10, 13] {
            assert!(out(403, &format!(r#"{{"error":{c},"message":"m"}}"#)) == Sent::Later, "{c}");
        }
        assert!(out(400, r#"{"error":6,"message":"m"}"#) == Sent::Rejected);
        assert!(outcome(&answer(None)) == Sent::Later && out(200, "<html>sign in to the hotel</html>") == Sent::Later && out(502, "{}") == Sent::Later);
        let s = a(200, r#"{"session":{"name":"some_user","key":"d580d57f32848f5dcf574d1ce18d78b2","subscriber":0}}"#).ok().unwrap();
        assert_eq!(word(&s, &["session", "name"]).as_deref(), Some("some_user"));
        assert_eq!(word(&s, &["session", "nope"]), None);
        // a token goes into an address: nothing but letters and digits
        assert_eq!(word(&a(200, r#"{"token":"x&y=\" z"}"#).ok().unwrap(), &["token"]), None);
    }

    #[test]
    fn keys_and_row() {
        let k = "0123456789ABCDEF0123456789abcdef";
        assert_eq!(clean_key(&format!(" {k}\r\n")), k.to_ascii_lowercase());
        assert!(clean_key("0123").is_empty() && clean_key(&"g".repeat(32)).is_empty() && clean_word("a\nb=c").is_empty());
        let mut l = LastFm::default();
        assert_eq!(l.row().1[0].1, id::LFM_KEY);
        l.key = clean_key(k);
        assert_eq!(l.row().1[0].1, id::LFM_SECRET);
        l.secret = clean_key(k);
        assert_eq!(l.row().1[0].1, id::LFM_CONNECT);
        l.step = Step::Allow("t".into());
        assert_eq!(l.row().1[0].1, id::LFM_FINISH);
        (l.session, l.user) = ("s1".into(), "me".into());
        assert!(l.row().1[0].1 == id::LFM_DISCONNECT && l.keys().is_none());
        l.on = true;
        assert!(l.keys().is_some());
    }
}
