//! Right-click shortcuts: the settings of the thing under the mouse, without opening Settings. Every entry runs
//! the same code as its switch there (App::settings_act).

use crate::app::{App, Mode};
use crate::gfx::utf16;
use crate::lang::tr;
use crate::settings::{Act, Key, Pick, SEC_APPEARANCE, SEC_DESIGNER};
use crate::win::*;
use std::ptr::null;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    /// TV mode, in either window.
    Tv,
    /// The Visuals view.
    Visual,
    /// The bars in the bottom bar.
    Bars,
    /// The now-playing cover and the theme button.
    Look,
    /// Free space in the library.
    Library,
}

#[derive(Clone, PartialEq, Debug)]
enum Do {
    Set(Act),
    Visual(u32),
    TvMode,
    Translation,
    FindCover,
    Page(usize),
}

enum Entry {
    Line,
    Item(String, bool, Do),
    /// The entries up to the next Line go into a submenu with this name.
    Sub(&'static str),
}

impl App {
    fn quick_entries(&self, what: What) -> Vec<Entry> {
        use Entry::*;
        let item = |label: &str, on: bool, d: Do| Item(tr(label).to_string(), on, d);
        let pick = |p: Pick, all: &[(u32, &str)]| -> Vec<Entry> { all.iter().map(|&(v, l)| item(l, self.pick_value(p) == v, Do::Set(Act::Pick(p, v)))).collect() };
        let toggle = |k: Key, label: &str| item(label, self.toggle_value(k), Do::Set(Act::Toggle(k)));
        let tv_on = self.mode == Mode::Tv || self.tvwin.is_some();
        let tv = || item("TV mode (F11)", tv_on, Do::TvMode);
        let mut page = SEC_APPEARANCE;
        let mut out = Vec::new();
        match what {
            What::Tv => {
                out.extend(pick(Pick::TvBack, &crate::tv::BACKS));
                out.extend([Line, toggle(Key::TvVinyl, "Record in TV mode"), item("Show translated lines", self.lyrics_trans, Do::Translation)]);
                let screens = crate::tvwin::screens();
                if screens.len() > 1 {
                    let now = screens.iter().position(|s| s.name == self.tv_screen).map_or(0, |i| i + 1);
                    let set = |i: usize| Do::Set(Act::Pick(Pick::TvScreen, i as u32));
                    out.extend([Line, Sub("TV mode screen"), item("This screen", now == 0, set(0))]);
                    out.extend(screens.iter().enumerate().map(|(i, s)| Item(s.label(), now == i + 1, set(i + 1))));
                }
                out.extend([Line, tv()]);
            }
            What::Visual => {
                out.extend(crate::vis::MODES.iter().enumerate().map(|(i, l)| item(l, self.vis.mode == i as u32, Do::Visual(i as u32))));
                out.extend([Line, tv()]);
            }
            What::Bars => {
                out.extend(pick(Pick::DBars, &[(0, "Bars"), (1, "Thin"), (2, "LED"), (3, "Peaks")]));
                out.extend([Line, toggle(Key::Spectrum, "Spectrum"), toggle(Key::Waveform, "Waveform seek bar")]);
            }
            What::Look => {
                if self.np.valid && self.cover_findable(&self.np.path) {
                    out.extend([item("Find cover online", false, Do::FindCover), Line]);
                }
                let blurred = self.pick_value(Pick::DBg) == 1;
                out.push(toggle(Key::AccentCover, "Accent from cover"));
                out.push(item("Blurred cover", blurred, Do::Set(Act::Pick(Pick::DBg, !blurred as u32))));
                out.extend([Line, tv()]);
                page = SEC_DESIGNER;
            }
            What::Library => out.extend(pick(Pick::LibMode, &[(0, "Large grid"), (1, "Small grid"), (2, "List")])),
        }
        out.extend([Line, item("Settings…", false, Do::Page(page))]);
        out
    }

    fn quick_run(&mut self, d: Do) {
        match d {
            Do::Set(act) => _ = self.settings_act(act), // none of these hands back a command
            Do::Visual(i) => self.vis_set(i),
            Do::TvMode => self.set_mode(if self.mode == Mode::Tv { Mode::Full } else { Mode::Tv }),
            Do::Translation => self.lyrics_trans_toggle(),
            Do::FindCover => {
                let (artist, album, path) = (self.np.album_artist.clone(), self.np.album.clone(), self.np.path.clone());
                self.cover_find(&artist, &album, &path);
            }
            Do::Page(i) => self.settings_section(i),
        }
    }

    /// The shortcuts for a right-click at (x, y) on something without a menu of its own.
    pub fn quick_at(&self, x: f32, y: f32) -> Option<What> {
        use crate::app::{Hit, View};
        let hit = self.hit(x, y);
        match self.mode {
            Mode::Tv => return (hit != Hit::Seek).then_some(What::Tv),
            Mode::Mini => return None,
            Mode::Full => {}
        }
        if self.pop.is_some() {
            return None;
        }
        match hit {
            Hit::Cover | Hit::Theme => return Some(What::Look),
            Hit::VisMode(_) => return Some(What::Visual),
            Hit::Spectrum => return Some(What::Bars),
            Hit::None => {}
            _ => return None,
        }
        match self.view {
            _ if !self.main().contains(x, y) => None,
            View::Visual => Some(What::Visual),
            View::Library => Some(What::Library),
            _ => None,
        }
    }
}

/// Shows the menu at screen position (x, y). Runs a message loop: call with the app NOT borrowed.
pub unsafe fn menu(h: HWND, x: i32, y: i32, what: What) {
    let Some(entries) = crate::ui::with_app(|a| a.quick_entries(what)) else { return };
    let root = CreatePopupMenu();
    let mut m = root;
    for (i, e) in entries.iter().enumerate() {
        match e {
            Entry::Line => {
                m = root;
                AppendMenuW(m, MF_SEPARATOR, 0, null());
            }
            Entry::Sub(name) => {
                m = CreatePopupMenu();
                AppendMenuW(root, MF_POPUP, m as usize, utf16(&format!("{}\0", tr(name))).as_ptr());
            }
            Entry::Item(label, on, _) => {
                AppendMenuW(m, MF_STRING | if *on { MF_CHECKED } else { 0 }, i + 1, utf16(&format!("{label}\0")).as_ptr());
            }
        }
    }
    let id = TrackPopupMenu(root, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, null()) as usize;
    DestroyMenu(root); // and its submenu
    if let Some(Entry::Item(_, _, d)) = id.checked_sub(1).and_then(|i| entries.into_iter().nth(i)) {
        crate::ui::with_app(|a| a.quick_run(d));
    }
}

#[cfg(test)]
mod tests {
    use crate::settings::*;
    #[test]
    fn pages() {
        assert_eq!((SECTIONS[SEC_APPEARANCE], SECTIONS[SEC_DESIGNER]), ("Appearance", "Designer"));
    }
}
