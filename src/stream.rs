//! Streamer extras: song-request moderation, who requested what, play history, "next up" for the
//! overlay, and the glue to Discord Rich Presence. Everything here runs on the main thread, driven by
//! foobar2000 events and web requests: no timer. Settings live in nova.cfg (`Stream::cfg`).

use crate::app::App;
use crate::fb::{PfcStr, Ptr};
use crate::lang::tr;
use crate::web::js;
use std::collections::VecDeque;
use std::io::Write;

pub const HISTORY_MAX: usize = 100;
/// history.txt is appended to; past this many lines it is rewritten with the newest HISTORY_MAX.
const HISTORY_FILE_MAX: usize = 400;
pub const PENDING_MAX: usize = 50;
const QUEUED_MAX: usize = 64;
/// shortcut: Nova has no Discord application of its own yet. TODO(owner): create one at
/// discord.com/developers/applications (its name is what Discord shows after "Listening to"; an art
/// asset named "nova" becomes the picture) and put its Application ID here. Until then the user's own
/// ID from Settings > Requests & Discord > Discord application ID is the only one used.
pub const DISCORD_APP_ID: &str = "";

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Entry {
    pub time: u64, // unix seconds
    pub artist: String,
    pub title: String,
    pub album: String,
    pub path: String,
    pub by: String, // requester, empty when nobody asked for it
}
impl Entry {
    /// One line of history.txt: tab-separated, so a field never holds a tab or a line break.
    pub fn line(&self) -> String {
        let c = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        format!("{}\t{}\t{}\t{}\t{}\t{}", self.time, c(&self.artist), c(&self.title), c(&self.album), c(&self.path), c(&self.by))
    }
    pub fn parse(line: &str) -> Option<Entry> {
        let mut f = line.trim_end_matches(['\r', '\n']).splitn(6, '\t');
        let time = f.next()?.parse().ok()?;
        let mut s = || f.next().unwrap_or("").to_string();
        let e = Entry { time, artist: s(), title: s(), album: s(), path: s(), by: s() };
        (!e.title.is_empty()).then_some(e)
    }
    pub fn name(&self) -> String {
        if self.artist.is_empty() { self.title.clone() } else { format!("{} - {}", self.artist, self.title) }
    }
}

/// The newest `max` entries of a history file's text, and how many lines the file has.
pub fn parse_history(text: &str, max: usize) -> (VecDeque<Entry>, usize) {
    let mut ring = VecDeque::new();
    let mut lines = 0;
    for l in text.lines() {
        lines += 1;
        if let Some(e) = Entry::parse(l) {
            if ring.len() == max {
                ring.pop_front();
            }
            ring.push_back(e);
        }
    }
    (ring, lines)
}

/// True when `name` is one of the comma-separated names (case and a leading @ do not matter).
pub fn in_list(list: &str, name: &str) -> bool {
    let norm = |s: &str| s.trim().trim_start_matches('@').to_lowercase();
    let name = norm(name);
    !name.is_empty() && list.split(',').any(|x| norm(x) == name)
}

/// True when `text` holds one of the comma-separated banned words (case does not matter).
pub fn has_banned(list: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    list.split(',').map(|w| w.trim().to_lowercase()).any(|w| !w.is_empty() && text.contains(&w))
}

pub struct Pending {
    pub id: u32,
    pub user: String,
    pub name: String,
    pub path: String,
    pub pl: usize,
    pub item: usize,
}

pub struct Stream {
    pub moderate: bool,
    pub banned_users: String, // comma-separated
    pub banned_words: String, // comma-separated; matched against the request text and artist/title/album
    pub max_min: u32,         // longest track a request may queue, minutes; 0 = no limit
    pub history_save: bool,
    pub discord_on: bool,
    pub discord_id: String,
    pub pending: Vec<Pending>,
    next_id: u32,
    /// (path, requester) of requests waiting in the playback queue.
    pub queued: Vec<(String, String)>,
    /// Who requested the playing track.
    pub now_by: String,
    /// "Artist - Title" of what plays next; only kept while the overlay shows it.
    pub next_up: String,
    pub history: VecDeque<Entry>,
    file_lines: usize,
}

impl Default for Stream {
    fn default() -> Self {
        Stream {
            moderate: false,
            banned_users: String::new(),
            banned_words: String::new(),
            max_min: 0,
            history_save: false,
            discord_on: false,
            discord_id: String::new(),
            pending: Vec::new(),
            next_id: 1,
            queued: Vec::new(),
            now_by: String::new(),
            next_up: String::new(),
            history: VecDeque::new(),
            file_lines: 0,
        }
    }
}

fn history_path() -> Option<std::path::PathBuf> {
    crate::ui::nova_dir("history.txt")
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Stream {
    /// The lines this module adds to nova.cfg.
    pub fn cfg(&self) -> String {
        format!(
            "req_moderate={}\nreq_ban_users={}\nreq_ban_words={}\nreq_max_min={}\nhistory={}\ndiscord={}\ndiscord_id={}\n",
            self.moderate as u8, self.banned_users, self.banned_words, self.max_min, self.history_save as u8, self.discord_on as u8, self.discord_id
        )
    }
    /// Reads its lines out of nova.cfg's text; other lines are ignored.
    pub fn load_cfg(&mut self, text: &str) {
        for line in text.lines() {
            match line.split_once('=') {
                Some(("req_moderate", v)) => self.moderate = v == "1",
                Some(("req_ban_users", v)) => self.banned_users = v.to_string(),
                Some(("req_ban_words", v)) => self.banned_words = v.to_string(),
                Some(("req_max_min", v)) => self.max_min = v.parse().unwrap_or(0).min(600),
                Some(("history", v)) => self.history_save = v == "1",
                Some(("discord", v)) => self.discord_on = v == "1",
                Some(("discord_id", v)) => self.discord_id = v.to_string(),
                _ => {}
            }
        }
        if self.history_save {
            self.load_history();
        }
    }

    fn load_history(&mut self) {
        let text = history_path().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        (self.history, self.file_lines) = parse_history(&String::from_utf8_lossy(&text), HISTORY_MAX);
    }

    fn rewrite_history(&mut self) {
        let Some(p) = history_path() else { return };
        let text: String = self.history.iter().map(|e| e.line() + "\n").collect();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if crate::npfile::write_atomic(&p, text.as_bytes()).is_ok() {
            self.file_lines = self.history.len();
        }
    }

    /// Remembers a played track; with saving on, one appended line per track (a rewrite every 300).
    pub fn push_history(&mut self, e: Entry) {
        let line = e.line() + "\n";
        if self.history.len() == HISTORY_MAX {
            self.history.pop_front();
        }
        self.history.push_back(e);
        if !self.history_save {
            return;
        }
        if self.file_lines >= HISTORY_FILE_MAX {
            return self.rewrite_history();
        }
        let Some(p) = history_path() else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            if f.write_all(line.as_bytes()).is_ok() {
                self.file_lines += 1;
            }
        }
    }

    /// Saving switched on: the file's tracks come back, the ones played since are added to it.
    pub fn set_history_save(&mut self, on: bool) {
        self.history_save = on;
        if on {
            let played = std::mem::take(&mut self.history);
            self.load_history();
            let last = self.history.back().map_or(0, |e| e.time);
            for e in played.into_iter().filter(|e| e.time > last) {
                if self.history.len() == HISTORY_MAX {
                    self.history.pop_front();
                }
                self.history.push_back(e);
            }
            self.rewrite_history();
        }
    }

    /// The Discord application the presence is shown under: the user's own, else Nova's.
    pub fn discord_app(&self) -> &str {
        let id = self.discord_id.trim();
        if id.is_empty() { DISCORD_APP_ID } else { id }
    }

    pub fn add_pending(&mut self, user: &str, name: &str, path: String, pl: usize, item: usize) {
        self.pending.push(Pending { id: self.next_id, user: user.to_string(), name: name.to_string(), path, pl, item });
        self.next_id = self.next_id.wrapping_add(1).max(1);
    }

    /// A request went into the playback queue: remember who asked, until the track plays.
    pub fn add_queued(&mut self, path: String, user: &str) {
        if user.is_empty() {
            return;
        }
        if self.queued.len() >= QUEUED_MAX {
            self.queued.remove(0);
        }
        self.queued.push((path, user.to_string()));
    }

    pub fn requests_json(&self) -> String {
        let v: Vec<String> = self.pending.iter().map(|p| format!("{{\"id\":{},\"user\":{},\"name\":{}}}", p.id, js(&p.user), js(&p.name))).collect();
        format!("{{\"moderation\":{},\"pending\":[{}]}}", self.moderate, v.join(","))
    }

    /// Newest first. The file path stays out: it would show folder names on stream.
    pub fn history_json(&self) -> String {
        let v: Vec<String> = self
            .history
            .iter()
            .rev()
            .map(|e| format!("{{\"time\":{},\"artist\":{},\"title\":{},\"album\":{},\"by\":{}}}", e.time, js(&e.artist), js(&e.title), js(&e.album), js(&e.by)))
            .collect();
        format!("{{\"history\":[{}]}}", v.join(","))
    }
}

impl App {
    pub(crate) fn track_text(&mut self, h: &Ptr, spec: &str) -> String {
        let mut s = PfcStr::new();
        if let Some(tf) = self.script(spec) {
            tf.format(h, &mut s);
        }
        s.as_str().to_string()
    }

    fn track_name(&mut self, h: &Ptr) -> String {
        self.track_text(h, "[%artist% - ]$if2(%title%,%filename%)")
    }

    /// Called for every batch of foobar2000 events, after the now-playing state was refreshed.
    pub fn stream_events(&mut self, flags: u32) {
        use crate::ui::ev::*;
        if flags & NEW_TRACK != 0 && self.playing && !self.np.path.is_empty() {
            let s = &mut self.stream;
            s.now_by = s.queued.iter().position(|(p, _)| *p == self.np.path).map_or(String::new(), |i| s.queued.remove(i).1);
            // a track that stream-safe mode is about to skip must not show up in "last played"
            if !self.hidden {
                let e = Entry {
                    time: now_secs(),
                    artist: self.np.artist.clone(),
                    title: self.np.title.clone(),
                    album: self.np.album.clone(),
                    path: self.np.path.clone(),
                    by: self.stream.now_by.clone(),
                };
                self.stream.push_history(e);
            }
        }
        if flags & STOP != 0 && !self.playing {
            self.stream.now_by.clear();
        }
        if flags & (NEW_TRACK | STOP | QUEUE | ORDER | PLAYLIST) != 0 {
            let next = if self.web_on && self.ov.next && self.playing { self.next_up_now() } else { String::new() };
            if next != self.stream.next_up {
                self.stream.next_up = next;
                if flags & (NEW_TRACK | STOP | PLAYLIST) == 0 {
                    self.publish_web(); // the other events publish by themselves
                }
            }
        }
        if flags & (QUEUE | ORDER) != 0 && crate::web::guests() {
            self.publish_web(); // their page lists the queue
        }
        if self.stream.discord_on && flags & (NEW_TRACK | STOP | PAUSE | SEEK | EDITED | DYN) != 0 {
            self.discord_update();
        }
    }

    /// The first queued track, else the next playlist item when the order is predictable.
    pub(crate) fn next_up_now(&mut self) -> String {
        let Some(pls) = &self.pls else { return String::new() };
        let h = match pls.queue_contents().into_iter().next() {
            Some(q) => Some(q.handle),
            None => pls.playing_location().and_then(|(pl, i)| {
                let n = pls.item_count(pl);
                match pls.order() {
                    0 => pls.item(pl, i + 1),                // Default
                    1 if n > 0 => pls.item(pl, (i + 1) % n), // Repeat (playlist)
                    _ => None, // shortcut: repeat-track/random/shuffle show no "next up"; the core does not say what it will pick
                }
            }),
        };
        h.filter(|h| !h.is_null()).map_or(String::new(), |h| self.track_name(&h))
    }

    /// A queued track's "Artist - Title" and who asked for it (empty: nobody).
    pub(crate) fn queued_name(&mut self, h: &Ptr) -> (String, String) {
        let path = crate::fb::track_path(h);
        let by = self.stream.queued.iter().find(|(p, _)| *p == path).map_or(String::new(), |(_, u)| u.clone());
        (self.track_name(h), by)
    }

    /// Chat line for `!queue`: the next few queued tracks with their requesters.
    pub fn queue_text(&mut self) -> String {
        let items = self.pls.as_ref().map(|p| p.queue_contents()).unwrap_or_default();
        if items.is_empty() {
            return tr("The queue is empty.").into();
        }
        let total = items.len();
        let mut parts = Vec::new();
        for (n, h) in items.iter().map(|q| &q.handle).take(5).enumerate() {
            let (name, by) = self.queued_name(h);
            let by = if by.is_empty() { by } else { format!(" (@{by})") };
            parts.push(format!("{}. {name}{by}", n + 1));
        }
        let more = if total > 5 { format!(" · +{}", total - 5) } else { String::new() };
        format!("{}{}{more}", tr("Up next: "), parts.join(" · "))
    }

    /// Chat line for `!last`: the track before the one playing now.
    pub fn last_text(&self) -> String {
        let h = &self.stream.history;
        let skip = (self.playing && h.back().is_some_and(|e| e.path == self.np.path)) as usize;
        match h.iter().rev().nth(skip) {
            Some(e) => format!("{}{}", tr("Last played: "), e.name()),
            None => tr("Nothing was played before this.").into(),
        }
    }

    /// Where a requested file is now: the remembered playlist position if it still holds it, else the first playlist that does.
    fn locate(&self, path: &str, pl: usize, item: usize) -> Option<(usize, usize)> {
        let pls = self.pls.as_ref()?;
        if pls.item(pl, item).is_some_and(|h| crate::fb::track_path(&h) == path) {
            return Some((pl, item));
        }
        (0..pls.count()).find_map(|pl| pls.items(pl).iter().position(|r| crate::fb::track_path(&r.handle) == path).map(|i| (pl, i)))
    }

    /// Approves (queues) or rejects a pending request. False: no such request, or its track is gone.
    pub fn request_decide(&mut self, id: u32, approve: bool) -> bool {
        let Some(pos) = self.stream.pending.iter().position(|p| p.id == id) else { return false };
        let p = self.stream.pending.remove(pos);
        let mut ok = true;
        if approve {
            match (self.locate(&p.path, p.pl, p.item), &self.pls) {
                (Some((pl, i)), Some(pls)) => {
                    pls.queue_add(pl, i);
                    self.stream.add_queued(p.path, &p.user);
                }
                _ => ok = false,
            }
        }
        self.publish_web(); // the remote page shows the pending count
        self.settings_refresh();
        ok
    }

    pub fn discord_update(&mut self) {
        if self.hidden {
            return;
        }
        let id = self.stream.discord_app().to_string();
        if !crate::discord::valid_id(&id) {
            return crate::discord::off(); // also when a working id was just edited into a broken one
        }
        let act = (self.playing && self.np.valid).then(|| {
            // timestamps only while it moves: a paused track would keep counting in Discord
            let pos = self.pb.as_ref().map_or(0.0, |p| p.position()).max(0.0);
            let start = (!self.paused).then(|| crate::discord::now_ms().saturating_sub((pos * 1000.0) as u64));
            let end = start.filter(|_| self.np.length > 0.0).map(|s| s.saturating_add((self.np.length * 1000.0) as u64));
            crate::discord::Activity { title: self.np.title.clone(), artist: self.np.artist.clone(), album: self.np.album.clone(), start, end }
        });
        crate::discord::set(&id, act);
    }

    pub fn set_discord(&mut self, on: bool) {
        self.stream.discord_on = on;
        if on {
            self.discord_update();
        } else {
            crate::discord::off();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(time: u64, title: &str) -> Entry {
        Entry { time, artist: "A".into(), title: title.into(), album: "Al".into(), path: r"C:\m\x.flac".into(), by: String::new() }
    }

    #[test]
    fn history_lines() {
        let mut x = e(1700000000, "Ti\ttle\n");
        x.by = "bob".into();
        let back = Entry::parse(&x.line()).unwrap();
        assert_eq!(back.title, "Ti tle ");
        assert_eq!((back.time, back.by.as_str(), back.path.as_str()), (1700000000, "bob", r"C:\m\x.flac"));
        assert_eq!(Entry::parse("garbage"), None);
        assert_eq!(Entry::parse("12\tA\t"), None); // no title
        assert_eq!(e(1, "T").name(), "A - T");
    }

    #[test]
    fn history_ring_is_bounded() {
        let text: String = (0..250u64).map(|i| e(i, &format!("t{i}")).line() + "\r\n").collect::<String>() + "broken line\n";
        let (ring, lines) = parse_history(&text, HISTORY_MAX);
        assert_eq!((ring.len(), lines), (HISTORY_MAX, 251));
        assert_eq!((ring.front().unwrap().time, ring.back().unwrap().time), (150, 249));
        let mut s = Stream::default(); // saving off: memory only
        for i in 0..150 {
            s.push_history(e(i, "t"));
        }
        assert_eq!((s.history.len(), s.history.front().unwrap().time, s.file_lines), (HISTORY_MAX, 50, 0));
        assert!(s.history_json().starts_with("{\"history\":[{\"time\":149,"));
        assert!(!s.history_json().contains("flac"));
    }

    #[test]
    fn ban_lists() {
        assert!(in_list("bob, @Alice ,", "alice") && in_list("bob,alice", "@BOB"));
        assert!(!in_list("bob", "bobby") && !in_list("", "x") && !in_list("a,,b", ""));
        assert!(has_banned("nightcore, Baby Shark", "pinkfong\tBABY SHARK\tkids"));
        assert!(!has_banned("", "anything") && !has_banned(" , ", "anything") && !has_banned("shark", "sharp"));
    }

    #[test]
    fn cfg_roundtrip_and_pending() {
        let mut s = Stream { moderate: true, banned_users: "a,b".into(), banned_words: "x y".into(), max_min: 8, discord_on: true, discord_id: "123456789012345678".into(), ..Default::default() };
        let mut t = Stream::default();
        t.load_cfg(&format!("dark=1\n{}window=1,2\n", s.cfg()));
        assert_eq!((t.moderate, t.banned_users.as_str(), t.banned_words.as_str(), t.max_min, t.discord_on, t.discord_app()), (true, "a,b", "x y", 8, true, "123456789012345678"));
        s.add_pending("bob", "A - \"T\"", "p".into(), 0, 3);
        s.add_pending("", "B", "q".into(), 0, 4);
        assert_eq!(s.requests_json(), r#"{"moderation":true,"pending":[{"id":1,"user":"bob","name":"A - \"T\""},{"id":2,"user":"","name":"B"}]}"#);
        s.add_queued("q".into(), "");
        assert!(s.queued.is_empty()); // nobody to credit
        for i in 0..70 {
            s.add_queued(format!("p{i}"), "u");
        }
        assert_eq!((s.queued.len(), s.queued[0].0.as_str()), (QUEUED_MAX, "p6"));
    }
}
