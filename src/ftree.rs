//! The folder tree of the Library's Folders tab. It is built once per library change from the tracks' paths
//! and kept beside the other tabs' lists; painting only walks the rows on screen. Row `i` of the tree is
//! `lib.groups[i]` (name, depth, albums, track count) plus `Tree::nodes[i]` (path, tracks, open or closed).

use crate::app::App;
use crate::fb::{self, Ptr};
use crate::find::Words;
use crate::gfx::Rect;
use crate::lang::tr;
use crate::library::{GroupRow, LibTab};
use crate::palette::fold;
use std::collections::HashSet;

/// (album, track) in `lib.albums`.
type At = (u32, u32);

pub struct Node {
    pub path: String,
    /// Its tracks and those of all folders in it: this part of `Tree::order`.
    first: usize,
    end: usize,
    parent: Option<usize>,
    open: bool,
    /// The search leaves it on screen.
    show: bool,
}

#[derive(Default)]
pub struct Tree {
    nodes: Vec<Node>,
    /// Every track in path order; the files of a folder come before the folders in it.
    order: Vec<At>,
    /// The rows while another tab uses `lib.groups`.
    rows: Vec<GroupRow>,
    /// Open folders by lower-case path, kept while foobar2000 runs. None: the tree was never shown.
    open: Option<HashSet<String>>,
    /// A search decides what is open; what the user opened comes back when it is cleared.
    searching: bool,
    /// First folder the search found.
    found: Option<usize>,
}

/// The folder and the file name of a track; None for an address (radio). A track in an archive belongs to
/// the folder of the archive: C:\a\b.zip|c.mp3 or unpack://zip|12|file://C:\a\b.zip|c.mp3
fn split(path: &str) -> Option<(&str, &str)> {
    let file = match path.split_once("://") {
        None => path.split('|').next()?,
        Some((_, rest)) => rest.split_once("file://")?.1.rsplit_once('|')?.0,
    };
    file.rsplit_once(['\\', '/']).filter(|d| !d.0.is_empty())
}
/// Where each part of a folder's path ends; \\server\share is one part.
fn ends(dir: &str) -> Vec<usize> {
    let from = dir.strip_prefix("\\\\").map_or(0, |d| d.find('\\').map_or(dir.len(), |i| i + 3));
    dir.match_indices(['\\', '/']).map(|m| m.0).filter(|&i| i >= from).chain([dir.len()]).collect()
}

/// Text that sorts as people count: "disc 2" before "disc 10". Every number becomes its length, its digits without
/// leading zeros and how many zeros that left out, so two different names never turn into the same text.
fn natural(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    let mut rest = s;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        let n = &rest[at..];
        let n = &n[..n.find(|c: char| !c.is_ascii_digit()).unwrap_or(n.len())];
        let digits = n.trim_start_matches('0');
        o.push_str(&rest[..at]);
        o.push(char::from(b'0' + digits.len().min(70) as u8));
        o.push_str(digits);
        o.push(char::from(b'0' + (n.len() - digits.len()).min(70) as u8));
        rest = &rest[at + n.len()..];
    }
    o + rest
}

/// Nodes in path order, each followed by the folders in it, with their rows; folders that only hold one
/// other folder are joined with it ("Music\FLAC"). `tracks`: place, path and subsong of every track.
fn build(tracks: impl Iterator<Item = (At, String, u32)>) -> (Vec<Node>, Vec<At>, Vec<GroupRow>) {
    struct Raw {
        path: String,
        parent: Option<usize>,
        /// Number of path parts above it.
        level: usize,
        first: usize,
        end: usize,
        own: bool,
        kids: u32,
    }
    // \0 before the file and \1 between folders sort before every letter
    let mut v: Vec<(String, u32, At, String)> = tracks
        .filter_map(|(at, mut path, sub)| {
            let (dir, file) = split(&path)?;
            let key = format!("{}\0{}", natural(&dir.to_lowercase()).replace(['\\', '/'], "\u{1}"), natural(&file.to_lowercase()));
            let (at0, len) = (dir.as_ptr() as usize - path.as_ptr() as usize, dir.len());
            path.truncate(at0 + len);
            path.drain(..at0);
            Some((key, sub, at, path))
        })
        .collect();
    v.sort_unstable_by(|a, b| (&a.0, a.1, a.2).cmp(&(&b.0, b.1, b.2)));

    let mut raw: Vec<Raw> = Vec::new();
    let mut stack: Vec<usize> = Vec::new(); // the current folder and those above it
    let mut prev: Option<&str> = None;
    for (i, (key, _, _, dir)) in v.iter().enumerate() {
        let low = key.split('\0').next().unwrap_or("");
        if prev == Some(low) {
            continue;
        }
        let same = prev.map_or(0, |p| p.split('\u{1}').zip(low.split('\u{1}')).take_while(|(a, b)| a == b).count());
        let same = same.saturating_sub(if dir.starts_with("\\\\") { 3 } else { 0 }).min(stack.len()); // "", "", server
        for k in stack.drain(same..) {
            raw[k].end = i;
        }
        for &e in &ends(dir)[same..] {
            let parent = stack.last().copied();
            if let Some(p) = parent {
                raw[p].kids += 1;
            }
            stack.push(raw.len());
            raw.push(Raw { path: dir[..e].to_string(), parent, level: stack.len() - 1, first: i, end: v.len(), own: false, kids: 0 });
        }
        if let Some(&k) = stack.last() {
            raw[k].own = true;
        }
        prev = Some(low);
    }

    let (mut nodes, mut rows): (Vec<Node>, Vec<GroupRow>) = Default::default();
    let mut up: Vec<(usize, Option<usize>, Option<usize>)> = Vec::new(); // per raw folder: the path part its name starts at, parent node, own node
    for r in &raw {
        let (name, parent) = match r.parent.map(|p| (&raw[p], up[p])) {
            Some((_, (name, parent, None))) => (name, parent), // joined with the folder above it
            Some((p, (_, _, node))) => (p.level + 1, node),
            None => (0, None),
        };
        if r.kids == 1 && !r.own {
            up.push((name, parent, None));
            continue;
        }
        up.push((name, parent, Some(nodes.len())));
        let mut albums: Vec<u32> = v[r.first..r.end].iter().map(|t| t.2 .0).collect();
        albums.sort_unstable();
        albums.dedup();
        let depth = parent.map_or(0, |p| rows[p].depth.saturating_add(1).min(250));
        let from = name.checked_sub(1).map_or(0, |k| ends(&r.path)[k] + 1);
        rows.push(GroupRow { key: r.path.to_lowercase(), name: r.path[from..].to_string(), depth, albums, tracks: (r.end - r.first) as u32 });
        nodes.push(Node { path: r.path.clone(), first: r.first, end: r.end, parent, open: false, show: true });
    }
    (nodes, v.into_iter().map(|t| t.2).collect(), rows)
}

impl Tree {
    /// The albums changed: the next look at the tab builds the tree again.
    pub fn clear(&mut self) {
        (self.nodes, self.order, self.rows) = Default::default();
    }
    /// Takes the rows back when another tab needs `lib.groups`.
    pub fn put_away(&mut self, rows: Vec<GroupRow>) {
        self.rows = rows;
    }
    /// Open folders and visible rows for the search text (none: what the user opened).
    fn filter(&mut self, rows: &[GroupRow], find: &Words) {
        self.searching = !find.is_empty();
        self.found = None;
        if !self.searching {
            let first = rows.iter().position(|r| r.depth == 0).filter(|_| rows.iter().filter(|r| r.depth == 0).count() == 1);
            // a single drive or music folder starts open: one closed row says nothing
            if self.open.is_none() && !rows.is_empty() {
                self.open = Some(first.map(|i| rows[i].key.clone()).into_iter().collect());
            }
            for (n, r) in self.nodes.iter_mut().zip(rows) {
                n.show = true;
                n.open = self.open.as_ref().is_some_and(|o| o.contains(&r.key));
            }
            return;
        }
        // words may be spread over the path ("air safari"), one of them has to be in the folder's own name
        let mut hit: Vec<bool> = self.nodes.iter().zip(rows).map(|(n, r)| find.any(&fold(&r.name)) && find.hit(&fold(&n.path))).collect();
        if !hit.contains(&true) {
            hit = rows.iter().map(|r| find.near(&fold(&r.name))).collect();
        }
        self.found = hit.iter().position(|h| *h);
        for i in 0..self.nodes.len() {
            // everything in a found folder can be opened
            self.nodes[i].show = hit[i] || self.nodes[i].parent.is_some_and(|p| self.nodes[p].show);
            self.nodes[i].open = false;
        }
        for i in (0..self.nodes.len()).rev() {
            if let Some(p) = self.nodes[i].parent.filter(|_| hit[i] || self.nodes[i].open) {
                (self.nodes[p].show, self.nodes[p].open) = (true, true);
            }
        }
    }
    /// The rows to draw.
    fn visible(&self, rows: &[GroupRow]) -> Vec<usize> {
        let mut closed = u8::MAX; // deeper rows are in a closed folder
        let mut out = Vec::new();
        for (i, (n, r)) in self.nodes.iter().zip(rows).enumerate() {
            if r.depth > closed || !n.show {
                continue;
            }
            closed = if n.open { u8::MAX } else { r.depth };
            out.push(i);
        }
        out
    }
    fn set_open(&mut self, i: usize, key: &str, on: bool) {
        self.nodes[i].open = on;
        if let (false, Some(o)) = (self.searching, &mut self.open) {
            if on {
                o.insert(key.to_string());
            } else {
                o.remove(key);
            }
        }
    }
    /// The address of folder `i` for Explorer.
    pub fn explorer_path(&self, i: usize) -> Option<String> {
        self.nodes.get(i).map(|n| format!("{}\\", n.path)) // "C:" alone is the current folder of that drive
    }
}

impl App {
    /// The folder tree is on screen.
    pub fn lib_tree(&self) -> bool {
        self.lib.tab == LibTab::Folders && self.lib_group_list()
    }
    /// The rows of the Folders tab.
    pub fn tree_rows(&mut self) -> Vec<GroupRow> {
        if self.lib.tree.rows.is_empty() {
            let albums = self.lib.albums[..self.lib.real].iter().enumerate();
            let tracks = albums.flat_map(|(ai, a)| a.tracks.iter().enumerate().map(move |(ti, t)| ((ai as u32, ti as u32), &t.1)));
            let paths = tracks.filter_map(|(at, h)| {
                let (p, sub) = fb::track_file(h)?;
                Some((at, p.strip_prefix("file://").map(str::to_string).unwrap_or(p), sub))
            });
            (self.lib.tree.nodes, self.lib.tree.order, self.lib.tree.rows) = build(paths);
        }
        std::mem::take(&mut self.lib.tree.rows)
    }
    pub fn tree_filter(&mut self, find: &Words) -> Vec<usize> {
        self.lib.tree.filter(&self.lib.groups, find);
        self.lib.tree.visible(&self.lib.groups)
    }
    pub fn tree_handles(&self, g: usize) -> Vec<Ptr> {
        let t = &self.lib.tree;
        let Some(n) = t.nodes.get(g) else { return Vec::new() };
        let track = |&(a, i): &At| self.lib.albums.get(a as usize)?.tracks.get(i as usize).map(|t| t.1.clone());
        t.order[n.first..n.end].iter().filter_map(track).collect()
    }
    fn tree_kids(&self, g: usize) -> bool {
        matches!((self.lib.groups.get(g), self.lib.groups.get(g + 1)), (Some(a), Some(b)) if b.depth > a.depth)
    }
    /// None: no folders in it; else whether it is open.
    pub fn tree_state(&self, g: usize) -> Option<bool> {
        self.lib.tree.nodes.get(g).filter(|_| self.tree_kids(g)).map(|n| n.open)
    }
    /// Left edge of the name of folder `g` in row `r`; the chevron is in the 20 before it.
    pub fn tree_name_x(&self, r: Rect, g: usize) -> f32 {
        let depth = self.lib.groups.get(g).map_or(0, |g| g.depth);
        r.l + 28.0 + (depth as f32 * 18.0).min(r.w() * 0.4)
    }
    /// A click at `x` on row `vi`: true when it was on the chevron.
    pub fn tree_click(&mut self, vi: usize, x: f32) -> bool {
        if !self.lib_tree() {
            return false;
        }
        let Some(&g) = self.lib.gvisible.get(vi) else { return false };
        let name = self.tree_name_x(self.group_row_rect(vi), g);
        let on = self.tree_state(g).filter(|_| (name - 26.0..name - 1.0).contains(&x));
        if let Some(open) = on {
            self.lib.sel = Some(vi);
            self.tree_open(g, !open);
        }
        on.is_some()
    }
    /// Opens or closes folder `g`; the rows above it stay where they are.
    fn tree_open(&mut self, g: usize, on: bool) {
        self.lib.tree.set_open(g, &self.lib.groups[g].key, on);
        self.lib.gvisible = self.lib.tree.visible(&self.lib.groups);
        self.clamp_scroll();
        self.invalidate(self.main());
        self.acc_notify(crate::a11y::EVENT_STATE, crate::a11y::CHILD_ROW);
    }
    /// Left closes the selected folder or goes to the one above, Right opens it or goes to the first one in it.
    pub fn tree_key(&mut self, right: bool) -> bool {
        let Some((vi, &g)) = self.lib.sel.and_then(|vi| Some((vi, self.lib.gvisible.get(vi)?))) else { return false };
        match (self.tree_state(g), right) {
            (Some(open), _) if open != right => self.tree_open(g, right),
            (Some(_), true) => self.lib.sel = Some((vi + 1).min(self.lib.gvisible.len() - 1)),
            (None, true) => {}
            _ => {
                let parent = self.lib.tree.nodes[g].parent;
                self.lib.sel = self.lib.gvisible.iter().position(|&x| Some(x) == parent).or(Some(vi));
            }
        }
        self.lib_show_sel();
        true
    }
    /// Opens the folders above `g`, so that it is on screen when the user comes back to the tree.
    pub fn tree_reveal(&mut self, g: usize) {
        self.lib.tree.searching = false;
        let mut at = self.lib.tree.nodes.get(g).and_then(|n| n.parent);
        while let Some(p) = at {
            self.lib.tree.set_open(p, &self.lib.groups[p].key, true);
            at = self.lib.tree.nodes[p].parent;
        }
    }
    /// Enter in the search box: plays the first folder found.
    pub fn tree_play_found(&mut self) {
        if let Some(g) = self.lib.tree.found {
            self.play_tracks(&self.tree_handles(g), 0);
        }
    }
    /// What a screen reader says for the selected folder: name, level, open (None: nothing in it to open).
    pub fn tree_acc(&self) -> Option<(String, u8, Option<bool>, Rect)> {
        let vi = self.lib.sel?;
        let g = *self.lib.gvisible.get(vi)?;
        let row = self.lib.groups.get(g)?;
        let name = format!("{}, {}", row.name, tr("{n} tracks").replace("{n}", &row.tracks.to_string()));
        Some((name, row.depth, self.tree_state(g), self.group_row_rect(vi)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(paths: &[&str]) -> (Tree, Vec<GroupRow>) {
        let (nodes, order, rows) = build(paths.iter().enumerate().map(|(i, p)| ((i as u32 / 2, i as u32), p.to_string(), 0)));
        (Tree { nodes, order, ..Default::default() }, rows)
    }
    fn shown(t: &Tree, rows: &[GroupRow]) -> Vec<(String, u8, u32)> {
        t.visible(rows).iter().map(|&i| (rows[i].name.clone(), rows[i].depth, rows[i].tracks)).collect()
    }

    const LIB: [&str; 10] = [
        "D:\\Music\\FLAC\\Air\\Moon Safari\\02.flac",
        "D:\\Music\\FLAC\\air\\Moon Safari\\01.flac",
        "D:\\Music\\FLAC\\Air\\Talkie Walkie\\01.flac",
        "D:\\Music\\FLAC\\Air\\z.flac",
        "D:\\Music\\FLAC\\Air 2\\a.flac",
        "http://radio.example/stream.mp3",
        "\\\\nas\\music\\Zero 7\\01.flac",
        "\\\\nas\\Old\\x.mp3",
        "D:\\Music\\FLAC\\Air\\b.zip|in\\d.mp3",
        "unpack://zip|25|file://D:\\Music\\FLAC\\Air\\b.zip|in\\c.mp3",
    ];

    #[test]
    fn numbers_in_counting_order() {
        let mut v = ["disc 10", "disc 2", "disc", "disc 02", "disc 1b", "disc 1"];
        v.sort_by_key(|s| natural(s));
        assert_eq!(v, ["disc", "disc 1", "disc 1b", "disc 2", "disc 02", "disc 10"]);
        assert_ne!(natural("0"), natural("00"));
    }
    #[test]
    fn nests_joins_and_orders() {
        let (mut t, rows) = tree(&LIB);
        t.filter(&rows, &Words::new(""));
        let all: Vec<(&str, u8, u32)> = rows.iter().map(|r| (r.name.as_str(), r.depth, r.tracks)).collect();
        assert_eq!(all, [("\\\\nas\\music\\Zero 7", 0, 1), ("\\\\nas\\Old", 0, 1), ("D:\\Music\\FLAC", 0, 7), ("Air", 1, 6), ("Moon Safari", 2, 2), ("Talkie Walkie", 2, 1), ("Air 2", 1, 1)]);
        // no radio address; a folder's own files first, then the folders in it
        assert_eq!(t.order.iter().map(|a| a.1).collect::<Vec<_>>(), [6, 7, 8, 9, 3, 1, 0, 2, 4]);
        assert_eq!(rows[3].albums, [0, 1, 4]);
        assert_eq!(t.explorer_path(3).as_deref(), Some("D:\\Music\\FLAC\\Air\\"));
        assert_eq!(shown(&t, &rows).len(), 3); // several roots start closed
        t.set_open(2, &rows[2].key, true);
        t.filter(&rows, &Words::new("")); // remembered
        assert_eq!(shown(&t, &rows).iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["\\\\nas\\music\\Zero 7", "\\\\nas\\Old", "D:\\Music\\FLAC", "Air", "Air 2"]);
        // one root starts open; one folder is one row; a root can hold files itself
        let (mut t, rows) = tree(&["C:\\a.mp3", "C:\\x\\y\\b.mp3"]);
        t.filter(&rows, &Words::new(""));
        assert_eq!(shown(&t, &rows), [("C:".to_string(), 0, 2), ("x\\y".to_string(), 1, 1)]);
        assert_eq!(tree(&["a.mp3", "https://x/y"]).1.len(), 0);
    }

    #[test]
    fn search_opens_the_branches() {
        let (mut t, rows) = tree(&LIB);
        t.filter(&rows, &Words::new(""));
        let names = |t: &Tree| shown(t, &rows).into_iter().map(|r| r.0).collect::<Vec<_>>();
        t.filter(&rows, &Words::new("walkie"));
        assert_eq!(names(&t), ["D:\\Music\\FLAC", "Air", "Talkie Walkie"]);
        t.filter(&rows, &Words::new("air safari"));
        assert_eq!((names(&t), t.found), (["D:\\Music\\FLAC", "Air", "Moon Safari"].map(String::from).to_vec(), Some(4)));
        t.filter(&rows, &Words::new("air"));
        assert_eq!(names(&t), ["D:\\Music\\FLAC", "Air", "Air 2"]);
        t.set_open(3, &rows[3].key, true); // only for this search
        assert_eq!(names(&t).len(), 5);
        t.filter(&rows, &Words::new("nothing here"));
        assert!(names(&t).is_empty());
        t.filter(&rows, &Words::new(""));
        assert_eq!(names(&t).len(), 3);
    }

    #[test]
    fn large_library() {
        let paths: Vec<((u32, u32), String, u32)> = (0..50_000u32)
            .map(|i| {
                let d = i.wrapping_mul(7919) % 5000;
                ((d, i), format!("E:\\Müzik\\Collection {}\\Artist {}\\{} Album number {d}\\{i:05} A track with a usual name.flac", d % 7, d % 500, 1960 + d % 60), 0)
            })
            .collect();
        let at = std::time::Instant::now();
        let (nodes, order, rows) = build(paths.into_iter());
        let built = at.elapsed();
        assert_eq!((order.len(), rows[0].tracks, rows.iter().filter(|r| r.albums.len() == 1).count() >= 5000), (50_000, 50_000, true));
        let mut t = Tree { nodes, order, ..Default::default() };
        let at = std::time::Instant::now();
        t.filter(&rows, &Words::new("album 4999"));
        let n = t.visible(&rows).len();
        println!("{} folders built in {built:?}, search {:?}", rows.len(), at.elapsed());
        assert!(n >= 4 && built.as_secs() < 5);
    }
}
