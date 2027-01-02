//! The playlist selector's list: named folders, find as you type, deleted playlists.
//! foobar2000 has no folders. Nova keeps them in profile\nova\folders.txt, by the core's playlist GUIDs,
//! which survive renaming, reordering and a restart. The file is read at start and written on a change.

use crate::app::{App, Pop, PopKind, Popup};
use crate::gfx::utf16;
use crate::lang::tr;
use crate::palette::{fold, rank};
use crate::ui::with_app;
use crate::win::*;
use std::ffi::c_void;

pub struct Folder {
    pub name: String,
    pub open: bool,
    /// GUIDs as the core gives them.
    pub lists: Vec<String>,
}

#[derive(Default)]
pub struct Selector {
    pub folders: Vec<Folder>,
    /// What was typed while the selector is open.
    pub find: String,
    /// Recycler ids of playlists deleted in Nova since the start, and the GUID each had: a restored playlist
    /// gets a new one, and goes back into its folder.
    /// shortcut: one deleted outside Nova comes back outside the folders; watch on_playlists_removing if that matters
    gone: Vec<(u32, String)>,
}

/// What a row of the selector does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    None,
    Queue,
    Folder(usize),
    /// A playlist; true: indented under its folder.
    List(usize, bool),
    Deleted,
    New,
    /// Recycler id of a deleted playlist.
    Restore(u32),
}
pub type Rows = (Vec<(String, bool)>, Vec<Act>);

/// "+name" an open folder, "-name" a closed one, then a line per playlist GUID in it.
fn save(f: &[Folder]) -> String {
    let mut s = String::new();
    for f in f {
        s += &format!("{}{}\n", if f.open { '+' } else { '-' }, f.name);
        f.lists.iter().for_each(|g| s += &format!("{g}\n"));
    }
    s
}
fn load(text: &str) -> Vec<Folder> {
    let mut v: Vec<Folder> = Vec::new();
    for l in text.lines().map(str::trim_end).filter(|l| !l.is_empty()) {
        match (l.strip_prefix('+').or(l.strip_prefix('-')), v.last_mut()) {
            (Some(name), _) => v.push(Folder { name: name.to_string(), open: l.starts_with('+'), lists: Vec::new() }),
            (None, Some(f)) => f.lists.push(l.to_string()),
            _ => {}
        }
    }
    v
}

/// The names that hold every typed word, best match first.
fn find(names: &[String], text: &str) -> Vec<usize> {
    let words: Vec<String> = fold(text).split_whitespace().map(str::to_string).collect();
    let mut v: Vec<(u32, usize)> = names.iter().enumerate().filter_map(|(i, n)| rank(&fold(n), &words).map(|r| (r, i))).collect();
    v.sort_unstable();
    v.into_iter().map(|x| x.1).collect()
}

/// The nearest playlist before (-1) or after (+1) `i` in the same folder; `of[i]`: folder of playlist i.
fn neighbour(of: &[Option<usize>], i: usize, dir: isize) -> Option<usize> {
    let mine = of.get(i)?;
    if dir < 0 { (0..i).rev().find(|&j| of[j] == *mine) } else { (i + 1..of.len()).find(|&j| of[j] == *mine) }
}

impl App {
    pub fn folders_load(&mut self) {
        let text = crate::ui::nova_dir("folders.txt").and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        self.sel.folders = load(&String::from_utf8_lossy(&text));
    }
    fn folders_save(&self) {
        let Some(p) = crate::ui::nova_dir("folders.txt") else { return };
        let _ = p.parent().map(std::fs::create_dir_all);
        let _ = crate::npfile::write_atomic(&p, save(&self.sel.folders).as_bytes());
    }
    /// Folder of every playlist, in the core's order.
    fn folders_of(&self) -> Vec<Option<usize>> {
        let Some(p) = &self.pls else { return Vec::new() };
        let guids = if self.sel.folders.is_empty() { vec![None; p.count()] } else { p.guids() };
        guids.into_iter().map(|g| g.and_then(|g| self.sel.folders.iter().position(|f| f.lists.contains(&g)))).collect()
    }
    /// The playlist "Move up" (-1) or "Move down" (+1) swaps `i` with: its neighbour in the same folder.
    pub fn pl_neighbour(&self, i: usize, dir: isize) -> Option<usize> {
        neighbour(&self.folders_of(), i, dir)
    }

    /// Rows of the open selector: the queue, the folders, the playlists outside them, then the commands;
    /// or only the matches while something is typed.
    pub fn sel_rows(&self) -> Rows {
        let (mut items, mut acts) = (Vec::new(), Vec::new());
        let Some(p) = &self.pls else { return (items, acts) };
        let mut add = |label: String, on: bool, act: Act| {
            items.push((label, on));
            acts.push(act);
        };
        let names: Vec<String> = (0..p.count()).map(|i| p.name(i)).collect();
        let current = |i: usize| i == self.pl.playlist && !self.queue.open;
        let list = |i: usize| format!("{}{}\t{}", if self.pl.auto.get(i) == Some(&true) { "✦ " } else { "" }, names[i], p.item_count(i));
        if !self.sel.find.trim().is_empty() {
            let hits = find(&names, &self.sel.find);
            if hits.is_empty() {
                add(tr("No playlist matches").into(), false, Act::None);
            }
            hits.into_iter().for_each(|i| add(list(i), current(i), Act::List(i, false)));
            return (items, acts);
        }
        add(format!("{}\t{}", tr("Queue"), p.queue_count()), self.queue.open, Act::Queue);
        add(String::new(), false, Act::None);
        let of = self.folders_of();
        for (k, f) in self.sel.folders.iter().enumerate() {
            let inside: Vec<usize> = (0..of.len()).filter(|&i| of[i] == Some(k)).collect();
            // a closed folder stands for the current playlist in it
            add(format!("{}\t{}", f.name, inside.len()), !f.open && inside.iter().any(|&i| current(i)), Act::Folder(k));
            if f.open {
                inside.into_iter().for_each(|i| add(list(i), current(i), Act::List(i, true)));
            }
        }
        (0..of.len()).filter(|&i| of[i].is_none()).for_each(|i| add(list(i), current(i), Act::List(i, false)));
        add(String::new(), false, Act::None);
        add(format!("+  {}", tr("New playlist")), false, Act::New);
        let deleted = p.recycler().len();
        if deleted > 0 {
            add(format!("{}…\t{deleted}", tr("Deleted playlists")), false, Act::Deleted);
        }
        (items, acts)
    }
    /// The deleted playlists foobar2000 still keeps; a click restores one. Emptying is left to foobar2000.
    pub fn deleted_rows(&self) -> Rows {
        let v = self.pls.as_ref().map(|p| p.recycler()).unwrap_or_default();
        v.into_iter().map(|(id, name)| ((format!("{name}\t↺"), false), Act::Restore(id))).unzip()
    }
    /// The row that holds the playing playlist (or the closed folder it is in).
    pub fn sel_playing(&self, acts: &[Act]) -> Option<usize> {
        let pl = self.pls.as_ref().and_then(|p| p.playing_location())?.0;
        let of = self.folders_of().get(pl).copied().flatten();
        acts.iter().position(|a| matches!(a, Act::List(i, _) if *i == pl)).or_else(|| acts.iter().position(|a| matches!(a, Act::Folder(k) if Some(*k) == of)))
    }
    fn sel_open(&self) -> Option<&Pop> {
        self.pop.as_ref().filter(|p| p.kind == PopKind::Playlists)
    }
    /// Builds the open selector again in place: a folder was toggled, something was typed or playback moved on.
    pub fn sel_refresh(&mut self, top: bool) {
        let Some(scroll) = self.sel_open().map(|p| if top { 0.0 } else { p.scroll }) else { return };
        self.close_pop();
        self.open_pop(PopKind::Playlists);
        if let Some(p) = self.pop.as_mut() {
            p.scroll = scroll.min(p.max_scroll());
        }
    }
    fn sel_find(&mut self) {
        self.sel_refresh(true);
        // the best match is ready for Enter
        let hit = self.pop.as_ref().and_then(|p| p.acts.iter().position(|a| matches!(a, Act::List(..)))).filter(|_| !self.sel.find.trim().is_empty());
        self.hover = hit.map_or(crate::app::Hit::None, crate::app::Hit::PopItem);
    }
    /// A key while the selector is open. True: nobody else gets it, typed letters come through WM_CHAR.
    pub fn sel_key(&mut self, vk: u32, ctrl: bool, alt: bool) -> bool {
        // Ctrl+Alt is AltGr; arrows, Tab and Enter are focus_key's, function and media keys keep their meaning
        if self.sel_open().is_none() || ctrl != alt || matches!(vk, 0x09 | 0x0D | 0x26 | 0x28 | 0x70..=0x87 | 0xA6..=0xB7) {
            return false;
        }
        match vk {
            0x20 if self.sel.find.is_empty() => return false, // presses the focused row
            VK_ESCAPE if self.sel.find.is_empty() => self.close_pop(),
            VK_ESCAPE => {
                self.sel.find.clear();
                self.sel_find();
            }
            0x08 if self.sel.find.pop().is_some() => self.sel_find(),
            _ => {}
        }
        true
    }
    pub fn sel_char(&mut self, c: char) -> bool {
        if self.sel_open().is_none() {
            return false;
        }
        if !c.is_control() && self.sel.find.len() < 100 {
            self.sel.find.push(c);
            self.sel_find();
        }
        true
    }
    /// A click (or Enter) on row `act` of the selector or of the deleted playlists.
    pub fn sel_pick(&mut self, act: Act) {
        match act {
            Act::None => return,
            Act::Folder(k) => {
                if let Some(f) = self.sel.folders.get_mut(k) {
                    f.open = !f.open;
                    self.folders_save();
                }
                return self.sel_refresh(false);
            }
            Act::Deleted => {
                self.close_pop();
                return self.open_pop(PopKind::Deleted);
            }
            _ => self.close_pop(),
        }
        self.queue_show(act == Act::Queue);
        match (act, &self.pls) {
            (Act::List(i, _), Some(p)) if i < p.count() => p.set_active(i),
            (Act::New, _) => self.pl_new(),
            (Act::Restore(id), Some(p)) => {
                let before = p.guids();
                if p.recycler_restore(id) {
                    let now = p.guids();
                    if let Some(i) = now.iter().position(|g| !before.contains(g)) {
                        p.set_active(i);
                        let old = self.sel.gone.iter().find(|g| g.0 == id).map(|g| g.1.clone());
                        let mut slots = self.sel.folders.iter_mut().flat_map(|f| &mut f.lists);
                        if let (Some(slot), Some(new)) = (slots.find(|g| Some(&**g) == old.as_ref()), &now[i]) {
                            *slot = new.clone();
                            self.folders_save();
                        }
                    }
                }
                self.pl_changed();
            }
            _ => {}
        }
    }

    /// Remembers the GUID of a playlist just deleted; `before`: the recycler's ids from before.
    pub fn sel_deleted(&mut self, guid: Option<String>, before: &[(u32, String)]) {
        let new = self.pls.as_ref().and_then(|p| p.recycler().into_iter().find(|r| !before.contains(r)));
        if let (Some(g), Some((id, _))) = (guid, new) {
            self.sel.gone.push((id, g));
        }
    }
    /// Puts the playlist `guid` into folder `to`, or into none.
    fn folder_put(&mut self, guid: &str, to: Option<usize>) {
        self.sel.folders.iter_mut().for_each(|f| f.lists.retain(|g| g != guid));
        if let Some(f) = to.and_then(|k| self.sel.folders.get_mut(k)) {
            f.lists.push(guid.to_string());
        }
        self.folders_save();
    }
    /// The folder called `name`, made when there is none.
    fn folder_named(&mut self, name: &str) -> usize {
        let f = &mut self.sel.folders;
        f.iter().position(|f| f.name == name).unwrap_or_else(|| {
            f.push(Folder { name: name.to_string(), open: true, lists: Vec::new() });
            f.len() - 1
        })
    }
}

unsafe fn item(m: *mut c_void, id: usize, label: &str, checked: bool) {
    let l = utf16(&format!("{}\0", label.replace('&', "&&")));
    AppendMenuW(m, MF_STRING | if checked { MF_CHECKED } else { 0 }, id, l.as_ptr());
}
/// Asks for a folder name; None: cancelled or left empty.
fn ask(h: HWND, title: &str, old: &str) -> Option<String> {
    let v = crate::dialog::prompt(h, tr(title), &[(tr("Name"), old)], "", tr("OK"))?;
    Some(v[0].replace(['\t', '\r', '\n', '\0'], " ").trim().to_string()).filter(|n| !n.is_empty())
}

/// Menu ids of the "Move to folder" submenu; FOLDER0 + n: folder n.
const NEW: usize = 100;
const NONE: usize = 101;
const FOLDER0: usize = 200;

/// The "Move to folder" submenu for playlist `guid`.
pub unsafe fn submenu(guid: &str) -> *mut c_void {
    let m = CreatePopupMenu();
    let (names, cur) = with_app(|a| {
        let f = &a.sel.folders;
        (f.iter().map(|f| f.name.clone()).collect::<Vec<_>>(), f.iter().position(|f| f.lists.iter().any(|g| g == guid)))
    })
    .unwrap_or_default();
    for (k, n) in names.iter().enumerate() {
        item(m, FOLDER0 + k, n, cur == Some(k));
    }
    if !names.is_empty() {
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
    }
    item(m, NEW, &format!("{}…", tr("New folder")), false);
    item(m, NONE, tr("No folder"), cur.is_none());
    m
}
/// The submenu's answer. Runs a dialog: call with the app NOT borrowed. False: not one of its ids.
pub fn submenu_pick(h: HWND, id: usize, guid: &str) -> bool {
    match id {
        NEW => {
            if let Some(name) = ask(h, "New folder", "") {
                with_app(|a| {
                    let k = a.folder_named(&name);
                    a.folder_put(guid, Some(k));
                });
            }
        }
        NONE => {
            with_app(|a| a.folder_put(guid, None));
        }
        FOLDER0.. => {
            with_app(|a| a.folder_put(guid, Some(id - FOLDER0)));
        }
        _ => return false,
    }
    true
}
/// Right-click on folder `k`.
pub unsafe fn menu(h: HWND, x: i32, y: i32, k: usize) {
    let Some(name) = with_app(|a| a.sel.folders.get(k).map(|f| f.name.clone())).flatten() else { return };
    let m = CreatePopupMenu();
    item(m, 1, &format!("{}…", tr("Rename folder")), false);
    item(m, 2, tr("Remove folder (its playlists stay)"), false);
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null());
    DestroyMenu(m);
    let new = if id == 1 { ask(h, "Rename folder", &name) } else { None };
    with_app(|a| {
        match (id, new) {
            (1, Some(n)) => a.sel.folders[k].name = n,
            (2, _) => drop(a.sel.folders.remove(k)),
            _ => return,
        }
        a.folders_save();
    });
}
/// Popup for a right-click on selector row `act`; `n`: how many playlists there are.
pub fn popup(act: Act, x: i32, y: i32, n: usize) -> Option<Popup> {
    match act {
        Act::List(i, _) if i < n => Some(Popup::TabMenu(x, y, i)),
        Act::Folder(k) => Some(Popup::FolderMenu(x, y, k)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_file_round_trip() {
        let f = |name: &str, open, lists: &[&str]| Folder { name: name.into(), open, lists: lists.iter().map(|s| s.to_string()).collect() };
        let v = vec![f("Jazz & Çay", true, &["0a", "1b"]), f("-old", false, &[]), f("+ plus", false, &["2c"])];
        let text = save(&v);
        let back = load(&text.replace('\n', "\r\n")); // edited in Notepad
        assert_eq!(back.len(), 3);
        for (a, b) in v.iter().zip(&back) {
            assert_eq!((&a.name, a.open, &a.lists), (&b.name, b.open, &b.lists));
        }
        assert!(load("").is_empty() && load("0a\n1b\n").is_empty()); // playlists before any folder
    }

    #[test]
    fn typing_finds_playlists() {
        let names: Vec<String> = ["Old rock", "Müzik", "Rock 90s", "Hard-rock", "Jazz"].iter().map(|s| s.to_string()).collect();
        assert_eq!(find(&names, "rock"), [2, 0, 3]); // the start of the name first, then list order
        assert_eq!(find(&names, "MUZ"), [1]);
        assert_eq!(find(&names, "rock old"), [0]);
        assert!(find(&names, "xyz").is_empty());
    }

    #[test]
    fn moving_stays_in_the_folder() {
        let of = [None, Some(0), None, Some(0), Some(1)];
        assert_eq!((neighbour(&of, 2, -1), neighbour(&of, 2, 1)), (Some(0), None));
        assert_eq!((neighbour(&of, 1, -1), neighbour(&of, 1, 1)), (None, Some(3)));
        assert_eq!(neighbour(&of, 9, 1), None);
    }
}
