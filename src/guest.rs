//! Guests of the phone remote: a second key that shows what plays and takes song requests, nothing else.
//! web.rs asks `who` and `allowed` where a connection's key is checked, before any route runs. Guests have
//! routes of their own with fixed answers: no title formatting, file path, playlist or setting in them.

use crate::api::GUEST_SEARCH_MAX;
use crate::app::App;
use crate::lang::tr;
use crate::web::{self, js, parse_query, Req, Resp};

/// Everything a guest's key opens: method and exact path, after percent-decoding, as they are dispatched.
const OPEN: [(&str, &str); 9] = [
    ("GET", "/"),
    ("GET", "/remote"),
    ("GET", "/manifest.webmanifest"),
    ("GET", "/icon.png"),
    ("GET", "/nocover.jpg"),
    ("GET", "/api/artwork/current"),
    ("GET", "/guest/updates"),
    ("GET", "/guest/search"),
    ("POST", "/guest/request"),
];
pub fn allowed(method: &str, path: &str) -> bool {
    OPEN.contains(&(method, path))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Who {
    Owner,
    Guest,
}
/// Whose request it is; None: nobody Nova let in. `key`, `guest`: the two keys (empty: that way in is closed).
/// `asked`: the key in the address, which counts instead of the cookies. Each cookie only opens its own door.
pub fn who(local: bool, lan: bool, key: &str, guest: &str, asked: Option<&str>, own_cookie: Option<&str>, guest_cookie: Option<&str>) -> Option<Who> {
    let fits = |given: Option<&str>, key: &str| !key.is_empty() && given == Some(key);
    if local {
        Some(Who::Owner)
    } else if !lan {
        None
    } else if fits(asked.or(own_cookie), key) {
        Some(Who::Owner)
    } else if fits(asked.or(guest_cookie), guest) {
        Some(Who::Guest)
    } else {
        None
    }
}

/// The queue a guest sees is cut here.
const QUEUE_MAX: usize = 20;
/// All guests together get one search per this many milliseconds: it walks every playlist on the UI thread.
const SEARCH_GAP_MS: u64 = 300;

/// The name a request shows: what the guest typed, else "Guest" and the end of the phone's address.
fn name(typed: &str, from: &str) -> String {
    let n: String = typed.chars().filter(|c| !c.is_control()).take(30).collect();
    let n = n.trim().trim_start_matches('@').trim();
    if n.is_empty() { format!("{} {}", tr("Guest"), from.rsplit(['.', ':']).next().unwrap_or("")) } else { n.to_string() }
}

impl App {
    pub fn guest_api(&mut self, r: &Req) -> Resp {
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/guest/state") => Resp::json(self.guest_state()),
            ("GET", "/guest/search") => {
                let now = unsafe { crate::win::GetTickCount64() };
                if now < self.guest_searched + SEARCH_GAP_MS {
                    return Resp::code(429); // the page asks again
                }
                self.guest_searched = now;
                let q: String = r.q("q").unwrap_or("").chars().take(100).collect();
                let found = self.find_tracks(&q, GUEST_SEARCH_MAX);
                let rows: Vec<String> = found
                    .iter()
                    .map(|(_, _, t)| {
                        let mut f = t.split('\t').map(js);
                        let mut s = || f.next().unwrap_or_else(|| js(""));
                        format!("{{\"artist\":{},\"title\":{},\"album\":{}}}", s(), s(), s())
                    })
                    .collect();
                Resp::json(format!("{{\"results\":[{}]}}", rows.join(",")))
            }
            ("POST", "/guest/request") => {
                let form = parse_query(&r.body);
                let get = |k: &str| form.iter().find(|(n, _)| n == k).map_or("", |(_, v)| v.as_str());
                let q: String = get("q").chars().take(600).collect();
                Resp::text(self.song_request(&q, &name(get("name"), &r.from), Some(&r.from)))
            }
            _ => Resp::code(404),
        }
    }

    /// The whole picture a guest gets. A track stream-safe mode is skipping is not in it.
    fn guest_state(&mut self) -> String {
        let playing = !self.hidden && self.pb.as_ref().is_some_and(|p| p.is_playing());
        let queue = self.pls.as_ref().map(|p| p.queue_contents()).unwrap_or_default();
        let mut rows: Vec<String> = Vec::new();
        for h in queue.iter().take(QUEUE_MAX).map(|q| &q.handle) {
            let (name, by) = self.queued_name(h);
            rows.push(format!("{{\"name\":{},\"by\":{}}}", js(&name), js(&by)));
        }
        if rows.is_empty() && playing {
            let next = self.next_up_now();
            if !next.is_empty() {
                rows.push(format!("{{\"name\":{},\"by\":\"\"}}", js(&next)));
            }
        }
        let t = |s: &str| js(if playing { s } else { "" });
        format!(
            "{{\"title\":{},\"artist\":{},\"album\":{},\"year\":{},\"by\":{},\"lyric\":{},\"accent\":\"{}\",\"artId\":{},\"open\":{},\"queue\":[{}]}}",
            t(&self.np.title), t(&self.np.artist), t(&self.np.album), t(&self.np.year), t(&self.stream.now_by), t(&self.lyric_now()),
            self.accent_hex(), if playing { crate::api::hash(&self.np.path) } else { 0 }, self.requests_on, rows.join(",")
        )
    }

    /// Hands the server the guests' key: their own when they are welcome, else none. Makes one when it is missing.
    pub fn guest_sync(&mut self) {
        if self.web_guest && self.web_guest_key.is_empty() {
            self.web_guest_key = crate::ui::random_key();
        }
        web::set_guest(if self.web_guest { &self.web_guest_key } else { "" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guests_reach_nothing_else() {
        for (m, p) in OPEN {
            assert!(allowed(m, p) && !allowed(&m.to_lowercase(), p) && !allowed("PUT", p) && !allowed("OPTIONS", p) && !allowed("HEAD", p));
            assert!(p == "/" || (!allowed(m, &format!("{p}/")) && !allowed(m, &format!("/{p}")) && !allowed(m, &p.to_uppercase())));
        }
        let closed = [
            "/api/player", "/api/query", "/api/query/updates", "/api/playlists", "/api/playlists/p0/items/0:100", "/api/playqueue", "/api/playqueue/add", "/api/player/play/p0/0",
            "/api/player/next", "/api/player/pause/toggle", "/api/player/volume/up", "/api/artwork/p0/0", "/api/nowplaying", "/api/nova/history", "/nova/request", "/nova/search", "/nova/last",
            "/nova/queue", "/nova/requests", "/nova/requests/approve", "/nova/requests/reject", "/overlay", "/guest/state", "", "//", "/guest", "/guest/", "/api//player", "/api/artwork/current/../../player",
            "/guest/../api/player", "/%2e%2e/api/player", "/remote?", "/remote ", "/remote\0", "\\remote", "http://10.0.0.2/remote",
        ];
        for p in closed {
            for m in ["GET", "POST", "get", "Get", "post", "", "OPTIONS", "DELETE"] {
                assert!(!allowed(m, p), "{m} {p}");
            }
        }
        assert!(!allowed("POST", "/remote") && !allowed("GET", "/guest/request"));
    }

    #[test]
    fn each_cookie_opens_its_own_door() {
        let net = |asked, own, guest| who(false, true, "full", "gst", asked, own, guest);
        assert_eq!(net(Some("full"), None, None), Some(Who::Owner));
        assert_eq!(net(Some("gst"), None, None), Some(Who::Guest));
        assert_eq!(net(None, Some("full"), None), Some(Who::Owner));
        assert_eq!(net(None, None, Some("gst")), Some(Who::Guest));
        assert_eq!(net(None, Some("full"), Some("gst")), Some(Who::Owner));
        // a key in the other one's cookie, an old key, no key
        assert_eq!(net(None, Some("gst"), None), None);
        assert_eq!(net(None, None, Some("full")), None);
        assert_eq!(net(None, Some("gst"), Some("full")), None);
        assert_eq!(net(Some("old"), Some("full"), Some("gst")), None);
        assert_eq!(net(None, None, Some("old")), None);
        assert_eq!(net(None, None, None), None);
        // guests switched off, no key made yet, network access off, this PC
        for given in [Some(""), Some("gst"), None] {
            assert_eq!(who(false, true, "full", "", given, None, given), None);
            assert_eq!(who(false, true, "", "", given, given, given), None);
        }
        assert_eq!(who(false, false, "full", "gst", Some("full"), None, Some("gst")), None);
        assert_eq!(who(true, false, "full", "gst", Some("gst"), None, None), Some(Who::Owner));
    }

    #[test]
    fn guest_names() {
        assert_eq!(name(" @Ann\r\n\t", "192.168.1.23"), "Ann");
        assert_eq!(name(" \n", "192.168.1.23"), format!("{} 23", tr("Guest")));
        assert_eq!(name(&"x".repeat(99), "::1").len(), 30);
    }
}
