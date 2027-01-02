//! Internet radio: the "Radio" tab. Stations come from radio-browser.info (free, no key), asked only while the
//! tab is on screen: the chosen section (popular, trending, top rated) in the chosen language, and what is typed
//! into the search box.
//! Off by default. Favourites stay on this computer in profile\nova\radio.txt, one station per line:
//! address, name, country, tags, codec, kbps, separated by tabs.

use crate::app::{App, Hit, View};
use crate::draw::{NORMAL, SEMIBOLD};
use crate::fb::{self, Playlists};
use crate::gfx::{utf16, Align, Rect};
use crate::lang::tr;
use crate::library::GROUP_ROW;
use crate::lyrics::{enc, parse, Json};
use crate::win::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

pub const WM_RADIO: u32 = 0x8000 + 41; // WM_APP + 41: a search finished (see DONE)
const DOMAIN: &str = ".api.radio-browser.info";
/// Stations asked for at once, kept of one answer, and kept as favourites.
const ASK: usize = 100;
const MAX: usize = 200;
const MAX_FAVS: usize = 1000;
/// The playlist stations are played from.
const PLAYLIST: &str = "Radio";
/// The sections: label and the API's sort order. The last one is the favourites file.
const SECTIONS: [(&str, &str); 4] = [("Popular", "clickcount"), ("Trending", "clicktrend"), ("Top rated", "votes"), ("Favourites", "")];
const FAVS: usize = SECTIONS.len() - 1;
/// Answers kept, so going back to a section or language does not ask again.
const CACHE: usize = 12;
/// Station languages: the API's name, the language's own name, the interface language that picks it by itself.
const LANGS: [(&str, &str, &str); 42] = [
    ("albanian", "Shqip", ""), ("arabic", "العربية", ""), ("azerbaijani", "Azərbaycanca", ""), ("bosnian", "Bosanski", ""),
    ("bulgarian", "Български", ""), ("catalan", "Català", ""), ("chinese", "中文", "zh"), ("croatian", "Hrvatski", ""),
    ("czech", "Čeština", ""), ("danish", "Dansk", ""), ("german", "Deutsch", "de"), ("estonian", "Eesti", ""),
    ("greek", "Ελληνικά", ""), ("english", "English", "en"), ("spanish", "Español", "es"), ("persian", "فارسی", ""),
    ("french", "Français", "fr"), ("hebrew", "עברית", ""), ("hindi", "हिन्दी", ""), ("indonesian", "Indonesia", ""),
    ("italian", "Italiano", "it"), ("japanese", "日本語", "ja"), ("korean", "한국어", "ko"), ("kurdish", "Kurdî", ""),
    ("latvian", "Latviešu", ""), ("lithuanian", "Lietuvių", ""), ("hungarian", "Magyar", ""), ("dutch", "Nederlands", ""),
    ("norwegian", "Norsk", ""), ("polish", "Polski", "pl"), ("portuguese", "Português", "pt"), ("romanian", "Română", ""),
    ("russian", "Русский", "ru"), ("slovak", "Slovenčina", ""), ("slovenian", "Slovenščina", ""), ("serbian", "Srpski", ""),
    ("finnish", "Suomi", ""), ("swedish", "Svenska", ""), ("thai", "ไทย", ""), ("turkish", "Türkçe", "tr"),
    ("ukrainian", "Українська", ""), ("vietnamese", "Tiếng Việt", ""),
];

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Station {
    pub url: String,
    pub name: String,
    country: String,
    tags: String,
    codec: String,
    kbps: u32,
}

/// Newest search; an older one still waiting out its delay gives up.
static SEQ: AtomicU32 = AtomicU32::new(0);
/// Finished searches: (number, stations; None when no server answered).
static DONE: Mutex<Vec<(u32, Option<Vec<Station>>)>> = Mutex::new(Vec::new());

#[derive(Default)]
pub struct Radio {
    /// What the tab lists now.
    pub rows: Vec<Station>,
    /// None until the file was read.
    favs: Option<Vec<Station>>,
    /// Answers so far, newest last.
    cache: Vec<(Ask, Vec<Station>)>,
    /// The search on its way, with its number.
    asked: Option<(Ask, u32)>,
    failed: bool,
    section: usize,
    /// "" follows the interface language, "all", or a name of LANGS.
    lang: String,
    pub scroll: f32,
    pub sel: Option<usize>,
}
/// One question: search text, sort order and language ("" for all).
type Ask = (String, &'static str, &'static str);

/// The language stations are listed in: the chosen one, else the one of the interface; "" for all.
fn effective(chosen: &str, ui: &str) -> &'static str {
    LANGS.iter().find(|l| if chosen.is_empty() { l.2 == ui } else { l.0 == chosen }).map_or("", |l| l.0)
}

// ---------- data from outside ----------

/// One line of text at most `max` characters long.
fn clean(s: &str, max: usize) -> String {
    s.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect()
}
/// An address that may be played: http(s), one word, not endless.
fn good_url(u: &str) -> bool {
    let host = u.strip_prefix("http://").or_else(|| u.strip_prefix("https://"));
    u.len() <= 1000 && host.is_some_and(|h| h.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[')) && !u.chars().any(|c| c.is_control() || c.is_whitespace() || "\"<>|".contains(c))
}
fn station(url: &str, name: &str, country: &str, tags: &str, codec: &str, kbps: f64) -> Option<Station> {
    let url = url.trim();
    if !good_url(url) {
        return None;
    }
    let name = clean(name, 120);
    Some(Station {
        name: if name.is_empty() { clean(url, 120) } else { name },
        url: url.to_string(),
        country: clean(country.trim().trim_start_matches("The "), 60), // "The Netherlands"
        tags: clean(tags, 100),
        codec: clean(codec, 16),
        kbps: kbps.clamp(0.0, 9999.0) as u32,
    })
}

/// The stations of an API answer: entries that make no sense are left out. None: not a list at all.
fn stations(json: &str) -> Option<Vec<Station>> {
    let Json::Arr(items) = parse(json)? else { return None };
    let mut out: Vec<Station> = Vec::new();
    for it in &items {
        let s = |k: &str| it.get(k).and_then(Json::str).unwrap_or("");
        // url_resolved: the stream itself, where `url` can be a playlist file
        let url = [s("url_resolved"), s("url")].into_iter().find(|u| good_url(u.trim())).unwrap_or("");
        let tags: Vec<&str> = s("tags").split(',').map(str::trim).filter(|t| !t.is_empty()).take(3).collect();
        let codec = if s("codec").eq_ignore_ascii_case("unknown") { "" } else { s("codec") };
        let st = station(url, s("name"), s("country"), &tags.join(", "), codec, it.get("bitrate").and_then(Json::num).unwrap_or(0.0));
        if let Some(st) = st.filter(|st| !out.iter().any(|o| o.url == st.url)) {
            out.push(st);
            if out.len() == MAX {
                break;
            }
        }
    }
    Some(out)
}

fn to_line(s: &Station) -> String {
    format!("{}\t{}\t{}\t{}\t{}\t{}\n", s.url, s.name, s.country, s.tags, s.codec, s.kbps)
}
/// Favourites file; an address alone on a line is enough.
fn from_text(t: &str) -> Vec<Station> {
    let line = |l: &str| {
        let f: Vec<&str> = l.split('\t').collect();
        let get = |i: usize| f.get(i).copied().unwrap_or("");
        station(get(0), get(1), get(2), get(3), get(4), get(5).trim().parse().unwrap_or(0.0))
    };
    t.trim_start_matches('\u{feff}').lines().filter_map(line).take(MAX_FAVS).collect()
}

// ---------- radio-browser.info ----------

#[repr(C)]
struct DnsRecord {
    next: *mut DnsRecord,
    name: *const u16,
    kind: u16,
    len: u16,
    flags: u32,
    ttl: u32,
    reserved: u32,
    /// SRV data starts with the server's name.
    target: *const u16,
}
#[link(name = "dnsapi")]
extern "system" {
    fn DnsQuery_W(name: *const u16, kind: u16, options: u32, extra: *mut c_void, out: *mut *mut DnsRecord, reserved: *mut *mut c_void) -> i32;
    fn DnsRecordListFree(list: *mut DnsRecord, kind: i32);
}
const DNS_SRV: u16 = 33;

/// The API's servers in random order, from its SRV record (the way its docs ask for).
fn servers() -> Vec<String> {
    let name = utf16(&format!("_api._tcp{}\0", &DOMAIN[".api".len()..]));
    let mut v: Vec<String> = Vec::new();
    unsafe {
        let mut list: *mut DnsRecord = std::ptr::null_mut();
        if DnsQuery_W(name.as_ptr(), DNS_SRV, 0, std::ptr::null_mut(), &mut list, std::ptr::null_mut()) == 0 {
            let mut r = list;
            while !r.is_null() && v.len() < 16 {
                if (*r).kind == DNS_SRV && !(*r).target.is_null() {
                    let n = (0..255).take_while(|&i| *(*r).target.add(i) != 0).count();
                    let host = String::from_utf16_lossy(std::slice::from_raw_parts((*r).target, n)).to_ascii_lowercase();
                    if host.ends_with(DOMAIN) && host.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-') {
                        v.push(host);
                    }
                }
                r = (*r).next;
            }
        }
        if !list.is_null() {
            DnsRecordListFree(list, 1 /*DnsFreeRecordList*/);
        }
    }
    crate::palette::shuffle(&mut v, crate::discord::now_ms());
    v.truncate(3);
    v.push(format!("all{DOMAIN}")); // no answer from DNS: the name that stands for all of them
    v
}

/// One question; the server that answered is asked first the next time.
fn ask(query: &str, order: &str) -> Option<Vec<Station>> {
    static SERVERS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut hosts = SERVERS.lock().map(|s| s.clone()).unwrap_or_default();
    if hosts.is_empty() {
        hosts = servers();
    }
    let path = format!("/json/stations/search?{query}hidebroken=true&order={order}&reverse=true&limit={ASK}");
    for i in 0..hosts.len() {
        let r = crate::net::request("GET", &hosts[i], &path, &format!("User-Agent: Nova/{}\r\n", crate::VERSION), &[]);
        if let Some(v) = r.filter(|r| r.0 == 200).and_then(|r| stations(&r.1)) {
            hosts.swap(0, i);
            if let Ok(mut s) = SERVERS.lock() {
                *s = hosts;
            }
            return Some(v);
        }
    }
    if let Ok(mut s) = SERVERS.lock() {
        s.clear();
    }
    None
}

/// Stations by name, then by genre; an empty text gives the best of the order.
fn find((q, order, lang): &Ask) -> Option<Vec<Station>> {
    let lang = if lang.is_empty() { String::new() } else { format!("language={lang}&") };
    if q.is_empty() {
        return ask(&lang, order);
    }
    let mut v = ask(&format!("name={}&{lang}", enc(q)), order)?;
    for s in ask(&format!("tag={}&{lang}", enc(q)), order)? {
        if v.len() < MAX && !v.iter().any(|o| o.url == s.url) {
            v.push(s);
        }
    }
    Some(v)
}

// ---------- playing ----------

/// The core stores addresses without the %3d escapes.
fn plain(u: &str) -> String {
    crate::web::decode(u, false)
}
/// The server of an address, for a station whose name is not known.
fn host(u: &str) -> &str {
    let h = u.split_once("://").map_or(u, |p| p.1);
    h.split(['/', '?']).next().unwrap_or(h)
}

/// Plays a station from the "Radio" playlist, adding it there first when it is new. The core works on the
/// address on its own, so the app must not be borrowed.
pub fn play(h: HWND, url: &str) {
    let Some(p) = Playlists::get() else { return };
    let n = p.count();
    let auto = fb::autoplaylists(n); // nothing can be added to those
    let pl = (0..n).find(|&i| !auto[i] && p.name(i) == PLAYLIST).unwrap_or_else(|| p.create(PLAYLIST));
    p.set_active(pl);
    match p.items(pl).iter().position(|r| plain(&fb::track_path(&r.handle)) == plain(url)) {
        Some(i) => {
            p.play(pl, i);
        }
        None => {
            fb::add_locations(&[url.to_string()], pl, usize::MAX, h, true);
        }
    }
}

/// Right-click on a station; menus run their own message loop: call with the app NOT borrowed.
pub unsafe fn menu(h: HWND, x: i32, y: i32, s: &Station) {
    let fav = crate::ui::with_app(|a| a.radio_is_fav(&s.url)).unwrap_or(false);
    let m = CreatePopupMenu();
    for (id, label) in [(1usize, "Play"), (2, if fav { "Remove from favourites" } else { "Add to favourites" }), (3, "Copy address")] {
        AppendMenuW(m, MF_STRING, id, utf16(&format!("{}\0", tr(label))).as_ptr());
    }
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null());
    DestroyMenu(m);
    match id {
        1 => play(h, &s.url),
        2 => {
            crate::ui::with_app(|a| a.radio_star(s));
        }
        3 => {
            set_clipboard(h, &s.url);
            crate::ui::with_app(|a| a.radio_say(format!("{}{}", tr("Copied: "), s.url)));
        }
        _ => {}
    }
}

impl App {
    fn radio_shown(&self) -> bool {
        self.view == View::Radio
    }
    /// The tab is open but the service is off: a button offers to switch it on.
    pub fn radio_off(&self) -> bool {
        self.radio_shown() && !self.svc.radio_on
    }
    pub fn radio_set(&mut self, on: bool) {
        self.svc.radio_on = on;
        self.radio_refresh();
        self.save_config();
        self.invalidate(self.main());
        self.settings_refresh();
    }
    fn radio_load_favs(&mut self) {
        if self.radio.favs.is_none() {
            // a file that is there but cannot be read stays None, so it is never written over
            self.radio.favs = match crate::ui::nova_dir("radio.txt").map(std::fs::read) {
                Some(Ok(b)) => Some(from_text(&String::from_utf8_lossy(&b))),
                Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
                _ => None,
            };
        }
    }
    /// Name of the station behind an address, else its server.
    /// shortcut: names come from the favourites and the lists seen since the start; keep a file of them if other stations need one after a restart
    pub fn radio_name(&mut self, path: &str) -> String {
        self.radio_load_favs();
        let want = plain(path);
        let known = self.radio.favs.iter().flatten().chain(self.radio.cache.iter().flat_map(|c| &c.1));
        known.into_iter().find(|s| plain(&s.url) == want).map_or_else(|| host(path).to_string(), |s| s.name.clone())
    }
    fn radio_lang(&self) -> &'static str {
        effective(&self.radio.lang, &crate::lang::code())
    }
    fn radio_ask(&self) -> Ask {
        (self.search.trim().to_lowercase(), SECTIONS[self.radio.section].1, self.radio_lang())
    }
    /// `radio_view` in nova.cfg: section index, language.
    pub fn radio_cfg(&self) -> String {
        format!("{},{}", self.radio.section, self.radio.lang)
    }
    pub fn radio_load_cfg(&mut self, v: &str) {
        let (s, l) = v.split_once(',').unwrap_or((v, ""));
        self.radio.section = s.trim().parse().unwrap_or(0).min(FAVS);
        self.radio.lang = if l == "all" || LANGS.iter().any(|x| x.0 == l) { l.to_string() } else { String::new() };
    }
    /// A click on a section chip; on the open one it asks again after a failure.
    pub fn radio_section(&mut self, i: usize) {
        self.radio.section = i.min(FAVS);
        self.radio_refresh();
        self.save_config();
        self.invalidate(self.main());
    }
    /// Rows of the language list: (name, chosen).
    pub fn radio_lang_rows(&self) -> Vec<(String, bool)> {
        let cur = self.radio_lang();
        let all = (tr("All languages").to_string(), cur.is_empty());
        std::iter::once(all).chain(LANGS.iter().map(|l| (l.1.to_string(), l.0 == cur))).collect()
    }
    pub fn radio_lang_pick(&mut self, i: usize) {
        self.radio.lang = i.checked_sub(1).and_then(|i| LANGS.get(i)).map_or("all", |l| l.0).to_string();
        self.radio_refresh();
        self.save_config();
        self.invalidate(self.main());
    }
    /// The tab was opened, or the section, language or search text changed: lists what is known and asks for what is not.
    pub fn radio_refresh(&mut self) {
        if self.svc.radio_on && self.radio_shown() {
            let key = self.radio_ask();
            self.radio_load_favs();
            let r = &mut self.radio;
            let known = r.section == FAVS || r.cache.iter().any(|c| c.0 == key);
            if known || r.asked.as_ref().is_none_or(|a| a.0 != key) {
                let seq = SEQ.fetch_add(1, Ordering::AcqRel) + 1; // also calls off a search still waiting
                r.failed = false;
                r.asked = None;
                let h = self.hwnd as usize;
                let what = key.clone();
                let search = move || {
                    if !what.0.is_empty() {
                        // typing must not send a request per letter
                        std::thread::sleep(std::time::Duration::from_millis(400));
                        if SEQ.load(Ordering::Acquire) != seq {
                            return;
                        }
                    }
                    let v = find(&what);
                    if let Ok(mut d) = DONE.lock() {
                        d.push((seq, v));
                    }
                    unsafe { PostMessageW(h as _, WM_RADIO, 0, 0) };
                };
                if !known && std::thread::Builder::new().name("nova-radio".into()).stack_size(256 * 1024).spawn(search).is_ok() {
                    r.asked = Some((key, seq));
                }
            }
        }
        self.radio.scroll = 0.0;
        self.radio.sel = None;
        self.radio_rows();
    }
    /// After WM_RADIO.
    pub fn on_radio(&mut self) {
        let done = DONE.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default();
        for (seq, v) in done {
            if self.radio.asked.as_ref().is_none_or(|a| a.1 != seq) {
                continue;
            }
            let Some((key, _)) = self.radio.asked.take() else { continue };
            match v {
                None => self.radio.failed = true,
                Some(v) => {
                    if self.radio.cache.len() == CACHE {
                        self.radio.cache.remove(0);
                    }
                    self.radio.cache.push((key, v));
                }
            }
            if self.radio_shown() {
                self.radio_rows();
                self.clamp_scroll();
                self.invalidate(self.main());
            }
        }
    }
    /// The favourites the search leaves, or the answer to what is asked now.
    fn radio_rows(&mut self) {
        let key = self.radio_ask();
        let r = &mut self.radio;
        r.rows = if !self.svc.radio_on {
            Vec::new()
        } else if r.section == FAVS {
            let favs = r.favs.as_deref().unwrap_or_default();
            let hits = crate::find::Words::new(&self.search).pick(favs.iter().map(|s| format!("{} {} {}", s.name, s.country, s.tags)));
            hits.into_iter().map(|i| favs[i].clone()).collect()
        } else {
            r.cache.iter().find(|c| c.0 == key).map(|c| c.1.clone()).unwrap_or_default()
        };
    }

    /// Arrow keys, Page Up / Down, Home / End and Enter; false for any other key.
    pub fn radio_key(&mut self, vk: u32) -> bool {
        let n = self.radio.rows.len();
        if n == 0 || !matches!(vk, 0x21..=0x24 | 0x26 | 0x28 | 0x0D) {
            return false;
        }
        let page = ((self.list().h() / GROUP_ROW) as usize).max(1);
        let next = match (vk, self.radio.sel) {
            (0x0D, Some(i)) => {
                self.radio_play(i);
                return true;
            }
            (0x0D, None) => return false,
            (_, None) => 0, // the first key shows where the selection is
            (0x26, Some(i)) => i.saturating_sub(1),
            (0x28, Some(i)) => i + 1,
            (0x21, Some(i)) => i.saturating_sub(page),
            (0x22, Some(i)) => i + page,
            (0x24, _) => 0,
            _ => n - 1,
        }
        .min(n - 1);
        self.radio.sel = Some(next);
        let (l, r) = (self.list(), self.radio_row_rect(next));
        self.radio.scroll += (r.b + 8.0 - l.b).max(0.0) - (l.t + 8.0 - r.t).max(0.0);
        self.clamp_scroll();
        self.invalidate(self.main());
        true
    }

    pub fn radio_is_fav(&self, url: &str) -> bool {
        self.radio.favs.iter().flatten().any(|s| s.url == url)
    }
    /// Adds a station to the favourites or takes it out. The list on screen keeps its order until it is shown again.
    pub fn radio_star(&mut self, s: &Station) {
        let Some(mut favs) = self.radio.favs.clone() else { return self.radio_say(tr("The favourites could not be saved").to_string()) };
        let n = favs.len();
        favs.retain(|f| f.url != s.url);
        if favs.len() == n && n < MAX_FAVS {
            favs.push(s.clone());
        }
        let text: String = favs.iter().map(to_line).collect();
        let saved = crate::ui::nova_dir("radio.txt").is_some_and(|f| {
            f.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && crate::npfile::write_atomic(&f, text.as_bytes()).is_ok()
        });
        if saved {
            self.radio.favs = Some(favs);
        } else {
            self.radio_say(tr("The favourites could not be saved").to_string());
        }
        self.invalidate(self.main());
    }
    fn radio_say(&mut self, s: String) {
        self.status = s;
        self.invalidate(Rect::new(0.0, 0.0, self.w, crate::app::TOP));
    }
    pub fn radio_play(&mut self, i: usize) {
        if let Some(s) = self.radio.rows.get(i) {
            let c = crate::palette::Cmd::Station(s.url.clone());
            self.run_later(c);
        }
    }

    pub fn radio_row_rect(&self, i: usize) -> Rect {
        let l = self.list();
        Rect::xywh(l.l + 16.0, l.t + 8.0 + i as f32 * GROUP_ROW - self.radio.scroll, l.w() - 40.0, GROUP_ROW - 2.0)
    }
    /// Section chip `i`; widths come from the label length, like the Library's.
    fn radio_tab_rect(&self, i: usize) -> Rect {
        let m = self.main();
        let want = |k: usize| tr(SECTIONS[k].0).chars().count() as f32 * 6.8 + 24.0;
        let fit = ((self.radio_lang_rect().l - m.l - 50.0) / (0..SECTIONS.len()).map(want).sum::<f32>()).min(1.0);
        let x: f32 = (0..i).map(|k| want(k) * fit + 6.0).sum();
        Rect::xywh(m.l + 16.0 + x, m.t + 11.0, want(i) * fit, 28.0)
    }
    /// The language button, right in the header.
    pub fn radio_lang_rect(&self) -> Rect {
        let m = self.main();
        Rect::xywh(m.r - 180.0, m.t + 11.0, 160.0, 28.0)
    }
    /// Hit test of the header. The favourites are not sorted by language.
    pub fn radio_head_hit(&self, x: f32, y: f32) -> Option<Hit> {
        if self.radio_off() {
            return None;
        }
        if self.radio.section != FAVS && self.radio_lang_rect().contains(x, y) {
            return Some(Hit::RadioLang);
        }
        (0..SECTIONS.len()).find(|&i| self.radio_tab_rect(i).contains(x, y)).map(Hit::RadioTab)
    }
    fn radio_star_rect(row: Rect) -> Rect {
        Rect::new(row.l + 4.0, row.t, row.l + 38.0, row.b)
    }
    /// The station, or its star, under a point of the list.
    pub fn radio_hit(&self, x: f32, y: f32) -> Option<Hit> {
        let i = ((y - self.radio_row_rect(0).t) / GROUP_ROW).floor();
        if i < 0.0 || i as usize >= self.radio.rows.len() {
            return None;
        }
        let i = i as usize;
        Some(if Self::radio_star_rect(self.radio_row_rect(i)).contains(x, y) { Hit::RadioStar(i) } else { Hit::Radio(i) })
    }

    pub fn radio_view(&mut self, dirty: Rect) {
        let t = self.theme();
        let l = self.list();
        if self.radio_off() {
            self.g.para(
                tr("Finds stations through radio-browser.info. What you search for goes there, and only while the Radio tab is open."),
                Rect::new(l.cx() - 260.0, l.cy() - 40.0, l.cx() + 260.0, l.cy() + 10.0), 13.0, NORMAL, Align::Center, t.dim,
            );
            let b = self.lib_setup_rect();
            self.g.round(b, 10.0, self.accent.alpha(if self.hover == Hit::LibSetup { 0.35 } else { 0.22 }));
            self.g.text(tr("Switch on"), b, 14.0, SEMIBOLD, Align::Center, t.text);
            return;
        }
        let a = self.accent;
        let section = self.radio.section;
        for (i, (label, _)) in SECTIONS.iter().enumerate() {
            let r = self.radio_tab_rect(i);
            let (on, hot) = (i == section, self.hover == Hit::RadioTab(i));
            self.g.round(r, 8.0, if on { a.alpha(0.22) } else if hot { t.panel.mix(t.text, 0.06) } else { t.panel });
            self.g.text(tr(label), r, 12.5, if on { SEMIBOLD } else { NORMAL }, Align::Center, if on { t.text } else { t.dim });
        }
        if section != FAVS {
            let r = self.radio_lang_rect();
            let open = self.pop.as_ref().is_some_and(|p| p.kind == crate::app::PopKind::RadioLang);
            self.g.round(r, 8.0, if open { a.alpha(0.2) } else if self.hover == Hit::RadioLang { t.panel.mix(t.text, 0.06) } else { t.panel });
            let cur = self.radio_lang();
            let name = LANGS.iter().find(|l| l.0 == cur).map_or_else(|| tr("All languages"), |l| l.1);
            self.g.text(name, Rect::new(r.l + 12.0, r.t, r.r - 24.0, r.b), 12.5, NORMAL, Align::Left, t.text);
            let (vx, vy) = (r.r - 14.0, r.cy() - 2.0);
            self.g.line(vx - 4.0, vy, vx, vy + 4.0, t.dim, 1.4);
            self.g.line(vx, vy + 4.0, vx + 4.0, vy, t.dim, 1.4);
        }
        let note = if self.radio.asked.is_some() {
            "Searching stations…"
        } else if self.radio.failed {
            "radio-browser.info could not be reached. Click the Radio tab to try again."
        } else if !self.radio.rows.is_empty() {
            ""
        } else if section == FAVS && self.search.trim().is_empty() {
            "No favourites yet. Click the star of a station to keep it here."
        } else if section != FAVS && !self.radio_lang().is_empty() {
            "No stations found in this language"
        } else {
            "No stations found"
        };
        if !note.is_empty() {
            self.g.text(tr(note), l, 13.0, NORMAL, Align::Center, t.faint); // rows are empty until the answer is in
        }
        self.g.clip(l);
        for i in ((self.radio.scroll - 8.0).max(0.0) / GROUP_ROW) as usize..self.radio.rows.len() {
            let r = self.radio_row_rect(i);
            if r.t > l.b {
                break;
            }
            if !r.intersects(&dirty) {
                continue;
            }
            let s = self.radio.rows[i].clone();
            let star = self.hover == Hit::RadioStar(i);
            if self.radio.sel == Some(i) {
                self.g.round(r, 7.0, self.accent.alpha(0.20));
            } else if star || self.hover == Hit::Radio(i) {
                self.g.round(r, 7.0, t.panel);
            }
            let sr = Self::radio_star_rect(r);
            let c = if self.radio_is_fav(&s.url) { self.accent } else { t.dim.alpha(if star { 0.8 } else { 0.3 }) };
            self.g.poly(&crate::stats::star_shape(sr.cx(), sr.cy(), 1.15), c);
            let join = |v: [&str; 2]| v.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
            let kbps = if s.kbps > 0 { format!("{} kbps", s.kbps) } else { String::new() };
            let (x1, x2) = (sr.r + (r.r - sr.r) * 0.42, r.r - 130.0);
            self.g.text(&s.name, Rect::new(sr.r + 4.0, r.t, x1, r.b), 13.5, SEMIBOLD, Align::Left, t.text);
            self.g.text(&join([&s.country, &s.tags]), Rect::new(x1 + 12.0, r.t, x2, r.b), 12.0, NORMAL, Align::Left, t.dim);
            self.g.text(&join([&s.codec, &kbps]), Rect::new(x2 + 8.0, r.t, r.r - 12.0, r.b), 12.0, NORMAL, Align::Right, t.faint);
        }
        self.g.unclip();
        self.scrollbar_view();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_answers_with_bad_entries() {
        let j = r#"[
            {"name":" Jazz\tFM\n","url":"http://x.example/a.m3u","url_resolved":"https://x.example/a","country":"The Norway","tags":"jazz, smooth jazz,,blues,late","codec":"MP3","bitrate":128},
            {"name":"same stream","url_resolved":"https://x.example/a"},
            {"name":"file","url":"file:///C:/Windows/win.ini","url_resolved":"C:\\x"},
            {"name":"script","url":"javascript:alert(1)"},
            {"name":"","url":"http://y.example/","url_resolved":"","codec":"UNKNOWN","bitrate":-5},
            {"name":5,"url":["http://z.example/"]}, null, 7
        ]"#;
        let v = stations(j).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], Station { url: "https://x.example/a".into(), name: "Jazz FM".into(), country: "Norway".into(), tags: "jazz, smooth jazz, blues".into(), codec: "MP3".into(), kbps: 128 });
        assert_eq!((v[1].name.as_str(), v[1].codec.as_str(), v[1].kbps), ("http://y.example/", "", 0));
        let many: Vec<String> = (0..500).map(|i| format!(r#"{{"url":"http://h/{i}","name":"{}","bitrate":1e99}}"#, "n".repeat(5000))).collect();
        let v = stations(&format!("[{}]", many.join(","))).unwrap();
        assert!(v.len() == MAX && v[0].name.len() == 120 && v[0].kbps == 9999);
        assert!(stations("{}").is_none() && stations("[{").is_none() && stations("").is_none() && stations("[]").unwrap().is_empty());
    }

    #[test]
    fn languages() {
        assert_eq!([effective("", "tr"), effective("all", "tr"), effective("german", "tr"), effective("", "nl")], ["turkish", "", "german", ""]);
        // every built-in interface language has its stations
        assert!(crate::lang::choices_builtin().all(|c| !effective("", c).is_empty()));
    }

    #[test]
    fn addresses() {
        assert!(["http://1.2.3.4:8000/;", "https://a.b/c?d=e&f", "http://[::1]/x"].iter().all(|u| good_url(u)));
        assert!(["", "http://", "ftp://a/b", "http:///x", "http://a/b c", "http://a/\"b", "HTTP//a", "file://a"].iter().all(|u| !good_url(u)));
        assert_eq!([host("https://a.b:80/c?d"), host("http://x?y"), host("")], ["a.b:80", "x", ""]);
        assert!(!good_url(&format!("http://a/{}", "x".repeat(1000))));
    }

    #[test]
    fn favourites_file() {
        let s = station("http://a/b", "Böyle\tFM", "Türkiye", "pop", "AAC+", 64.0).unwrap();
        let text = to_line(&s) + "\r\nhttp://only.address/\r\nnot an address\tx\n";
        let v = from_text(&text);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], s);
        assert_eq!(v[1].name, "http://only.address/");
        assert!(from_text("").is_empty());
    }
}
