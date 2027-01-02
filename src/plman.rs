//! Playlist management: delete, rename (inline edit on the tab), duplicate, move, sort, undo/redo.
//! Every change goes through foobar2000's playlist_manager, so other components see it at once.

use crate::app::App;
use crate::fb::{Bits, BitsKind};
use crate::gfx::utf16;
use crate::win::*;
use std::sync::atomic::{AtomicIsize, Ordering};

/// Posted to the main window when the inline rename edit ends; wParam 1 = commit, 0 = cancel,
/// lParam = the edit, so a message from an edit that is already gone cannot close the next one.
pub const WM_RENAME_DONE: u32 = 0x8000 + 7;
static EDIT_PROC: AtomicIsize = AtomicIsize::new(0);

/// Sort choices for the tab menu: (label, title format).
pub const SORTS: [(&str, &str); 6] = [
    ("Artist / album / track", "%album artist% - %date% - %album% - %discnumber% - %tracknumber%"),
    ("Title", "%title%"),
    ("Album", "%album% - %discnumber% - %tracknumber%"),
    ("Year", "%date% - %album artist% - %album% - %tracknumber%"),
    ("File path", "%path%"),
    ("Shuffle", "$rand()"),
];

impl App {
    pub fn pl_name(&self, i: usize) -> (String, usize) {
        self.pls.as_ref().map_or((String::new(), 0), |p| (p.name(i), p.item_count(i)))
    }

    pub fn pl_new(&mut self) {
        if let Some(p) = &self.pls {
            let i = p.create(crate::lang::tr("New playlist"));
            p.set_active(i);
        }
        self.pl_changed();
    }

    /// Playlists were added, removed or moved: only the active one reports changes by callback.
    pub(crate) fn pl_changed(&mut self) {
        self.pl.dirty = true;
        self.invalidate(self.main());
    }

    /// Deletes playlist `i` if it is still the one called `name` (the list can change while the
    /// confirmation box is open).
    pub fn pl_delete(&mut self, i: usize, name: &str) {
        if let Some(p) = &self.pls {
            if i < p.count() && p.name(i) == name {
                let (guid, before) = (p.guids().into_iter().nth(i).flatten(), p.recycler());
                p.remove_playlists(&Bits::new(BitsKind::One(i)));
                // foobar leaves no active playlist after removing the active one; pick its neighbour
                let n = p.count();
                if n > 0 {
                    p.set_active(i.min(n - 1));
                }
                self.sel_deleted(guid, &before);
            }
        }
        self.pl_changed();
    }

    pub fn pl_duplicate(&mut self, i: usize) {
        let Some(p) = &self.pls else { return };
        if i >= p.count() {
            return;
        }
        let name = p.name(i);
        let items: Vec<_> = p.items(i).into_iter().map(|r| r.handle).collect();
        let n = p.create(&crate::lang::tr("{name} (copy)").replace("{name}", &name));
        p.insert(n, 0, &items);
        p.set_active(n);
        self.pl_changed();
    }

    /// Moves playlist `i` one place up (-1) or down (+1) among the playlists of its folder.
    pub fn pl_move(&mut self, i: usize, dir: isize) {
        let (Some(p), Some(j)) = (&self.pls, self.pl_neighbour(i, dir)) else { return };
        let mut order: Vec<usize> = (0..p.count()).collect();
        order.swap(i, j);
        p.reorder(&order);
        self.pl_changed();
    }

    pub fn pl_sort(&mut self, i: usize, pattern: &str) {
        if let Some(p) = &self.pls {
            p.undo_backup(i);
            p.sort_by_format(i, pattern, false);
        }
    }

    /// Undo/redo act on the active playlist; a tab menu targets its own tab, so make it active first.
    pub fn pl_set_active_for_undo(&mut self, i: usize) {
        if let Some(p) = &self.pls {
            p.set_active(i);
        }
        self.pl.playlist = i;
    }

    pub fn pl_undo(&mut self, redo: bool) -> bool {
        let pl = self.pl.playlist;
        let Some(p) = &self.pls else { return false };
        if redo { p.redo(pl) } else { p.undo(pl) }
    }

    /// Opens an edit box over the tab; Enter or leaving it commits, Esc cancels.
    pub fn pl_start_rename(&mut self, i: usize) {
        self.pl_end_rename(true, std::ptr::null_mut());
        // only the current playlist has a place on screen; another one is renamed there too
        let Some(r) = [i, self.pl.playlist].iter().filter_map(|&t| self.pl.tabs.get(t)).map(|t| t.1).find(|r| r.w() > 0.0) else { return };
        let name = self.pls.as_ref().map(|p| p.name(i)).unwrap_or_default();
        let s = self.g.scale();
        unsafe {
            let cls = utf16("EDIT\0");
            let text = utf16(&format!("{name}\0"));
            let w = (r.w().max(160.0) * s) as i32;
            let e = CreateWindowExW(
                0, cls.as_ptr(), text.as_ptr(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL,
                (r.l * s) as i32, ((r.cy() - 11.0) * s) as i32, w, (22.0 * s) as i32,
                self.hwnd, std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null_mut(),
            );
            if e.is_null() {
                return;
            }
            SendMessageW(e, WM_SETFONT, self.edit_font_handle() as usize, 1);
            let old = SetWindowLongPtrW(e, GWLP_WNDPROC, rename_proc as *const () as isize);
            EDIT_PROC.store(old, Ordering::Release);
            SendMessageW(e, EM_SETSEL, 0, -1);
            SetFocus(e);
            self.rename = Some((i, e, name));
        }
    }

    /// `from`: the edit that asked (null: whichever is open).
    pub fn pl_end_rename(&mut self, commit: bool, from: HWND) {
        if !from.is_null() && self.rename.as_ref().is_some_and(|r| r.1 != from) {
            return;
        }
        let Some((i, e, old)) = self.rename.take() else { return };
        unsafe {
            if commit {
                let mut buf = [0u16; 256];
                let n = GetWindowTextW(e, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                let name = String::from_utf16_lossy(&buf[..n]);
                let name = name.trim();
                if let (Some(p), false) = (&self.pls, name.is_empty()) {
                    // the playlist can have moved or gone while the box was open
                    if name != old && i < p.count() && p.name(i) == old {
                        p.rename(i, name);
                    }
                }
            }
            let focused = GetFocus() == e;
            DestroyWindow(e);
            if focused {
                SetFocus(self.hwnd); // not when the user clicked into another box
            }
        }
        self.pl_changed();
    }
}

unsafe extern "system" fn rename_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let parent = GetParent(h);
    match msg {
        WM_KEYDOWN if wp == 0x0D || wp == VK_ESCAPE as usize => {
            PostMessageW(parent, WM_RENAME_DONE, (wp == 0x0D) as usize, h as isize);
            return 0;
        }
        WM_CHAR if wp == 0x0D || wp == 0x1B => return 0, // no beep
        WM_KILLFOCUS => {
            PostMessageW(parent, WM_RENAME_DONE, 1, h as isize);
        }
        _ => {}
    }
    CallWindowProcW(EDIT_PROC.load(Ordering::Acquire), h, msg, wp, lp)
}
