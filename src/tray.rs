//! The notification-area icon (off by default): while it is there, X hides the main window and the music goes on.
//! Nothing runs for it: the tip changes with the track, everything else answers the icon's messages.

use crate::app::App;
use crate::gfx::utf16;
use crate::lang::tr;
use crate::win::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// The icon's messages (version 4: event in the low word of lParam, the place in wParam).
pub const WM_TRAY: u32 = 0x8000 + 42; // WM_APP + 42
const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
const WM_CONTEXTMENU: u32 = 0x007B;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const SHOW: u32 = 1;
const EXIT: u32 = 2;

/// NOTIFYICONDATAW (shellapi.h)
#[repr(C)]
struct IconData {
    size: u32,
    hwnd: HWND,
    id: u32,
    flags: u32, // NIF_MESSAGE 1 | NIF_ICON 2 | NIF_TIP 4 | NIF_SHOWTIP 0x80
    message: u32,
    icon: *mut c_void,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: crate::Guid,
    balloon: *mut c_void,
}
#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(msg: u32, d: *const IconData) -> BOOL;
}
#[link(name = "user32")]
extern "system" {
    fn RegisterWindowMessageW(s: *const u16) -> u32;
    fn LoadImageW(inst: *mut c_void, name: *const u16, kind: u32, w: i32, h: i32, flags: u32) -> *mut c_void;
    fn DestroyIcon(i: *mut c_void) -> BOOL;
    fn GetSystemMetrics(i: i32) -> i32;
}

/// The tip of the icon; None while the switch is off.
static TIP: Mutex<Option<String>> = Mutex::new(None);
/// Explorer took the icon. Without it a hidden window could not be brought back: X minimises then.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// Explorer sends it to every window when it has (re)started: icons must be added again.
pub fn created_msg() -> u32 {
    static MSG: OnceLock<u32> = OnceLock::new();
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(utf16("TaskbarCreated\0").as_ptr()) })
}

/// At most `n` UTF-16 units of `s`, never half a character.
fn cut(s: &str, n: usize) -> &str {
    let mut len = 0;
    let end = s.char_indices().find(|(_, c)| {
        len += c.len_utf16();
        len > n
    });
    end.map_or(s, |(i, _)| &s[..i])
}

fn notify(h: HWND, msg: u32, tip: &str) -> bool {
    let mut d: IconData = unsafe { std::mem::zeroed() };
    (d.size, d.hwnd, d.id, d.version) = (size_of::<IconData>() as u32, h, 1, 4);
    unsafe {
        if msg == NIM_ADD || msg == NIM_MODIFY {
            (d.flags, d.message) = (1 | 4 | 0x80, WM_TRAY);
            for (a, b) in d.tip.iter_mut().zip(cut(tip, 127).encode_utf16()) {
                *a = b;
            }
        }
        if msg == NIM_ADD {
            let px = GetSystemMetrics(49); // SM_CXSMICON
            d.icon = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as *const u16, 1, px, px, 0); // foobar2000.exe's own icon
            d.flags |= 2;
        }
        let ok = Shell_NotifyIconW(msg, &d) != 0;
        if !d.icon.is_null() {
            DestroyIcon(d.icon); // the shell keeps a copy
        }
        ok
    }
}
fn add(h: HWND, tip: &str) {
    notify(h, NIM_DELETE, ""); // one that is still there (an add that timed out) would refuse the new one
    let ok = notify(h, NIM_ADD, tip) && notify(h, NIM_SETVERSION, "");
    SHOWN.store(ok, Ordering::Relaxed);
}
/// Explorer is new: it knows no icon.
pub fn created(h: HWND) {
    SHOWN.store(false, Ordering::Relaxed);
    if let Some(t) = TIP.lock().ok().and_then(|t| t.clone()) {
        add(h, &t);
    }
}
/// Adds, changes or (None) removes the icon; returns whether there was one to remove.
pub fn set(h: HWND, tip: Option<String>) -> bool {
    let Ok(mut old) = TIP.lock() else { return false };
    match &tip {
        Some(t) if !SHOWN.load(Ordering::Relaxed) => add(h, t),
        Some(t) if old.as_ref() != Some(t) => _ = notify(h, NIM_MODIFY, t),
        None if old.is_some() => {
            notify(h, NIM_DELETE, "");
            SHOWN.store(false, Ordering::Relaxed);
        }
        _ => {}
    }
    let gone = tip.is_none() && old.is_some();
    *old = tip;
    gone
}

impl App {
    fn now_text(&self) -> Option<String> {
        let (a, t) = (&self.np.artist, &self.np.title);
        (self.playing && self.np.valid).then(|| if a.is_empty() { t.clone() } else { format!("{a} - {t}") })
    }
    /// Brings the icon in line with the switch and the playing track.
    pub fn tray_sync(&mut self) {
        let tip = self.tray.then(|| self.now_text().unwrap_or_else(|| "foobar2000".to_string()));
        if set(self.hwnd, tip) && unsafe { IsWindowVisible(self.hwnd) == 0 } {
            unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) }; // switched off from the hub's menu while hidden
        }
    }
}

/// X with the switch on. The settings and equalizer windows go with the main one (WM_SHOWWINDOW in ui.rs).
pub unsafe fn hide(h: HWND) {
    let shown = SHOWN.load(Ordering::Relaxed);
    crate::ui::with_app(|a| {
        a.save_config();
        if shown {
            a.taskbar = None; // its button goes; a new one is announced with "TaskbarButtonCreated"
        }
    });
    ShowWindow(h, if shown { SW_HIDE } else { SW_MINIMIZE });
}

/// WM_TRAY. Runs a menu: call with the app NOT borrowed.
pub unsafe fn message(h: HWND, wp: WPARAM, lp: LPARAM) {
    match lp as u32 & 0xFFFF {
        NIN_SELECT | NIN_KEYSELECT => {
            // a double click and the Enter key come as two
            static LAST: AtomicU64 = AtomicU64::new(0);
            let now = GetTickCount64();
            if now - LAST.swap(now, Ordering::Relaxed) < 400 {
                return;
            }
            if IsWindowVisible(h) != 0 && IsIconic(h) == 0 {
                hide(h);
            } else {
                crate::ui::activate();
            }
        }
        WM_CONTEXTMENU => menu(h, wp as i16 as i32, (wp >> 16) as i16 as i32),
        _ => {}
    }
}
unsafe fn menu(h: HWND, x: i32, y: i32) {
    use crate::taskbar::{ID_NEXT, ID_PLAY, ID_PREV};
    let Some((now, going)) = crate::ui::with_app(|a| (a.now_text(), a.playing && !a.paused)) else { return };
    let m = CreatePopupMenu();
    let item = |flags: u32, id: u32, s: &str| AppendMenuW(m, flags, id as usize, utf16(&format!("{s}\0")).as_ptr());
    let line = || AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
    if let Some(t) = now {
        item(MF_GRAYED, 0, &cut(&t, 80).replace('&', "&&"));
        line();
    }
    item(MF_STRING, ID_PLAY, tr(if going { "Pause" } else { "Play" }));
    item(MF_STRING, ID_PREV, tr("Previous"));
    item(MF_STRING, ID_NEXT, tr("Next"));
    line();
    item(MF_STRING, SHOW, tr("Show Nova"));
    item(MF_STRING, EXIT, tr("Exit"));
    SetForegroundWindow(h); // without these two the menu stays open when the user clicks elsewhere
    let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null()) as u32;
    PostMessageW(h, 0, 0, 0);
    DestroyMenu(m);
    match id {
        0 => {}
        SHOW => crate::ui::activate(),
        EXIT => crate::ui::exit(h),
        id => _ = crate::ui::with_app(|a| a.thumb_click(id)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tip_and_layout() {
        assert_eq!(size_of::<IconData>(), 976); // NOTIFYICONDATAW on x64
        assert_eq!((cut("abc", 3), cut("abcd", 3), cut("ab🎵c", 3), cut("ab🎵c", 4)), ("abc", "abc", "ab", "ab🎵"));
    }
}
