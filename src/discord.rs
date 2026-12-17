//! Discord Rich Presence over Discord's local IPC pipe (\\.\pipe\discord-ipc-0..9).
//! Frames: u32 opcode + u32 length (little-endian) + JSON. Opcode 0 is the handshake, 1 a command.
//! One background thread, asleep in `recv` between updates and started at the first one: the UI
//! thread only sends a message. Discord not running: the update is dropped and the next one tries again.

use crate::web::js;
use std::fs::File;
use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

#[derive(Clone, PartialEq, Debug)]
pub struct Activity {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Unix milliseconds the track started at and ends at; None while paused (or for an endless stream).
    pub start: Option<u64>,
    pub end: Option<u64>,
}

enum Msg {
    /// Show this (None: clear) under the given application id.
    Set(String, Option<Activity>),
    /// Switched off: clear and close the pipe.
    Off,
}

static TX: Mutex<Option<Sender<Msg>>> = Mutex::new(None);

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Discord application ids are snowflakes: digits only.
pub fn valid_id(id: &str) -> bool {
    (15..=22).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn set(app_id: &str, act: Option<Activity>) {
    send(Msg::Set(app_id.to_string(), act));
}

pub fn off() {
    if TX.lock().unwrap().is_some() {
        send(Msg::Off);
    }
}

fn send(m: Msg) {
    let mut tx = TX.lock().unwrap();
    if tx.is_none() {
        let (s, r) = channel();
        if std::thread::Builder::new().name("nova-discord".into()).stack_size(64 * 1024).spawn(move || run(r)).is_err() {
            return;
        }
        *tx = Some(s);
    }
    if let Some(s) = tx.as_ref() {
        let _ = s.send(m);
    }
}

fn frame(op: u32, json: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + json.len());
    v.extend_from_slice(&op.to_le_bytes());
    v.extend_from_slice(&(json.len() as u32).to_le_bytes());
    v.extend_from_slice(json.as_bytes());
    v
}

/// (opcode, payload) of the next frame; None when the pipe closed or the frame makes no sense.
fn read_frame(r: &mut impl Read) -> Option<(u32, Vec<u8>)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head).ok()?;
    let op = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if len > 64 * 1024 {
        return None;
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).ok()?;
    Some((op, body))
}

/// Text Discord accepts for `details`/`state`: 2 to 128 characters.
fn field(s: &str) -> String {
    let s: String = s.trim().chars().take(128).collect();
    if s.chars().count() < 2 { format!("♪ {s}") } else { s }
}

/// The SET_ACTIVITY command; activity type 2 is what Discord shows as "Listening to".
fn payload(act: Option<&Activity>, pid: u32, nonce: u32) -> String {
    let Some(a) = act else { return format!("{{\"cmd\":\"SET_ACTIVITY\",\"args\":{{\"pid\":{pid}}},\"nonce\":\"{nonce}\"}}") };
    let mut o = format!("\"type\":2,\"details\":{}", js(&field(&a.title)));
    if !a.artist.trim().is_empty() {
        o += &format!(",\"state\":{}", js(&field(&a.artist)));
    }
    match (a.start, a.end) {
        (Some(s), Some(e)) => o += &format!(",\"timestamps\":{{\"start\":{s},\"end\":{e}}}"),
        (Some(s), None) => o += &format!(",\"timestamps\":{{\"start\":{s}}}"),
        _ => {}
    }
    // the picture is the application's art asset named "nova"; without one Discord shows the app icon
    o += ",\"assets\":{\"large_image\":\"nova\"";
    if !a.album.trim().is_empty() {
        o += &format!(",\"large_text\":{}", js(&field(&a.album)));
    }
    o += "}";
    format!("{{\"cmd\":\"SET_ACTIVITY\",\"args\":{{\"pid\":{pid},\"activity\":{{{o}}}}},\"nonce\":\"{nonce}\"}}")
}

/// Sends one frame and reads Discord's answer (it answers every frame; leaving answers unread would fill the pipe).
/// shortcut: the read blocks; a foreign program squatting the pipe name without answering parks this thread
/// (presence stops, nothing else is affected). Move to overlapped I/O with a timeout if that is ever seen.
fn talk(f: &mut File, op: u32, json: &str) -> Option<()> {
    f.write_all(&frame(op, json)).ok()?;
    let (reply, _) = read_frame(f)?;
    (reply != 2).then_some(()) // 2 = close: wrong application id, or Discord is shutting down
}

fn connect(app_id: &str) -> Option<File> {
    (0..10).find_map(|n| {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{n}")).ok()?;
        talk(&mut f, 0, &format!("{{\"v\":1,\"client_id\":\"{app_id}\"}}"))?;
        Some(f)
    })
}

/// True when showing `b` after `a` would change nothing visible (the start drifts by a few ms per event).
fn same(a: &Option<Activity>, b: &Option<Activity>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let near = |x: Option<u64>, y: Option<u64>| match (x, y) {
                (Some(x), Some(y)) => x.abs_diff(y) < 2000,
                (None, None) => true,
                _ => false,
            };
            a.title == b.title && a.artist == b.artist && a.album == b.album && near(a.start, b.start) && near(a.end, b.end)
        }
        _ => false,
    }
}

fn run(rx: Receiver<Msg>) {
    let pid = std::process::id();
    let mut pipe: Option<(File, String)> = None; // the connection and the application id it was opened with
    let mut shown: Option<Activity> = None;
    let mut nonce = 0u32;
    while let Ok(mut m) = rx.recv() {
        while let Ok(newer) = rx.try_recv() {
            m = newer; // only the newest state matters (seeking sends many)
        }
        let (id, act) = match m {
            Msg::Off => {
                if let Some((f, _)) = pipe.as_mut() {
                    nonce += 1;
                    let _ = talk(f, 1, &payload(None, pid, nonce));
                }
                pipe = None;
                shown = None;
                continue;
            }
            Msg::Set(id, act) => (id, act),
        };
        if pipe.as_ref().is_some_and(|(_, i)| *i != id) {
            pipe = None; // the id was changed in the settings
            shown = None;
        }
        if pipe.is_some() && same(&shown, &act) {
            continue;
        }
        // second round: Discord was restarted since the last update, so the old pipe is dead
        for _ in 0..2 {
            if pipe.is_none() {
                if act.is_none() {
                    break; // nothing is shown, so there is nothing to clear
                }
                pipe = connect(&id).map(|f| (f, id.clone()));
            }
            let Some((f, _)) = pipe.as_mut() else { break };
            nonce += 1;
            if talk(f, 1, &payload(act.as_ref(), pid, nonce)).is_some() {
                break;
            }
            pipe = None;
        }
        shown = if pipe.is_some() { act } else { None };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames() {
        let f = frame(1, "{\"a\":1}");
        assert_eq!(&f[..8], &[1, 0, 0, 0, 7, 0, 0, 0]);
        let mut both = f.clone();
        both.extend(frame(2, ""));
        let mut r = &both[..];
        assert_eq!(read_frame(&mut r), Some((1, b"{\"a\":1}".to_vec())));
        assert_eq!(read_frame(&mut r), Some((2, Vec::new())));
        assert_eq!(read_frame(&mut r), None); // closed
        assert_eq!(read_frame(&mut &f[..10]), None); // cut short
        assert_eq!(read_frame(&mut &[0u8, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0x7F][..]), None); // absurd length
    }

    #[test]
    fn activity_json() {
        let a = Activity { title: "So \"What\"".into(), artist: "Miles Davis".into(), album: "Kind of Blue".into(), start: Some(1000), end: Some(9000) };
        assert_eq!(
            payload(Some(&a), 42, 7),
            r#"{"cmd":"SET_ACTIVITY","args":{"pid":42,"activity":{"type":2,"details":"So \"What\"","state":"Miles Davis","timestamps":{"start":1000,"end":9000},"assets":{"large_image":"nova","large_text":"Kind of Blue"}}},"nonce":"7"}"#
        );
        let paused = Activity { title: "X".into(), artist: " ".into(), album: String::new(), start: None, end: None };
        assert_eq!(payload(Some(&paused), 1, 1), r#"{"cmd":"SET_ACTIVITY","args":{"pid":1,"activity":{"type":2,"details":"♪ X","assets":{"large_image":"nova"}}},"nonce":"1"}"#);
        assert_eq!(payload(None, 1, 2), r#"{"cmd":"SET_ACTIVITY","args":{"pid":1},"nonce":"2"}"#);
        assert_eq!(field(&"x".repeat(300)).chars().count(), 128);
    }

    #[test]
    fn ids_and_changes() {
        assert!(valid_id("1234567890123456789") && !valid_id("") && !valid_id("12345") && !valid_id("12345678901234567x"));
        let a = Activity { title: "T".into(), artist: "A".into(), album: String::new(), start: Some(10_000), end: None };
        let drift = Activity { start: Some(10_900), ..a.clone() };
        let seek = Activity { start: Some(40_000), ..a.clone() };
        let paused = Activity { start: None, ..a.clone() };
        assert!(same(&Some(a.clone()), &Some(drift)) && same(&None, &None));
        assert!(!same(&Some(a.clone()), &Some(seek)) && !same(&Some(a.clone()), &Some(paused)) && !same(&Some(a), &None));
    }
}
