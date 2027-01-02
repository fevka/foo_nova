//! Nova main window as a foobar2000 user_interface module (SDK ui.h).
//! Event driven: paints on WM_PAINT only; a timer runs only while playing (33 ms with a spectrum on screen, else 250 ms).

use crate::app::{App, Hit, Mode, Popup, MINI_H, MINI_W};
use crate::fb::{self, Event};
use crate::gfx::{utf16, Gfx, Rect};
use crate::win::*;
use crate::{service_ptr_assign, static_refcount, Guid, Service, ServiceBaseVtbl};
use std::cell::RefCell;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};

// {1ADD4DC4-B278-4A0C-A105-2629F4B312F4} user_interface::class_guid
pub const USER_INTERFACE_GUID: Guid = Guid::new(0x1add4dc4, 0xb278, 0x4a0c, [0xa1, 0x05, 0x26, 0x29, 0xf4, 0xb3, 0x12, 0xf4]);
// {9737A6D7-C390-482D-A381-8FDE3096DE44} Nova's own id, stored by the core in its config
const NOVA_UI_GUID: Guid = Guid::new(0x9737a6d7, 0xc390, 0x482d, [0xa3, 0x81, 0x8f, 0xde, 0x30, 0x96, 0xde, 0x44]);

type HookProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, *mut LRESULT) -> BOOL;

static HOOK: AtomicUsize = AtomicUsize::new(0);
static WND: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the app unless it is already borrowed (re-entrant message); returns None then.
pub(crate) fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

const WM_EVENTS: u32 = 0x8000 + 2; // WM_APP + 2: queued foobar2000 events
const WM_SEARCH: u32 = 0x8000 + 3; // WM_APP + 3: search text changed
const WM_REPAINT: u32 = 0x8000 + 4; // WM_APP + 4: paint that hit a busy app
const WM_RESIZE: u32 = 0x8000 + 6; // WM_APP + 6: size change that hit a busy app (WM_APP + 5 is web)
const WM_DPI_SYNC: u32 = 0x8000 + 9; // WM_APP + 9: DPI change that hit a busy app
const WM_TASKBAR: u32 = 0x8000 + 12; // WM_APP + 12: "TaskbarButtonCreated" that hit a busy app

/// Messages that must not be lost when they arrive while the app is busy (a menu or a foobar2000
/// dialog opened from inside an app call). Each gets a one-shot 15 ms timer that posts it again:
/// reposting at once would spin the message loop at 100% CPU for as long as the dialog is open.
const RETRY: [u32; 12] = [crate::palette::WM_LATER, WM_EVENTS, WM_REPAINT, WM_RESIZE, WM_DPI_SYNC, WM_TASKBAR, crate::web::WM_WEB, crate::lyrics::WM_LYRICS_READY, crate::img::WM_COVER_READY, crate::cover::WM_COVER_FOUND, crate::bio::WM_BIO_READY, crate::radio::WM_RADIO];
const RETRY_ID: usize = 100;
unsafe fn retry(h: HWND, msg: u32) {
    if let Some(i) = RETRY.iter().position(|m| *m == msg) {
        SetTimer(h, RETRY_ID + i, 15, std::ptr::null());
    }
}
/// The key press was used as a command: its WM_CHAR must not also feed type-to-find.
static SKIP_CHAR: AtomicBool = AtomicBool::new(false);

/// foobar2000 callbacks only set bits here; the window processes them in one batch.
/// Callbacks can fire inside our own calls into the core, so they must never touch App directly.
pub mod ev {
    pub const NEW_TRACK: u32 = 1;
    pub const STOP: u32 = 2;
    pub const PAUSE: u32 = 4;
    pub const SEEK: u32 = 8;
    pub const EDITED: u32 = 16;
    pub const VOLUME: u32 = 64;
    pub const DYN: u32 = 128;
    pub const PLAYLIST: u32 = 256;
    pub const SELECTION: u32 = 512;
    pub const ENSURE: u32 = 1024;
    pub const ORDER: u32 = 2048;
    pub const LIBRARY: u32 = 4096;
    pub const QUEUE: u32 = 8192;
    /// Comes with STOP: the list is over.
    pub const ENDED: u32 = 1 << 20;
}
static PENDING: AtomicU32 = AtomicU32::new(0);
static ENSURE_ITEM: AtomicUsize = AtomicUsize::new(0);
/// The item of the last "ensure visible" request (ev::ENSURE).
pub fn ensure_item() -> usize {
    ENSURE_ITEM.load(Ordering::Relaxed)
}

pub fn event(e: Event) {
    use ev::*;
    if hwnd().is_null() {
        return; // library callbacks can come before the window: a bit left set would stop all later posts
    }
    let bit = match e {
        Event::NewTrack => NEW_TRACK,
        Event::Stop => STOP,
        Event::Ended => STOP | ENDED,
        Event::Pause => PAUSE,
        Event::Seek => SEEK,
        Event::Edited => EDITED,
        Event::Volume => VOLUME,
        Event::DynamicInfo => DYN,
        Event::PlaylistChanged => PLAYLIST,
        Event::Selection => SELECTION,
        Event::EnsureVisible(i) => {
            ENSURE_ITEM.store(i, Ordering::Relaxed);
            ENSURE
        }
        Event::Order => ORDER,
        Event::LibraryChanged => LIBRARY,
        Event::QueueChanged => QUEUE,
    };
    if PENDING.fetch_or(bit, Ordering::AcqRel) == 0 {
        unsafe { post(hwnd(), WM_EVENTS) };
    }
}

unsafe fn post(h: HWND, m: u32) {
    PostMessageW(h, m, 0, 0);
}

pub(crate) fn hwnd() -> HWND {
    WND.load(Ordering::Acquire)
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // The core's hook sees every message first (taskbar buttons, global hotkeys, shortcuts...).
    let hook = HOOK.load(Ordering::Acquire);
    if hook != 0 {
        let hook: HookProc = std::mem::transmute(hook);
        let mut ret: LRESULT = 0;
        if hook(h, msg, wp, lp, &mut ret) != 0 {
            return ret;
        }
    }
    let scale = || with_app(|a| a.g.scale()).unwrap_or(1.0);
    match msg {
        WM_CLOSE => {
            // foobar's own exit never comes through here
            if !fb::is_shutting_down() && with_app(|a| a.tray).unwrap_or(false) {
                crate::tray::hide(h);
                return 0;
            }
            // with the hub on, X sends the window to the taskbar
            if !fb::is_shutting_down() && with_app(|a| a.hub_on && a.close_min).unwrap_or(false) {
                ShowWindow(h, SW_MINIMIZE);
                return 0;
            }
            exit(h);
            0
        }
        WM_SHOWWINDOW if lp == 0 => {
            // hidden to the notification area or back: no WM_SIZE comes, and Windows leaves the owned windows
            ShowOwnedPopups(h, wp as BOOL);
            post(h, WM_RESIZE);
            DefWindowProcW(h, msg, wp, lp)
        }
        crate::tray::WM_TRAY => {
            crate::tray::message(h, wp, lp);
            0
        }
        WM_ERASEBKGND => 1,
        // a screen reader asks for the window's content (compared as DWORD: the id is sign-extended on the way)
        crate::a11y::WM_GETOBJECT if lp as u32 == crate::a11y::OBJID_CLIENT as u32 => crate::a11y::lresult(wp),
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            BeginPaint(h, &mut ps);
            let done = with_app(|a| {
                let s = a.g.scale();
                let r = ps.rcPaint;
                a.paint(Rect::new(r.left as f32 / s, r.top as f32 / s, r.right as f32 / s, r.bottom as f32 / s));
            });
            EndPaint(h, &ps);
            if done.is_none() {
                retry(h, WM_REPAINT);
            }
            0
        }
        WM_REPAINT => {
            InvalidateRect(h, std::ptr::null(), 0);
            0
        }
        WM_SIZE => {
            let (w, hh) = ((lp & 0xFFFF) as u32, ((lp >> 16) & 0xFFFF) as u32);
            let done = with_app(|a| {
                if w > 0 && hh > 0 {
                    a.on_resize(w, hh);
                }
                a.update_timer();
            });
            if done.is_none() {
                post(h, WM_RESIZE); // sized from inside an app call: apply it afterwards
            }
            0
        }
        crate::plman::WM_RENAME_DONE => {
            with_app(|a| a.pl_end_rename(wp == 1, lp as HWND));
            0
        }
        crate::app::WM_SEARCH_KEY => {
            if wp == 4 {
                with_app(|a| a.pal_toggle());
            } else if wp == 1 {
                SendMessageW(h, WM_SEARCH, 0, 0); // Enter right after typing: the filter must be current
                with_app(|a| a.play_first_match());
            } else if wp >= 2 {
                with_app(|a| a.focus_tab(wp == 3)); // Tab / Shift+Tab out of the search box
            } else {
                let edit = with_app(|a| a.edit).unwrap_or(std::ptr::null_mut());
                SetWindowTextW(edit, [0u16].as_ptr());
                SetFocus(h);
                post(h, WM_SEARCH);
            }
            0
        }
        WM_RESIZE | WM_DPI_SYNC => {
            let mut rc = RECT::default();
            GetClientRect(h, &mut rc);
            let dpi = GetDpiForWindow(h).max(96) as f32;
            let done = with_app(|a| {
                if msg == WM_DPI_SYNC {
                    a.g.set_dpi(dpi);
                    a.full_redraw = true;
                }
                if rc.right > 0 && rc.bottom > 0 {
                    a.on_resize(rc.right as u32, rc.bottom as u32);
                }
                a.update_timer();
            });
            if done.is_none() {
                retry(h, msg);
            }
            0
        }
        WM_DPICHANGED => {
            let dpi = (wp & 0xFFFF) as f32;
            let done = with_app(|a| {
                a.g.set_dpi(dpi);
                a.full_redraw = true;
            });
            let r = &*(lp as *const RECT);
            SetWindowPos(h, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            if done.is_none() {
                retry(h, WM_DPI_SYNC); // or every size would stay scaled for the old monitor
            }
            0
        }
        WM_GETMINMAXINFO => {
            let m = &mut *(lp as *mut MINMAXINFO);
            let s = GetDpiForWindow(h).max(96) as f32 / 96.0;
            let (w, hh) = match with_app(|a| a.mode) {
                Some(Mode::Full) | None => (880.0, 580.0),
                Some(_) => (MINI_W * 0.8, MINI_H * 0.8),
            };
            m.min_track = POINT { x: (w * s) as i32, y: (hh * s) as i32 };
            0
        }
        WM_NCCALCSIZE if wp != 0 && GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CAPTION != 0 => {
            // no Windows caption: keep the side and bottom resize frame, give the top to the client area
            let r = lp as *mut RECT; // NCCALCSIZE_PARAMS starts with the proposed window rect
            let top = (*r).top;
            let res = DefWindowProcW(h, msg, wp, lp);
            if res != 0 {
                return res;
            }
            (*r).top = top;
            if IsZoomed(h) != 0 {
                // a maximised window hangs its frame off screen; keep the top bar on screen
                let dpi = GetDpiForWindow(h).max(96);
                (*r).top += GetSystemMetricsForDpi(33 /*SM_CYFRAME*/, dpi) + GetSystemMetricsForDpi(92 /*SM_CXPADDEDBORDER*/, dpi);
            }
            0
        }
        WM_NCHITTEST if with_app(|a| a.mode) == Some(Mode::Full) => {
            let res = DefWindowProcW(h, msg, wp, lp);
            if res != HTCLIENT {
                return res;
            }
            let mut p = POINT { x: lparam_xy(lp).0, y: lparam_xy(lp).1 };
            ScreenToClient(h, &mut p);
            let dpi = GetDpiForWindow(h).max(96);
            if IsZoomed(h) == 0 && p.y < GetSystemMetricsForDpi(33, dpi) + GetSystemMetricsForDpi(92, dpi) {
                return HTTOP; // the top resize edge the caption used to give
            }
            let s = scale();
            let (x, y) = (p.x as f32 / s, p.y as f32 / s);
            if y < crate::app::TOP && with_app(|a| a.hit(x, y)) == Some(Hit::None) {
                return HTCAPTION; // empty top bar: drag, double-click to maximise, right-click for the system menu
            }
            HTCLIENT
        }
        WM_NCHITTEST => {
            // the mini player has no title bar: drag it by any empty spot
            if with_app(|a| a.mode) == Some(Mode::Mini) {
                let mut p = POINT { x: lparam_xy(lp).0, y: lparam_xy(lp).1 };
                ScreenToClient(h, &mut p);
                let s = scale();
                if with_app(|a| a.hit(p.x as f32 / s, p.y as f32 / s)) == Some(Hit::None) {
                    return HTCAPTION;
                }
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_DROPFILES => {
            drop_files(h, wp as *mut c_void);
            0
        }
        crate::web::WM_WEB => {
            if with_app(|a| a.on_web()).is_none() {
                retry(h, msg);
            }
            0
        }
        WM_TIMER => {
            if (RETRY_ID..RETRY_ID + RETRY.len()).contains(&wp) {
                KillTimer(h, wp);
                post(h, RETRY[wp - RETRY_ID]);
            } else if wp == crate::app::TIMER_SEARCH {
                post(h, WM_SEARCH);
            } else {
                with_app(|a| a.on_timer_id(wp));
            }
            0
        }
        WM_EVENTS => {
            let flags = PENDING.swap(0, Ordering::AcqRel);
            if flags != 0 && with_app(|a| a.on_events(flags)).is_none() {
                PENDING.fetch_or(flags, Ordering::AcqRel);
                retry(h, msg);
            }
            0
        }
        crate::lyrics::WM_LYRICS_READY => {
            if with_app(|a| a.on_lyrics_ready()).is_none() {
                retry(h, msg);
            }
            0
        }
        crate::img::WM_COVER_READY => {
            if with_app(|a| a.on_covers_ready()).is_none() {
                retry(h, msg);
            }
            0
        }
        crate::health::WM_ART_SCANNED => {
            if with_app(|a| a.art_scanned()).is_none() {
                retry(h, msg);
            }
            0
        }
        crate::cover::WM_COVER_FOUND => {
            if with_app(|a| a.on_cover_found()).is_none() {
                retry(h, msg);
            }
            0
        }
        crate::bio::WM_BIO_READY => {
            if with_app(|a| a.on_bio_ready()).is_none() {
                retry(h, msg);
            }
            0
        }
        crate::radio::WM_RADIO => {
            if with_app(|a| a.on_radio()).is_none() {
                retry(h, msg);
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lp);
            let s = scale();
            with_app(|a| a.on_move(x as f32 / s, y as f32 / s));
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut t);
            0
        }
        WM_MOUSELEAVE => {
            with_app(|a| a.on_move(-1.0, -1.0));
            0
        }
        WM_SETCURSOR => {
            let hand = with_app(|a| a.hover.clickable()).unwrap_or(false);
            if (lp & 0xFFFF) == 1 && hand {
                SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_HAND as *const u16));
                return 1;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = lparam_xy(lp);
            let s = scale();
            let (ctrl, shift) = (wp & 0x0008 != 0, wp & 0x0004 != 0);
            if GetFocus() == with_app(|a| a.edit).unwrap_or(std::ptr::null_mut()) {
                SetFocus(h);
            }
            with_app(|a| a.pl_end_rename(true, std::ptr::null_mut())); // a click elsewhere ends an inline rename
            with_app(|a| a.focus_clear());
            let popup = with_app(|a| a.on_down(x as f32 / s, y as f32 / s, ctrl, shift)).flatten();
            if let Some(p) = popup {
                show_popup(h, p, s);
            }
            0
        }
        WM_LBUTTONUP => {
            with_app(|a| a.on_up());
            0
        }
        WM_CAPTURECHANGED => {
            with_app(|a| a.on_capture_lost());
            0
        }
        WM_RBUTTONUP => {
            let (x, y) = lparam_xy(lp);
            let s = scale();
            if let Some(p) = with_app(|a| a.on_right_up(x as f32 / s, y as f32 / s)).flatten() {
                show_popup(h, p, s);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as i16;
            let mut p = POINT { x: lparam_xy(lp).0, y: lparam_xy(lp).1 };
            ScreenToClient(h, &mut p);
            let s = scale();
            with_app(|a| a.on_wheel(p.x as f32 / s, p.y as f32 / s, delta));
            0
        }
        WM_MBUTTONDOWN => {
            let (x, y) = lparam_xy(lp);
            let s = scale();
            with_app(|a| a.on_middle(x as f32 / s, y as f32 / s));
            0
        }
        WM_XBUTTONDOWN => {
            // back / forward mouse buttons: previous / next track
            let cmd = if (wp >> 16) & 0xFFFF == 1 { fb::CMD_PREV } else { fb::CMD_NEXT };
            with_app(|a| {
                if let Some(pb) = &a.pb {
                    pb.start(cmd);
                }
            });
            1
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wp as u32;
            if matches!(vk, 0x10..=0x12 | 0x5B | 0x5C) {
                return DefWindowProcW(h, msg, wp, lp); // a modifier on its own
            }
            let (ctrl, alt) = (GetKeyState(VK_CONTROL) < 0, GetKeyState(0x12) < 0);
            if msg == WM_KEYDOWN && with_app(|a| a.pal_key(vk, ctrl, alt) || a.sel_key(vk, ctrl, alt)).unwrap_or(false) {
                SKIP_CHAR.store(false, Ordering::Relaxed); // typed letters go to the palette or the selector through WM_CHAR
                return 0;
            }
            let held = ctrl || alt;
            // keyboard focus: Tab moves it, Space / Enter press the focused button, arrows walk an open list
            if msg == WM_KEYDOWN && !held && matches!(vk, 0x09 | 0x0D | 0x20 | 0x26 | 0x28) {
                if let Some(popup) = with_app(|a| a.focus_key(vk, GetKeyState(VK_SHIFT) < 0)).flatten() {
                    SKIP_CHAR.store(true, Ordering::Relaxed);
                    if let Some(p) = popup {
                        show_popup(h, p, scale());
                    }
                    return 0;
                }
            }
            // Moving in the list (arrows, page, home, end, Enter) and Delete are Nova's, and so is every key
            // while a search hides rows: foobar2000's own commands would also act on the hidden ones.
            // All other keys are offered to the user's foobar2000 shortcuts first (Ctrl+O, Ctrl+P, Alt+Enter...).
            // Ctrl+F stays Nova's search box (foobar2000 binds it to its own search window by default).
            let ctrl_f = vk == 0x46 && GetKeyState(VK_CONTROL) < 0 && GetKeyState(0x12) >= 0;
            // Alt+Up / Alt+Down move a row in the queue view (they arrive as WM_SYSKEYDOWN)
            let queue_move = matches!(vk, 0x26 | 0x28) && GetKeyState(0x12) < 0 && GetKeyState(VK_CONTROL) >= 0 && with_app(|a| a.queue.open).unwrap_or(false);
            let nova_first = ctrl_f || queue_move || (!held && matches!(vk, 0x21..=0x28 | 0x0D | 0x2E)) || with_app(|a| !a.search.is_empty()).unwrap_or(false);
            let nova = || (msg == WM_KEYDOWN || queue_move) && with_app(|a| a.on_key(vk)).unwrap_or(false);
            let done = if nova_first { nova() || fb::process_key(vk) } else { fb::process_key(vk) || nova() };
            SKIP_CHAR.store(done, Ordering::Relaxed);
            if done {
                return 0;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_CHAR => {
            if !SKIP_CHAR.swap(false, Ordering::Relaxed) {
                if let Some(c) = char::from_u32(wp as u32) {
                    with_app(|a| {
                        if a.palette.is_some() {
                            a.pal_char(c)
                        } else if !a.sel_char(c) {
                            a.on_char(c)
                        }
                    });
                }
            }
            0
        }
        WM_COMMAND => {
            match (wp >> 16) as u32 & 0xFFFF {
                EN_CHANGE => {
                    SetTimer(h, crate::app::TIMER_SEARCH, 150, std::ptr::null());
                }
                crate::taskbar::THBN_CLICKED => {
                    with_app(|a| a.thumb_click(wp as u32 & 0xFFFF));
                }
                _ => {}
            }
            0
        }
        crate::palette::WM_LATER => {
            if !crate::palette::run_pending(h) {
                retry(h, msg);
            }
            0
        }
        m if m == crate::tray::created_msg() => {
            crate::tray::created(h);
            0
        }
        m if m == WM_TASKBAR || m == crate::taskbar::created_msg() => {
            if with_app(|a| a.taskbar_created()).is_none() {
                retry(h, WM_TASKBAR);
            }
            0
        }
        WM_SEARCH => {
            KillTimer(h, crate::app::TIMER_SEARCH);
            let edit = with_app(|a| a.edit).unwrap_or(std::ptr::null_mut());
            let mut buf = [0u16; 256];
            let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            let text = String::from_utf16_lossy(&buf[..n]);
            with_app(|a| a.on_search(text));
            0
        }
        WM_CTLCOLOREDIT => edit_color(h, wp, lp),
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
/// WM_CTLCOLOREDIT: text boxes in the theme's colours.
pub unsafe fn edit_color(h: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let dc = wp as HDC;
    match with_app(|a| (a.edit_colors(), a.edit_brush)) {
        Some(((fg, bg), brush)) => {
            SetTextColor(dc, fg);
            SetBkColor(dc, bg);
            brush as LRESULT
        }
        None => DefWindowProcW(h, WM_CTLCOLOREDIT, wp, lp),
    }
}

/// Menus run their own message loop, so they are shown with the app NOT borrowed.
unsafe fn show_popup(h: HWND, p: Popup, scale: f32) {
    let to_screen = |x: i32, y: i32| {
        let mut pt = POINT { x: (x as f32 * scale) as i32, y: (y as f32 * scale) as i32 };
        ClientToScreen(h, &mut pt);
        pt
    };
    match p {
        Popup::ThemeMenu(x, y) => {
            let cur = with_app(|a| a.theme_name.clone()).unwrap_or_default();
            let (m, names) = theme_menu(&cur);
            let pt = to_screen(x, y + 4);
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | 0x0008 /*TPM_RIGHTALIGN*/, pt.x, pt.y, 0, h, std::ptr::null()) as u32;
            DestroyMenu(m);
            nova_command(id, &names);
        }
        Popup::MainMenu(x, y) => {
            let root = CreatePopupMenu();
            let nova = nova_menu();
            AppendMenuW(root, MF_POPUP, nova.0 as usize, utf16("Nova\0").as_ptr());
            AppendMenuW(root, MF_SEPARATOR, 0, std::ptr::null());
            let mut groups = Vec::new();
            for (i, (name, guid)) in fb::MENU_GROUPS.iter().enumerate() {
                let Some(g) = fb::MenuGroup::new(guid) else { continue };
                let sub = CreatePopupMenu();
                let base = (i as u32 + 1) * 1000;
                g.fill(sub, base, 999);
                let label = utf16(&format!("{}\0", crate::lang::tr(name)));
                AppendMenuW(root, MF_POPUP, sub as usize, label.as_ptr());
                groups.push((base, g));
            }
            let pt = to_screen(x, y + 4);
            let id = TrackPopupMenu(root, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, std::ptr::null()) as u32;
            DestroyMenu(root);
            if let Some((base, g)) = groups.iter().find(|(b, _)| id >= *b && id < *b + 1000) {
                g.execute(id - base);
            } else {
                nova_command(id, &nova.1);
            }
        }
        Popup::TabMenu(x, y, i) => {
            let Some((name, count)) = with_app(|a| a.pl_name(i)) else { return };
            let m = CreatePopupMenu();
            let sort = CreatePopupMenu();
            for (k, (label, _)) in crate::plman::SORTS.iter().enumerate() {
                AppendMenuW(sort, MF_STRING, 20 + k, utf16(&format!("{}\0", crate::lang::tr(label))).as_ptr());
            }
            let (up, down, guid, auto) = with_app(|a| {
                let guid = a.pls.as_ref().and_then(|p| p.guids().into_iter().nth(i).flatten()).unwrap_or_default();
                (a.pl_neighbour(i, -1).is_some(), a.pl_neighbour(i, 1).is_some(), guid, a.pl.auto.get(i) == Some(&true))
            })
            .unwrap_or_default();
            let folders = crate::folders::submenu(&guid);
            for (id, label, on) in [
                (1usize, "New playlist", true),
                (2, "Rename\tF2", true),
                (3, "Duplicate", true),
                (0, "", true),
                (4, "Move up", up),
                (5, "Move down", down),
                (10, "Move to folder", !guid.is_empty()),
                (9, "Sort", count > 1),
                (11, "Remove duplicates", count > 1 && !auto),
                (6, "Undo\tCtrl+Z", true),
                (7, "Redo\tCtrl+Y", true),
                (0, "", true),
                (8, "Delete playlist", true),
            ] {
                if id == 0 {
                    AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
                } else if id == 9 || id == 10 {
                    let s = if id == 9 { sort } else { folders };
                    AppendMenuW(m, MF_POPUP | if on { 0 } else { MF_GRAYED }, s as usize, utf16(&format!("{}\0", crate::lang::tr(label))).as_ptr());
                } else {
                    AppendMenuW(m, MF_STRING | if on { 0 } else { MF_GRAYED }, id, utf16(&format!("{}\0", crate::lang::tr(label))).as_ptr());
                }
            }
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null()) as usize;
            DestroyMenu(m); // destroys the submenus too
            if crate::folders::submenu_pick(h, id, &guid) {
                return;
            }
            if id == 8 && count > 0 {
                // the box runs its own message loop: pl_delete checks that tab i is still this playlist
                let text = crate::lang::tr("Delete the playlist \"{name}\" ({n} tracks)?").replace("{name}", &name).replace("{n}", &count.to_string());
                if !crate::dialog::confirm(h, &text, true) {
                    return;
                }
            }
            with_app(|a| match id {
                1 => a.pl_new(),
                2 => a.pl_start_rename(i),
                3 => a.pl_duplicate(i),
                4 => a.pl_move(i, -1),
                5 => a.pl_move(i, 1),
                6 | 7 => {
                    a.pl_set_active_for_undo(i);
                    a.pl_undo(id == 7);
                }
                8 => a.pl_delete(i, &name),
                11 => a.pl_remove_dups(i),
                20..=29 => {
                    if let Some((_, pat)) = crate::plman::SORTS.get(id - 20) {
                        a.pl_sort(i, pat);
                    }
                }
                _ => {}
            });
        }
        Popup::AddMenu(x, y) => {
            let cmds = [
                ("Add files…", fb::CMD_ADD_FILES),
                ("Add folder…", fb::CMD_ADD_FOLDER),
                ("Add location…", fb::CMD_ADD_LOCATION),
                ("Load playlist…", fb::CMD_LOAD_PLAYLIST),
                ("Save playlist…", fb::CMD_SAVE_PLAYLIST),
            ];
            let m = CreatePopupMenu();
            for (i, (label, _)) in cmds.iter().enumerate() {
                if i == 3 {
                    AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
                }
                item(m, i as u32 + 1, label, false);
            }
            AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            item(m, 9, "New playlist", false);
            item(m, 10, "New smart playlist…", false);
            let pt = to_screen(x, y + 4);
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, std::ptr::null()) as usize;
            DestroyMenu(m);
            match id {
                9 => {
                    with_app(|a| a.pl_new());
                }
                10 => crate::smart::run(h),
                // foobar2000's own dialogs; they add to the active playlist
                1..=5 => {
                    fb::run_main_command(&cmds[id - 1].1);
                }
                _ => {}
            }
        }
        Popup::FolderMenu(x, y, k) => crate::folders::menu(h, x, y, k),
        Popup::LibMenu(x, y, target) => crate::library::menu(h, x, y, target),
        Popup::LyricsMenu(x, y) => crate::lyrui::menu(h, x, y),
        Popup::RadioMenu(x, y, s) => crate::radio::menu(h, x, y, &s),
        Popup::CoverMenu(x, y) => {
            let m = CreatePopupMenu();
            let l = utf16(&format!("{}\0", crate::lang::tr("Find cover online")));
            AppendMenuW(m, MF_STRING, 1, l.as_ptr());
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null());
            DestroyMenu(m);
            if id == 1 {
                with_app(|a| {
                    let (artist, album, path) = (a.np.album_artist.clone(), a.np.album.clone(), a.np.path.clone());
                    a.cover_find(&artist, &album, &path);
                });
            }
        }
        Popup::RowMenu(x, y) => {
            let m = CreatePopupMenu();
            for (id, label) in [(1usize, "Play"), (4, "Add to queue\tQ"), (5, "Remove from queue"), (0, ""), (3, "Remove from playlist\tDel")] {
                if id == 0 {
                    AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
                } else {
                    let l = utf16(&format!("{}\0", crate::lang::tr(label)));
                    AppendMenuW(m, MF_STRING, id, l.as_ptr());
                }
            }
            // then foobar2000's own track menu: Properties, Convert, ReplayGain, Tagging, File operations...
            let ctx = fb::ContextMenu::playlist_selection();
            if let Some(c) = &ctx {
                AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
                c.fill(m, 1000);
            }
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, h, std::ptr::null());
            DestroyMenu(m);
            if id >= 1000 {
                if let Some(c) = &ctx {
                    c.execute(id as u32 - 1000);
                }
                return;
            }
            with_app(|a| match id {
                1 => a.play_focused(),
                3 => a.remove_selected(),
                4 => a.queue_selected(Some(true)),
                5 => a.queue_selected(Some(false)),
                _ => {}
            });
        }
    }
}

// ---------- Nova menu ----------
pub(crate) mod id {
    pub const SETTINGS: u32 = 100;
    pub const HUB: u32 = 104;
    pub const FULL: u32 = 101;
    pub const MINI: u32 = 102;
    pub const TV: u32 = 103;
    pub const THEME0: u32 = 200; // ..299
    pub const THEME_DIR: u32 = 399;
    pub const OVERLAY0: u32 = 410; // ..413: card, bar, minimal, vinyl
    pub const OVERLAY_LIVE: u32 = 414; // no style in the URL: follows Settings > Overlay
    pub const OPEN_OVERLAY: u32 = 415;
    pub const COPY_REMOTE: u32 = 420;
    pub const OPEN_REMOTE: u32 = 421;
    pub const COPY_NP: u32 = 422;
    pub const COPY_REQ: u32 = 423;
    pub const COPY_GUEST: u32 = 424;
    pub const LAN: u32 = 430;
    pub const REQ: u32 = 431;
    pub const SAFE: u32 = 432;
    pub const STREAM_DIR: u32 = 433;
    pub const SLEEP0: u32 = 460; // ..471: sleep::CHOICES
    pub const SLEEP_FADE: u32 = 472;
    pub const DESIGN_COLOR0: u32 = 500; // ..506
    pub const DESIGN_IMAGE: u32 = 510;
    pub const DESIGN_SAVE: u32 = 511;
    pub const THEME_PACK_EXPORT: u32 = 512;
    pub const THEME_PACK_IMPORT: u32 = 513;
    pub const LANG_MENU: u32 = 514;
    pub const PALETTE: u32 = 520;
    pub const CARD0: u32 = 530; // ..=532
}
const OVERLAY_STYLES: [(&str, &str); 4] = [("card", "Card"), ("bar", "Bottom band"), ("minimal", "Minimal"), ("vinyl", "Vinyl")];

unsafe fn item(m: *mut c_void, id: u32, label: &str, checked: bool) {
    let l = utf16(&format!("{}\0", crate::lang::tr(label)));
    AppendMenuW(m, MF_STRING | if checked { MF_CHECKED } else { 0 }, id as usize, l.as_ptr());
}
unsafe fn sub(m: *mut c_void, s: *mut c_void, label: &str) {
    let l = utf16(&format!("{}\0", crate::lang::tr(label)));
    AppendMenuW(m, MF_POPUP, s as usize, l.as_ptr());
}

unsafe fn theme_menu(cur: &str) -> (*mut c_void, Vec<String>) {
    let m = CreatePopupMenu();
    let names: Vec<String> = crate::theme::all().into_iter().map(|(n, _)| n).take(99).collect();
    for (i, n) in names.iter().enumerate() {
        item(m, id::THEME0 + i as u32, n, n == cur);
    }
    AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
    item(m, id::THEME_DIR, "Open themes folder…", false);
    (m, names)
}

unsafe fn nova_menu() -> (*mut c_void, Vec<String>) {
    let (mode, theme, lan, req, safe, hub) = with_app(|a| (a.mode, a.theme_name.clone(), a.web_lan, a.requests_on, a.safe_mode, a.hub_on)).unwrap_or((Mode::Full, String::new(), false, false, false, false));
    let m = CreatePopupMenu();
    item(m, id::PALETTE, "Command palette\tCtrl+K", false);
    item(m, id::SETTINGS, "Settings…", false);
    crate::services::menu(m);
    AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
    let view = CreatePopupMenu();
    item(view, id::FULL, "Full window", mode == Mode::Full);
    item(view, id::MINI, "Mini player", mode == Mode::Mini);
    item(view, id::TV, "TV mode (F11)", mode == Mode::Tv);
    AppendMenuW(view, MF_SEPARATOR, 0, std::ptr::null());
    item(view, id::HUB, "Hub", hub);
    sub(m, view, "View");
    let (themes, names) = theme_menu(&theme);
    sub(m, themes, "Theme");
    let (choice, fade) = with_app(|a| (a.sleep.choice, a.sleep.fade)).unwrap_or((0, false));
    let sl = CreatePopupMenu();
    for c in 0..crate::sleep::CHOICES {
        if c == 1 || c == 6 {
            AppendMenuW(sl, MF_SEPARATOR, 0, std::ptr::null());
        }
        // already translated: item() translating again finds nothing and leaves it
        item(sl, id::SLEEP0 + c as u32, &crate::sleep::label(c), c == choice);
    }
    AppendMenuW(sl, MF_SEPARATOR, 0, std::ptr::null());
    item(sl, id::SLEEP_FADE, "Fade out over the last 10 s", fade);
    sub(m, sl, "Sleep timer");
    let cards = CreatePopupMenu();
    for s in &crate::card::SPANS {
        item(cards, s.0, s.2, false);
    }
    sub(m, cards, "Listening card");
    let st = CreatePopupMenu();
    let ov = CreatePopupMenu();
    for (i, (_, label)) in OVERLAY_STYLES.iter().enumerate() {
        item(ov, id::OVERLAY0 + i as u32, label, false);
    }
    sub(st, ov, "Copy OBS overlay URL");
    item(st, id::COPY_NP, "Copy now-playing URL (bot / !song)", false);
    item(st, id::COPY_REQ, "Copy song request URL (bot / !sr)", false);
    AppendMenuW(st, MF_SEPARATOR, 0, std::ptr::null());
    item(st, id::COPY_REMOTE, "Copy remote URL", false);
    item(st, id::OPEN_REMOTE, "Open remote in browser", false);
    AppendMenuW(st, MF_SEPARATOR, 0, std::ptr::null());
    item(st, id::LAN, "Allow network access (phone, tablet)", lan);
    item(st, id::REQ, "Accept song requests", req);
    item(st, id::SAFE, "Stream safe mode (skip NOSTREAM-tagged tracks)", safe);
    AppendMenuW(st, MF_SEPARATOR, 0, std::ptr::null());
    item(st, id::STREAM_DIR, "Open stream files folder…", false);
    sub(m, st, "Streamer kit");
    (m, names)
}

pub(crate) fn nova_dir(sub: &str) -> Option<std::path::PathBuf> {
    fb::profile_path().map(|p| std::path::Path::new(&p).join("nova").join(sub))
}

pub(crate) fn open(h: HWND, target: &str) {
    let t = utf16(&format!("{target}\0"));
    unsafe { ShellExecuteW(h, std::ptr::null(), t.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

/// Runs a Nova menu command from another window (settings); the app must not be borrowed.
pub(crate) fn run_command(cmd: u32) {
    if cmd == id::LANG_MENU {
        return language_menu();
    }
    nova_command(cmd, &[]);
}

/// The language list, as a menu at the mouse over the settings window.
fn language_menu() {
    let Some((h, cur)) = with_app(|a| (a.settings_hwnd(), a.lang.clone())) else { return };
    let langs = crate::lang::choices();
    let i = unsafe {
        let m = CreatePopupMenu();
        for (i, (code, name)) in langs.iter().enumerate() {
            item(m, i as u32 + 1, name, *code == cur);
            if i == 0 {
                AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            }
        }
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let i = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, h, std::ptr::null());
        DestroyMenu(m);
        i as usize
    };
    if let Some((code, _)) = i.checked_sub(1).and_then(|i| langs.get(i)) {
        with_app(|a| {
            a.set_lang(code);
            a.publish_web();
            a.save_config();
        });
    }
}

pub(crate) fn open_settings() {
    with_app(|a| a.settings_open());
}

fn nova_command(cmd: u32, themes: &[String]) {
    if crate::designer::run(cmd) || crate::services::run(cmd) || crate::card::run(cmd) {
        return;
    }
    let port = crate::web::port();
    let local = format!("http://127.0.0.1:{port}");
    with_app(|a| {
        let copy = |a: &mut App, url: String| {
            set_clipboard(a.hwnd, &url);
            a.status = format!("{}{url}", crate::lang::tr("Copied: "));
            a.invalidate(Rect::new(0.0, 0.0, a.w, crate::app::TOP));
        };
        match cmd {
            id::FULL => a.set_mode(Mode::Full),
            id::MINI => a.set_mode(Mode::Mini),
            id::TV => a.set_mode(Mode::Tv),
            id::SETTINGS => a.settings_open(),
            id::PALETTE => a.pal_toggle(),
            id::HUB => {
                a.hub_set(!a.hub_on);
                a.save_config();
                a.settings_refresh();
            }
            c if (id::THEME0..id::THEME0 + 99).contains(&c) => {
                if let Some(n) = themes.get((c - id::THEME0) as usize) {
                    a.set_theme(n);
                    a.apply_theme();
                    a.save_config();
                    a.publish_web();
                }
            }
            id::THEME_DIR => {
                if let Some(d) = crate::theme::user_dir() {
                    let _ = std::fs::create_dir_all(&d);
                    open(a.hwnd, &d.to_string_lossy());
                }
            }
            c if (id::OVERLAY0..id::OVERLAY0 + 4).contains(&c) => copy(a, format!("{local}/overlay?style={}", OVERLAY_STYLES[(c - id::OVERLAY0) as usize].0)),
            id::OVERLAY_LIVE => copy(a, format!("{local}/overlay")),
            id::OPEN_OVERLAY => open(a.hwnd, &format!("{local}/overlay")),
            id::COPY_NP => copy(a, format!("{local}/api/nowplaying")),
            id::COPY_REQ => copy(a, format!("{local}/nova/request?user=$user&q=$msg")),
            id::COPY_REMOTE => {
                let url = match crate::web::lan_ip().filter(|_| a.web_lan) {
                    Some(ip) => crate::web::lan_remote_url(ip, port, &a.web_key),
                    None => format!("{local}/remote"),
                };
                copy(a, url);
            }
            id::COPY_GUEST => {
                if let Some(ip) = crate::web::lan_ip().filter(|_| a.web_guest) {
                    copy(a, crate::web::lan_remote_url(ip, port, &a.web_guest_key));
                }
            }
            id::OPEN_REMOTE => open(a.hwnd, &format!("{local}/remote")),
            id::LAN => {
                a.web_lan = !a.web_lan;
                crate::web::set_lan(a.web_lan);
                a.save_config();
            }
            id::REQ => {
                a.requests_on = !a.requests_on;
                a.save_config();
            }
            id::SAFE => {
                a.safe_mode = !a.safe_mode;
                a.save_config();
            }
            c if (id::SLEEP0..id::SLEEP0 + crate::sleep::CHOICES as u32).contains(&c) => a.sleep_set((c - id::SLEEP0) as usize),
            id::SLEEP_FADE => a.sleep_toggle_fade(),
            id::STREAM_DIR => {
                if let Some(d) = nova_dir("stream") {
                    let _ = std::fs::create_dir_all(&d);
                    open(a.hwnd, &d.to_string_lossy());
                }
            }
            _ => {}
        }
    });
}

/// Files dropped from Explorer go through the core's incoming-item filter (folders, playlists, cue sheets,
/// the user's sort and file-type settings) into the active playlist: before the row they were dropped on,
/// at the end when dropped anywhere else.
unsafe fn drop_files(h: HWND, drop: *mut c_void) {
    let n = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
    let mut paths = Vec::with_capacity(n as usize);
    for i in 0..n {
        let len = DragQueryFileW(drop, i, std::ptr::null_mut(), 0);
        let mut buf = vec![0u16; len as usize + 1];
        DragQueryFileW(drop, i, buf.as_mut_ptr(), len + 1);
        paths.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    let mut pt = POINT::default();
    DragQueryPoint(drop, &mut pt);
    DragFinish(drop);
    if paths.is_empty() {
        return;
    }
    let s = with_app(|a| a.g.scale()).unwrap_or(1.0);
    let (pl, at) = with_app(|a| a.drop_target(pt.x as f32 / s, pt.y as f32 / s)).unwrap_or((usize::MAX, usize::MAX));
    if fb::add_locations(&paths, pl, at, h, false) {
        return;
    }
    // a core without that API: its `/add` command line, in pieces under the 32K limit (appends only)
    let mut exe = [0u16; 1024];
    let len = GetModuleFileNameW(std::ptr::null_mut(), exe.as_mut_ptr(), exe.len() as u32) as usize;
    if len == 0 || len >= exe.len() {
        return; // no path, or one cut off without its terminator
    }
    for args in command_lines(&paths, 30000) {
        let a = utf16(&format!("{args}\0"));
        ShellExecuteW(h, std::ptr::null(), exe.as_ptr(), a.as_ptr(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

/// `/add "a" "b"...` command lines, each at most `max` characters (a single longer path still gets its own).
fn command_lines(paths: &[String], max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let arg = format!(" \"{p}\"");
        match out.last_mut() {
            Some(l) if l.chars().count() + arg.chars().count() <= max => l.push_str(&arg),
            _ => out.push(format!("/add{arg}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn drop_command_lines_stay_short() {
        let paths: Vec<String> = (0..10).map(|i| format!("C:\\music\\{i}.flac")).collect();
        let l = super::command_lines(&paths, 60);
        assert!(l.len() > 1 && l.iter().all(|c| c.len() <= 60 && c.starts_with("/add \"")));
        assert_eq!(l.iter().map(|c| c.matches(".flac").count()).sum::<usize>(), 10);
        assert_eq!(super::command_lines(&["x".repeat(100)], 10).len(), 1);
    }
}

pub(crate) fn random_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    let r = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", r(), r() ^ unsafe { GetTickCount64() })
}

// ---------- user_interface vtable ----------
#[repr(C)]
struct UiVtbl {
    base: ServiceBaseVtbl,
    get_name: unsafe extern "system" fn(*mut Service) -> *const c_char,
    init: unsafe extern "system" fn(*mut Service, usize) -> HWND,
    shutdown: unsafe extern "system" fn(*mut Service),
    activate: unsafe extern "system" fn(*mut Service),
    hide: unsafe extern "system" fn(*mut Service),
    is_visible: unsafe extern "system" fn(*mut Service) -> bool,
    // MSVC returns a GUID from a member function through a hidden pointer after `this`.
    get_guid: unsafe extern "system" fn(*mut Service, *mut Guid) -> *mut Guid,
    override_statusbar_text: unsafe extern "system" fn(*mut Service, *const c_char),
    revert_statusbar_text: unsafe extern "system" fn(*mut Service),
    show_now_playing: unsafe extern "system" fn(*mut Service),
}

unsafe extern "system" fn ui_query(this: *mut Service, out: *mut *mut Service, g: *const Guid) -> bool {
    if *g == USER_INTERFACE_GUID {
        service_ptr_assign(out, this);
        true
    } else {
        false
    }
}
unsafe extern "system" fn ui_name(_: *mut Service) -> *const c_char {
    c"Nova".as_ptr()
}

static CLASS: [u16; 9] = wide("NovaMain");
static TITLE: [u16; 11] = wide("foobar2000");

unsafe extern "system" fn ui_init(_: *mut Service, hook: usize) -> HWND {
    HOOK.store(hook, Ordering::Release);
    crate::win::HOST_DPI.store(crate::win::GetThreadDpiAwarenessContext(), Ordering::Relaxed);
    let inst = GetModuleHandleW(std::ptr::null());
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: wndproc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: inst,
        hIcon: crate::win::LoadIconW(inst, 1 as *const u16), // foobar2000.exe's own icon
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW as *const u16),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: CLASS.as_ptr(),
        hIconSm: std::ptr::null_mut(),
    };
    RegisterClassExW(&wc);
    let saved = App::saved_window();
    let (x, y, w, hh) = saved.map_or((CW_USEDEFAULT, CW_USEDEFAULT, 1280, 800), |s| (s.0, s.1, s.2, s.3));
    // per-monitor DPI: foobar2000 leaves the thread system-aware, which pins the window to the
    // primary monitor's scale and has Windows stretch it (blurred, wrong size) on any other monitor
    let h = crate::win::with_pmv2(|| {
        CreateWindowExW(
            0, CLASS.as_ptr(), TITLE.as_ptr(), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            x, y, w, hh, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null_mut(),
        )
    });
    WND.store(h, Ordering::Release);
    SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED); // apply WM_NCCALCSIZE
    crate::win::with_pmv2(|| fit_to_monitor(h));
    if let Some(mut g) = Gfx::new() {
        g.dpi = GetDpiForWindow(h).max(96) as f32;
        let mut app = App::new(h, g);
        crate::win::with_pmv2(|| app.create_edit());
        let mut rc = RECT::default();
        GetClientRect(h, &mut rc);
        app.on_resize(rc.right as u32, rc.bottom as u32);
        APP.with(|a| *a.borrow_mut() = Some(app));
        let (port, lan, key, on) = with_app(|a| {
            if a.web_key.is_empty() {
                a.web_key = random_key();
                a.save_config();
            }
            (a.web_port, a.web_lan, a.web_key.clone(), a.web_on)
        })
        .unwrap_or((8880, false, String::new(), false));
        if on {
            crate::web::start(h, port, lan, &key, nova_dir("stream"));
        }
        with_app(|a| {
            a.guest_sync();
            a.publish_web();
            if a.hub_on {
                a.hub_set(true);
            }
            a.desk_set(a.desk_cfg.on);
            a.tray_sync();
            a.services_start();
            a.queue_restore();
        });
        DragAcceptFiles(h, 1);
    }
    fb::register_callbacks();
    ShowWindow(h, if saved.is_some_and(|s| s.4) { SW_MAXIMIZE } else { SW_SHOW });
    h
}
/// Keeps the window inside the work area of the monitor it is (mostly) on: the saved rect can
/// come from a monitor that is gone, another resolution, or an older build that saved scaled
/// coordinates.
unsafe fn fit_to_monitor(h: HWND) {
    let mut r = RECT::default();
    GetWindowRect(h, &mut r);
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
        return;
    }
    let wa = mi.rcWork;
    let (w, hh) = ((r.right - r.left).min(wa.right - wa.left), (r.bottom - r.top).min(wa.bottom - wa.top));
    let x = r.left.clamp(wa.left, wa.right - w);
    let y = r.top.clamp(wa.top, wa.bottom - hh);
    if (x, y, w, hh) != (r.left, r.top, r.right - r.left, r.bottom - r.top) {
        SetWindowPos(h, std::ptr::null_mut(), x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}
unsafe extern "system" fn ui_shutdown(_: *mut Service) {
    crate::web::stop();
    fb::unregister_callbacks();
    let h = WND.swap(std::ptr::null_mut(), Ordering::AcqRel);
    crate::tray::set(h, None);
    if let Some(mut app) = APP.with(|a| a.borrow_mut().take()) {
        app.sleep_cancel(); // a fade in progress must not leave the volume down
        app.wave_flush(true);
        app.scrobble_shutdown();
        app.queue_save();
        app.save_config();
        drop(app);
    }
    if !h.is_null() {
        DestroyWindow(h);
    }
}
unsafe extern "system" fn ui_activate(_: *mut Service) {
    activate();
}
/// The user quits: X without an option that keeps foobar2000 running, or the tray menu.
pub(crate) unsafe fn exit(h: HWND) {
    with_app(|a| a.save_config());
    if !fb::run_main_command(&fb::CMD_MAIN_EXIT) {
        DestroyWindow(h);
    }
}
/// Brings the main window to the front, also from the taskbar or the notification area.
pub(crate) unsafe fn activate() {
    if IsIconic(hwnd()) != 0 {
        ShowWindow(hwnd(), SW_RESTORE);
    } else {
        ShowWindow(hwnd(), SW_SHOW);
    }
    SetForegroundWindow(hwnd());
}
unsafe extern "system" fn ui_hide(_: *mut Service) {
    ShowWindow(hwnd(), SW_MINIMIZE);
}
unsafe extern "system" fn ui_is_visible(_: *mut Service) -> bool {
    let h = hwnd();
    !h.is_null() && IsWindowVisible(h) != 0 && IsIconic(h) == 0
}
unsafe extern "system" fn ui_guid(_: *mut Service, out: *mut Guid) -> *mut Guid {
    *out = NOVA_UI_GUID;
    out
}
unsafe extern "system" fn ui_status(_: *mut Service, text: *const c_char) {
    let s = fb::cstr(text);
    with_app(|a| {
        a.status = s;
        a.invalidate(Rect::new(0.0, 0.0, a.w, crate::app::TOP));
    });
}
unsafe extern "system" fn ui_status_revert(_: *mut Service) {
    with_app(|a| {
        a.status.clear();
        a.invalidate(Rect::new(0.0, 0.0, a.w, crate::app::TOP));
    });
}
unsafe extern "system" fn ui_show_now_playing(this: *mut Service) {
    ui_activate(this);
    with_app(|a| a.jump_to_playing());
}

static UI_VTBL: UiVtbl = UiVtbl {
    base: ServiceBaseVtbl { release: static_refcount, add_ref: static_refcount, query: ui_query },
    get_name: ui_name,
    init: ui_init,
    shutdown: ui_shutdown,
    activate: ui_activate,
    hide: ui_hide,
    is_visible: ui_is_visible,
    get_guid: ui_guid,
    override_statusbar_text: ui_status,
    revert_statusbar_text: ui_status_revert,
    show_now_playing: ui_show_now_playing,
};
pub static UI_OBJ: crate::Shared<Service> = crate::Shared(Service { vtbl: &UI_VTBL.base });
