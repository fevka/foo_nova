//! Scrobbling to ListenBrainz (listenbrainz.org) and Last.fm (calls and sign-in: lastfm.rs). Both off by
//! default; they need the user's own token / API key.
//! Sent: artist, title, album and length of the track, nothing else. "playing_now" when a track starts,
//! one "single" listen when it ends after being heard for half its length or 4 minutes (tracks under
//! 30 s never count). Listens wait in a queue file per service (QUEUES) until the server took them, so
//! being offline loses nothing. One background thread, asleep between tracks; no timers.

use crate::app::App;
use crate::web::js;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where listens go; the numbers index QUEUES and every [_; 2] below.
const LISTENBRAINZ: usize = 0;
const LASTFM: usize = 1;
const QUEUES: [&str; 2] = ["scrobble-queue.txt", "lastfm-queue.txt"];
/// Listens kept on disk at most per service; the oldest go first.
const QUEUE_MAX: usize = 200;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Track {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub secs: f64,
}

/// The standard scrobble rule: heard for half the track or 4 minutes, and the track is at least 30 s long.
/// shortcut: radio streams have no length and are never scrobbled; scrobble per stream title if wanted.
pub fn eligible(played: f64, length: f64) -> bool {
    length >= 30.0 && heard(played, length)
}
/// Half the track or 4 minutes: counts as a play (plays.rs), also for short tracks.
pub fn heard(played: f64, length: f64) -> bool {
    length > 0.0 && (played >= length / 2.0 || played >= 240.0)
}

/// One queue line: start time (unix), length in seconds, artist, title, album; tab separated.
pub fn line(t: &Track, ts: u64) -> String {
    let c = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    format!("{ts}\t{:.0}\t{}\t{}\t{}", t.secs, c(&t.artist), c(&t.title), c(&t.album))
}

pub fn parse_line(l: &str) -> Option<(Track, u64)> {
    let mut f = l.split('\t');
    let ts = f.next()?.parse().ok()?;
    let secs = f.next()?.parse().ok()?;
    let (artist, title) = (f.next()?.to_string(), f.next()?.to_string());
    let album = f.next().unwrap_or("").to_string();
    (!artist.trim().is_empty() && !title.trim().is_empty()).then_some((Track { artist, title, album, secs }, ts))
}

/// Body for POST /1/submit-listens: "playing_now" without a time, "single" with the time the track started.
pub fn json(t: &Track, listened_at: Option<u64>) -> String {
    let (kind, at) = match listened_at {
        Some(ts) => ("single", format!("\"listened_at\":{ts},")),
        None => ("playing_now", String::new()),
    };
    let album = if t.album.is_empty() { String::new() } else { format!("\"release_name\":{},", js(&t.album)) };
    let dur = if t.secs > 0.0 { format!(",\"duration_ms\":{}", (t.secs * 1000.0) as u64) } else { String::new() };
    format!(
        "{{\"listen_type\":\"{kind}\",\"payload\":[{{{at}\"track_metadata\":{{\"artist_name\":{},\"track_name\":{},{album}\"additional_info\":{{\"media_player\":\"foobar2000\",\"submission_client\":\"Nova\",\"submission_client_version\":\"{}\"{dur}}}}}}}]}}",
        js(&t.artist),
        js(&t.title),
        crate::VERSION,
    )
}

/// A pasted token as it goes into the Authorization header: letters, digits and dashes only (it is a UUID);
/// anything else gives an empty string, so a stray clipboard can never inject a header.
pub fn clean_token(s: &str) -> String {
    let s = s.trim();
    if (8..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { s.to_string() } else { String::new() }
}

/// Drops the oldest lines beyond the limit.
pub fn keep_newest(v: &mut Vec<String>, max: usize) {
    if v.len() > max {
        v.drain(..v.len() - max);
    }
}

#[derive(PartialEq, Debug)]
pub enum Sent {
    Ok,
    /// The server will never take it (bad payload): drop it.
    Rejected,
    /// Offline, rate limited, server error or bad token: keep it for the next try.
    Later,
}
pub fn outcome(status: Option<u32>) -> Sent {
    match status {
        Some(200) => Sent::Ok,
        Some(400) => Sent::Rejected,
        _ => Sent::Later,
    }
}

// ---------- queue file ----------

/// Paths of the queue files; the lock also keeps the worker and the shutdown write apart.
static FILES: Mutex<[Option<PathBuf>; 2]> = Mutex::new([None, None]);

fn with_queue(to: usize, f: impl FnOnce(&mut Vec<String>)) {
    let Ok(g) = FILES.lock() else { return };
    let Some(p) = g[to].as_ref() else { return };
    let mut v: Vec<String> = std::fs::read_to_string(p).unwrap_or_default().lines().filter(|l| !l.is_empty()).map(String::from).collect();
    let before = v.clone();
    f(&mut v);
    if v == before {
        return;
    }
    if v.is_empty() {
        let _ = std::fs::remove_file(p);
    } else {
        let _ = crate::npfile::write_atomic(p, (v.join("\n") + "\n").as_bytes());
    }
}

fn enqueue(l: &str, to: [bool; 2]) {
    for i in (0..2).filter(|&i| to[i]) {
        with_queue(i, |v| {
            v.push(l.to_string());
            keep_newest(v, QUEUE_MAX);
        });
    }
}

// ---------- background sender ----------

enum Job {
    Now(Track),
    Listen(String, [bool; 2]),
    Love(Track),
    Flush,
}
static TX: Mutex<Option<Sender<Job>>> = Mutex::new(None);
/// ListenBrainz token; empty while it is switched off.
static TOKEN: Mutex<String> = Mutex::new(String::new());

/// The sender thread starts with the first job.
fn send(job: Job) {
    let Ok(mut tx) = TX.lock() else { return };
    if tx.is_none() {
        let (s, r) = channel();
        if std::thread::Builder::new().name("nova-scrobble".into()).stack_size(256 * 1024).spawn(move || worker(r)).is_err() {
            return;
        }
        *tx = Some(s);
    }
    if let Some(s) = tx.as_ref() {
        let _ = s.send(job);
    }
}

fn worker(rx: Receiver<Job>) {
    let mut next: Option<Job> = None;
    loop {
        let Some(job) = next.take().or_else(|| rx.recv().ok()) else { return };
        match job {
            Job::Now(t) => {
                // skipping through tracks must not send a request per track
                match rx.recv_timeout(Duration::from_millis(1500)) {
                    Ok(j) => {
                        next = Some(j);
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                (0..2).for_each(|to| drop(submit(to, &t, None)));
            }
            Job::Listen(l, to) => enqueue(&l, to),
            Job::Love(t) => crate::lastfm::love(&t),
            Job::Flush => {}
        }
        (0..2).for_each(flush);
    }
}

/// Now playing (`at` None) or a listen. A service that is off or has no keys answers Later without a request.
fn submit(to: usize, t: &Track, at: Option<u64>) -> Sent {
    if to == LASTFM {
        return crate::lastfm::submit(t, at);
    }
    let token = TOKEN.lock().map(|t| t.clone()).unwrap_or_default();
    if token.is_empty() {
        return Sent::Later;
    }
    let body = json(t, at);
    let headers = format!("Authorization: Token {token}\r\nContent-Type: application/json\r\n");
    outcome(crate::net::request("POST", "api.listenbrainz.org", "/1/submit-listens", &headers, body.as_bytes()).map(|r| r.0))
}

/// Sends the queued listens, oldest first, until one cannot be sent now.
/// shortcut: one request per listen; send them as one "import" batch if long offline queues hit the rate limit.
fn flush(to: usize) {
    loop {
        let mut first = None;
        with_queue(to, |v| first = v.first().cloned());
        let Some(l) = first else { return };
        let sent = match parse_line(&l) {
            Some((t, ts)) => submit(to, &t, Some(ts)),
            None => Sent::Rejected,
        };
        if sent == Sent::Later {
            return;
        }
        with_queue(to, |v| {
            if let Some(i) = v.iter().position(|x| *x == l) {
                v.remove(i);
            }
        });
    }
}

/// Switches and keys changed (or start-up); a service without keys is off. Listens left from earlier
/// sessions go out now.
fn configure(token: &str, lastfm: Option<crate::lastfm::Keys>, queues: [Option<PathBuf>; 2]) {
    let on = [!token.is_empty(), lastfm.is_some()];
    if let Ok(mut t) = TOKEN.lock() {
        *t = token.to_string();
    }
    crate::lastfm::set_keys(lastfm);
    let waiting = (0..2).any(|i| on[i] && queues[i].as_ref().is_some_and(|p| p.exists()));
    if let Ok(mut f) = FILES.lock() {
        *f = queues;
    }
    if waiting {
        send(Job::Flush);
    }
}

// ---------- the track being heard ----------

pub struct Listening {
    handle: crate::fb::Ptr,
    track: Track,
    /// Genre and codec for the diary; None while it is switched off.
    diary: Option<(String, String)>,
    /// Goes to ListenBrainz, to Last.fm; the play counter counts it either way.
    scrobble: [bool; 2],
    started: u64,
    played: Duration,
    /// Since when it has been playing without a pause; None while paused.
    since: Option<Instant>,
}
impl Listening {
    fn pause(&mut self, paused: bool) {
        match (paused, self.since) {
            (true, Some(s)) => {
                self.played += s.elapsed();
                self.since = None;
            }
            (false, None) => self.since = Some(Instant::now()),
            _ => {}
        }
    }
    /// Counts the play when the track was heard long enough; the track when it was, and the queue line to scrobble.
    fn done(self) -> (Option<crate::fb::Ptr>, Option<String>) {
        let played = (self.played + self.since.map_or(Duration::ZERO, |s| s.elapsed())).as_secs_f64();
        let l = (self.scrobble.contains(&true) && eligible(played, self.track.secs)).then(|| line(&self.track, self.started));
        let counted = heard(played, self.track.secs).then_some(self.handle);
        if let Some(h) = &counted {
            crate::plays::add(h);
            if let (Some((genre, codec)), Some((path, sub))) = (self.diary, crate::fb::track_location(h)) {
                let Track { artist, title, album, .. } = self.track;
                crate::diary::add(&crate::diary::Entry { at: self.started, secs: played as u32, artist, title, album, genre, codec, key: crate::plays::key(&path, sub).into_owned() });
            }
        }
        (counted, l)
    }
}

impl App {
    /// Called after the playback state was refreshed for `flags`.
    pub fn scrobble_events(&mut self, flags: u32) {
        use crate::ui::ev::*;
        if flags & (NEW_TRACK | STOP) != 0 {
            let to = self.svc.listening.as_ref().map_or([false; 2], |l| l.scrobble);
            let (counted, l) = self.svc.listening.take().map_or((None, None), Listening::done);
            if let Some(l) = l {
                send(Job::Listen(l, to));
            }
            let np = &self.np;
            let handle = self.pb.as_ref().and_then(|p| p.now_playing());
            if let (true, Some(handle)) = (flags & NEW_TRACK != 0 && self.playing, handle) {
                let track = Track { artist: np.artist.clone(), title: np.title.clone(), album: np.album.clone(), secs: np.length };
                let named = !track.artist.trim().is_empty() && !track.title.trim().is_empty();
                let scrobble = self.scrobbling().map(|on| on && named);
                if scrobble.contains(&true) {
                    send(Job::Now(track.clone()));
                }
                let diary = (!self.svc.diary_off).then(|| {
                    let mut s = crate::fb::PfcStr::new();
                    if let Some(tf) = crate::fb::Script::compile("[$meta(genre,0)]$char(9)[%codec%]") {
                        tf.format(&handle, &mut s);
                    }
                    s.as_str().split_once('\t').map_or_else(Default::default, |(g, c)| (g.to_string(), c.to_string()))
                });
                let started = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                self.svc.listening = Some(Listening { handle, track, diary, scrobble, started, played: Duration::ZERO, since: (!self.paused).then(Instant::now) });
            }
            if let Some(h) = counted {
                crate::fb::refresh_track(&h);
                self.pl.dirty = true; // the rows cache their columns
                self.invalidate(self.main());
            }
        } else if flags & PAUSE != 0 {
            let paused = self.paused;
            if let Some(l) = self.svc.listening.as_mut() {
                l.pause(paused);
            }
        }
    }

    /// foobar2000 is closing: the sender thread will not live to send, so the listen goes to the queue file.
    pub fn scrobble_shutdown(&mut self) {
        let to = self.svc.listening.as_ref().map_or([false; 2], |l| l.scrobble);
        if let Some(l) = self.svc.listening.take().and_then(|l| l.done().1) {
            enqueue(&l, to);
        }
    }

    /// Which services are switched on and have their keys.
    fn scrobbling(&self) -> [bool; 2] {
        let s = &self.svc;
        [s.lb_on && !s.lb_token.is_empty(), s.lastfm.keys().is_some()]
    }

    /// "Love this track on Last.fm" (command palette).
    pub fn love_playing(&self) {
        let (artist, title) = (self.np.artist.clone(), self.np.title.clone());
        if self.playing && self.scrobbling()[LASTFM] && !artist.trim().is_empty() {
            send(Job::Love(Track { artist, title, ..Default::default() }));
        }
    }

    /// Applies the switches and keys to the sender.
    pub fn scrobble_configure(&mut self) {
        let on = self.scrobbling();
        if let Some(l) = self.svc.listening.as_mut() {
            (0..2).for_each(|i| l.scrobble[i] &= on[i]);
        }
        configure(if on[LISTENBRAINZ] { &self.svc.lb_token } else { "" }, self.svc.lastfm.keys(), QUEUES.map(crate::ui::nova_dir));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule() {
        assert!(eligible(100.0, 200.0)); // half
        assert!(!eligible(99.0, 200.0));
        assert!(eligible(240.0, 1200.0)); // 4 minutes of a long track
        assert!(!eligible(239.0, 1200.0));
        assert!(!eligible(29.0, 29.0)); // under 30 s never counts
        assert!(eligible(15.0, 30.0));
        assert!(!eligible(500.0, 0.0)); // a stream without a length
        assert!(heard(10.0, 20.0) && !heard(9.0, 20.0) && !heard(500.0, 0.0)); // a short track counts as a play
    }

    #[test]
    fn queue_lines() {
        let t = Track { artist: "Sigur\tRós".into(), title: "Hoppí\npolla".into(), album: String::new(), secs: 268.4 };
        let l = line(&t, 1_700_000_000);
        assert_eq!(l, "1700000000\t268\tSigur Rós\tHoppí polla\t");
        let (back, ts) = parse_line(&l).unwrap();
        assert_eq!((back.artist.as_str(), back.title.as_str(), back.album.as_str(), back.secs, ts), ("Sigur Rós", "Hoppí polla", "", 268.0, 1_700_000_000));
        assert!(parse_line("").is_none() && parse_line("x\t1\ta\tb").is_none() && parse_line("1\t1\t\ttitle").is_none());
        let mut v: Vec<String> = (0..5).map(|i| i.to_string()).collect();
        keep_newest(&mut v, 3);
        assert_eq!(v, ["2", "3", "4"]);
    }

    #[test]
    fn queues_are_separate() {
        let dir = std::env::temp_dir().join(format!("nova-queues-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        *FILES.lock().unwrap() = QUEUES.map(|q| Some(dir.join(q)));
        let l = |ts| line(&Track { artist: "a".into(), title: "t".into(), album: String::new(), secs: 100.0 }, ts);
        enqueue(&l(1), [true, true]);
        enqueue(&l(2), [false, true]);
        enqueue(&l(3), [false, false]);
        flush(LASTFM); // not connected: nothing is sent and nothing is lost
        let read = |i: usize| std::fs::read_to_string(dir.join(QUEUES[i])).unwrap().lines().map(String::from).collect::<Vec<_>>();
        assert_eq!((read(LISTENBRAINZ), read(LASTFM)), (vec![l(1)], vec![l(1), l(2)]));
        *FILES.lock().unwrap() = [None, None];
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn listen_json() {
        let t = Track { artist: "AC/DC".into(), title: "Say \"Hi\"\\".into(), album: "Live".into(), secs: 200.5 };
        let j = json(&t, Some(42));
        assert!(j.starts_with(r#"{"listen_type":"single","payload":[{"listened_at":42,"track_metadata":{"artist_name":"AC/DC","track_name":"Say \"Hi\"\\","release_name":"Live","additional_info":{"#));
        assert!(j.ends_with(r#""duration_ms":200500}}}]}"#));
        assert!(crate::lyrics::parse(&j).is_some());
        let now = json(&Track { album: String::new(), secs: 0.0, ..t }, None);
        assert!(now.contains(r#""listen_type":"playing_now""#) && !now.contains("listened_at") && !now.contains("release_name") && !now.contains("duration_ms"));
        assert!(crate::lyrics::parse(&now).is_some());
    }

    #[test]
    fn tokens_and_answers() {
        assert_eq!(clean_token("  0123abcd-45ef-6789-abcd-0123456789ab\r\n"), "0123abcd-45ef-6789-abcd-0123456789ab");
        assert_eq!(clean_token("abc\r\nX-Evil: 1"), "");
        assert_eq!(clean_token("short"), "");
        assert_eq!(outcome(Some(200)), Sent::Ok);
        assert_eq!(outcome(Some(400)), Sent::Rejected);
        assert!([None, Some(401), Some(429), Some(503)].into_iter().all(|s| outcome(s) == Sent::Later));
    }
}
