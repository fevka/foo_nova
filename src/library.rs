//! Library browsing beyond the album wall: Artists, Genres, Years and Folders list the albums' groups
//! and drill into the album grid; "Most played" and "Recently added" are top-100 track lists shown as
//! an album page. Everything works on the albums build_library made: a group list is built when its
//! tab is first shown and kept until the library changes, never while painting.

use crate::app::{Album, App, Hit, ALBUM_ROW};
use crate::draw::{NORMAL, SEMIBOLD};
use crate::fb::{self, PfcStr, Ptr, Script};
use crate::gfx::{utf16, Align, Rect};
use crate::lang::tr;
use crate::win::*;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LibTab {
    #[default]
    Albums,
    Artists,
    Genres,
    Years,
    Folders,
    MostPlayed,
    RecentlyAdded,
    Rediscover,
    Health,
    /// Internet radio (radio.rs); its rows go through the group list's geometry and keys.
    Radio,
}
impl LibTab {
    pub const ALL: [LibTab; 10] = [LibTab::Albums, LibTab::Artists, LibTab::Genres, LibTab::Years, LibTab::Folders, LibTab::MostPlayed, LibTab::RecentlyAdded, LibTab::Rediscover, LibTab::Health, LibTab::Radio];
    pub fn label(self) -> &'static str {
        ["Albums", "Artists", "Genres", "Years", "Folders", "Most played", "Recently added", "Rediscover", "Health", "Radio"][self as usize]
    }
    /// Shows a list of groups that drill into the album grid.
    pub fn grouped(self) -> bool {
        matches!(self, LibTab::Artists | LibTab::Genres | LibTab::Years | LibTab::Folders | LibTab::Health)
    }
    /// Index of the top list this tab shows (TOPS).
    pub fn top(self) -> Option<usize> {
        (self as usize).checked_sub(LibTab::MostPlayed as usize).filter(|&k| k < TOPS.len())
    }
}
/// Top lists: (field that ranks the tracks, album page row format).
const TOPS: [(&str, &str); 3] =
    [("[%play_count%]", "%play_count%\t[%artist% - ]%title%\t[%length%]"), ("[%added%]", "$substr(%added%,6,10)\t[%artist% - ]%title%\t[%length%]"),
     ("[%play_count%]\t[%rating%]\t[%last_played%]", "$if2([%play_count%],–)\t[%artist% - ]%title%\t[%length%]")];
/// "Rediscover" leaves out what was heard in the last half year.
const AWAY_DAYS: u64 = 180;
const TOP_N: usize = 100;
/// Album sort choices; "Date added" needs a component that knows %added%.
pub const SORTS: [&str; 4] = ["Artist", "Album", "Year", "Date added"];
pub const GROUP_ROW: f32 = 40.0;
/// Height of the Library header: the tab chips, then the path / count / sort / layout row.
pub const HEAD: f32 = 84.0;
/// shortcut: "Play next" queues at most this many tracks, foobar2000's queue is meant for a handful; raise if asked for
const QUEUE_MAX: usize = 64;

/// One line of a group list: an artist, a genre, a year or a folder, with the albums under it.
pub struct GroupRow {
    /// Identity that survives a library rebuild: the lower-case name, for folders the lower-case path.
    pub key: String,
    pub name: String,
    /// Indent (folders).
    pub depth: u8,
    pub albums: Vec<u32>,
    pub tracks: u32,
}

/// What a Library context menu acts on: an album, one track of the open album, a group (index into groups).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LibTarget {
    Album(usize),
    Track(usize, usize),
    Group(usize),
}

/// The year in a %date% value: its first run of four digits ("2019-05-17", "17.05.2019").
pub fn year_of(date: &str) -> &str {
    let b = date.as_bytes();
    (0..b.len().saturating_sub(3)).find(|&i| b[i..i + 4].iter().all(u8::is_ascii_digit)).map_or("", |i| &date[i..i + 4])
}

/// The group list of `tab` over `albums`. Artists and genres by name with the unnamed group last,
/// years newest first, folders as a tree in path order.
pub fn groups(tab: LibTab, albums: &[Album]) -> Vec<GroupRow> {
    if tab == LibTab::Folders {
        return folders(albums);
    }
    let mut map: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<GroupRow> = Vec::new();
    for (i, a) in albums.iter().enumerate() {
        let mut add = |name: &str| {
            let name = name.trim();
            let key = name.to_lowercase();
            let g = *map.entry(key).or_insert_with_key(|key| {
                out.push(GroupRow { key: key.clone(), name: name.to_string(), depth: 0, albums: Vec::new(), tracks: 0 });
                out.len() - 1
            });
            // "Rock; rock" on one album counts once
            if out[g].albums.last() != Some(&(i as u32)) {
                out[g].albums.push(i as u32);
                out[g].tracks += a.tracks.len() as u32;
            }
        };
        match tab {
            LibTab::Artists => add(&a.artist),
            LibTab::Years => add(year_of(&a.year)),
            _ if a.genres.is_empty() => add(""),
            _ => a.genres.iter().for_each(|g| add(g)),
        }
    }
    if tab == LibTab::Years {
        out.sort_by(|a, b| b.key.cmp(&a.key));
    } else {
        out.sort_by(|a, b| (a.key.is_empty(), &a.key).cmp(&(b.key.is_empty(), &b.key)));
    }
    out
}

/// Folder tree as indented rows in path order; a row holds every album at or under its folder.
/// Folders above the one all albums share are left out.
/// shortcut: the tree is always fully open; add collapsing when libraries with thousands of folders ask for it
fn folders(albums: &[Album]) -> Vec<GroupRow> {
    let mut dirs: Vec<(Vec<String>, Vec<&str>, usize)> = albums
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let dir = a.path.rsplit_once(['\\', '/']).map_or("", |d| d.0);
            let parts: Vec<&str> = dir.split(['\\', '/']).filter(|c| !c.is_empty()).collect();
            (parts.iter().map(|c| c.to_lowercase()).collect(), parts, i)
        })
        .filter(|d| !d.1.is_empty())
        .collect();
    dirs.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
    let Some(first) = dirs.first().map(|d| d.0.clone()) else { return Vec::new() };
    let shared = |d: &[String], o: &[String]| d.iter().zip(o).take_while(|(a, b)| a == b).count();
    let common = dirs.iter().map(|d| shared(&d.0, &first)).min().unwrap_or(0);
    let skip = common.min(dirs.iter().map(|d| d.0.len()).min().unwrap_or(1) - 1);
    let mut out: Vec<GroupRow> = Vec::new();
    let mut stack: Vec<usize> = Vec::new(); // rows of the current path, one per depth
    let mut prev: &[String] = &[];
    for (low, parts, album) in &dirs {
        let same = shared(low, prev).max(skip);
        stack.truncate(same - skip);
        for ci in same..low.len() {
            stack.push(out.len());
            out.push(GroupRow { key: low[..=ci].join("\\"), name: parts[ci].to_string(), depth: (ci - skip).min(40) as u8, albums: Vec::new(), tracks: 0 });
        }
        for &row in &stack {
            out[row].albums.push(*album as u32);
            out[row].tracks += albums[*album].tracks.len() as u32;
        }
        prev = low;
    }
    out
}

/// Orders album indexes: 0 artist (the albums' own order), 1 album title, 2 year, 3 date added; the last two newest first.
pub fn sort_albums(v: &mut [usize], albums: &[Album], sort: u32) {
    use std::cmp::Reverse;
    match sort {
        1 => v.sort_by_cached_key(|&i| (albums[i].title.to_lowercase(), i)),
        2 => v.sort_by_cached_key(|&i| (Reverse(year_of(&albums[i].year).to_string()), i)),
        3 => v.sort_by_cached_key(|&i| (Reverse(albums[i].added.clone()), i)),
        _ => v.sort_unstable(),
    }
}

/// Rank key of a top-list value: numbers compare by value, dates as text; None for "never".
fn top_key(v: &str) -> Option<String> {
    let v = v.trim();
    (!v.is_empty() && v != "0" && v != "?").then(|| if v.bytes().all(|c| c.is_ascii_digit()) { format!("{v:0>12}") } else { v.to_string() })
}

/// A track as "Rediscover" sees it.
struct Seen {
    at: (u32, u32),
    plays: u32,
    stars: u8,
    recent: bool,
}
/// Favourites not heard for half a year (played twice or rated 4+), then tracks never played: both shuffled,
/// half and half while there are enough of each. The same `seed` gives the same list.
fn rediscover(mut v: Vec<Seen>, seed: u64) -> Vec<(u32, u32)> {
    v.retain(|t| !t.recent);
    crate::palette::shuffle(&mut v, seed);
    let (mut favs, rest): (Vec<Seen>, Vec<Seen>) = v.into_iter().partition(|t| t.plays >= 2 || t.stars >= 4);
    let fresh: Vec<Seen> = rest.into_iter().filter(|t| t.plays == 0).collect();
    favs.truncate((TOP_N / 2).max(TOP_N.saturating_sub(fresh.len())));
    favs.iter().chain(&fresh).take(TOP_N).map(|t| t.at).collect()
}

impl App {
    fn lib_tab_shown(&self, t: LibTab) -> bool {
        match t {
            LibTab::Albums | LibTab::Radio => true,
            _ if self.lib.real == 0 => false,
            LibTab::MostPlayed | LibTab::Rediscover => self.stats.plays,
            LibTab::RecentlyAdded => self.stats.added,
            _ => true,
        }
    }
    /// The chip of tab `i`; zero-sized when that tab is not offered.
    /// Widths come from the label length: hit testing runs on every mouse move and must not measure text.
    pub fn lib_tab_rect(&self, i: usize) -> Rect {
        let m = self.main();
        let mut x = m.l + 16.0;
        let want = |t: &LibTab| if self.lib_tab_shown(*t) { tr(t.label()).chars().count() as f32 * 6.8 + 22.0 } else { 0.0 };
        // a narrow window gives every chip a little less
        let fit = ((m.w() - 32.0 - 6.0 * (LibTab::ALL.len() - 1) as f32) / LibTab::ALL.iter().map(want).sum::<f32>()).min(1.0);
        for (k, t) in LibTab::ALL.iter().enumerate() {
            let w = want(t) * fit;
            if k == i {
                return Rect::xywh(x, m.t + 9.0, w, 28.0);
            }
            if w > 0.0 {
                x += w + 6.0;
            }
        }
        Rect::default()
    }
    pub fn lib_sort_rect(&self) -> Rect {
        let b = self.lib_mode_rect(0);
        Rect::xywh(b.l - 160.0, b.t, 150.0, 26.0)
    }
    pub fn group_row_rect(&self, i: usize) -> Rect {
        let l = self.list();
        Rect::xywh(l.l + 16.0, l.t + 8.0 + i as f32 * GROUP_ROW - self.lib.scroll, l.w() - 40.0, GROUP_ROW - 2.0)
    }
    /// A group list is on screen (not the album grid, not an album page).
    pub fn lib_group_list(&self) -> bool {
        (self.lib.tab.grouped() || self.lib.tab == LibTab::Radio) && self.lib.group.is_none() && self.lib.open.is_none()
    }
    /// The album grid is on screen.
    fn lib_grid(&self) -> bool {
        self.lib.open.is_none() && !self.lib_group_list() && self.lib.real > 0
    }
    /// Hit test of the Library header.
    pub fn lib_head_hit(&self, x: f32, y: f32) -> Option<Hit> {
        if y > self.main().t + HEAD {
            return None;
        }
        if let Some(i) = (0..LibTab::ALL.len()).find(|&i| self.lib_tab_rect(i).contains(x, y)) {
            return Some(Hit::LibTab(i as u32));
        }
        if (self.lib.open.is_some() || self.lib.group.is_some()) && self.lib_back_rect().contains(x, y) {
            return Some(Hit::LibBack);
        }
        if self.lib_grid() {
            if self.lib_sort_rect().contains(x, y) {
                return Some(Hit::LibSort);
            }
            return (0..3).find(|&i| self.lib_mode_rect(i).contains(x, y)).map(Hit::LibMode);
        }
        None
    }
    /// Group row under a point of the list area.
    pub fn group_at(&self, y: f32) -> Option<usize> {
        let fy = y - self.list().t - 8.0 + self.lib.scroll;
        let i = (fy / GROUP_ROW) as usize;
        (fy >= 0.0 && i < self.lib.gvisible.len()).then_some(i)
    }

    /// Key of the group the grid is drilled into, to find it again after a library rebuild.
    pub fn lib_group_key(&self) -> Option<String> {
        self.lib.group.and_then(|g| self.lib.groups.get(g)).map(|g| g.key.clone())
    }
    /// build_library made new albums: every index into the old ones is void.
    pub fn lib_rebuilt(&mut self, group_key: Option<String>) {
        let tab = self.lib.tab;
        self.lib.real = self.lib.albums.len();
        self.lib.groups.clear();
        self.lib.groups_of = None;
        self.lib.group = None;
        self.lib.sel = None;
        self.health = Default::default();
        if let (true, Some(key)) = (tab.grouped(), group_key) {
            self.lib.groups = self.lib_groups(tab);
            self.lib.groups_of = Some(tab);
            self.lib.group = self.lib.groups.iter().position(|g| g.key == key);
        }
    }
    /// What the current tab, group, search text and sort order show; closes an open album page.
    pub fn lib_refilter(&mut self) {
        self.lib.open = None;
        self.lib.sel = None; // it indexes what was on screen
        self.lib.albums.truncate(self.lib.real); // drops the top list of the last tab
        if self.lib.tab.top().is_some() && (self.lib.real == 0 || !self.search.is_empty() || !self.lib_tab_shown(self.lib.tab)) {
            self.lib.tab = LibTab::Albums; // a search looks through the albums
        }
        let tab = self.lib.tab;
        if tab.grouped() && self.lib.groups_of != Some(tab) {
            self.lib.groups = self.lib_groups(tab);
            self.lib.groups_of = Some(tab);
            self.lib.group = None;
        }
        let lib = &mut self.lib;
        let n = self.search.to_lowercase();
        lib.gvisible = if tab.grouped() { (0..lib.groups.len()).filter(|&i| n.is_empty() || lib.groups[i].name.to_lowercase().contains(&n)).collect() } else { Vec::new() };
        let hit = |a: &Album| n.is_empty() || a.title.to_lowercase().contains(&n) || a.artist.to_lowercase().contains(&n);
        let mut v: Vec<usize> = match lib.group.filter(|_| tab.grouped()).and_then(|g| lib.groups.get(g)) {
            Some(g) => g.albums.iter().map(|&i| i as usize).filter(|&i| i < lib.real && hit(&lib.albums[i])).collect(),
            None => (0..lib.real).filter(|&i| hit(&lib.albums[i])).collect(),
        };
        sort_albums(&mut v, &lib.albums, lib.sort);
        lib.visible = v;
        if tab == LibTab::Radio {
            self.radio_refresh();
        }
        if let Some(k) = tab.top() {
            self.lib_open_top(k);
        }
        self.clamp_scroll();
    }
    fn lib_groups(&mut self, tab: LibTab) -> Vec<GroupRow> {
        if tab == LibTab::Health { self.health_groups() } else { groups(tab, &self.lib.albums) }
    }
    pub fn lib_set_tab(&mut self, tab: LibTab) {
        self.lib.tab = tab;
        self.lib.group = None;
        self.lib.sel = None;
        self.lib.scroll = 0.0;
        self.lib_refilter();
        self.lib.back_scroll = 0.0;
        self.save_config();
        self.invalidate(self.main());
    }
    /// "Most played" / "Recently added": the best TOP_N tracks of the library as one more album, opened as a page.
    /// shortcut: every track is formatted again each time the tab is opened or the library changes; keep the values from build_library if that shows on 100k+ libraries
    fn lib_open_top(&mut self, k: usize) {
        let Some(tf) = Script::compile(TOPS[k].0) else { return };
        let mut s = PfcStr::new();
        let mut v: Vec<(String, u32, u32)> = Vec::new();
        let now = crate::stream::now_secs();
        let away = now.saturating_sub(AWAY_DAYS * 86_400);
        let find = LibTab::MostPlayed as usize + k == LibTab::Rediscover as usize;
        let heard: std::collections::HashSet<String> = if find { crate::diary::load().into_iter().filter(|e| e.at >= away).map(|e| e.key).collect() } else { Default::default() };
        let since = crate::card::date(away / 86_400);
        let mut seen: Vec<Seen> = Vec::new();
        for (ai, a) in self.lib.albums.iter().enumerate() {
            for (ti, (_, h)) in a.tracks.iter().enumerate() {
                tf.format(h, &mut s);
                if find {
                    let f: Vec<&str> = s.as_str().split('\t').collect();
                    let get = |i: usize| f.get(i).copied().unwrap_or("");
                    let recent = get(2) >= since.as_str() && get(2).starts_with(|c: char| c.is_ascii_digit())
                        || fb::track_location(h).is_some_and(|(p, n)| heard.contains(crate::plays::key(&p, n).as_ref()));
                    seen.push(Seen { at: (ai as u32, ti as u32), plays: get(0).parse().unwrap_or(0), stars: crate::stats::stars(get(1)), recent });
                } else if let Some(key) = top_key(s.as_str()) {
                    v.push((key, ai as u32, ti as u32));
                }
            }
        }
        v.sort_by(|a, b| b.0.cmp(&a.0));
        if find {
            // one list a day: it stays put while the Library reloads
            v = rediscover(seen, (now / 86_400).wrapping_mul(0x9E37_79B9_7F4A_7C15)).into_iter().map(|(a, t)| (String::new(), a, t)).collect();
        }
        let tracks: Vec<(String, Ptr)> = v.iter().take(TOP_N).map(|&(_, ai, ti)| (String::new(), self.lib.albums[ai as usize].tracks[ti as usize].1.clone())).collect();
        let path = tracks.first().map(|t| fb::track_path(&t.1)).unwrap_or_default();
        let title = tr(LibTab::ALL[LibTab::MostPlayed as usize + k].label()).to_string();
        self.lib.albums.push(Album { artist: String::new(), title, year: String::new(), path, tracks, genres: Vec::new(), added: String::new() });
        self.open_album(self.lib.real);
    }
    /// Row format of the album page of album `ai`.
    pub fn lib_row_format(&self, ai: usize) -> &'static str {
        match self.lib.tab.top() {
            Some(k) if ai >= self.lib.real => TOPS[k].1,
            _ => "[%tracknumber%]\t%title%\t[%length%]",
        }
    }

    /// Shows the albums of group row `vi`.
    pub fn lib_drill(&mut self, vi: usize) {
        let Some(&g) = self.lib.gvisible.get(vi) else { return };
        if !self.search.is_empty() {
            // the search found the group; left in place it would go on to filter the group's albums by name
            self.search.clear();
            unsafe { SetWindowTextW(self.edit, [0u16].as_ptr()) };
        }
        self.lib.group_scroll = self.lib.scroll;
        self.lib.group = Some(g);
        self.lib.sel = None;
        self.lib.scroll = 0.0;
        self.lib_refilter();
        self.invalidate(self.main());
    }
    /// One level up: album page -> its grid (from a top list: the Albums tab) -> the group list.
    pub fn lib_back(&mut self) {
        if let Some(ai) = self.lib.open {
            if self.lib.tab.top().is_some() {
                return self.lib_set_tab(LibTab::Albums);
            }
            self.close_album();
            self.lib.sel = self.lib.visible.iter().position(|&x| x == ai);
        } else if let Some(g) = self.lib.group.take() {
            self.lib_refilter();
            self.lib.sel = self.lib.gvisible.iter().position(|&x| x == g);
            self.lib.scroll = self.lib.group_scroll;
            self.clamp_scroll();
            self.invalidate(self.main());
        }
    }
    /// Enter or a double-click on item `i` of what is on screen.
    pub fn lib_activate(&mut self, i: usize) {
        if let Some(ai) = self.lib.open {
            self.play_album(ai, i);
        } else if self.lib.tab == LibTab::Radio {
            self.radio_play(i);
        } else if self.lib_group_list() {
            self.lib_drill(i);
        } else if let Some(&ai) = self.lib.visible.get(i) {
            self.open_album(ai);
            self.lib.sel = None;
        }
    }
    /// Arrow keys, Page Up / Down, Home / End and Enter in the Library; false for a key that is not one of these
    /// (left / right stay seek keys in a one-column list, and in the grid until up / down or a click selected a tile).
    pub fn lib_key(&mut self, vk: u32) -> bool {
        let (n, cols, row_h) = if self.lib.open.is_some() {
            (self.lib.rows.len(), 1, ALBUM_ROW)
        } else if self.lib_group_list() {
            (self.lib.gvisible.len(), 1, GROUP_ROW)
        } else {
            (self.lib.visible.len(), self.lib_cols(), self.lib_row_h())
        };
        if n == 0 || !matches!(vk, 0x21..=0x28 | 0x0D) || ((cols == 1 || self.lib.sel.is_none()) && matches!(vk, 0x25 | 0x27)) {
            return false;
        }
        let Some(cur) = self.lib.sel.filter(|&s| s < n) else {
            if vk == 0x0D {
                return false;
            }
            self.lib.sel = Some(0); // the first key shows where the selection is
            self.lib_show_sel();
            return true;
        };
        let page = ((self.list().h() / row_h) as usize).max(1) * cols;
        let next = match vk {
            0x0D => {
                self.lib_activate(cur);
                return true;
            }
            0x25 => cur.saturating_sub(1),
            0x27 => cur + 1,
            0x26 if cur >= cols => cur - cols,
            0x28 if cur + cols < n => cur + cols,
            0x21 => cur.saturating_sub(page),
            0x22 => cur + page,
            0x24 => 0,
            0x23 => n - 1,
            _ => cur,
        };
        self.lib.sel = Some(next.min(n - 1));
        self.lib_show_sel();
        true
    }
    /// Scrolls the selected item into view.
    fn lib_show_sel(&mut self) {
        let Some(i) = self.lib.sel else { return };
        let r = if self.lib.open.is_some() {
            self.album_row_rect(i)
        } else if self.lib_group_list() {
            self.group_row_rect(i)
        } else {
            self.tile_rect(i)
        };
        let l = self.list();
        if i == 0 {
            self.lib.scroll = 0.0; // also brings back what is above the first item (the album page's head)
        } else if r.t < l.t {
            self.lib.scroll -= l.t - r.t + 8.0;
        } else if r.b > l.b {
            self.lib.scroll += r.b - l.b + 8.0;
        }
        self.clamp_scroll();
        self.invalidate(self.main());
    }

    pub fn lib_handles(&self, t: LibTarget) -> Vec<Ptr> {
        let of = |ai: usize| self.lib.albums.get(ai).into_iter().flat_map(|a| a.tracks.iter().map(|t| t.1.clone()));
        match t {
            LibTarget::Album(ai) => of(ai).collect(),
            LibTarget::Track(ai, i) => of(ai).skip(i).take(1).collect(),
            LibTarget::Group(g) => self.lib.groups.get(g).into_iter().flat_map(|g| g.albums.iter()).flat_map(|&ai| of(ai as usize)).collect(),
        }
    }
    fn lib_target_name(&self, t: LibTarget) -> String {
        match t {
            LibTarget::Album(ai) | LibTarget::Track(ai, _) => self.lib.albums.get(ai).map(|a| a.title.clone()),
            LibTarget::Group(g) => self.lib.groups.get(g).map(|g| g.name.clone()),
        }
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| tr("New playlist").to_string())
    }
    /// A command of the Library menu. `into`: for "Add to playlist" the chosen playlist and the name it had
    /// when the menu opened, None for a new one.
    fn lib_command(&mut self, t: LibTarget, id: usize, handles: &[Ptr], into: Option<(usize, &str)>) {
        match (id, t) {
            (1, LibTarget::Album(ai)) => self.play_album(ai, 0),
            (1, LibTarget::Track(ai, i)) => self.play_album(ai, i),
            (1, LibTarget::Group(_)) => self.play_tracks(handles, 0),
            (2, LibTarget::Album(ai)) => self.open_album(ai),
            (2, LibTarget::Group(g)) => {
                if let Some(vi) = self.lib.gvisible.iter().position(|&x| x == g) {
                    self.lib_drill(vi);
                }
            }
            (3, _) => {
                if let Some(p) = &self.pls {
                    handles.iter().take(QUEUE_MAX).for_each(|h| p.queue_add_handle(h));
                }
            }
            (4, _) => {
                let Some(p) = &self.pls else { return };
                let pl = match into {
                    Some((i, name)) if i < p.count() && p.name(i) == name => i,
                    Some(_) => return, // the playlists changed while the menu was open
                    None => p.create(&self.lib_target_name(t)),
                };
                p.undo_backup(pl);
                p.insert(pl, p.item_count(pl), handles);
                self.status = tr("Added {n} tracks to \"{name}\"").replace("{n}", &handles.len().to_string()).replace("{name}", &p.name(pl));
                self.pl.dirty = true;
                self.invalidate_all();
            }
            _ => {}
        }
    }

    /// The Library header: tab chips, then where we are (back), how many, and for the grid sort and layout.
    pub fn lib_header(&mut self) {
        let t = self.theme();
        let a = self.accent;
        let m = self.main();
        self.g.clip(Rect::new(m.l, m.t, m.r, m.t + HEAD));
        for (i, tab) in LibTab::ALL.iter().enumerate() {
            let r = self.lib_tab_rect(i);
            if r.w() == 0.0 {
                continue;
            }
            let on = self.lib.tab == *tab;
            self.g.round(r, 8.0, if on { a.alpha(0.22) } else if self.hover == Hit::LibTab(i as u32) { t.panel.mix(t.text, 0.06) } else { t.panel });
            let size = (12.5 * (r.w() - 6.0) / (tr(tab.label()).chars().count() as f32 * 6.8)).clamp(10.0, 12.5);
            self.g.text(tr(tab.label()), r, size, if on { SEMIBOLD } else { NORMAL }, Align::Center, if on { t.text } else { t.dim });
        }
        let group = self.lib.group.and_then(|g| self.lib.groups.get(g)).map(|g| if g.name.is_empty() { tr("(unknown)").to_string() } else { g.name.clone() });
        let b = self.lib_back_rect();
        if self.lib.open.is_some() || group.is_some() {
            if self.hover == Hit::LibBack {
                self.g.round(b, 6.0, t.panel);
            }
            let c = if self.hover == Hit::LibBack { t.text } else { t.dim };
            self.g.line(b.l + 11.0, b.cy(), b.l + 16.0, b.cy() - 5.0, c, 1.6);
            self.g.line(b.l + 11.0, b.cy(), b.l + 16.0, b.cy() + 5.0, c, 1.6);
            // back leads to the group's albums from an album page, else to the tab's first level
            let tab = tr(if self.lib.tab.top().is_some() { "Albums" } else { self.lib.tab.label() });
            let up = if self.lib.open.is_some() { group.as_deref().unwrap_or(tab) } else { tab };
            self.g.text(up, Rect::new(b.l + 24.0, b.t, b.r - 4.0, b.b), 13.5, SEMIBOLD, Align::Left, c);
            if let (None, Some(name)) = (self.lib.open, &group) {
                self.g.text(&format!("/   {name}"), Rect::new(b.r + 6.0, b.t, m.r - 420.0, b.b), 13.5, SEMIBOLD, Align::Left, t.text);
            }
        }
        if self.lib.open.is_none() && !self.radio_off() && (self.lib.real > 0 || self.lib.tab == LibTab::Radio) {
            let grid = self.lib_grid();
            let count = if grid { tr("{n} albums").replace("{n}", &self.lib.visible.len().to_string()) } else { tr("{n} entries").replace("{n}", &self.lib.gvisible.len().to_string()) };
            let right = if grid { self.lib_sort_rect().l - 10.0 } else { m.r - 20.0 };
            self.g.text(&count, Rect::new(right - 160.0, b.t, right, b.b), 12.0, NORMAL, Align::Right, t.faint);
        }
        if self.lib_grid() {
            let s = self.lib_sort_rect();
            let open = self.pop.as_ref().is_some_and(|p| p.kind == crate::app::PopKind::LibSort);
            self.g.round(s, 7.0, if open { a.alpha(0.2) } else if self.hover == Hit::LibSort { t.panel.mix(t.text, 0.06) } else { t.panel });
            let label = format!("{}: {}", tr("Sort"), tr(SORTS[(self.lib.sort as usize).min(3)]));
            self.g.text(&label, Rect::new(s.l + 10.0, s.t, s.r - 22.0, s.b), 12.0, NORMAL, Align::Left, t.dim);
            let (vx, vy) = (s.r - 13.0, s.cy() - 2.0);
            self.g.line(vx - 4.0, vy, vx, vy + 4.0, t.dim, 1.4);
            self.g.line(vx, vy + 4.0, vx + 4.0, vy, t.dim, 1.4);
            for i in 0..3u32 {
                let b = self.lib_mode_rect(i);
                let on = self.lib_mode == i;
                self.g.round(b, 7.0, if on { a.alpha(0.22) } else if self.hover == Hit::LibMode(i) { t.panel.mix(t.text, 0.06) } else { t.panel });
                let c = if on { t.text } else { t.dim };
                let (x, y) = (b.cx() - 7.0, b.cy() - 7.0);
                match i {
                    0 => (0..4).for_each(|k| self.g.round(Rect::xywh(x + (k % 2) as f32 * 8.0, y + (k / 2) as f32 * 8.0, 6.0, 6.0), 1.5, c)),
                    1 => (0..9).for_each(|k| self.g.fill(Rect::xywh(x + (k % 3) as f32 * 5.0, y + (k / 3) as f32 * 5.0, 4.0, 4.0), c)),
                    _ => (0..3).for_each(|k| self.g.round(Rect::xywh(x, y + 1.0 + k as f32 * 5.0, 14.0, 2.0), 1.0, c)),
                }
            }
        }
        self.g.unclip();
    }

    /// The group list: name, indented for folders, with album and track counts.
    pub fn lib_groups_view(&mut self, dirty: Rect) {
        let t = self.theme();
        let l = self.list();
        let n = self.lib.gvisible.len();
        if n == 0 {
            let ok = self.lib.tab == LibTab::Health && self.search.is_empty();
            self.g.text(tr(if ok { "Nothing to fix" } else { "Nothing matches the search" }), l, 14.0, NORMAL, Align::Center, t.faint);
            return;
        }
        self.g.clip(l);
        for vi in ((self.lib.scroll - 8.0).max(0.0) / GROUP_ROW) as usize..n {
            let r = self.group_row_rect(vi);
            if r.t > l.b {
                break;
            }
            let Some(g) = self.lib.groups.get(self.lib.gvisible[vi]).filter(|_| r.intersects(&dirty)) else { continue };
            let name = if g.name.is_empty() { tr("(unknown)").to_string() } else { g.name.clone() };
            let meta = format!("{}  ·  {}", tr("{n} albums").replace("{n}", &g.albums.len().to_string()), tr("{n} tracks").replace("{n}", &g.tracks.to_string()));
            let (x, top) = (r.l + 14.0 + g.depth.min(12) as f32 * 18.0, g.depth == 0);
            if self.lib.sel == Some(vi) {
                self.g.round(r, 7.0, self.accent.alpha(0.20));
            } else if self.hover == Hit::Group(vi) {
                self.g.round(r, 7.0, t.panel);
            }
            self.g.text(&name, Rect::new(x, r.t, r.r - 240.0, r.b), 13.5, if top { SEMIBOLD } else { NORMAL }, Align::Left, t.text);
            self.g.text(&meta, Rect::new(r.r - 240.0, r.t, r.r - 12.0, r.b), 12.0, NORMAL, Align::Right, t.faint);
        }
        self.g.unclip();
    }

    /// `lib_view` in nova.cfg: tab index, sort index.
    pub fn lib_cfg(&self) -> String {
        // not the Radio tab: a start of the player must not ask the internet for stations
        format!("{},{}", if self.lib.tab == LibTab::Radio { 0 } else { self.lib.tab as usize }, self.lib.sort)
    }
    pub fn lib_load_cfg(&mut self, v: &str) {
        let mut n = v.split(',').map(|x| x.trim().parse::<usize>().unwrap_or(0));
        self.lib.tab = LibTab::ALL.get(n.next().unwrap_or(0)).copied().unwrap_or_default();
        self.lib.sort = n.next().unwrap_or(0).min(3) as u32;
    }
}

/// The Library right-click menu: Play, Open, Play next, Add to playlist, then foobar2000's own track menu.
/// Menus run their own message loop: call with the app NOT borrowed.
pub unsafe fn menu(h: HWND, x: i32, y: i32, target: LibTarget) {
    let Some((handles, lists, find)) = crate::ui::with_app(|a| {
        let lists: Vec<(String, bool)> = a.pls.as_ref().map_or(Vec::new(), |p| (0..p.count().min(800)).map(|i| p.name(i)).zip(fb::autoplaylists(p.count())).collect());
        // "Find cover online" for an album whose tile shows no cover (artist, album, a track path)
        let find = match target {
            LibTarget::Album(ai) => a.lib.albums.get(ai).filter(|al| a.cover_findable(&std::path::Path::new(&al.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())).map(|al| (al.artist.clone(), al.title.clone(), al.path.clone())),
            _ => None,
        };
        (a.lib_handles(target), lists, find)
    }) else { return };
    if handles.is_empty() {
        return;
    }
    let add = |m, flags: u32, id: usize, label: &str| AppendMenuW(m, flags, id, utf16(&format!("{label}\0")).as_ptr());
    let m = CreatePopupMenu();
    add(m, MF_STRING, 1, tr("Play"));
    match target {
        LibTarget::Album(_) => {
            add(m, MF_STRING, 2, tr("Open album"));
        }
        LibTarget::Group(_) => {
            add(m, MF_STRING, 2, tr("Open"));
        }
        LibTarget::Track(..) => {}
    }
    add(m, MF_STRING, 3, tr("Play next"));
    let sub = CreatePopupMenu();
    add(sub, MF_STRING, 99, tr("New playlist"));
    AppendMenuW(sub, MF_SEPARATOR, 0, std::ptr::null());
    for (i, (name, auto)) in lists.iter().enumerate() {
        // an autoplaylist fills itself: nothing can be added by hand
        add(sub, if *auto { MF_GRAYED } else { MF_STRING }, 100 + i, &name.replace('&', "&&"));
    }
    add(m, MF_POPUP, sub as usize, tr("Add to playlist"));
    if find.is_some() {
        add(m, MF_STRING, 5, tr("Find cover online"));
    }
    // foobar2000's track menu: Properties, Convert, File Operations (delete, move, rename)...
    let ctx = fb::ContextMenu::for_tracks(&handles);
    if let Some(c) = &ctx {
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        c.fill(m, 1000);
    }
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null()) as usize;
    DestroyMenu(m); // destroys the submenu too
    match id {
        0 => {}
        1000.. => {
            if let Some(c) = &ctx {
                c.execute(id as u32 - 1000);
            }
        }
        5 => {
            if let Some((artist, album, path)) = &find {
                crate::ui::with_app(|a| a.cover_find(artist, album, path));
            }
        }
        99.. => {
            let into = lists.get(id.wrapping_sub(100)).map(|l| (id - 100, l.0.as_str()));
            crate::ui::with_app(|a| a.lib_command(target, 4, &handles, into));
        }
        _ => {
            crate::ui::with_app(|a| a.lib_command(target, id, &handles, None));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(artist: &str, title: &str, year: &str, path: &str, genres: &[&str], tracks: usize) -> Album {
        Album {
            artist: artist.into(),
            title: title.into(),
            year: year.into(),
            path: path.into(),
            tracks: (0..tracks).map(|_| (String::new(), Ptr::null())).collect(),
            genres: genres.iter().map(|g| g.to_string()).collect(),
            added: String::new(),
        }
    }
    fn lib() -> Vec<Album> {
        vec![
            album("Air", "Moon Safari", "1998-01-16", "D:\\Music\\Air\\Moon Safari\\01.flac", &["Electronic", "Downtempo"], 10),
            album("air", "Talkie Walkie", "2004", "D:\\Music\\Air\\Talkie Walkie\\01.flac", &["electronic"], 10),
            album("Zero 7", "Simple Things", "23.04.2001", "D:\\Music\\zero 7\\Simple Things\\CD1\\01.flac", &["Downtempo", "downtempo"], 12),
            album("", "Loose", "", "D:\\Music\\01.mp3", &[], 1),
        ]
    }
    fn names(g: &[GroupRow]) -> Vec<(&str, usize, u32)> {
        g.iter().map(|g| (g.name.as_str(), g.albums.len(), g.tracks)).collect()
    }

    #[test]
    fn groups_by_artist_genre_year() {
        let a = lib();
        assert_eq!(names(&groups(LibTab::Artists, &a)), [("Air", 2, 20), ("Zero 7", 1, 12), ("", 1, 1)]);
        assert_eq!(names(&groups(LibTab::Genres, &a)), [("Downtempo", 2, 22), ("Electronic", 2, 20), ("", 1, 1)]);
        assert_eq!(names(&groups(LibTab::Years, &a)), [("2004", 1, 10), ("2001", 1, 12), ("1998", 1, 10), ("", 1, 1)]);
        assert_eq!(groups(LibTab::Genres, &a)[0].albums, [0, 2]);
        assert!(groups(LibTab::Artists, &[]).is_empty());
    }

    #[test]
    fn folder_tree() {
        let a = lib();
        let f = folders(&a);
        // "D:" is shared by everything and left out; "Music" stays because one album sits right in it
        let rows: Vec<(&str, u8, usize)> = f.iter().map(|g| (g.name.as_str(), g.depth, g.albums.len())).collect();
        assert_eq!(rows, [("Music", 0, 4), ("Air", 1, 2), ("Moon Safari", 2, 1), ("Talkie Walkie", 2, 1), ("zero 7", 1, 1), ("Simple Things", 2, 1), ("CD1", 3, 1)]);
        assert_eq!(f[1].key, "d:\\music\\air");
        assert_eq!(f[0].tracks, 33);
        // one folder only: it is the single row
        assert_eq!(names(&folders(&a[..1])), [("Moon Safari", 1, 10)]);
        assert!(folders(&[album("", "x", "", "no-folder.mp3", &[], 1)]).is_empty());
    }

    #[test]
    fn album_sorting_and_years() {
        let mut a = lib();
        a[0].added = "2024-01-01 10:00:00".into();
        a[2].added = "2025-06-01 10:00:00".into();
        let order = |sort| {
            let mut v = vec![0, 1, 2, 3];
            sort_albums(&mut v, &a, sort);
            v
        };
        assert_eq!(order(0), [0, 1, 2, 3]);
        assert_eq!(order(1), [3, 0, 2, 1]);
        assert_eq!(order(2), [1, 2, 0, 3]);
        assert_eq!(order(3), [2, 0, 1, 3]);
        assert_eq!(["2019-05-17", "17.05.2019", "19", "", "abcd2020x", "ölü 1999"].map(year_of), ["2019", "2019", "", "", "2020", "1999"]);
    }

    #[test]
    fn rediscover_mixes() {
        let t = |i: u32, plays, stars, recent| Seen { at: (0, i), plays, stars, recent };
        let v = || (0..400).map(|i| t(i, [0, 1, 3, 3][i as usize % 4], 0, i % 4 == 3)).chain([t(900, 1, 5, false), t(901, 0, 5, true)]).collect::<Vec<_>>();
        let a = rediscover(v(), 7);
        assert_eq!(a.len(), TOP_N);
        assert!(a[..50].iter().all(|x| x.1 % 4 == 2 || x.1 == 900) && a[50..].iter().all(|x| x.1 % 4 == 0));
        assert_eq!(a, rediscover(v(), 7));
        assert_ne!(a, rediscover(v(), 8));
        // nothing new left: favourites fill the list
        assert_eq!(rediscover((0..80).map(|i| t(i, 2, 0, false)).collect(), 1).len(), 80);
    }

    #[test]
    fn top_list_keys() {
        assert_eq!(top_key("0"), None);
        assert_eq!(top_key(" "), None);
        assert!(top_key("9") < top_key("10"));
        assert!(top_key("2024-12-31 23:59:59") < top_key("2025-01-01 00:00:00"));
    }
}
