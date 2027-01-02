//! Accessibility: Tab / Shift+Tab focus over the window's controls with a visible ring, and a minimal
//! MSAA object (IAccessible, oleacc.h) for screen readers, answered to WM_GETOBJECT.
//! shortcut: six fixed children (four transport buttons, the now-playing text, the focused list row), not
//! one object per control or per row; build a UI Automation provider tree if screen reader users need
//! to browse the whole playlist, the library or the settings window.

use crate::app::{App, Hit, LineKind, Mode, Popup, View};
use crate::gfx::Rect;
use crate::lang::tr;
use crate::win::*;
use crate::{Guid, Shared};
use std::ffi::c_void;

// ---------- keyboard focus ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stop {
    Btn(Hit),
    Search,
    List,
}
/// Tab order: top bar left to right, the list, the artist info button, then the bottom bar left to right.
pub const STOPS: [Stop; 22] = [
    Stop::Btn(Hit::Menu),
    Stop::Btn(Hit::ViewTab(View::Playlist)),
    Stop::Btn(Hit::ViewTab(View::Library)),
    Stop::Btn(Hit::ViewTab(View::Radio)),
    Stop::Btn(Hit::ViewTab(View::Visual)),
    Stop::Search,
    Stop::Btn(Hit::Theme),
    Stop::Btn(Hit::WinMin),
    Stop::Btn(Hit::WinMax),
    Stop::Btn(Hit::WinClose),
    Stop::List,
    Stop::Btn(Hit::QueueSave), // these three are skipped while hidden
    Stop::Btn(Hit::QueueClear),
    Stop::Btn(Hit::NpArtist),
    Stop::Btn(Hit::Order),
    Stop::Btn(Hit::Prev),
    Stop::Btn(Hit::Play),
    Stop::Btn(Hit::Next),
    Stop::Btn(Hit::Stop),
    Stop::Btn(Hit::Eq),
    Stop::Btn(Hit::Device),
    Stop::Btn(Hit::Mute),
];

/// The stop after (or before) `cur` of `n`, wrapping; from nothing, the first (or the last).
pub fn next_stop(cur: Option<usize>, back: bool, n: usize) -> usize {
    match (cur, back) {
        (Some(i), false) => (i + 1) % n,
        (Some(i), true) => (i + n - 1) % n,
        (None, false) => 0,
        (None, true) => n - 1,
    }
}

impl App {
    fn focus_stop(&self) -> Option<Stop> {
        self.kfocus.and_then(|i| STOPS.get(i).copied())
    }
    fn stop_rect(&self, s: Stop) -> Rect {
        match s {
            Stop::Btn(h) => self.btn(h),
            Stop::Search => self.search_rect(),
            Stop::List => self.list(),
        }
    }
    fn focus_invalidate(&self) {
        if let Some(s) = self.focus_stop() {
            self.invalidate(self.stop_rect(s).inset(-6.0, -6.0));
        }
    }

    /// Tab (`back`: Shift+Tab): moves the keyboard focus to the next control.
    pub fn focus_tab(&mut self, back: bool) {
        if self.mode != Mode::Full {
            return;
        }
        self.close_pop();
        self.focus_invalidate();
        if unsafe { GetFocus() } == self.edit {
            self.kfocus = STOPS.iter().position(|s| *s == Stop::Search); // clicked into the search box, now tabbing on
        }
        let mut i = next_stop(self.kfocus, back, STOPS.len());
        while self.stop_rect(STOPS[i]).w() <= 0.0 {
            i = next_stop(Some(i), back, STOPS.len());
        }
        self.kfocus = Some(i);
        self.focus_invalidate();
        unsafe {
            if STOPS[i] == Stop::Search {
                SetFocus(self.edit);
            } else if GetFocus() == self.edit {
                SetFocus(self.hwnd);
            }
        }
        self.acc_notify(EVENT_FOCUS, self.acc_focus());
    }

    /// Activates a button or popover item as a click on it would.
    pub fn on_down_hit(&mut self, h: Hit) -> Option<Popup> {
        let r = match h {
            Hit::PopItem(i) => self.pop.as_ref().filter(|p| i < p.items.len()).map(|p| p.row(i))?,
            _ => self.btn(h),
        };
        self.on_down(r.cx(), r.cy(), false, false)
    }

    /// A mouse click ends keyboard focus: the ring is for keyboard users only.
    pub fn focus_clear(&mut self) {
        self.focus_invalidate();
        self.kfocus = None;
    }

    /// Tab, and Space / Enter / arrows where the keyboard focus gives them a meaning. None: not used
    /// here; Some(popup): used, with a menu to show once the app is no longer borrowed.
    pub fn focus_key(&mut self, vk: u32, shift: bool) -> Option<Option<Popup>> {
        if self.mode != Mode::Full {
            return None;
        }
        if let (Some(p), 0x26 | 0x28 | 0x0D | 0x20) = (&self.pop, vk) {
            // an open popover: arrows move over its items, Enter or Space picks
            let rows: Vec<usize> = (0..p.items.len()).filter(|&i| !p.items[i].0.is_empty()).collect();
            let cur = rows.iter().position(|&i| self.hover == Hit::PopItem(i));
            let (rect, n) = (p.rect, rows.len());
            if n == 0 {
                return Some(None);
            }
            if vk == 0x0D || vk == 0x20 {
                return Some(cur.and_then(|c| self.on_down_hit(Hit::PopItem(rows[c]))));
            }
            let next = rows[next_stop(cur, vk == 0x26, n)];
            self.hover = Hit::PopItem(next);
            if let Some(p) = self.pop.as_mut() {
                let r = p.row(next);
                p.scroll = (p.scroll + (r.b - rect.b + 6.0).max(0.0) - (rect.t + p.head + 6.0 - r.t).max(0.0)).clamp(0.0, p.max_scroll());
            }
            self.invalidate(rect);
            return Some(None);
        }
        match (vk, self.focus_stop()) {
            (0x09, _) => {
                self.focus_tab(shift);
                Some(None)
            }
            (0x0D | 0x20, Some(Stop::Btn(h))) => Some(self.on_down_hit(h)),
            _ => None,
        }
    }

    /// The ring around the control that has the keyboard focus.
    pub fn focus_ring(&mut self, dirty: Rect) {
        let Some(s) = self.focus_stop() else { return };
        let r = self.stop_rect(s).inset(-3.0, -3.0);
        if dirty.intersects(&r.inset(-3.0, -3.0)) {
            self.g.round_stroke(r, 9.0, self.accent, 2.0);
        }
    }

    // ---------- what a screen reader is told ----------

    /// Child that has the focus: a transport button, the list row, else the window itself.
    fn acc_focus(&self) -> i32 {
        match self.focus_stop() {
            Some(Stop::Btn(h)) => BUTTONS.iter().position(|b| *b == h).map_or(0, |i| i as i32 + 1),
            Some(Stop::List) => CHILD_ROW,
            _ => 0,
        }
    }

    /// (name, value, role, state, place in the window) of child `id`; 0 is the window.
    fn acc_item(&self, id: i32) -> Option<(String, String, i32, i32, Rect)> {
        let focused = |on: bool| STATE_FOCUSABLE | if on { STATE_FOCUSED } else { 0 };
        Some(match id {
            0 => ("Nova".to_string(), String::new(), ROLE_CLIENT, focused(self.acc_focus() == 0), Rect::new(0.0, 0.0, self.w, self.h)),
            1..=4 => {
                let h = BUTTONS[id as usize - 1];
                let state = tr(if !self.playing { "Stopped" } else if self.paused { "Paused" } else { "Playing" });
                let value = if h == Hit::Play { state.to_string() } else { String::new() };
                (tr(self.tip_text(h).unwrap_or("")).to_string(), value, ROLE_PUSHBUTTON, focused(self.acc_focus() == id), self.btn(h))
            }
            CHILD_NOW => {
                let np = &self.np;
                let value = [&np.title, &np.artist, &np.album].iter().filter(|s| !s.is_empty()).map(|s| s.as_str()).collect::<Vec<_>>().join(" — ");
                (tr("Now playing").to_string(), value, ROLE_STATICTEXT, STATE_READONLY, self.info_rect())
            }
            CHILD_ROW => {
                let on = self.acc_focus() == CHILD_ROW;
                let l = self.list();
                let join = |title: &str, artist: &str, length: &str| [title, artist, length].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ");
                let state = STATE_SELECTABLE | focused(on);
                if self.view == View::Library && self.lib_tree() {
                    // MSAA: the value of an outline item is its level, from 0
                    let (name, level, open, place) = self.tree_acc()?;
                    let open = open.map_or(0, |o| if o { STATE_EXPANDED } else { STATE_COLLAPSED });
                    (name, level.to_string(), ROLE_OUTLINEITEM, state | STATE_SELECTED | open, place)
                } else if self.queue.open {
                    let q = self.queue.rows.get(self.queue.sel)?;
                    (join(&q.title, &q.artist, &q.length), String::new(), ROLE_LISTITEM, state | STATE_SELECTED, l)
                } else {
                    let ri = self.pl.rows.binary_search_by_key(&self.pl.focus, |r| r.index).ok()?;
                    let row = &self.pl.rows[ri];
                    let place = self.line_of_row(ri).and_then(|i| self.pl.lines.get(i)).map(|ln| Rect::xywh(l.l, l.t + ln.y - self.pl.scroll, l.w(), ln.h));
                    let place = place.filter(|r| r.t >= l.t && r.b <= l.b).unwrap_or(l);
                    (join(&row.title, &row.artist, &row.length), String::new(), ROLE_LISTITEM, state | if row.selected { STATE_SELECTED } else { 0 }, place)
                }
            }
            _ => return None,
        })
    }

    /// Child under a point of the window, for accHitTest.
    fn acc_at(&self, x: f32, y: f32) -> i32 {
        if let Some(i) = BUTTONS.iter().position(|h| self.btn(*h).contains(x, y)) {
            return i as i32 + 1;
        }
        if self.info_rect().contains(x, y) {
            return CHILD_NOW;
        }
        match self.hit(x, y) {
            Hit::QueueRow(_) => CHILD_ROW,
            Hit::Group(i) if self.lib_tree() && self.lib.sel == Some(i) => CHILD_ROW,
            Hit::Line(i) if matches!(self.pl.lines.get(i).map(|l| l.kind), Some(LineKind::Row(_))) => CHILD_ROW,
            _ => 0,
        }
    }

    /// Tells screen readers that child `child` changed (`event`: one of the EVENT_ constants).
    pub fn acc_notify(&self, event: u32, child: i32) {
        unsafe { NotifyWinEvent(event, self.hwnd, OBJID_CLIENT, child) };
    }
}

// ---------- IAccessible ----------

const BUTTONS: [Hit; 4] = [Hit::Prev, Hit::Play, Hit::Next, Hit::Stop];
pub const CHILD_NOW: i32 = 5;
pub const CHILD_ROW: i32 = 6;
const CHILDREN: i32 = 6;

pub const EVENT_FOCUS: u32 = 0x8005; // EVENT_OBJECT_FOCUS
pub const EVENT_STATE: u32 = 0x800A; // EVENT_OBJECT_STATECHANGE
pub const EVENT_VALUE: u32 = 0x800E; // EVENT_OBJECT_VALUECHANGE
pub const WM_GETOBJECT: u32 = 0x003D;
pub const OBJID_CLIENT: i32 = -4;
const ROLE_CLIENT: i32 = 0x0A;
const ROLE_LISTITEM: i32 = 0x22;
const ROLE_OUTLINEITEM: i32 = 0x24;
const ROLE_STATICTEXT: i32 = 0x29;
const ROLE_PUSHBUTTON: i32 = 0x2B;
const STATE_SELECTED: i32 = 0x2;
const STATE_FOCUSED: i32 = 0x4;
const STATE_EXPANDED: i32 = 0x200;
const STATE_COLLAPSED: i32 = 0x400;
const STATE_READONLY: i32 = 0x40;
const STATE_FOCUSABLE: i32 = 0x10_0000;
const STATE_SELECTABLE: i32 = 0x20_0000;

type Hr = i32;
const S_OK: Hr = 0;
const S_FALSE: Hr = 1;
const E_NOTIMPL: Hr = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: Hr = 0x8000_4002_u32 as i32;
const E_POINTER: Hr = 0x8000_4003_u32 as i32;
const E_FAIL: Hr = 0x8000_4005_u32 as i32;
const E_INVALIDARG: Hr = 0x8007_0057_u32 as i32;
const DISP_E_MEMBERNOTFOUND: Hr = 0x8002_0003_u32 as i32;

const IID_IUNKNOWN: Guid = Guid::new(0x00000000, 0x0000, 0x0000, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDISPATCH: Guid = Guid::new(0x00020400, 0x0000, 0x0000, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IACCESSIBLE: Guid = Guid::new(0x618736e0, 0x3c3d, 0x11cf, [0x81, 0x0c, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);

/// VARIANT (24 bytes on x64); passed "by value" it arrives as a pointer to the caller's copy.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Variant {
    vt: u16,
    reserved: [u16; 3],
    val: i64,
    pad: u64,
}
const VT_EMPTY: u16 = 0;
const VT_I4: u16 = 3;
impl Variant {
    fn i4(v: i32) -> Variant {
        Variant { vt: VT_I4, reserved: [0; 3], val: v as i64, pad: 0 }
    }
    const EMPTY: Variant = Variant { vt: VT_EMPTY, reserved: [0; 3], val: 0, pad: 0 };
    /// The child id a client passed, if it is one.
    unsafe fn child(v: *const Variant) -> Option<i32> {
        (!v.is_null() && (*v).vt == VT_I4).then(|| (*v).val as i32)
    }
}
type Bstr = *mut u16;

#[link(name = "oleacc")]
extern "system" {
    fn LresultFromObject(riid: *const Guid, wp: WPARAM, unk: *mut c_void) -> LRESULT;
    fn AccessibleObjectFromWindow(h: HWND, id: u32, riid: *const Guid, out: *mut *mut c_void) -> Hr;
}
#[link(name = "oleaut32")]
extern "system" {
    fn SysAllocStringLen(s: *const u16, n: u32) -> Bstr;
}
#[link(name = "user32")]
extern "system" {
    fn NotifyWinEvent(event: u32, h: HWND, object: i32, child: i32);
}

#[repr(C)]
struct Acc {
    vtbl: *const AccVtbl,
}
type This = *mut Acc;
type V = *const Variant;
/// IUnknown, IDispatch, IAccessible in oleacc.h order (IAccessibleVtbl).
#[repr(C)]
struct AccVtbl {
    query_interface: unsafe extern "system" fn(This, *const Guid, *mut *mut c_void) -> Hr,
    add_ref: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
    get_type_info_count: unsafe extern "system" fn(This, *mut u32) -> Hr,
    get_type_info: unsafe extern "system" fn(This, u32, u32, *mut *mut c_void) -> Hr,
    get_ids_of_names: unsafe extern "system" fn(This, *const Guid, *const *const u16, u32, u32, *mut i32) -> Hr,
    invoke: unsafe extern "system" fn(This, i32, *const Guid, u32, u16, *mut c_void, *mut Variant, *mut c_void, *mut u32) -> Hr,
    get_parent: unsafe extern "system" fn(This, *mut *mut c_void) -> Hr,
    get_child_count: unsafe extern "system" fn(This, *mut i32) -> Hr,
    get_child: unsafe extern "system" fn(This, V, *mut *mut c_void) -> Hr,
    get_name: unsafe extern "system" fn(This, V, *mut Bstr) -> Hr,
    get_value: unsafe extern "system" fn(This, V, *mut Bstr) -> Hr,
    get_description: unsafe extern "system" fn(This, V, *mut Bstr) -> Hr,
    get_role: unsafe extern "system" fn(This, V, *mut Variant) -> Hr,
    get_state: unsafe extern "system" fn(This, V, *mut Variant) -> Hr,
    get_help: unsafe extern "system" fn(This, V, *mut Bstr) -> Hr,
    get_help_topic: unsafe extern "system" fn(This, *mut Bstr, V, *mut i32) -> Hr,
    get_keyboard_shortcut: unsafe extern "system" fn(This, V, *mut Bstr) -> Hr,
    get_focus: unsafe extern "system" fn(This, *mut Variant) -> Hr,
    get_selection: unsafe extern "system" fn(This, *mut Variant) -> Hr,
    get_default_action: unsafe extern "system" fn(This, V, *mut Bstr) -> Hr,
    select: unsafe extern "system" fn(This, i32, V) -> Hr,
    location: unsafe extern "system" fn(This, *mut i32, *mut i32, *mut i32, *mut i32, V) -> Hr,
    navigate: unsafe extern "system" fn(This, i32, V, *mut Variant) -> Hr,
    hit_test: unsafe extern "system" fn(This, i32, i32, *mut Variant) -> Hr,
    do_default_action: unsafe extern "system" fn(This, V) -> Hr,
    put_name: unsafe extern "system" fn(This, V, Bstr) -> Hr,
    put_value: unsafe extern "system" fn(This, V, Bstr) -> Hr,
}

/// Runs `f` on child `v` of the live app. A busy app (the call came in from inside one of its own)
/// or a closed window answers E_FAIL: clients ask again.
unsafe fn with_child<R>(v: V, f: impl FnOnce(&App, i32) -> Option<R>) -> Result<R, Hr> {
    let id = Variant::child(v).ok_or(E_INVALIDARG)?;
    crate::ui::with_app(|a| f(a, id)).ok_or(E_FAIL)?.ok_or(E_INVALIDARG)
}
unsafe fn bstr(out: *mut Bstr, s: Result<String, Hr>) -> Hr {
    if out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    match s {
        Ok(s) if s.is_empty() => S_FALSE,
        Ok(s) => {
            let w = crate::gfx::utf16(&s);
            *out = SysAllocStringLen(w.as_ptr(), w.len() as u32);
            S_OK
        }
        Err(hr) => hr,
    }
}
unsafe fn variant(out: *mut Variant, v: Result<i32, Hr>) -> Hr {
    if out.is_null() {
        return E_POINTER;
    }
    *out = Variant::EMPTY;
    match v {
        Ok(v) => {
            *out = Variant::i4(v);
            S_OK
        }
        Err(hr) => hr,
    }
}

unsafe extern "system" fn acc_qi(this: This, iid: *const Guid, out: *mut *mut c_void) -> Hr {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    let ok = *iid == IID_IUNKNOWN || *iid == IID_IDISPATCH || *iid == IID_IACCESSIBLE;
    *out = if ok { this as *mut c_void } else { std::ptr::null_mut() };
    if ok { S_OK } else { E_NOINTERFACE }
}
// a static object, like Nova's foobar2000 services: it is never freed
unsafe extern "system" fn acc_ref(_: This) -> u32 {
    1
}
unsafe extern "system" fn acc_type_info_count(_: This, n: *mut u32) -> Hr {
    if !n.is_null() {
        *n = 0;
    }
    S_OK
}
unsafe extern "system" fn acc_type_info(_: This, _: u32, _: u32, out: *mut *mut c_void) -> Hr {
    if !out.is_null() {
        *out = std::ptr::null_mut();
    }
    E_NOTIMPL
}
unsafe extern "system" fn acc_ids(_: This, _: *const Guid, _: *const *const u16, _: u32, _: u32, _: *mut i32) -> Hr {
    E_NOTIMPL
}
unsafe extern "system" fn acc_invoke(_: This, _: i32, _: *const Guid, _: u32, _: u16, _: *mut c_void, _: *mut Variant, _: *mut c_void, _: *mut u32) -> Hr {
    E_NOTIMPL
}
unsafe extern "system" fn acc_parent(_: This, out: *mut *mut c_void) -> Hr {
    if out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    // the window object Windows itself provides (title bar, frame) is the client's parent
    AccessibleObjectFromWindow(crate::ui::hwnd(), 0 /*OBJID_WINDOW*/, &IID_IDISPATCH, out)
}
unsafe extern "system" fn acc_child_count(_: This, n: *mut i32) -> Hr {
    if n.is_null() {
        return E_POINTER;
    }
    *n = CHILDREN;
    S_OK
}
/// The children are simple elements: they have no object of their own.
unsafe extern "system" fn acc_child(_: This, _: V, out: *mut *mut c_void) -> Hr {
    if out.is_null() {
        return E_POINTER;
    }
    *out = std::ptr::null_mut();
    S_FALSE
}
unsafe extern "system" fn acc_name(_: This, v: V, out: *mut Bstr) -> Hr {
    bstr(out, with_child(v, |a, id| a.acc_item(id).map(|i| i.0)))
}
unsafe extern "system" fn acc_value(_: This, v: V, out: *mut Bstr) -> Hr {
    bstr(out, with_child(v, |a, id| a.acc_item(id).map(|i| i.1)))
}
unsafe extern "system" fn acc_no_text(_: This, _: V, out: *mut Bstr) -> Hr {
    bstr(out, Ok(String::new()))
}
unsafe extern "system" fn acc_role(_: This, v: V, out: *mut Variant) -> Hr {
    variant(out, with_child(v, |a, id| a.acc_item(id).map(|i| i.2)))
}
unsafe extern "system" fn acc_state(_: This, v: V, out: *mut Variant) -> Hr {
    variant(out, with_child(v, |a, id| a.acc_item(id).map(|i| i.3)))
}
unsafe extern "system" fn acc_help_topic(_: This, file: *mut Bstr, _: V, topic: *mut i32) -> Hr {
    if !file.is_null() {
        *file = std::ptr::null_mut();
    }
    if !topic.is_null() {
        *topic = 0;
    }
    S_FALSE
}
unsafe extern "system" fn acc_get_focus(_: This, out: *mut Variant) -> Hr {
    variant(out, crate::ui::with_app(|a| a.acc_focus()).ok_or(E_FAIL))
}
unsafe extern "system" fn acc_selection(_: This, out: *mut Variant) -> Hr {
    if out.is_null() {
        return E_POINTER;
    }
    *out = Variant::EMPTY;
    S_FALSE
}
unsafe extern "system" fn acc_default_action(_: This, v: V, out: *mut Bstr) -> Hr {
    bstr(out, with_child(v, |_, id| Some(if (1..=4).contains(&id) { tr("Press").to_string() } else { String::new() })))
}
unsafe extern "system" fn acc_select(_: This, _: i32, _: V) -> Hr {
    DISP_E_MEMBERNOTFOUND
}
unsafe extern "system" fn acc_location(_: This, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32, v: V) -> Hr {
    if x.is_null() || y.is_null() || w.is_null() || h.is_null() {
        return E_POINTER;
    }
    match with_child(v, |a, id| a.acc_item(id).map(|i| (i.4, a.g.scale(), a.hwnd))) {
        Ok((r, s, hwnd)) => {
            let mut p = POINT { x: (r.l * s) as i32, y: (r.t * s) as i32 };
            ClientToScreen(hwnd, &mut p);
            (*x, *y, *w, *h) = (p.x, p.y, (r.w() * s) as i32, (r.h() * s) as i32);
            S_OK
        }
        Err(hr) => hr,
    }
}
// shortcut: no spatial navigation between the children; clients walk them by index (get_accChildCount)
unsafe extern "system" fn acc_navigate(_: This, _: i32, _: V, out: *mut Variant) -> Hr {
    if out.is_null() {
        return E_POINTER;
    }
    *out = Variant::EMPTY;
    S_FALSE
}
unsafe extern "system" fn acc_hit_test(_: This, x: i32, y: i32, out: *mut Variant) -> Hr {
    let child = crate::ui::with_app(|a| {
        let mut p = POINT { x, y };
        ScreenToClient(a.hwnd, &mut p);
        let s = a.g.scale();
        let (x, y) = (p.x as f32 / s, p.y as f32 / s);
        (x >= 0.0 && y >= 0.0 && x < a.w && y < a.h).then(|| a.acc_at(x, y))
    });
    match child {
        Some(Some(c)) => variant(out, Ok(c)),
        Some(None) => variant(out, Err(S_FALSE)), // outside the window: VT_EMPTY
        None => variant(out, Err(E_FAIL)),
    }
}
/// "Press" on a transport button; the app must not be borrowed (a busy app answers E_FAIL).
unsafe extern "system" fn acc_do(_: This, v: V) -> Hr {
    let Some(id) = Variant::child(v) else { return E_INVALIDARG };
    if !(1..=4).contains(&id) {
        return DISP_E_MEMBERNOTFOUND;
    }
    // transport buttons open no menu, so there is no popup to show
    match crate::ui::with_app(|a| a.on_down_hit(BUTTONS[id as usize - 1])) {
        Some(_) => S_OK,
        None => E_FAIL,
    }
}
unsafe extern "system" fn acc_put(_: This, _: V, _: Bstr) -> Hr {
    DISP_E_MEMBERNOTFOUND
}

static ACC_VTBL: AccVtbl = AccVtbl {
    query_interface: acc_qi,
    add_ref: acc_ref,
    release: acc_ref,
    get_type_info_count: acc_type_info_count,
    get_type_info: acc_type_info,
    get_ids_of_names: acc_ids,
    invoke: acc_invoke,
    get_parent: acc_parent,
    get_child_count: acc_child_count,
    get_child: acc_child,
    get_name: acc_name,
    get_value: acc_value,
    get_description: acc_no_text,
    get_role: acc_role,
    get_state: acc_state,
    get_help: acc_no_text,
    get_help_topic: acc_help_topic,
    get_keyboard_shortcut: acc_no_text,
    get_focus: acc_get_focus,
    get_selection: acc_selection,
    get_default_action: acc_default_action,
    select: acc_select,
    location: acc_location,
    navigate: acc_navigate,
    hit_test: acc_hit_test,
    do_default_action: acc_do,
    put_name: acc_put,
    put_value: acc_put,
};
static ACC: Shared<Acc> = Shared(Acc { vtbl: &ACC_VTBL });

/// Answer to WM_GETOBJECT for the client area: hands the object to the asking process.
pub unsafe fn lresult(wp: WPARAM) -> LRESULT {
    LresultFromObject(&IID_IACCESSIBLE, wp, &ACC.0 as *const Acc as *mut c_void)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_order_wraps() {
        let n = STOPS.len();
        assert_eq!(next_stop(None, false, n), 0);
        assert_eq!(next_stop(None, true, n), n - 1);
        assert_eq!(next_stop(Some(n - 1), false, n), 0);
        assert_eq!(next_stop(Some(0), true, n), n - 1);
        assert_eq!(next_stop(Some(4), false, n), 5);
        assert_eq!(STOPS[5], Stop::Search);
        // every stop once
        assert!((0..n).all(|i| (0..n).filter(|&j| STOPS[j] == STOPS[i]).count() == 1));
    }

    #[test]
    fn iaccessible_object() {
        assert_eq!(std::mem::size_of::<Variant>(), 24);
        assert_eq!(std::mem::size_of::<AccVtbl>(), 28 * 8); // IUnknown 3, IDispatch 4, IAccessible 21
        let this = &ACC.0 as *const Acc as This;
        let v = unsafe { &*(*this).vtbl };
        unsafe {
            let mut out: *mut c_void = std::ptr::null_mut();
            for iid in [IID_IUNKNOWN, IID_IDISPATCH, IID_IACCESSIBLE] {
                assert_eq!((v.query_interface)(this, &iid, &mut out), S_OK);
                assert_eq!(out, this as *mut c_void);
            }
            assert_eq!((v.query_interface)(this, &crate::COMPONENTVERSION_GUID, &mut out), E_NOINTERFACE);
            assert!(out.is_null());
            let mut n = 0;
            assert_eq!(((v.get_child_count)(this, &mut n), n), (S_OK, 6));
            // no window in a test: every question about a child fails cleanly instead of crashing
            let (child, mut role) = (Variant::i4(2), Variant::EMPTY);
            assert_eq!((v.get_role)(this, &child, &mut role), E_FAIL);
            assert_eq!(role.vt, VT_EMPTY);
            assert_eq!((v.get_role)(this, &Variant::EMPTY, &mut role), E_INVALIDARG);
            let mut s: Bstr = std::ptr::null_mut();
            assert_eq!((v.get_name)(this, &child, &mut s), E_FAIL);
            assert_eq!((v.get_name)(this, &child, std::ptr::null_mut()), E_POINTER);
            assert_eq!((v.do_default_action)(this, &Variant::i4(5)), DISP_E_MEMBERNOTFOUND);
            assert_eq!((v.do_default_action)(this, &child), E_FAIL);
            assert_eq!(Variant::child(&Variant::i4(-7)), Some(-7));
            assert_eq!(Variant::child(std::ptr::null()), None);
        }
    }
}
