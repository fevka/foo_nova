//! Web requests answered on the main thread (the only thread allowed to call foobar2000).
//! The /api/ routes follow Beefweb's player API, so its Stream Deck plugin and phone clients work with Nova.

use crate::app::App;
use crate::fb::{self, PfcStr, Script};
use crate::stream;
use crate::web::{self, js, jbool, jnum, jstr, Req, Resp};

const BEEFWEB_VERSION: &str = "0.11";
const REQUEST_QUEUE_MAX: usize = 20;
/// Tracks a guest's search lists; a request looks as far, so that it finds the one tapped.
pub const GUEST_SEARCH_MAX: usize = 60;

impl App {
    pub fn on_web(&mut self) {
        for r in web::take_requests() {
            if r.at.elapsed() > web::ASK_TIMEOUT {
                continue; // its connection gave up waiting: do not run the command late
            }
            let resp = self.api(&r);
            let _ = r.reply.send(resp);
        }
    }

    fn api(&mut self, r: &Req) -> Resp {
        let post = r.method == "POST";
        let p = r.path.trim_end_matches('/');
        let ok = || Resp::code(204);
        match (post, p) {
            (false, "/api/player") => Resp::json(format!("{{\"player\":{}}}", self.player_json(r.q("columns")))),
            (false, "/api/query") => self.query(r),
            (false, "/api/playlists") => Resp::json(format!("{{\"playlists\":{}}}", self.playlists_json())),
            (false, "/api/playqueue") => Resp::json(format!("{{{}}}", self.playqueue_json(r.q("columns")))),
            (true, "/api/player") => {
                self.set_player(&r.body);
                ok()
            }
            (true, "/api/player/play") => {
                if let Some(pb) = &self.pb {
                    if pb.is_paused() {
                        pb.pause(false)
                    } else {
                        pb.start(fb::CMD_PLAY)
                    }
                }
                ok()
            }
            (true, "/api/player/stop") => self.pb_do(|p| p.stop()),
            (true, "/api/player/pause") => self.pb_do(|p| p.pause(true)),
            (true, "/api/player/pause/toggle" | "/api/player/play-pause") => {
                self.play_pause();
                ok()
            }
            (true, "/api/player/next") => self.pb_do(|p| p.start(fb::CMD_NEXT)),
            (true, "/api/player/previous") => self.pb_do(|p| p.start(fb::CMD_PREV)),
            (true, "/api/player/play/random") => self.pb_do(|p| p.start(fb::CMD_RAND)),
            (true, "/api/player/volume/up") => self.pb_do(|p| p.set_volume((p.volume() + 2.0).min(0.0))),
            (true, "/api/player/volume/down") => self.pb_do(|p| p.set_volume((p.volume() - 2.0).max(-100.0))),
            (true, p) if p.starts_with("/api/player/play/") => {
                let mut it = p["/api/player/play/".len()..].split('/');
                match (it.next().and_then(|s| self.pl_ref(s)), it.next().and_then(|s| s.parse::<usize>().ok()), &self.pls) {
                    (Some(pl), Some(i), Some(pls)) if i < pls.item_count(pl) => {
                        pls.play(pl, i);
                        ok()
                    }
                    _ => Resp::code(404),
                }
            }
            (true, "/api/playlists") => {
                if let (Some(pl), Some(pls)) = (jstr(&r.body, "current").and_then(|s| self.pl_ref(&s)), &self.pls) {
                    pls.set_active(pl);
                }
                ok()
            }
            (true, "/api/playqueue/add") => {
                let pl = jstr(&r.body, "plref").and_then(|s| self.pl_ref(&s));
                match (pl, jnum(&r.body, "itemIndex"), &self.pls) {
                    (Some(pl), Some(i), Some(pls)) if i >= 0.0 && (i as usize) < pls.item_count(pl) => {
                        pls.queue_add(pl, i as usize);
                        ok()
                    }
                    _ => Resp::code(400),
                }
            }
            (false, p) if p.starts_with("/api/playlists/") => self.items(r, &p["/api/playlists/".len()..]),
            (false, p) if p.starts_with("/api/artwork/") => {
                let mut it = p["/api/artwork/".len()..].split('/');
                let path = match (it.next().and_then(|s| self.pl_ref(s)), it.next().and_then(|s| s.parse::<usize>().ok()), &self.pls) {
                    // shortcut: copies the playlist's handles to read one path (fb::Playlists has no single-item getter); add one in fb.rs if artwork of huge playlists gets slow
                    (Some(pl), Some(i), Some(pls)) if i < pls.item_count(pl) => pls.items(pl).get(i).map(|row| fb::track_path(&row.handle)),
                    _ => None,
                };
                match path {
                    Some(path) => Resp { status: 200, ctype: "", body: Vec::new(), art: Some(path) },
                    None => Resp::code(404),
                }
            }
            (_, "/nova/request") => Resp::text(self.song_request(r.q("q").unwrap_or(""), r.q("user").unwrap_or(""), None)),
            (false, "/nova/search") => Resp::json(self.search_json(r.q("q").unwrap_or(""))),
            (_, p) if p.starts_with("/guest/") => self.guest_api(r),
            (false, "/nova/last") => Resp::text(self.last_text()),
            (false, "/nova/queue") => Resp::text(self.queue_text()),
            (false, "/api/nova/history") => Resp::json(self.stream.history_json()),
            (false, "/nova/requests") => Resp::json(self.stream.requests_json()),
            (true, "/nova/requests/approve" | "/nova/requests/reject") => {
                // id in the query (?id=3) or in a JSON body ({"id":3})
                match r.q("id").and_then(|s| s.parse::<u32>().ok()).or_else(|| jnum(&r.body, "id").map(|v| v as u32)) {
                    Some(id) if self.request_decide(id, p.ends_with("approve")) => ok(),
                    Some(_) => Resp::code(404),
                    None => Resp::code(400),
                }
            }
            _ => Resp::code(404),
        }
    }

    fn pb_do(&self, f: impl FnOnce(&fb::Playback)) -> Resp {
        if let Some(pb) = &self.pb {
            f(pb);
        }
        Resp::code(204)
    }

    /// "p3", "3" or "current".
    fn pl_ref(&self, s: &str) -> Option<usize> {
        let pls = self.pls.as_ref()?;
        let i = if s == "current" { pls.active() } else { s.trim_start_matches('p').parse().ok()? };
        (i < pls.count()).then_some(i)
    }

    pub(crate) fn script(&mut self, spec: &str) -> Option<&Script> {
        if !self.tf_cache.contains_key(spec) {
            if self.tf_cache.len() > 64 {
                self.tf_cache.clear();
            }
            let s = Script::compile(spec)?;
            self.tf_cache.insert(spec.to_string(), s);
        }
        self.tf_cache.get(spec)
    }

    fn columns_now(&mut self, cols: Option<&str>) -> String {
        let cols = columns(cols);
        let playing = self.pb.as_ref().is_some_and(|p| p.is_playing());
        let mut out = Vec::with_capacity(cols.len());
        for c in cols {
            let mut s = PfcStr::new();
            if playing {
                let pb = self.pb.as_ref().map(|p| p as *const fb::Playback);
                if let (Some(pb), Some(tf)) = (pb, self.script(c)) {
                    unsafe { (*pb).format(tf, &mut s) };
                }
            }
            out.push(js(s.as_str()));
        }
        format!("[{}]", out.join(","))
    }

    pub(crate) fn accent_hex(&self) -> String {
        let a = self.accent;
        format!("#{:02x}{:02x}{:02x}", (a.r * 255.0) as u8, (a.g * 255.0) as u8, (a.b * 255.0) as u8)
    }
    /// The line being sung; empty without synced lyrics.
    pub(crate) fn lyric_now(&self) -> String {
        self.lyrics.current.filter(|_| self.lyrics.synced).and_then(|i| self.lyrics.lines.get(i)).map_or(String::new(), |l| l.1.clone())
    }

    fn player_json(&mut self, cols: Option<&str>) -> String {
        let columns = self.columns_now(cols);
        let (playing, paused) = self.pb.as_ref().map_or((false, false), |p| (p.is_playing(), p.is_paused()));
        let (pl, idx) = self.pls.as_ref().and_then(|p| p.playing_location()).map_or((String::new(), -1i64), |(p, i)| (format!("p{p}"), i as i64));
        // "NaN"/"inf" are not JSON: one bad value would break every client's parse
        let fin = |v: f64| if v.is_finite() { v } else { 0.0 };
        let pos = if playing { self.pb.as_ref().map_or(0.0, |p| fin(p.position())) } else { 0.0 };
        let state = if !playing { "stopped" } else if paused { "paused" } else { "playing" };
        let (order, names) = self.pls.as_ref().map_or((0, Vec::new()), |p| (p.order(), (0..p.order_count()).map(|i| js(&p.order_name(i))).collect()));
        let names = names.join(",");
        let (accent, lyric) = (self.accent_hex(), self.lyric_now());
        format!(
            concat!(
                "{{\"info\":{{\"name\":\"foobar2000\",\"title\":\"foobar2000 (Nova)\",\"version\":\"2\",\"pluginVersion\":\"{bw}\"}},",
                "\"activeItem\":{{\"playlistId\":{pl},\"playlistIndex\":{pli},\"index\":{idx},\"position\":{pos},\"duration\":{dur},\"columns\":{cols}}},",
                "\"playbackState\":\"{state}\",\"playbackMode\":{order},\"playbackModes\":[{names}],",
                "\"options\":[{{\"id\":\"playbackOrder\",\"name\":\"Playback order\",\"type\":\"enum\",\"value\":{order},\"enumNames\":[{names}]}}],",
                "\"volume\":{{\"type\":\"db\",\"min\":-100,\"max\":0,\"value\":{vol},\"isMuted\":{muted}}},",
                "\"permissions\":{{\"changePlaylists\":true,\"changeOutput\":false,\"changeClientConfig\":false}},",
                "\"nova\":{{\"title\":{title},\"artist\":{artist},\"album\":{album},\"year\":{year},\"accent\":\"{accent}\",\"artId\":{art},\"lyric\":{lyric},\"theme\":{theme},\"dark\":{dark},\"next\":{next},\"by\":{by},\"pending\":{pending},\"ov\":{ov}}}}}"
            ),
            bw = BEEFWEB_VERSION,
            pl = js(&pl),
            pli = if idx < 0 { -1 } else { pl.trim_start_matches('p').parse::<i64>().unwrap_or(-1) },
            idx = idx,
            pos = pos,
            dur = if playing { fin(self.np.length) } else { 0.0 },
            cols = columns,
            state = state,
            order = order,
            names = names,
            vol = if self.vol_db.is_finite() { self.vol_db } else { -100.0 },
            muted = self.vol_db <= -99.0,
            title = js(if playing { &self.np.title } else { "" }),
            artist = js(if playing { &self.np.artist } else { "" }),
            album = js(if playing { &self.np.album } else { "" }),
            year = js(if playing { &self.np.year } else { "" }),
            accent = accent,
            art = hash(&self.np.path),
            lyric = js(&lyric),
            theme = js(&self.theme_name),
            dark = self.dark,
            next = js(if playing { &self.stream.next_up } else { "" }),
            by = js(if playing { &self.stream.now_by } else { "" }),
            pending = self.stream.pending.len(),
            ov = self.ov.json(),
        )
    }

    fn playlists_json(&self) -> String {
        let Some(pls) = &self.pls else { return "[]".into() };
        let cur = pls.active();
        let v: Vec<String> = (0..pls.count())
            .map(|i| format!("{{\"id\":\"p{i}\",\"index\":{i},\"title\":{},\"isCurrent\":{},\"itemCount\":{},\"totalTime\":0}}", js(&pls.name(i)), i == cur, pls.item_count(i)))
            .collect();
        format!("[{}]", v.join(","))
    }

    /// The playback queue as the `"playQueue":[...]` member of Beefweb's answers; a track queued without a playlist position has indexes -1.
    fn playqueue_json(&mut self, cols: Option<&str>) -> String {
        let queue = self.pls.as_ref().map(|p| p.queue_contents()).unwrap_or_default();
        let cols = columns(cols);
        let mut items = Vec::with_capacity(queue.len());
        let mut s = PfcStr::new();
        for q in &queue {
            let mut c = Vec::with_capacity(cols.len());
            for &col in &cols {
                s.clear();
                if let Some(tf) = self.script(col) {
                    tf.format(&q.handle, &mut s);
                }
                c.push(js(s.as_str()));
            }
            let (pl, item) = if q.pl == usize::MAX { (-1, -1) } else { (q.pl as i64, q.item as i64) };
            let id = if pl < 0 { String::new() } else { format!("p{pl}") };
            items.push(format!("{{\"playlistId\":\"{id}\",\"playlistIndex\":{pl},\"itemIndex\":{item},\"columns\":[{}]}}", c.join(",")));
        }
        format!("\"playQueue\":[{}]", items.join(","))
    }

    fn items_json(&mut self, pl: usize, range: &str, cols: Option<&str>) -> Option<String> {
        let pls = self.pls.as_ref()?;
        let rows = pls.items(pl);
        let (off, cnt) = range.split_once(':').map_or((0, 100), |(a, b)| (a.parse().unwrap_or(0), b.parse().unwrap_or(100)));
        let off = off.min(rows.len());
        let end = off.saturating_add(cnt.min(5000)).min(rows.len());
        let cols = columns(cols);
        let mut items = Vec::with_capacity(end - off);
        let mut s = PfcStr::new();
        for row in &rows[off..end] {
            let mut c = Vec::with_capacity(cols.len());
            for &col in &cols {
                s.clear();
                if let Some(tf) = self.script(col) {
                    tf.format(&row.handle, &mut s);
                }
                c.push(js(s.as_str()));
            }
            items.push(format!("{{\"columns\":[{}]}}", c.join(",")));
        }
        Some(format!("{{\"offset\":{off},\"totalCount\":{},\"items\":[{}]}}", rows.len(), items.join(",")))
    }

    fn items(&mut self, r: &Req, rest: &str) -> Resp {
        // {pl}/items/{range}
        let mut it = rest.split('/');
        let pl = it.next().and_then(|s| self.pl_ref(s));
        match (pl, it.next(), it.next()) {
            (Some(pl), Some("items"), Some(range)) => match self.items_json(pl, range, r.q("columns")) {
                Some(j) => Resp::json(format!("{{\"playlistItems\":{j}}}")),
                None => Resp::code(404),
            },
            _ => Resp::code(404),
        }
    }

    fn query(&mut self, r: &Req) -> Resp {
        let on = |k: &str| r.q(k) == Some("true");
        let mut parts = Vec::new();
        if on("player") {
            parts.push(format!("\"player\":{}", self.player_json(r.q("trcolumns"))));
        }
        if on("playlists") {
            parts.push(format!("\"playlists\":{}", self.playlists_json()));
        }
        if on("playlistItems") {
            let pl = r.q("plref").and_then(|s| self.pl_ref(s)).or_else(|| self.pls.as_ref().map(|p| p.active()));
            if let Some(j) = pl.and_then(|pl| self.items_json(pl, r.q("plrange").unwrap_or("0:100"), r.q("plcolumns"))) {
                parts.push(format!("\"playlistItems\":{j}"));
            }
        }
        if on("playQueue") {
            parts.push(self.playqueue_json(r.q("qcolumns")));
        }
        Resp::json(format!("{{{}}}", parts.join(",")))
    }

    fn set_player(&mut self, body: &str) {
        let Some(pb) = &self.pb else { return };
        if let Some(v) = jnum(body, "volume") {
            pb.set_volume((v as f32).clamp(-100.0, 0.0));
        }
        if let Some(v) = jnum(body, "relativeVolume") {
            pb.set_volume((pb.volume() + v as f32).clamp(-100.0, 0.0));
        }
        self.vol_db = pb.volume();
        if jbool(body, "isMuted").is_some_and(|m| m != (self.vol_db <= -99.0)) {
            self.toggle_mute(); // gives back the level from before, never full volume
        }
        let Some(pb) = &self.pb else { return };
        if pb.is_playing() && pb.can_seek() {
            if let Some(t) = jnum(body, "position") {
                pb.seek(t.max(0.0));
            }
            if let Some(d) = jnum(body, "relativePosition") {
                pb.seek((pb.position() + d).max(0.0));
            }
        }
        let order = jnum(body, "playbackMode").or_else(|| body.contains("playbackOrder").then(|| jnum(body, "value")).flatten());
        if let (Some(o), Some(pls)) = (order, &self.pls) {
            if (o as usize) < pls.order_count() {
                pls.set_order(o as usize);
            }
        }
    }

    /// (playlist, index, "artist\ttitle") of every item whose text holds all words of `q`.
    /// shortcut: formats every playlist item per search; fine for a few thousand tracks, index it beyond that.
    pub(crate) fn find_tracks(&mut self, q: &str, max: usize) -> Vec<(usize, usize, String)> {
        let find = crate::find::Words::new(q);
        if find.is_empty() {
            return Vec::new();
        }
        let Some(n) = self.pls.as_ref().map(|p| p.count()) else { return Vec::new() };
        let mut out: Vec<(usize, usize, String)> = Vec::new();
        let mut near: Vec<(usize, usize, String)> = Vec::new(); // matches but for a typo
        let mut s = PfcStr::new();
        for pl in 0..n {
            let rows = self.pls.as_ref().map(|p| p.items(pl)).unwrap_or_default();
            for (i, row) in rows.iter().enumerate() {
                s.clear();
                if let Some(tf) = self.script("[%artist%]\t$if2(%title%,%filename%)\t[%album%]") {
                    tf.format(&row.handle, &mut s);
                }
                let text = s.as_str();
                let hay = crate::palette::fold(text);
                let to = if find.hit(&hay) {
                    &mut out
                } else if out.is_empty() && near.len() < max && find.near(&hay) {
                    &mut near
                } else {
                    continue;
                };
                if !to.iter().any(|t| t.2 == text) {
                    to.push((pl, i, text.to_string()));
                    if out.len() >= max {
                        return out;
                    }
                }
            }
        }
        if out.is_empty() { near } else { out }
    }

    fn search_json(&mut self, q: &str) -> String {
        let v: Vec<String> = self
            .find_tracks(q, 60)
            .into_iter()
            .map(|(pl, i, t)| {
                let mut f = t.split('\t');
                let (artist, title, album) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
                format!("{{\"playlistId\":\"p{pl}\",\"index\":{i},\"artist\":{},\"title\":{},\"album\":{}}}", js(artist), js(title), js(album))
            })
            .collect();
        format!("{{\"results\":[{}]}}", v.join(","))
    }

    /// Chat-bot song request: `!sr <words>` -> queue the first match. Returns the line the bot should post.
    /// `device`: the address of a guest of the phone remote, who can type any name: the wait belongs to the device.
    pub(crate) fn song_request(&mut self, q: &str, user: &str, device: Option<&str>) -> String {
        if !self.requests_on {
            return crate::lang::tr("Song requests are closed right now.").into();
        }
        let q = q.trim();
        if q.chars().count() < 2 {
            return crate::lang::tr("Usage: !sr artist or song title").into();
        }
        let user = user.trim().trim_start_matches('@');
        if stream::in_list(&self.stream.banned_users, user) || device.is_some_and(|d| stream::in_list(&self.stream.banned_users, d)) {
            return crate::lang::tr("@{user} cannot make requests.").replace("{user}", user);
        }
        if stream::has_banned(&self.stream.banned_words, q) {
            return crate::lang::tr("That request is not allowed.").into();
        }
        let now = unsafe { crate::win::GetTickCount64() };
        let who = device.map_or_else(|| user.to_lowercase(), |d| format!("\u{1}{d}")); // no chat name starts like this
        if let Some(secs) = request_wait(&self.req_until, self.req_searched, &who, now) {
            let name = if user.is_empty() { "chat" } else { user };
            return crate::lang::tr("@{user} wait a bit: you can request again in {n} s.").replace("{user}", name).replace("{n}", &secs.to_string());
        }
        let Some(queued) = self.pls.as_ref().map(|p| p.queue_count()) else { return crate::lang::tr("The player is not ready.").into() };
        let moderate = self.stream.moderate;
        if queued >= REQUEST_QUEUE_MAX || (moderate && self.stream.pending.len() >= stream::PENDING_MAX) {
            return crate::lang::tr("The request queue is full, try again in a bit.").into();
        }
        // the wait starts before the search: a request that finds nothing costs as much as one that does
        let cooldown = self.req_cooldown_s * 1000;
        self.req_searched = now;
        self.req_until.retain(|_, t| *t > now);
        self.req_until.insert(who.clone(), now + cooldown.min(RETRY_MS));
        // the first match that is not a banned track
        let found = self.find_tracks(q, if device.is_some() { GUEST_SEARCH_MAX } else { 8 });
        if found.is_empty() {
            return crate::lang::tr("\"{q}\" was not found in the library.").replace("{q}", q);
        }
        let mut free = found.into_iter().filter(|(_, _, t)| !stream::has_banned(&self.stream.banned_words, t));
        let first = free.next();
        // the phone page sends the whole line of the track that was tapped
        let tapped = first.as_ref().filter(|f| f.2.trim() != q).and_then(|_| free.find(|f| f.2.trim() == q));
        let Some((pl, i, text)) = tapped.or(first) else {
            return crate::lang::tr("That request is not allowed.").into();
        };
        let Some(handle) = self.pls.as_ref().and_then(|p| p.item(pl, i)) else { return crate::lang::tr("The player is not ready.").into() };
        let max_min = self.stream.max_min;
        if max_min > 0 && self.track_text(&handle, "%length_seconds%").parse::<u64>().is_ok_and(|s| s > max_min as u64 * 60) {
            return crate::lang::tr("That track is too long (limit: {n} min).").replace("{n}", &max_min.to_string());
        }
        let path = fb::track_path(&handle);
        self.req_until.insert(who, now + cooldown);
        let mut f = text.split('\t');
        let (artist, title) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
        let name = if artist.is_empty() { title.to_string() } else { format!("{artist} - {title}") };
        let by = if user.is_empty() { String::new() } else { format!(" (@{user})") };
        if moderate {
            self.stream.add_pending(user, &name, path, pl, i);
            self.publish_web(); // the remote page shows the pending count
            self.settings_refresh();
            return crate::lang::tr("Request received: {name} · waiting for approval").replace("{name}", &format!("{name}{by}"));
        }
        if let Some(pls) = &self.pls {
            pls.queue_add(pl, i);
        }
        self.stream.add_queued(path, user);
        crate::lang::tr("Queued: {name} · position {n}").replace("{name}", &format!("{name}{by}")).replace("{n}", &(queued + 1).to_string())
    }
}

/// Wait after a request that was not accepted, so a typo does not cost the whole cooldown.
const RETRY_MS: u64 = 10_000;
/// All of chat together gets one search per second: it walks every playlist on the UI thread.
const SEARCH_GAP_MS: u64 = 1000;

/// Seconds until `who` may request again; None: now. `until`: end of each user's own wait, `searched`: the
/// last search by anyone. A bot that sends no user name ("") only shares the search gap.
fn request_wait(until: &std::collections::HashMap<String, u64>, searched: u64, who: &str, now: u64) -> Option<u64> {
    let own = until.get(who).filter(|_| !who.is_empty()).copied().unwrap_or(0);
    let ms = own.max(searched + SEARCH_GAP_MS).saturating_sub(now);
    (ms > 0).then(|| ms.div_ceil(1000))
}

/// Stable small id for a path (cover cache-busting in pages).
pub fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) % 1_000_000_007
}

/// Title-format specs of a `columns=a,b,c` parameter. The request is untrusted and every spec is
/// compiled and run on the main thread: at most 16 columns, an over-long spec becomes an empty column.
fn columns(cols: Option<&str>) -> Vec<&str> {
    cols.map(|c| c.split(',').take(16).map(|s| if s.len() > 256 { "" } else { s }).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{columns, request_wait};
    #[test]
    fn column_limits() {
        assert_eq!(columns(Some("%artist%,%title%")), ["%artist%", "%title%"]);
        assert!(columns(None).is_empty());
        let long = "x".repeat(257);
        assert_eq!(columns(Some(&format!("a,{long},b"))), ["a", "", "b"]);
        assert_eq!(columns(Some(&"c,".repeat(40))).len(), 16);
    }
    #[test]
    fn song_request_waits() {
        let until = [("ann".to_string(), 130_000), (String::new(), 130_000)].into();
        assert_eq!(request_wait(&until, 10_000, "ann", 100_000), Some(30));
        assert_eq!(request_wait(&until, 10_000, "ann", 130_000), None);
        assert_eq!(request_wait(&until, 10_000, "bob", 100_000), None);
        assert_eq!(request_wait(&until, 99_500, "bob", 100_000), Some(1)); // someone else searched just now
        assert_eq!(request_wait(&until, 10_000, "", 100_000), None); // unnamed requests share only the gap
        assert_eq!(request_wait(&until, 99_500, "", 100_000), Some(1));
    }
}
