//! foobar2000 core services, called through hand-built MSVC vtables.
//! Slots verified against SDK 2026-12-03 headers. Conventions used below:
//! - `this` first, win64 calling convention ("system").
//! - by-value service_ptr_t parameters: pointer to the caller's temp; the CALLEE destroys it (MSVC).
//! - class return values (GUID, service_ptr_t) via hidden pointer after `this`.

use crate::{Guid, Service, API};
use std::ffi::{c_char, c_void};
use std::sync::atomic::Ordering;

// ---------- generic service handling ----------

/// Owned service reference (service_ptr_t). Releases on drop.
pub struct Ptr(pub *mut Service);
impl Drop for Ptr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ((*(*self.0).vtbl).release)(self.0) };
        }
    }
}
impl Clone for Ptr {
    fn clone(&self) -> Ptr {
        if !self.0.is_null() {
            unsafe { ((*(*self.0).vtbl).add_ref)(self.0) };
        }
        Ptr(self.0)
    }
}
impl PartialEq for Ptr {
    fn eq(&self, o: &Ptr) -> bool {
        self.0 == o.0
    }
}
impl Ptr {
    pub fn null() -> Ptr {
        Ptr(std::ptr::null_mut())
    }
    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }
    /// Copies a borrowed `const service_ptr_t&` (adds a reference).
    pub unsafe fn borrow(p: *const *mut Service) -> Ptr {
        // not `Ptr(*p).clone()`: the temporary would release the reference it borrowed
        let raw = *p;
        if !raw.is_null() {
            ((*(*raw).vtbl).add_ref)(raw);
        }
        Ptr(raw)
    }
    /// Vtable slot `n` cast to the caller's fn type.
    pub unsafe fn slot<F: Copy>(&self, n: usize) -> F {
        let table = (*self.0).vtbl as *const usize;
        std::mem::transmute_copy(&*table.add(n))
    }
}

/// `svc!(ptr, slot, (types) -> ret, args)`: call a service method.
macro_rules! svc {
    ($p:expr, $slot:expr, ($($t:ty),*) -> $r:ty $(, $a:expr)*) => {{
        let p: &Ptr = &$p;
        let f: unsafe extern "system" fn(*mut Service $(, $t)*) -> $r = p.slot($slot);
        f(p.0 $(, $a)*)
    }};
}

#[repr(C)]
struct ApiVtbl {
    find_class: unsafe extern "system" fn(*mut Api, *const Guid) -> *const c_void,
    create: unsafe extern "system" fn(*mut Api, *mut *mut Service, *const c_void, usize) -> bool,
    get_count: unsafe extern "system" fn(*mut Api, *const c_void) -> usize,
    get_main_window: usize,
    assert_main_thread: usize,
    is_main_thread: usize,
    is_shutting_down: unsafe extern "system" fn(*mut Api) -> bool,
    get_profile_path: unsafe extern "system" fn(*mut Api) -> *const c_char,
}
#[repr(C)]
struct Api {
    vtbl: *const ApiVtbl,
}
fn api() -> Option<&'static Api> {
    unsafe { (API.load(Ordering::Acquire) as *const Api).as_ref() }
}

/// First instance of a service class (core APIs are single instance).
pub fn get(class: &Guid) -> Option<Ptr> {
    let api = api()? as *const Api as *mut Api;
    unsafe {
        let v = &*(*api).vtbl;
        let cls = (v.find_class)(api, class);
        let mut out: *mut Service = std::ptr::null_mut();
        if (v.get_count)(api, cls) == 0 || !(v.create)(api, &mut out, cls, 0) {
            return None;
        }
        Some(Ptr(out))
    }
}

pub fn is_shutting_down() -> bool {
    api().is_some_and(|a| unsafe { ((*a.vtbl).is_shutting_down)(a as *const Api as *mut Api) })
}

/// Profile folder as a plain path (core returns "file://...").
pub fn profile_path() -> Option<String> {
    let a = api()?;
    let s = unsafe { cstr(((*a.vtbl).get_profile_path)(a as *const Api as *mut Api)) };
    Some(s.strip_prefix("file://").unwrap_or(&s).to_string())
}

pub unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
}

// ---------- pfc::string_base implemented in Rust ----------
// vtable: add_string, get_ptr, set_string, truncate, get_length, lock_buffer, unlock_buffer

#[repr(C)]
pub struct PfcStr {
    vtbl: *const PfcStrVtbl,
    buf: Vec<u8>, // always NUL terminated
}
#[repr(C)]
struct PfcStrVtbl {
    add_string: unsafe extern "system" fn(*mut PfcStr, *const c_char, usize),
    get_ptr: unsafe extern "system" fn(*const PfcStr) -> *const c_char,
    set_string: unsafe extern "system" fn(*mut PfcStr, *const c_char, usize),
    truncate: unsafe extern "system" fn(*mut PfcStr, usize),
    get_length: unsafe extern "system" fn(*const PfcStr) -> usize,
    lock_buffer: unsafe extern "system" fn(*mut PfcStr, usize) -> *mut c_char,
    unlock_buffer: unsafe extern "system" fn(*mut PfcStr),
}
unsafe fn strnlen(p: *const c_char, max: usize) -> usize {
    let mut n = 0;
    while n < max && *p.add(n) != 0 {
        n += 1;
    }
    n
}
unsafe extern "system" fn ps_add(s: *mut PfcStr, p: *const c_char, len: usize) {
    if p.is_null() {
        return;
    }
    let n = strnlen(p, len);
    let b = &mut (*s).buf;
    b.pop();
    b.extend_from_slice(std::slice::from_raw_parts(p.cast::<u8>(), n));
    b.push(0);
}
unsafe extern "system" fn ps_get(s: *const PfcStr) -> *const c_char {
    (*s).buf.as_ptr().cast()
}
unsafe extern "system" fn ps_set(s: *mut PfcStr, p: *const c_char, len: usize) {
    // copy first: p may point into our own buffer
    let v = if p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p.cast::<u8>(), strnlen(p, len)).to_vec() };
    let b = &mut (*s).buf;
    b.clear();
    b.extend_from_slice(&v);
    b.push(0);
}
unsafe extern "system" fn ps_truncate(s: *mut PfcStr, len: usize) {
    let b = &mut (*s).buf;
    if len + 1 < b.len() {
        b.truncate(len);
        b.push(0);
    }
}
unsafe extern "system" fn ps_len(s: *const PfcStr) -> usize {
    (*s).buf.len() - 1
}
unsafe extern "system" fn ps_lock(s: *mut PfcStr, len: usize) -> *mut c_char {
    let b = &mut (*s).buf;
    b.resize(len + 1, 0);
    b.as_mut_ptr().cast()
}
unsafe extern "system" fn ps_unlock(s: *mut PfcStr) {
    let b = &mut (*s).buf;
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    b.truncate(n);
    b.push(0);
}
static PFC_STR_VTBL: PfcStrVtbl = PfcStrVtbl {
    add_string: ps_add,
    get_ptr: ps_get,
    set_string: ps_set,
    truncate: ps_truncate,
    get_length: ps_len,
    lock_buffer: ps_lock,
    unlock_buffer: ps_unlock,
};
impl PfcStr {
    pub fn new() -> PfcStr {
        PfcStr { vtbl: &PFC_STR_VTBL, buf: vec![0] }
    }
    pub fn clear(&mut self) {
        self.buf.clear();
        self.buf.push(0);
    }
    pub fn as_str(&self) -> &str {
        let b = &self.buf[..self.buf.len() - 1];
        // a tag with one broken byte keeps its readable start instead of blanking the whole row
        std::str::from_utf8(b).unwrap_or_else(|e| std::str::from_utf8(&b[..e.valid_up_to()]).unwrap_or(""))
    }
    pub fn ptr(&mut self) -> *mut c_void {
        self as *mut PfcStr as *mut c_void
    }
}

// ---------- GUIDs (SDK guids.cpp) ----------
const METADB_IO: Guid = Guid::new(0x64d18b80, 0x5e97, 0x40e4, [0xa3, 0x0c, 0xa4, 0x64, 0x0c, 0x60, 0xbc, 0xe5]);
const PLAYBACK_CONTROL: Guid = Guid::new(0xbf803668, 0x2977, 0x4c71, [0xb9, 0xab, 0x5c, 0x77, 0xc3, 0x38, 0xc9, 0x70]);
const PLAY_CALLBACK_MANAGER: Guid = Guid::new(0x78bcbfa1, 0xdfb9, 0x487f, [0xab, 0x16, 0xcd, 0x82, 0xbf, 0x90, 0xcc, 0xf7]);
const TITLEFORMAT_COMPILER: Guid = Guid::new(0x3f7674ab, 0x044c, 0x4796, [0x88, 0x01, 0x6c, 0x44, 0x3c, 0x24, 0x4d, 0x88]);
const PLAYLIST_MANAGER: Guid = Guid::new(0xd8d51855, 0xd79d, 0x49b8, [0x97, 0xa8, 0x06, 0x57, 0x85, 0xfa, 0x24, 0x26]);
const PLAYLIST_MANAGER_V3: Guid = Guid::new(0x3b6575c8, 0x021a, 0x4474, [0xbb, 0x60, 0x6c, 0xfc, 0xfe, 0x33, 0xc3, 0x4f]);
const PLAYLIST_MANAGER_V5: Guid = Guid::new(0xb1e55754, 0x54f5, 0x4001, [0x93, 0x34, 0x88, 0x78, 0xf7, 0xb5, 0xdd, 0x01]);
const LIBRARY_MANAGER: Guid = Guid::new(0xfebd85b5, 0xc12d, 0x45b5, [0xb5, 0x5d, 0x0d, 0x3f, 0x43, 0x2b, 0x0c, 0x6b]);
const MAINMENU_MANAGER: Guid = Guid::new(0x350b3ea8, 0x6b3e, 0x4346, [0xb6, 0xd2, 0x79, 0x9e, 0x98, 0xef, 0xc9, 0x20]);
const MENU_ITEM_RESOLVER: Guid = Guid::new(0xac70ecdc, 0x0e1d, 0x4db2, [0x9c, 0xd0, 0xc9, 0xb8, 0xa9, 0xcd, 0x28, 0xfa]);
const CONTEXTMENU_MANAGER: Guid = Guid::new(0xd3bd5f53, 0xa6d6, 0x4346, [0x99, 0x1f, 0xcf, 0x14, 0xdf, 0xad, 0x2b, 0x3a]);
const OUTPUT_MANAGER: Guid = Guid::new(0x6cc5827e, 0x2c89, 0x42ff, [0x83, 0x51, 0x76, 0xa9, 0x2e, 0x2f, 0x34, 0x50]);
const OUTPUT_MANAGER_V2: Guid = Guid::new(0xcc8aa352, 0x7af1, 0x41d2, [0x94, 0x7e, 0xa2, 0x65, 0x17, 0x5b, 0x68, 0x96]);
const VISUALISATION_MANAGER: Guid = Guid::new(0x98b00b13, 0x8c0e, 0x49ff, [0xb1, 0x7c, 0x5e, 0x53, 0x7d, 0x3a, 0xe4, 0xb7]);

const KEYBOARD_SHORTCUT_MANAGER: Guid = Guid::new(0x95de5842, 0x30f5, 0x4f72, [0xb4, 0x0c, 0x19, 0x16, 0x63, 0x78, 0x2f, 0x80]);
const KEYBOARD_SHORTCUT_MANAGER_V2: Guid = Guid::new(0xcd19c870, 0xda6a, 0x4b8a, [0xa1, 0x18, 0x73, 0x2a, 0x81, 0x02, 0xd0, 0x7d]);
const INCOMING_ITEM_FILTER: Guid = Guid::new(0xeb8fa333, 0xf365, 0x46ad, [0x86, 0x21, 0x34, 0x56, 0x71, 0x56, 0x7b, 0xaa]);
const INCOMING_ITEM_FILTER_V2: Guid = Guid::new(0xf335802b, 0xa522, 0x434d, [0xbe, 0x89, 0xe8, 0x6d, 0x59, 0x56, 0x16, 0x48]);
const PROCESS_LOCATIONS_NOTIFY: Guid = Guid::new(0x7d7eddac, 0xf93e, 0x4707, [0x96, 0x9b, 0xcf, 0x44, 0xa9, 0xe1, 0xfb, 0x78]);
const AUTOPLAYLIST_MANAGER: Guid = Guid::new(0x01571d0d, 0xc1e1, 0x44bf, [0xb5, 0x29, 0x7a, 0x0e, 0x4e, 0x89, 0x15, 0xbc]);
const LIBRARY_SEARCH_UI: Guid = Guid::new(0xe5eb14fa, 0xbb08, 0x4564, [0xaf, 0xfa, 0x6f, 0x27, 0x3f, 0x37, 0xbd, 0x3d]);
pub const DISPLAY_FIELD_PROVIDER: Guid = Guid::new(0x5923fa2a, 0x504b, 0x4022, [0xb2, 0x86, 0x00, 0x22, 0x75, 0x38, 0x45, 0x5e]);
pub const LIBRARY_CALLBACK: Guid = Guid::new(0x9a08b50f, 0xe8c6, 0x40c0, [0x88, 0xc3, 0x75, 0x30, 0xcf, 0x2c, 0x31, 0x15]);
pub const PLAYBACK_QUEUE_CALLBACK: Guid = Guid::new(0xa49e087e, 0xd064, 0x4b2e, [0xa0, 0x8d, 0x11, 0x26, 0x4f, 0x69, 0x1f, 0xfe]);

// standard_commands (SDK guids.cpp)
pub const CMD_ADD_FILES: Guid = Guid::new(0xfc89c278, 0x4475, 0x4853, [0x96, 0xc9, 0xf7, 0xf0, 0x5e, 0x8c, 0xc8, 0x37]);
pub const CMD_ADD_FOLDER: Guid = Guid::new(0x2dc43c22, 0xca09, 0x4ef9, [0xa6, 0x1e, 0x7a, 0x0c, 0x1d, 0xaa, 0xe2, 0x1e]);
pub const CMD_ADD_LOCATION: Guid = Guid::new(0x9ca39d38, 0xac9b, 0x4cca, [0xb0, 0xce, 0xc0, 0xf6, 0x2d, 0x18, 0x81, 0x14]);
pub const CMD_LOAD_PLAYLIST: Guid = Guid::new(0xd94393d4, 0x9dbb, 0x4e5c, [0xbe, 0x8c, 0xbe, 0x9c, 0xa8, 0x0e, 0x21, 0x4d]);
pub const CMD_SAVE_PLAYLIST: Guid = Guid::new(0x370b720b, 0x4cf7, 0x465b, [0x90, 0x8c, 0x2d, 0x2a, 0xdd, 0x02, 0x79, 0x00]);
pub const CMD_MAIN_EXIT: Guid = Guid::new(0x6d38c73a, 0x15d8, 0x472c, [0x8e, 0x68, 0x6f, 0x94, 0x6b, 0x82, 0xec, 0xb4]);
pub const MENU_GROUPS: [(&str, Guid); 6] = [
    ("File", Guid::new(0x8f487f1f, 0x419f, 0x47a7, [0x8e, 0xcf, 0xec, 0x44, 0xaf, 0x44, 0x49, 0xa3])),
    ("Edit", Guid::new(0x8cda6b10, 0x0613, 0x4cfd, [0x87, 0x30, 0x3b, 0x9c, 0xbf, 0x4c, 0x6a, 0x39])),
    ("View", Guid::new(0xf8be5604, 0x165f, 0x4bb9, [0xb6, 0xa9, 0x15, 0xe5, 0x5e, 0x0e, 0x0d, 0x3a])),
    ("Playback", Guid::new(0x53fa5b8a, 0xfcbc, 0x4296, [0xb9, 0x68, 0x45, 0xba, 0xe6, 0x88, 0x88, 0x45])),
    ("Library", Guid::new(0x15d22753, 0x9d30, 0x4929, [0xaa, 0x14, 0x51, 0x24, 0x01, 0x6f, 0x7e, 0x68])),
    ("Help", Guid::new(0x25dc3db7, 0x996a, 0x4f48, [0xaf, 0x53, 0x71, 0x20, 0x32, 0xef, 0xa0, 0x4f])),
];

/// service_query: the extension interface `class` of `p`, if it has one.
fn query(p: &Ptr, class: &Guid) -> Option<Ptr> {
    let mut out = Ptr::null();
    let ok = unsafe { svc!(p, 2, (*mut *mut Service, *const Guid) -> bool, &mut out.0, class) };
    (ok && !out.is_null()).then_some(out)
}

// ---------- keyboard shortcuts ----------

/// SDK get_key_code: virtual key in the low byte, HOTKEYF_* modifiers shifted left by 8.
pub fn key_code(vk: u32, shift: bool, ctrl: bool, alt: bool, win: bool) -> u32 {
    (vk & 0xFF) | (shift as u32) << 8 | (ctrl as u32) << 9 | (alt as u32) << 10 | (win as u32) << 11
}

/// Runs the user's foobar2000 keyboard shortcut for this key (Preferences > Keyboard Shortcuts), if one is bound.
/// keyboard_shortcut_manager_v2 slot 6: process_keydown_simple. Can open dialogs: call with the app not borrowed.
pub fn process_key(vk: u32) -> bool {
    use crate::win::GetKeyState;
    let Some(v2) = get(&KEYBOARD_SHORTCUT_MANAGER).and_then(|m| query(&m, &KEYBOARD_SHORTCUT_MANAGER_V2)) else { return false };
    let down = |k: i32| unsafe { GetKeyState(k) } < 0;
    let code = key_code(vk, down(0x10), down(0x11), down(0x12), down(0x5B) || down(0x5C));
    crate::win::with_host_dpi(|| unsafe { svc!(v2, 6, (u32) -> bool, code) })
}

// ---------- menus ----------

/// Runs a main menu command by GUID (mainmenu_commands::g_execute).
pub fn run_main_command(cmd: &Guid) -> bool {
    let Some(resolver) = get(&MENU_ITEM_RESOLVER) else { return false };
    unsafe {
        let mut cmds = Ptr::null();
        let mut index = 0u32;
        // menu_item_resolver slot 4: resolve_main_command
        if !svc!(resolver, 4, (*const Guid, *mut *mut Service, *mut u32) -> bool, cmd, &mut cmds.0, &mut index) || cmds.is_null() {
            return false;
        }
        // mainmenu_commands slot 10: execute(index, service_ptr_t callback by value)
        let mut cb: *mut Service = std::ptr::null_mut();
        crate::win::with_host_dpi(|| svc!(cmds, 10, (u32, *mut *mut Service) -> (), index, &mut cb));
    }
    true
}

/// One instantiated main menu group (File, Edit...).
pub struct MenuGroup(Ptr);
impl MenuGroup {
    pub fn new(root: &Guid) -> Option<MenuGroup> {
        let m = get(&MAINMENU_MANAGER)?;
        unsafe { svc!(m, 3, (*const Guid) -> (), root) };
        Some(MenuGroup(m))
    }
    pub fn fill(&self, hmenu: *mut c_void, base: u32, count: u32) {
        unsafe { svc!(self.0, 4, (*mut c_void, u32, u32, u32) -> (), hmenu, base, count, 1 /*show shortcuts*/) };
    }
    pub fn execute(&self, id: u32) -> bool {
        let mut cb: *mut Service = std::ptr::null_mut();
        crate::win::with_host_dpi(|| unsafe { svc!(self.0, 5, (u32, *mut *mut Service) -> bool, id, &mut cb) })
    }
}

/// Runs a main menu item found by its labels, e.g. ["View", "DSP", "Equalizer"] (foobar's menus are English only).
pub fn run_menu_path(path: &[&str]) -> bool {
    use crate::win::*;
    let Some((_, guid)) = path.first().and_then(|first| MENU_GROUPS.iter().find(|(n, _)| n == first)) else { return false };
    let Some(g) = MenuGroup::new(guid) else { return false };
    let mut id = 0u32;
    unsafe {
        let root = CreatePopupMenu();
        g.fill(root, 1, 999);
        let mut m = root;
        for (k, want) in path[1..].iter().enumerate() {
            let found = (0..GetMenuItemCount(m)).find(|&i| {
                let mut buf = [0u16; 128];
                let n = GetMenuStringW(m, i as u32, buf.as_mut_ptr(), 128, 0x400 /*MF_BYPOSITION*/);
                String::from_utf16_lossy(&buf[..n.max(0) as usize]).split('\t').next() == Some(*want)
            });
            let Some(i) = found else { break };
            if k + 2 == path.len() {
                id = GetMenuItemID(m, i);
            } else {
                m = GetSubMenu(m, i);
                if m.is_null() {
                    break;
                }
            }
        }
        DestroyMenu(root);
    }
    id != 0 && id != u32::MAX && g.execute(id - 1) // execute takes the id relative to fill's base
}

/// foobar2000's own track menu (Properties, Convert, ReplayGain, Tagging...) for the active playlist's selection.
pub struct ContextMenu(Ptr);
impl ContextMenu {
    pub fn playlist_selection() -> Option<ContextMenu> {
        let m = get(&CONTEXTMENU_MANAGER)?;
        unsafe { svc!(m, 4, (u32) -> (), 1 /*show shortcuts*/) }; // init_context_playlist
        Some(ContextMenu(m))
    }
    /// The same menu for the given tracks (library albums, album page rows).
    pub fn for_tracks(handles: &[Ptr]) -> Option<ContextMenu> {
        Self::for_tracks_flags(handles, 1)
    }
    /// `flags` (contextmenu_manager.h:88-95): 1 show shortcuts, 8 the full menu, also what the user hid.
    pub fn for_tracks_flags(handles: &[Ptr], flags: u32) -> Option<ContextMenu> {
        // pfc::list_base_const_t<metadb_handle_ptr>: vtable [get_count, get_item_ex], no destructor slot
        #[repr(C)]
        struct List {
            vtbl: *const ListVt,
            items: *const Ptr,
            n: usize,
        }
        #[repr(C)]
        struct ListVt {
            count: unsafe extern "system" fn(*const List) -> usize,
            item: unsafe extern "system" fn(*const List, *mut *mut Service, usize),
        }
        unsafe extern "system" fn count(l: *const List) -> usize {
            (*l).n
        }
        unsafe extern "system" fn item(l: *const List, out: *mut *mut Service, i: usize) {
            let new = (*(*l).items.add(i)).clone(); // service_ptr_t assignment: add_ref the new, release the old
            let old = std::ptr::replace(out, new.0);
            std::mem::forget(new);
            drop(Ptr(old));
        }
        static VT: ListVt = ListVt { count, item };
        let m = get(&CONTEXTMENU_MANAGER)?;
        let list = List { vtbl: &VT, items: handles.as_ptr(), n: handles.len() };
        unsafe { svc!(m, 3, (*const List, u32) -> (), &list, flags) }; // init_context(data, flags)
        Some(ContextMenu(m))
    }
    /// The command at `path` (labels, e.g. ["Playback Statistics", "Rating", "5"]) exists; `run` also executes it.
    pub fn run_path(&self, path: &[&str], run: bool) -> bool {
        unsafe {
            let n = find_node(svc!(self.0, 5, () -> *mut c_void), path); // get_root
            if n.is_null() {
                return false;
            }
            if run {
                crate::win::with_host_dpi(|| node_fn::<unsafe extern "system" fn(*mut c_void)>(n, 6)(n)); // execute
            }
            true
        }
    }
    /// Appends the items to `hmenu`; command ids are `base` + the node's id.
    pub fn fill(&self, hmenu: *mut c_void, base: u32) {
        unsafe { build_context(hmenu, svc!(self.0, 5, () -> *mut c_void), base) } // get_root
    }
    pub fn execute(&self, id: u32) {
        unsafe {
            let n = svc!(self.0, 6, (u32) -> *mut c_void, id); // find_by_id
            if !n.is_null() {
                crate::win::with_host_dpi(|| node_fn::<unsafe extern "system" fn(*mut c_void)>(n, 6)(n)); // execute
            }
        }
    }
}

/// contextmenu_node is a plain C++ object (not a service): vtable slot `slot` of node `n`.
unsafe fn node_fn<F: Copy>(n: *mut c_void, slot: usize) -> F {
    let table = *(n as *const *const usize);
    std::mem::transmute_copy(&*table.add(slot))
}

/// The command node reached from popup `parent` by the labels in `path`; null when there is none.
/// A label is also looked for inside other submenus: the user can regroup the context menu.
unsafe fn find_node(parent: *mut c_void, path: &[&str]) -> *mut c_void {
    type U32 = unsafe extern "system" fn(*mut c_void) -> u32;
    if parent.is_null() || path.is_empty() || node_fn::<U32>(parent, 0)(parent) != 0 {
        return std::ptr::null_mut();
    }
    let count = node_fn::<unsafe extern "system" fn(*mut c_void) -> usize>(parent, 2)(parent);
    for i in 0..count {
        let c = node_fn::<unsafe extern "system" fn(*mut c_void, usize) -> *mut c_void>(parent, 3)(parent, i);
        let kind = if c.is_null() { 2 } else { node_fn::<U32>(c, 0)(c) };
        if kind == 2 {
            continue;
        }
        let named = cstr(node_fn::<unsafe extern "system" fn(*mut c_void) -> *const c_char>(c, 1)(c)).eq_ignore_ascii_case(path[0]);
        let found = match (named, kind, path.len()) {
            (true, 1, 1) => c,
            (true, 0, 2..) => find_node(c, &path[1..]),
            (false, 0, _) => find_node(c, path),
            _ => std::ptr::null_mut(),
        };
        if !found.is_null() {
            return found;
        }
    }
    std::ptr::null_mut()
}

/// SDK contextmenu_manager::win32_build_menu: 0 popup, 1 command, 2 separator.
unsafe fn build_context(m: *mut c_void, parent: *mut c_void, base: u32) {
    use crate::win::*;
    type U32 = unsafe extern "system" fn(*mut c_void) -> u32;
    if parent.is_null() || node_fn::<U32>(parent, 0)(parent) != 0 {
        return;
    }
    let count = node_fn::<unsafe extern "system" fn(*mut c_void) -> usize>(parent, 2)(parent);
    for i in 0..count {
        let c = node_fn::<unsafe extern "system" fn(*mut c_void, usize) -> *mut c_void>(parent, 3)(parent, i);
        if c.is_null() {
            continue;
        }
        let name = cstr(node_fn::<unsafe extern "system" fn(*mut c_void) -> *const c_char>(c, 1)(c)).replace('&', "&&");
        let flags = node_fn::<U32>(c, 4)(c);
        let w = if flags & 1 != 0 { MF_CHECKED } else { 0 } | if flags & 6 != 0 { MF_GRAYED } else { 0 };
        let label = crate::gfx::utf16(&format!("{name}\0"));
        match node_fn::<U32>(c, 0)(c) {
            0 => {
                let sub = CreatePopupMenu();
                AppendMenuW(m, MF_POPUP | w, sub as usize, label.as_ptr());
                build_context(sub, c, base);
            }
            2 => {
                AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            }
            _ => {
                AppendMenuW(m, MF_STRING | w, (base + node_fn::<U32>(c, 5)(c)) as usize, label.as_ptr());
            }
        }
    }
}

/// output_manager_v2 (core, foobar2000 1.4+): the output devices and the one in use.
fn output_v2() -> Option<Ptr> {
    query(&get(&OUTPUT_MANAGER)?, &OUTPUT_MANAGER_V2)
}

/// (name, output, device) for every device, and the index of the device in use.
pub fn output_devices() -> (Vec<(String, Guid, Guid)>, Option<usize>) {
    #[repr(C)]
    struct Cb {
        vtbl: *const unsafe extern "system" fn(*mut Cb, *const c_char, *const Guid, *const Guid),
        list: Vec<(String, Guid, Guid)>,
    }
    unsafe extern "system" fn on_device(cb: *mut Cb, name: *const c_char, o: *const Guid, d: *const Guid) {
        (*cb).list.push((cstr(name), *o, *d));
    }
    static VT: [unsafe extern "system" fn(*mut Cb, *const c_char, *const Guid, *const Guid); 1] = [on_device];
    let Some(m) = output_v2() else { return (Vec::new(), None) };
    let mut cb = Cb { vtbl: VT.as_ptr(), list: Vec::new() };
    let mut cfg = [0u8; 48]; // outputCoreConfig_t: output GUID, device GUID, buffer, flags, bit depth
    unsafe {
        svc!(m, 7, (*mut Cb) -> (), &mut cb); // listDevices
        svc!(m, 4, (*mut u8, usize) -> (), cfg.as_mut_ptr(), cfg.len()); // getCoreConfig
        let (o, d) = (std::ptr::read_unaligned(cfg.as_ptr() as *const Guid), std::ptr::read_unaligned(cfg.as_ptr().add(16) as *const Guid));
        let cur = cb.list.iter().position(|(_, lo, ld)| *lo == o && *ld == d);
        (cb.list, cur)
    }
}

pub fn set_output_device(o: &Guid, d: &Guid) {
    if let Some(m) = output_v2() {
        unsafe { svc!(m, 6, (*const Guid, *const Guid) -> (), o, d) } // setCoreConfigDevice
    }
}

/// dsp_config_manager_v2 (dsp_manager.h:96, foobar2000 1.4+): the DSP presets the user saved.
fn dsp_v2() -> Option<Ptr> {
    query(&get(&DSP_CONFIG_MANAGER)?, &DSP_CONFIG_MANAGER_V2)
}
/// Names of the saved DSP presets and the selected one. Slots: 9 count, 10 name, 13 selected.
pub fn dsp_presets() -> (Vec<String>, Option<usize>) {
    let Some(m) = dsp_v2() else { return (Vec::new(), None) };
    unsafe {
        let n = svc!(m, 9, () -> usize);
        let names: Vec<String> = (0..n)
            .map(|i| {
                let mut s = PfcStr::new();
                svc!(m, 10, (usize, *mut c_void) -> (), i, s.ptr());
                s.as_str().to_string()
            })
            .collect();
        let cur = svc!(m, 13, () -> usize);
        (names, (cur < n).then_some(cur))
    }
}
pub fn select_dsp_preset(i: usize) {
    if let Some(m) = dsp_v2() {
        unsafe {
            if i < svc!(m, 9, () -> usize) {
                svc!(m, 12, (usize) -> (), i);
            }
        }
    }
}

// ---------- signal path: ReplayGain mode, DSP chain ----------

const REPLAYGAIN_MANAGER: Guid = Guid::new(0xa00cb77d, 0xed72, 0x4031, [0x80, 0x6b, 0x4e, 0x45, 0xaf, 0x99, 0x52, 0x41]);
const DSP_CONFIG_MANAGER: Guid = Guid::new(0xee65d408, 0x70d6, 0x40f6, [0x94, 0x0d, 0xd9, 0xf5, 0x37, 0xf1, 0xbe, 0xf1]);
const DSP_CONFIG_MANAGER_V2: Guid = Guid::new(0x660c3fdb, 0x16d5, 0x49d5, [0x87, 0xec, 0x98, 0x76, 0x6d, 0x67, 0x26, 0x4f]);
const DSP_CONFIG_MANAGER_V3: Guid = Guid::new(0xc8043869, 0xa1a9, 0x4089, [0xa3, 0x83, 0x94, 0xd9, 0x3b, 0xdd, 0xbb, 0xc7]);
const DSP_ENTRY: Guid = Guid::new(0x0d048731, 0x8aa8, 0x4704, [0x8a, 0xd6, 0x18, 0x9e, 0x24, 0xd4, 0x8c, 0x88]);

/// Every instance of a service class (service_enum_create with an index).
fn all(class: &Guid) -> Vec<Ptr> {
    let Some(api) = api() else { return Vec::new() };
    let api = api as *const Api as *mut Api;
    unsafe {
        let v = &*(*api).vtbl;
        let cls = (v.find_class)(api, class);
        (0..(v.get_count)(api, cls))
            .filter_map(|i| {
                let mut out: *mut Service = std::ptr::null_mut();
                ((v.create)(api, &mut out, cls, i) && !out.is_null()).then(|| Ptr(out))
            })
            .collect()
    }
}

/// Core playback ReplayGain settings (replaygain_manager slot 3 get_core_settings, replaygain.h:53):
/// (source mode, processing mode), t_replaygain_config's first two fields.
pub fn replaygain_mode() -> Option<(u32, u32)> {
    let m = get(&REPLAYGAIN_MANAGER)?;
    let mut cfg = [0u32; 4]; // source, processing, preamp without RG, preamp with RG (floats)
    unsafe { svc!(m, 3, (*mut u32) -> (), cfg.as_mut_ptr()) };
    Some((cfg[0], cfg[1]))
}

// dsp_chain_config and dsp_preset written in Rust (dsp.h:629 and :238, no service_base, no
// virtual destructor): the core copies its chain into ours through insert_item / remove_mask.
#[repr(C)]
struct Preset {
    vtbl: *const PresetVtbl,
    owner: Guid,
    data: Vec<u8>,
}
#[repr(C)]
struct PresetVtbl {
    get_owner: unsafe extern "system" fn(*const Preset, *mut Guid) -> *mut Guid,
    set_owner: unsafe extern "system" fn(*mut Preset, *const Guid),
    get_data: unsafe extern "system" fn(*const Preset) -> *const c_void,
    get_data_size: unsafe extern "system" fn(*const Preset) -> usize,
    set_data: unsafe extern "system" fn(*mut Preset, *const c_void, usize),
    set_data_from_stream: unsafe extern "system" fn(*mut Preset, *mut c_void, usize, *mut c_void),
}
#[repr(C)]
struct Chain {
    vtbl: *const ChainVtbl,
    items: Vec<Box<Preset>>,
}
#[repr(C)]
struct ChainVtbl {
    get_count: unsafe extern "system" fn(*const Chain) -> usize,
    get_item: unsafe extern "system" fn(*const Chain, usize) -> *const Preset,
    replace_item: unsafe extern "system" fn(*mut Chain, *const c_void, usize),
    insert_item: unsafe extern "system" fn(*mut Chain, *const c_void, usize),
    remove_mask: unsafe extern "system" fn(*mut Chain, *const c_void),
}
unsafe extern "system" fn pr_get_owner(p: *const Preset, out: *mut Guid) -> *mut Guid {
    *out = (*p).owner;
    out
}
unsafe extern "system" fn pr_set_owner(p: *mut Preset, g: *const Guid) {
    (*p).owner = *g;
}
unsafe extern "system" fn pr_get_data(p: *const Preset) -> *const c_void {
    (*p).data.as_ptr() as *const c_void
}
unsafe extern "system" fn pr_get_size(p: *const Preset) -> usize {
    (*p).data.len()
}
unsafe extern "system" fn pr_set_data(p: *mut Preset, d: *const c_void, n: usize) {
    (*p).data = bytes(d, n);
}
unsafe fn bytes(d: *const c_void, n: usize) -> Vec<u8> {
    if d.is_null() || n == 0 { Vec::new() } else { std::slice::from_raw_parts(d as *const u8, n).to_vec() }
}
unsafe extern "system" fn pr_set_stream(_: *mut Preset, _: *mut c_void, _: usize, _: *mut c_void) {}
static PRESET_VT: PresetVtbl = PresetVtbl { get_owner: pr_get_owner, set_owner: pr_set_owner, get_data: pr_get_data, get_data_size: pr_get_size, set_data: pr_set_data, set_data_from_stream: pr_set_stream };

/// Copy of a foreign `const dsp_preset&`, read through its own vtable.
unsafe fn preset_copy(p: *const c_void) -> Preset {
    let p = p as *const Preset;
    let vt = &*(*p).vtbl;
    let mut g = Guid::new(0, 0, 0, [0; 8]);
    (vt.get_owner)(p, &mut g);
    Preset { vtbl: &PRESET_VT, owner: g, data: bytes((vt.get_data)(p), (vt.get_data_size)(p)) }
}
unsafe extern "system" fn ch_count(c: *const Chain) -> usize {
    (*c).items.len()
}
unsafe extern "system" fn ch_get(c: *const Chain, i: usize) -> *const Preset {
    let items = &(*c).items;
    &*items[i.min(items.len().saturating_sub(1))] // the core asks only below get_count
}
unsafe extern "system" fn ch_replace(c: *mut Chain, p: *const c_void, i: usize) {
    let n = preset_copy(p);
    if let Some(it) = (&mut (*c).items).get_mut(i) {
        **it = n;
    }
}
unsafe extern "system" fn ch_insert(c: *mut Chain, p: *const c_void, i: usize) {
    let n = preset_copy(p);
    let items = &mut (*c).items;
    items.insert(i.min(items.len()), Box::new(n));
}
unsafe extern "system" fn ch_remove_mask(c: *mut Chain, mask: *const c_void) {
    // foreign bit_array: slot 0 is get(n)
    let get: unsafe extern "system" fn(*const c_void, usize) -> bool = std::mem::transmute(**(mask as *const *const usize));
    let mut i = 0;
    (*c).items.retain(|_| {
        i += 1;
        !get(mask, i - 1)
    });
}
static CHAIN_VT: ChainVtbl = ChainVtbl { get_count: ch_count, get_item: ch_get, replace_item: ch_replace, insert_item: ch_insert, remove_mask: ch_remove_mask };

/// Names of the DSPs in the core playback chain, in order (dsp_config_manager slot 3
/// get_core_settings; names from dsp_entry slot 6 get_guid and slot 3 get_name, dsp.h:364-367).
pub fn dsp_chain_names() -> Option<Vec<String>> {
    let m = get(&DSP_CONFIG_MANAGER)?;
    let mut chain = Chain { vtbl: &CHAIN_VT, items: Vec::new() };
    unsafe { svc!(m, 3, (*mut Chain) -> (), &mut chain) };
    if chain.items.is_empty() {
        return Some(Vec::new());
    }
    let entries: Vec<(Guid, Ptr)> = all(&DSP_ENTRY)
        .into_iter()
        .map(|e| {
            let mut g = Guid::new(0, 0, 0, [0; 8]);
            unsafe { svc!(e, 6, (*mut Guid) -> *mut Guid, &mut g) };
            (g, e)
        })
        .collect();
    Some(
        chain
            .items
            .iter()
            .map(|p| match entries.iter().find(|(g, _)| *g == p.owner) {
                Some((_, e)) => {
                    let mut s = PfcStr::new();
                    unsafe { svc!(e, 3, (*mut c_void) -> (), s.ptr()) };
                    s.as_str().to_string()
                }
                None => "?".to_string(),
            })
            .collect(),
    )
}

/// foo_dsp_eq's DSP. Its preset is 18 bytes, one per band: dB + 20.
const DSP_EQ: Guid = Guid::new(0x82aef845, 0xdcc3, 0x4da5, [0x9d, 0x80, 0xe9, 0xa9, 0x72, 0xb2, 0x14, 0x0d]);

/// None: no equalizer component, or one whose data Nova does not know. Some(None): not in the chain (off).
pub fn eq_get() -> Option<Option<crate::eq::Values>> {
    let m = get(&DSP_CONFIG_MANAGER)?;
    let mut chain = Chain { vtbl: &CHAIN_VT, items: Vec::new() };
    unsafe { svc!(m, 3, (*mut Chain) -> (), &mut chain) };
    match chain.items.iter().find(|p| p.owner == DSP_EQ) {
        Some(p) => {
            let d: &[u8; crate::eq::BANDS] = p.data.as_slice().try_into().ok()?;
            d.iter().all(|b| *b <= 40).then(|| Some(d.map(|b| b as i8 - 20)))
        }
        None => all(&DSP_ENTRY)
            .iter()
            .any(|e| {
                let mut g = Guid::new(0, 0, 0, [0; 8]);
                unsafe { svc!(e, 6, (*mut Guid) -> *mut Guid, &mut g) };
                g == DSP_EQ
            })
            .then_some(None),
    }
}
/// Every DSP of the playback chain with its settings, in order. None: no core.
pub fn dsp_chain() -> Option<Vec<(Guid, Vec<u8>)>> {
    let m = get(&DSP_CONFIG_MANAGER)?;
    let mut chain = Chain { vtbl: &CHAIN_VT, items: Vec::new() };
    unsafe { svc!(m, 3, (*mut Chain) -> (), &mut chain) };
    Some(chain.items.iter().map(|p| (p.owner, p.data.clone())).collect())
}
pub fn dsp_chain_set(v: &[(Guid, Vec<u8>)]) {
    let Some(m) = get(&DSP_CONFIG_MANAGER) else { return };
    let chain = Chain { vtbl: &CHAIN_VT, items: v.iter().map(|(owner, data)| Box::new(Preset { vtbl: &PRESET_VT, owner: *owner, data: data.clone() })).collect() };
    unsafe { svc!(m, 4, (*const Chain) -> (), &chain) }; // set_core_settings
}
/// Puts the equalizer with these values into the playback chain, or takes it out. The other DSPs go back
/// as they came; a new equalizer comes first, so a limiter in the chain still works on its output.
pub fn eq_set(v: Option<&crate::eq::Values>) {
    let Some(m) = get(&DSP_CONFIG_MANAGER) else { return };
    let mut chain = Chain { vtbl: &CHAIN_VT, items: Vec::new() };
    unsafe { svc!(m, 3, (*mut Chain) -> (), &mut chain) };
    let at = chain.items.iter().position(|p| p.owner == DSP_EQ);
    match (at, v) {
        (Some(i), None) => drop(chain.items.remove(i)),
        (None, None) => return,
        (at, Some(v)) => {
            let data = v.map(|x| (x + 20) as u8).to_vec();
            match at {
                Some(i) => chain.items[i].data = data,
                None => chain.items.insert(0, Box::new(Preset { vtbl: &PRESET_VT, owner: DSP_EQ, data })),
            }
        }
    }
    unsafe { svc!(m, 4, (*const Chain) -> (), &chain) }; // set_core_settings
}
/// dsp_config_manager_v3 slot 14 acquire_live_edit_scope (dsp_manager.h:122): keep it while DSPs are being edited.
pub fn dsp_live_edit() -> Option<Ptr> {
    let m = query(&get(&DSP_CONFIG_MANAGER)?, &DSP_CONFIG_MANAGER_V3)?;
    let mut out = Ptr::null();
    unsafe { svc!(m, 14, (*mut *mut Service) -> *mut *mut Service, &mut out.0) };
    (!out.is_null()).then_some(out)
}

// ---------- titleformat ----------

pub struct Script(Ptr);
impl Script {
    pub fn compile(spec: &str) -> Option<Script> {
        let c = get(&TITLEFORMAT_COMPILER)?;
        let spec = std::ffi::CString::new(spec).ok()?;
        let mut out = Ptr::null();
        unsafe { svc!(c, 3, (*mut *mut Service, *const c_char) -> bool, &mut out.0, spec.as_ptr()) };
        (!out.is_null()).then_some(Script(out))
    }
    /// Formats a metadb_handle (metadb_handle slot 4: format_title).
    pub fn format(&self, track: &Ptr, out: &mut PfcStr) {
        out.buf.clear();
        out.buf.push(0);
        if track.is_null() {
            return;
        }
        unsafe {
            svc!(track, 4, (*mut c_void, *mut c_void, *const *mut Service, *mut c_void) -> bool,
                std::ptr::null_mut(), out.ptr(), &self.0 .0, std::ptr::null_mut());
        }
    }
    pub fn raw(&self) -> *const *mut Service {
        &self.0 .0
    }
}

/// Path of a track (metadb_handle slot 3 -> playable_location slot 0).
/// Path (as the core spells it) and subsong of a metadb_handle: get_location is slot 3, and
/// playable_location.h:14-17 has get_path at 0 and get_subsong at 2.
/// # Safety
/// `track` is null or a live metadb_handle; the path lives as long as it does.
pub unsafe fn raw_location(track: *mut Service) -> Option<(*const c_char, u32)> {
    if track.is_null() {
        return None;
    }
    let get_location: unsafe extern "system" fn(*mut Service) -> *mut Service = std::mem::transmute(*((*track).vtbl as *const usize).add(3));
    let loc = get_location(track);
    if loc.is_null() {
        return None;
    }
    let v = (*loc).vtbl as *const usize;
    let get_path: unsafe extern "system" fn(*mut Service) -> *const c_char = std::mem::transmute(*v);
    let get_subsong: unsafe extern "system" fn(*mut Service) -> u32 = std::mem::transmute(*v.add(2));
    let p = get_path(loc);
    (!p.is_null()).then(|| (p, get_subsong(loc)))
}
pub fn track_location(track: &Ptr) -> Option<(String, u32)> {
    unsafe { raw_location(track.0).map(|(p, n)| (cstr(p), n)) }
}
/// Tells the whole player that what Nova's %play_count% or %rating% says about `track` changed (metadb.h:63,
/// metadb_io slot 15: dispatch_refresh).
pub fn refresh_track(track: &Ptr) {
    if let Some(io) = get(&METADB_IO) {
        let list = HandleList { vtbl: &HL_VTBL, items: std::slice::from_ref(track) };
        unsafe { svc!(io, 15, (*const HandleList) -> (), &list) }
    }
}

/// `track_location` with a place on disk the file functions understand. A portable foobar2000 writes files on its
/// own drive as "file-relative://..\..\x"; only the core knows what that is relative to.
pub fn track_file(track: &Ptr) -> Option<(String, u32)> {
    thread_local!(static PATH: Option<&'static Script> = Script::compile("%path%").map(|s| &*Box::leak(Box::new(s))));
    let (p, n) = track_location(track)?;
    if p.contains("file-relative://") {
        if let Some(full) = PATH.with(|s| s.map(|s| { let mut o = PfcStr::new(); s.format(track, &mut o); o.as_str().to_string() })).filter(|f| !f.is_empty()) {
            return Some((format!("file://{full}"), n));
        }
    }
    Some((p, n))
}
/// Where a track is: "C:\..." for local files, else its address.
pub fn track_path(track: &Ptr) -> String {
    let p = track_file(track).map_or(String::new(), |t| t.0);
    p.strip_prefix("file://").map(str::to_string).unwrap_or(p)
}

// ---------- playback_control ----------

pub struct Playback(Ptr);
pub const CMD_PLAY: u32 = 1;
pub const CMD_NEXT: u32 = 2;
pub const CMD_PREV: u32 = 3;
pub const CMD_RAND: u32 = 5;
impl Playback {
    pub fn get() -> Option<Playback> {
        get(&PLAYBACK_CONTROL).map(Playback)
    }
    pub fn stop_after_current(&self) -> bool {
        unsafe { svc!(self.0, 9, () -> bool) }
    }
    pub fn set_stop_after_current(&self, on: bool) {
        unsafe { svc!(self.0, 10, (bool) -> (), on) }
    }
    pub fn now_playing(&self) -> Option<Ptr> {
        let mut out = Ptr::null();
        let ok = unsafe { svc!(self.0, 3, (*mut *mut Service) -> bool, &mut out.0) };
        (ok && !out.is_null()).then_some(out)
    }
    pub fn start(&self, cmd: u32) {
        unsafe { svc!(self.0, 4, (u32, bool) -> (), cmd, false) }
    }
    pub fn stop(&self) {
        unsafe { svc!(self.0, 5, () -> ()) }
    }
    pub fn is_playing(&self) -> bool {
        unsafe { svc!(self.0, 6, () -> bool) }
    }
    pub fn is_paused(&self) -> bool {
        unsafe { svc!(self.0, 7, () -> bool) }
    }
    pub fn pause(&self, p: bool) {
        unsafe { svc!(self.0, 8, (bool) -> (), p) }
    }
    /// dB, 0 = max, -100 = mute
    pub fn set_volume(&self, db: f32) {
        unsafe { svc!(self.0, 11, (f32) -> (), db) }
    }
    pub fn volume(&self) -> f32 {
        unsafe { svc!(self.0, 12, () -> f32) }
    }
    pub fn seek(&self, t: f64) {
        unsafe { svc!(self.0, 16, (f64) -> (), t) }
    }
    pub fn can_seek(&self) -> bool {
        unsafe { svc!(self.0, 18, () -> bool) }
    }
    pub fn position(&self) -> f64 {
        unsafe { svc!(self.0, 19, () -> f64) }
    }
    /// Formats the playing track including dynamic info (streams).
    pub fn format(&self, s: &Script, out: &mut PfcStr) -> bool {
        out.buf.clear();
        out.buf.push(0);
        unsafe {
            svc!(self.0, 20, (*mut c_void, *mut c_void, *const *mut Service, *mut c_void, u32) -> bool,
                std::ptr::null_mut(), out.ptr(), s.raw(), std::ptr::null_mut(), 3 /*display_level_all*/)
        }
    }
}

// ---------- play_callback (plain interface, ours) ----------

pub enum Event {
    NewTrack,
    Stop,
    /// Stopped because there was no track left to play.
    Ended,
    Seek,
    Pause,
    Edited,
    Volume,
    DynamicInfo,
    PlaylistChanged,
    /// Selection or focus moved: no row text changed.
    Selection,
    /// The core asks to scroll the active playlist to this item.
    EnsureVisible(usize),
    Order,
    LibraryChanged,
    QueueChanged,
}

#[repr(C)]
struct PlayCbVtbl {
    starting: unsafe extern "system" fn(*mut c_void, u32, bool),
    new_track: unsafe extern "system" fn(*mut c_void, *mut *mut Service),
    stop: unsafe extern "system" fn(*mut c_void, u32),
    seek: unsafe extern "system" fn(*mut c_void, f64),
    pause: unsafe extern "system" fn(*mut c_void, bool),
    edited: unsafe extern "system" fn(*mut c_void, *mut *mut Service),
    dynamic_info: unsafe extern "system" fn(*mut c_void, *const c_void),
    dynamic_info_track: unsafe extern "system" fn(*mut c_void, *const c_void),
    time: unsafe extern "system" fn(*mut c_void, f64),
    volume: unsafe extern "system" fn(*mut c_void, f32),
}
unsafe extern "system" fn pc_starting(_: *mut c_void, _: u32, _: bool) {}
unsafe extern "system" fn pc_new_track(_: *mut c_void, t: *mut *mut Service) {
    drop(Ptr(*t)); // callee owns by-value argument
    crate::ui::event(Event::NewTrack);
}
unsafe extern "system" fn pc_stop(_: *mut c_void, reason: u32) {
    // reason 2 = starting another track: NewTrack follows, avoid a flash of the stopped state
    // reason 1 = end of file: the list is over, or "stop after current" (also the sleep timer's) ended it
    if reason == 1 && Playback::get().is_some_and(|p| !p.stop_after_current()) {
        crate::ui::event(Event::Ended);
    } else if reason != 2 {
        crate::ui::event(Event::Stop);
    }
}
unsafe extern "system" fn pc_seek(_: *mut c_void, _: f64) {
    crate::ui::event(Event::Seek);
}
unsafe extern "system" fn pc_pause(_: *mut c_void, _: bool) {
    crate::ui::event(Event::Pause);
}
unsafe extern "system" fn pc_edited(_: *mut c_void, t: *mut *mut Service) {
    drop(Ptr(*t));
    crate::ui::event(Event::Edited);
}
unsafe extern "system" fn pc_dyn(_: *mut c_void, _: *const c_void) {
    crate::ui::event(Event::DynamicInfo);
}
unsafe extern "system" fn pc_time(_: *mut c_void, _: f64) {} // our timer is finer
unsafe extern "system" fn pc_volume(_: *mut c_void, _: f32) {
    crate::ui::event(Event::Volume);
}
static PLAY_CB_VTBL: PlayCbVtbl = PlayCbVtbl {
    starting: pc_starting,
    new_track: pc_new_track,
    stop: pc_stop,
    seek: pc_seek,
    pause: pc_pause,
    edited: pc_edited,
    dynamic_info: pc_dyn,
    dynamic_info_track: pc_dyn,
    time: pc_time,
    volume: pc_volume,
};
static PLAY_CB: crate::Shared<*const PlayCbVtbl> = crate::Shared(&PLAY_CB_VTBL);
fn play_cb_ptr() -> *mut c_void {
    &PLAY_CB.0 as *const _ as *mut c_void
}

// ---------- playlist_callback_single (ours) ----------
#[repr(C)]
struct PlCbVtbl([unsafe extern "system" fn(); 19]);
unsafe extern "system" fn pl_changed() {
    crate::ui::event(Event::PlaylistChanged);
}
unsafe extern "system" fn pl_ignore() {}
unsafe extern "system" fn pl_selection() {
    crate::ui::event(Event::Selection);
}
unsafe extern "system" fn pl_order() {
    crate::ui::event(Event::Order);
}
unsafe extern "system" fn pl_ensure(_: *mut c_void, item: usize) {
    crate::ui::event(Event::EnsureVisible(item));
}
// Extra args are ignored (win64: caller cleans the stack). Selection and focus have their own event:
// they fire on every click and must not cost a title-format pass over the whole playlist.
static PL_CB_VTBL: PlCbVtbl = PlCbVtbl([
    pl_changed, pl_changed, pl_ignore, pl_changed, pl_selection, // added, reordered, removing, removed, selection
    pl_selection, pl_changed, pl_changed, pl_changed, // focus, modified, modified_fromplayback, replaced
    unsafe { std::mem::transmute::<unsafe extern "system" fn(*mut c_void, usize), unsafe extern "system" fn()>(pl_ensure) }, // ensure_visible
    pl_changed, pl_changed, pl_changed, pl_changed, pl_order, // switch, renamed, locked, default_format, order
    pl_changed, pl_changed, pl_changed, pl_changed, // spare: playlist_callback (non-single) has 19 methods
]);
static PL_CB: crate::Shared<*const PlCbVtbl> = crate::Shared(&PL_CB_VTBL);
fn pl_cb_ptr() -> *mut c_void {
    &PL_CB.0 as *const _ as *mut c_void
}

/// Registers play and playlist callbacks.
pub fn register_callbacks() {
    if let Some(m) = get(&PLAY_CALLBACK_MANAGER) {
        // not on_playback_starting (bit 0), on_playback_time (bit 8: our timer is finer) and
        // on_playback_dynamic_info (bit 6: about once a second on VBR); bit 7 still brings stream titles
        let flags = 0x3FF & !(1 | 1 << 6 | 1 << 8);
        unsafe { svc!(m, 3, (*mut c_void, u32, bool) -> (), play_cb_ptr(), flags, false) };
    }
    if let Some(p) = get(&PLAYLIST_MANAGER) {
        // playlist_manager overload group register_callback(playlist_callback*), (playlist_callback_single*):
        // MSVC puts overloads in reverse declaration order, so slot 50 is the _single variant.
        unsafe { svc!(p, 50, (*mut c_void, u32) -> (), pl_cb_ptr(), 0x7FFF) };
    }
}
pub fn unregister_callbacks() {
    if let Some(m) = get(&PLAY_CALLBACK_MANAGER) {
        unsafe { svc!(m, 4, (*mut c_void) -> (), play_cb_ptr()) };
    }
    if let Some(p) = get(&PLAYLIST_MANAGER) {
        unsafe { svc!(p, 52, (*mut c_void) -> (), pl_cb_ptr()) };
    }
}

// ---------- library_callback and playback_queue_callback (static services, registered in lib.rs) ----------
#[repr(C)]
struct LibCbVtbl {
    base: crate::ServiceBaseVtbl,
    changed: [unsafe extern "system" fn(*mut Service, *const c_void); 3], // on_items_added, removed, modified
}
unsafe extern "system" fn lib_query(this: *mut Service, out: *mut *mut Service, g: *const Guid) -> bool {
    let ok = *g == LIBRARY_CALLBACK;
    if ok {
        crate::service_ptr_assign(out, this);
    }
    ok
}
unsafe extern "system" fn lib_changed(_: *mut Service, _: *const c_void) {
    crate::ui::event(Event::LibraryChanged);
}
static LIB_CB_VTBL: LibCbVtbl = LibCbVtbl {
    base: crate::ServiceBaseVtbl { release: crate::static_refcount, add_ref: crate::static_refcount, query: lib_query },
    changed: [lib_changed; 3],
};
pub static LIB_CB_OBJ: crate::Shared<Service> = crate::Shared(Service { vtbl: &LIB_CB_VTBL.base });

#[repr(C)]
struct QueueCbVtbl {
    base: crate::ServiceBaseVtbl,
    on_changed: unsafe extern "system" fn(*mut Service, u32),
}
unsafe extern "system" fn queue_query(this: *mut Service, out: *mut *mut Service, g: *const Guid) -> bool {
    let ok = *g == PLAYBACK_QUEUE_CALLBACK;
    if ok {
        crate::service_ptr_assign(out, this);
    }
    ok
}
unsafe extern "system" fn queue_changed(_: *mut Service, _origin: u32) {
    crate::ui::event(Event::QueueChanged);
}
static QUEUE_CB_VTBL: QueueCbVtbl = QueueCbVtbl {
    base: crate::ServiceBaseVtbl { release: crate::static_refcount, add_ref: crate::static_refcount, query: queue_query },
    on_changed: queue_changed,
};
pub static QUEUE_CB_OBJ: crate::Shared<Service> = crate::Shared(Service { vtbl: &QUEUE_CB_VTBL.base });

// ---------- dropped files: playlist_incoming_item_filter_v2::process_locations_async ----------
// The core resolves folders, playlists and cue sheets in the background, applies the user's sort
// and filter settings, then hands the tracks to our notify object on the main thread.
static DROP_PLAYLIST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);
static DROP_AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

#[repr(C)]
struct NotifyVtbl {
    base: crate::ServiceBaseVtbl,
    on_completion: unsafe extern "system" fn(*mut Service, *const c_void),
    on_aborted: unsafe extern "system" fn(*mut Service),
}
unsafe extern "system" fn notify_query(this: *mut Service, out: *mut *mut Service, g: *const Guid) -> bool {
    let ok = *g == PROCESS_LOCATIONS_NOTIFY;
    if ok {
        crate::service_ptr_assign(out, this);
    }
    ok
}
/// `items` is the core's own metadb_handle_list: it goes straight back into playlist_insert_items.
/// The drop in DROP_PLAYLIST plays once it is in (radio stations).
static DROP_PLAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
unsafe extern "system" fn notify_done(_: *mut Service, items: *const c_void) {
    let Some(p) = Playlists::get() else { return };
    let pl = DROP_PLAYLIST.load(Ordering::Relaxed);
    let mut pl = if pl < p.count() { pl } else { p.active() };
    if pl >= p.count() {
        // no playlist to drop into: make one, as the core's own "add files" does
        pl = p.create("Default");
        p.set_active(pl);
    }
    let n = p.item_count(pl);
    let at = DROP_AT.load(Ordering::Relaxed).min(n);
    p.undo_backup(pl);
    p.set_selection(pl, &Bits::new(BitsKind::All(true)), &Bits::new(BitsKind::All(false)));
    let all = Bits::new(BitsKind::All(true));
    svc!(p.0, 20, (usize, usize, *const c_void, *const c_void) -> usize, pl, at, items, all.ptr());
    p.set_focus(pl, at);
    if DROP_PLAY.swap(false, Ordering::Relaxed) && p.item_count(pl) > n {
        p.play(pl, at);
    }
}
unsafe extern "system" fn notify_aborted(_: *mut Service) {}
static NOTIFY_VTBL: NotifyVtbl = NotifyVtbl {
    base: crate::ServiceBaseVtbl { release: crate::static_refcount, add_ref: crate::static_refcount, query: notify_query },
    on_completion: notify_done,
    on_aborted: notify_aborted,
};
static NOTIFY_OBJ: crate::Shared<Service> = crate::Shared(Service { vtbl: &NOTIFY_VTBL.base });

/// Adds files, folders, playlists or stream addresses to playlist `pl` at item `at` (usize::MAX: the end)
/// and plays the first one when `play` is set. False when the
/// core has no incoming-item filter v2 (older than 0.9.3).
/// shortcut: one target for all running drops, a second drop before the first finished lands at the newer spot.
pub fn add_locations(paths: &[String], pl: usize, at: usize, parent: *mut c_void, play: bool) -> bool {
    // pfc::list_base_const_t<const char*>: vtable [get_count, get_item_ex]
    #[repr(C)]
    struct Urls {
        vtbl: *const UrlsVt,
        items: Vec<std::ffi::CString>,
    }
    #[repr(C)]
    struct UrlsVt {
        count: unsafe extern "system" fn(*const Urls) -> usize,
        item: unsafe extern "system" fn(*const Urls, *mut *const c_char, usize),
    }
    unsafe extern "system" fn count(l: *const Urls) -> usize {
        (*l).items.len()
    }
    unsafe extern "system" fn item(l: *const Urls, out: *mut *const c_char, n: usize) {
        let items = &(*l).items;
        *out = items.get(n).map_or(std::ptr::null(), |s| s.as_ptr());
    }
    static VT: UrlsVt = UrlsVt { count, item };
    let Some(f) = get(&INCOMING_ITEM_FILTER).and_then(|f| query(&f, &INCOMING_ITEM_FILTER_V2)) else { return false };
    let urls = Urls { vtbl: &VT, items: paths.iter().filter_map(|p| std::ffi::CString::new(p.as_str()).ok()).collect() };
    if urls.items.is_empty() {
        return true;
    }
    DROP_PLAYLIST.store(pl, Ordering::Relaxed);
    DROP_AT.store(at, Ordering::Relaxed);
    DROP_PLAY.store(play, Ordering::Relaxed);
    // by-value service_ptr_t: the callee releases it (a no-op on our static object)
    let mut notify = &NOTIFY_OBJ.0 as *const Service as *mut Service;
    unsafe {
        // slot 11: process_locations_async(urls, op_flags, restrict mask, exclude mask, parent, notify); 4 = op_flag_delay_ui
        svc!(f, 11, (*const Urls, u32, *const c_char, *const c_char, *mut c_void, *mut *mut Service) -> (),
            &urls, 4, std::ptr::null(), std::ptr::null(), parent, &mut notify);
    }
    true
}

// ---------- bit_array (ours) ----------
#[repr(C)]
pub struct Bits {
    vtbl: *const BitsVtbl,
    kind: BitsKind,
}
pub enum BitsKind {
    All(bool),
    One(usize),
    Set(Vec<bool>),
}
#[repr(C)]
struct BitsVtbl {
    get: unsafe extern "system" fn(*const Bits, usize) -> bool,
    find: unsafe extern "system" fn(*const Bits, bool, usize, isize) -> usize,
}
unsafe extern "system" fn bits_get(b: *const Bits, n: usize) -> bool {
    match &(*b).kind {
        BitsKind::All(v) => *v,
        BitsKind::One(i) => *i == n,
        BitsKind::Set(v) => v.get(n).copied().unwrap_or(false),
    }
}
unsafe extern "system" fn bits_find(b: *const Bits, val: bool, start: usize, count: isize) -> usize {
    // pfc semantics: search [start, start+count) (or backwards for negative count), return start+count if none
    if count >= 0 {
        for i in start..start + count as usize {
            if bits_get(b, i) == val {
                return i;
            }
        }
        start + count as usize
    } else {
        let mut i = start as isize;
        let end = start as isize + count;
        while i > end {
            if bits_get(b, i as usize) == val {
                return i as usize;
            }
            i -= 1;
        }
        end as usize
    }
}
static BITS_VTBL: BitsVtbl = BitsVtbl { get: bits_get, find: bits_find };
impl Bits {
    pub fn new(kind: BitsKind) -> Bits {
        Bits { vtbl: &BITS_VTBL, kind }
    }
    fn ptr(&self) -> *const c_void {
        self as *const Bits as *const c_void
    }
}

// ---------- pfc::list_base_const_t<metadb_handle_ptr> (ours) ----------
#[repr(C)]
struct HandleList<'a> {
    vtbl: *const ListVtbl,
    items: &'a [Ptr],
}
#[repr(C)]
struct ListVtbl {
    get_count: unsafe extern "system" fn(*const HandleList) -> usize,
    get_item_ex: unsafe extern "system" fn(*const HandleList, *mut *mut Service, usize),
}
unsafe extern "system" fn hl_count(l: *const HandleList) -> usize {
    let l = &*l;
    l.items.len()
}
unsafe extern "system" fn hl_item(l: *const HandleList, out: *mut *mut Service, n: usize) {
    let l = &*l;
    crate::service_ptr_assign(out, l.items[n].0);
}
static HL_VTBL: ListVtbl = ListVtbl { get_count: hl_count, get_item_ex: hl_item };

// ---------- pfc::list_base_t<t_playback_queue_item> (ours, filled by queue_get_contents) ----------
/// One queue entry; `pl` and `item` are usize::MAX for a track queued without a playlist position.
/// The core clears only one of them when the playlist is deleted (`pl`) or undone (`item`) afterwards.
pub struct QItem {
    pub handle: Ptr,
    pub pl: usize,
    pub item: usize,
}
impl QItem {
    /// It still has a place in a playlist.
    pub fn placed(&self) -> bool {
        self.pl != usize::MAX && self.item != usize::MAX
    }
}
/// t_playback_queue_item as the core sees it (playlist.h:69): metadb_handle_ptr, playlist, item.
#[repr(C)]
struct RawQ {
    h: *mut Service,
    pl: usize,
    item: usize,
}
#[repr(C)]
struct QList {
    vtbl: *const QListVt,
    items: Vec<QItem>,
}
/// pfc/list.h:63-64 (list_base_const_t) then :259-266 (list_base_t), in declaration order.
#[repr(C)]
struct QListVt {
    get_count: unsafe extern "system" fn(*const QList) -> usize,
    get_item_ex: unsafe extern "system" fn(*const QList, *mut RawQ, usize),
    filter_mask: unsafe extern "system" fn(*mut QList, *const c_void),
    insert_items: unsafe extern "system" fn(*mut QList, *const c_void, usize) -> usize,
    reorder_partial: unsafe extern "system" fn(*mut QList, usize, *const usize, usize),
    sort: unsafe extern "system" fn(*mut QList, *mut c_void),
    sort_stable: unsafe extern "system" fn(*mut QList, *mut c_void),
    replace_item: unsafe extern "system" fn(*mut QList, usize, *const RawQ),
    swap_item_with: unsafe extern "system" fn(*mut QList, usize, *mut RawQ),
    swap_items: unsafe extern "system" fn(*mut QList, usize, usize),
}
unsafe extern "system" fn ql_count(l: *const QList) -> usize {
    (*l).items.len()
}
unsafe extern "system" fn ql_get(l: *const QList, out: *mut RawQ, n: usize) {
    let Some(q) = (&(*l).items).get(n) else { return };
    let new = q.handle.clone(); // service_ptr_t assignment: add_ref the new, release the old
    drop(Ptr(std::ptr::replace(&mut (*out).h, new.0)));
    std::mem::forget(new);
    (*out).pl = q.pl;
    (*out).item = q.item;
}
unsafe extern "system" fn ql_filter(l: *mut QList, mask: *const c_void) {
    // foreign bit_array: slot 0 is get(n)
    let get: unsafe extern "system" fn(*const c_void, usize) -> bool = std::mem::transmute(**(mask as *const *const usize));
    let mut i = 0;
    (*l).items.retain(|_| {
        i += 1;
        get(mask, i - 1)
    });
}
unsafe extern "system" fn ql_insert(l: *mut QList, src: *const c_void, base: usize) -> usize {
    let vt = *(src as *const *const usize); // foreign list_base_const_t: get_count, get_item_ex
    let count: unsafe extern "system" fn(*const c_void) -> usize = std::mem::transmute(*vt);
    let item: unsafe extern "system" fn(*const c_void, *mut RawQ, usize) = std::mem::transmute(*vt.add(1));
    let items = &mut (*l).items;
    let base = base.min(items.len());
    for i in 0..count(src) {
        let mut q = RawQ { h: std::ptr::null_mut(), pl: usize::MAX, item: usize::MAX };
        item(src, &mut q, i); // leaves us one reference
        items.insert(base + i, QItem { handle: Ptr(q.h), pl: q.pl, item: q.item });
    }
    base
}
unsafe extern "system" fn ql_reorder(l: *mut QList, base: usize, order: *const usize, count: usize) {
    let items = &mut (*l).items;
    let order = std::slice::from_raw_parts(order, count);
    if base.checked_add(count).is_none_or(|end| end > items.len()) || !crate::queue::is_permutation(order) {
        return;
    }
    let mut old: Vec<Option<QItem>> = items.drain(base..base + count).map(Some).collect();
    for (i, &o) in order.iter().enumerate() {
        if let Some(q) = old[o].take() {
            items.insert(base + i, q);
        }
    }
}
// shortcut: sorting does nothing, queue_get_contents only fills the list; implement if a core ever sorts it
unsafe extern "system" fn ql_sort(_: *mut QList, _: *mut c_void) {}
unsafe extern "system" fn ql_replace(l: *mut QList, i: usize, q: *const RawQ) {
    if let Some(slot) = (&mut (*l).items).get_mut(i) {
        *slot = QItem { handle: Ptr::borrow(&(*q).h), pl: (*q).pl, item: (*q).item };
    }
}
unsafe extern "system" fn ql_swap_with(l: *mut QList, i: usize, q: *mut RawQ) {
    if let Some(slot) = (&mut (*l).items).get_mut(i) {
        std::mem::swap(&mut slot.handle.0, &mut (*q).h);
        std::mem::swap(&mut slot.pl, &mut (*q).pl);
        std::mem::swap(&mut slot.item, &mut (*q).item);
    }
}
unsafe extern "system" fn ql_swap(l: *mut QList, a: usize, b: usize) {
    let items = &mut (*l).items;
    if a < items.len() && b < items.len() {
        items.swap(a, b);
    }
}
static QLIST_VTBL: QListVt = QListVt {
    get_count: ql_count,
    get_item_ex: ql_get,
    filter_mask: ql_filter,
    insert_items: ql_insert,
    reorder_partial: ql_reorder,
    sort: ql_sort,
    sort_stable: ql_sort,
    replace_item: ql_replace,
    swap_item_with: ql_swap_with,
    swap_items: ql_swap,
};

// ---------- playlist_manager ----------

pub struct Playlists(Ptr);
pub struct Row {
    pub handle: Ptr,
    pub selected: bool,
}
impl Playlists {
    pub fn get() -> Option<Playlists> {
        get(&PLAYLIST_MANAGER).map(Playlists)
    }
    pub fn count(&self) -> usize {
        unsafe { svc!(self.0, 3, () -> usize) }
    }
    pub fn active(&self) -> usize {
        unsafe { svc!(self.0, 4, () -> usize) }
    }
    pub fn set_active(&self, i: usize) {
        unsafe { svc!(self.0, 5, (usize) -> (), i) }
    }
    pub fn create(&self, name: &str) -> usize {
        unsafe { svc!(self.0, 9, (*const u8, usize, usize) -> usize, name.as_ptr(), name.len(), usize::MAX) }
    }
    pub fn item_count(&self, pl: usize) -> usize {
        unsafe { svc!(self.0, 11, (usize) -> usize, pl) }
    }
    /// All items with selection state (playlist_enum_items + bit_array_true).
    pub fn items(&self, pl: usize) -> Vec<Row> {
        #[repr(C)]
        struct Cb {
            vtbl: *const unsafe extern "system" fn(*mut Cb, usize, *const *mut Service, bool) -> bool,
            out: Vec<Row>,
        }
        unsafe extern "system" fn on_item(cb: *mut Cb, _i: usize, h: *const *mut Service, sel: bool) -> bool {
            (*cb).out.push(Row { handle: Ptr::borrow(h), selected: sel });
            true
        }
        static VT: unsafe extern "system" fn(*mut Cb, usize, *const *mut Service, bool) -> bool = on_item;
        let mut cb = Cb { vtbl: &VT, out: Vec::with_capacity(self.item_count(pl)) };
        let all = Bits::new(BitsKind::All(true));
        unsafe { svc!(self.0, 12, (usize, *mut Cb, *const c_void) -> (), pl, &mut cb, all.ptr()) };
        cb.out
    }
    /// Selection state of every item, without touching the handles (no reference counting, no formatting).
    pub fn selection(&self, pl: usize) -> Vec<bool> {
        #[repr(C)]
        struct Cb {
            vtbl: *const unsafe extern "system" fn(*mut Cb, usize, *const *mut Service, bool) -> bool,
            out: Vec<bool>,
        }
        unsafe extern "system" fn on_item(cb: *mut Cb, _i: usize, _h: *const *mut Service, sel: bool) -> bool {
            (*cb).out.push(sel);
            true
        }
        static VT: unsafe extern "system" fn(*mut Cb, usize, *const *mut Service, bool) -> bool = on_item;
        let mut cb = Cb { vtbl: &VT, out: Vec::with_capacity(self.item_count(pl)) };
        let all = Bits::new(BitsKind::All(true));
        unsafe { svc!(self.0, 12, (usize, *mut Cb, *const c_void) -> (), pl, &mut cb, all.ptr()) };
        cb.out
    }
    /// `order[i]` = old index of the item that ends up at i (slot 15: playlist_reorder_items).
    pub fn reorder_items(&self, pl: usize, order: &[usize]) -> bool {
        unsafe { svc!(self.0, 15, (usize, *const usize, usize) -> bool, pl, order.as_ptr(), order.len()) }
    }
    pub fn focus(&self, pl: usize) -> usize {
        unsafe { svc!(self.0, 13, (usize) -> usize, pl) }
    }
    pub fn name(&self, pl: usize) -> String {
        let mut s = PfcStr::new();
        unsafe { svc!(self.0, 14, (usize, *mut c_void) -> bool, pl, s.ptr()) };
        s.as_str().to_string()
    }
    pub fn set_selection(&self, pl: usize, affected: &Bits, state: &Bits) {
        unsafe { svc!(self.0, 16, (usize, *const c_void, *const c_void) -> (), pl, affected.ptr(), state.ptr()) }
    }
    pub fn remove_playlists(&self, mask: &Bits) -> bool {
        unsafe { svc!(self.0, 8, (*const c_void) -> bool, mask.ptr()) }
    }
    /// `order[i]` = old index of the playlist that ends up at i.
    pub fn reorder(&self, order: &[usize]) -> bool {
        unsafe { svc!(self.0, 10, (*const usize, usize) -> bool, order.as_ptr(), order.len()) }
    }
    pub fn rename(&self, pl: usize, name: &str) -> bool {
        unsafe { svc!(self.0, 22, (usize, *const u8, usize) -> bool, pl, name.as_ptr(), name.len()) }
    }
    /// A lasting id of every playlist (playlist_manager_v5 slot 73: playlist_get_guid), as hex.
    pub fn guids(&self) -> Vec<Option<String>> {
        let v5 = query(&self.0, &PLAYLIST_MANAGER_V5);
        let hex = |p: &Ptr, i: usize| {
            let mut g = Guid::new(0, 0, 0, [0; 8]);
            unsafe { svc!(p, 73, (*mut Guid, usize) -> *mut Guid, &mut g, i) };
            format!("{:08x}{:04x}{:04x}{:016x}", g.d1, g.d2, g.d3, u64::from_be_bytes(g.d4))
        };
        (0..self.count()).map(|i| v5.as_ref().map(|p| hex(p, i))).collect()
    }
    /// Deleted playlists the core still keeps: (id, name) (playlist_manager_v3 slots 65 recycler_get_count,
    /// 67 recycler_get_name, 68 recycler_get_id).
    pub fn recycler(&self) -> Vec<(u32, String)> {
        let Some(p) = query(&self.0, &PLAYLIST_MANAGER_V3) else { return Vec::new() };
        let mut s = PfcStr::new();
        (0..unsafe { svc!(p, 65, () -> usize) })
            .map(|i| unsafe {
                s.clear();
                svc!(p, 67, (usize, *mut c_void) -> (), i, s.ptr());
                (svc!(p, 68, (usize) -> u32, i), s.as_str().to_string())
            })
            .collect()
    }
    /// Brings a deleted playlist back (slot 70: recycler_restore); false when the recycler no longer has it.
    pub fn recycler_restore(&self, id: u32) -> bool {
        let Some(i) = self.recycler().iter().position(|r| r.0 == id) else { return false };
        query(&self.0, &PLAYLIST_MANAGER_V3).is_some_and(|p| {
            unsafe { svc!(p, 70, (usize) -> (), i) };
            true
        })
    }
    pub fn undo_backup(&self, pl: usize) {
        unsafe { svc!(self.0, 23, (usize) -> (), pl) }
    }
    pub fn undo(&self, pl: usize) -> bool {
        unsafe { svc!(self.0, 24, (usize) -> bool, pl) }
    }
    pub fn redo(&self, pl: usize) -> bool {
        unsafe { svc!(self.0, 25, (usize) -> bool, pl) }
    }
    pub fn sort_by_format(&self, pl: usize, pattern: &str, sel_only: bool) -> bool {
        let z = format!("{pattern}\0");
        unsafe { svc!(self.0, 30, (usize, *const u8, bool) -> bool, pl, z.as_ptr(), sel_only) }
    }
    pub fn remove(&self, pl: usize, mask: &Bits) {
        unsafe { svc!(self.0, 17, (usize, *const c_void) -> bool, pl, mask.ptr()) };
    }
    pub fn set_focus(&self, pl: usize, item: usize) {
        unsafe { svc!(self.0, 19, (usize, usize) -> (), pl, item) }
    }
    pub fn insert(&self, pl: usize, at: usize, items: &[Ptr]) {
        let list = HandleList { vtbl: &HL_VTBL, items };
        let none = Bits::new(BitsKind::All(false));
        unsafe {
            svc!(self.0, 20, (usize, usize, *const HandleList, *const c_void) -> usize,
                pl, at, &list, none.ptr())
        };
    }
    pub fn playing_location(&self) -> Option<(usize, usize)> {
        let (mut p, mut i) = (0usize, 0usize);
        let ok = unsafe { svc!(self.0, 29, (*mut usize, *mut usize) -> bool, &mut p, &mut i) };
        ok.then_some((p, i))
    }
    pub fn order_count(&self) -> usize {
        unsafe { svc!(self.0, 39, () -> usize) }
    }
    pub fn order_name(&self, i: usize) -> String {
        unsafe { cstr(svc!(self.0, 40, (usize) -> *const c_char, i)) }
    }
    pub fn order(&self) -> usize {
        unsafe { svc!(self.0, 42, () -> usize) }
    }
    pub fn set_order(&self, i: usize) {
        unsafe { svc!(self.0, 43, (usize) -> (), i) }
    }
    /// Playback queue (queue_add_item_playlist / queue_get_count).
    pub fn queue_add(&self, pl: usize, item: usize) {
        unsafe { svc!(self.0, 45, (usize, usize) -> (), pl, item) }
    }
    pub fn queue_count(&self) -> usize {
        unsafe { svc!(self.0, 47, () -> usize) }
    }
    /// Position of a playlist item in the queue (slot 49: queue_find_index, "infinite" when absent).
    pub fn queue_find(&self, handle: &Ptr, pl: usize, item: usize) -> Option<usize> {
        // t_playback_queue_item: metadb_handle_ptr, playlist, item; borrowed for the call
        let q: [usize; 3] = [handle.0 as usize, pl, item];
        let i = unsafe { svc!(self.0, 49, (*const [usize; 3]) -> usize, &q) };
        (i != usize::MAX).then_some(i)
    }
    /// One playlist item (playlist_enum_items with a one-bit mask: no other handle is touched).
    pub fn item(&self, pl: usize, i: usize) -> Option<Ptr> {
        #[repr(C)]
        struct Cb {
            vtbl: *const unsafe extern "system" fn(*mut Cb, usize, *const *mut Service, bool) -> bool,
            out: Option<Ptr>,
        }
        unsafe extern "system" fn on_item(cb: *mut Cb, _i: usize, h: *const *mut Service, _sel: bool) -> bool {
            (*cb).out = Some(Ptr::borrow(h));
            false
        }
        static VT: unsafe extern "system" fn(*mut Cb, usize, *const *mut Service, bool) -> bool = on_item;
        if i >= self.item_count(pl) {
            return None;
        }
        let mut cb = Cb { vtbl: &VT, out: None };
        let one = Bits::new(BitsKind::One(i));
        unsafe { svc!(self.0, 12, (usize, *mut Cb, *const c_void) -> (), pl, &mut cb, one.ptr()) };
        cb.out.filter(|p| !p.is_null())
    }
    pub fn queue_remove(&self, mask: &Bits) {
        unsafe { svc!(self.0, 44, (*const c_void) -> (), mask.ptr()) }
    }
    /// The queue in play order (slot 48: queue_get_contents, playlist.h:223).
    pub fn queue_contents(&self) -> Vec<QItem> {
        let mut l = QList { vtbl: &QLIST_VTBL, items: Vec::new() };
        unsafe { svc!(self.0, 48, (*mut QList) -> (), &mut l) };
        l.items
    }
    /// Queues a track that is not tied to a playlist item (slot 46: queue_add_item, playlist.h:221).
    pub fn queue_add_handle(&self, h: &Ptr) {
        let mut tmp = h.clone(); // by-value metadb_handle_ptr: the callee releases it
        unsafe { svc!(self.0, 46, (*mut *mut Service) -> (), &mut tmp.0) };
        std::mem::forget(tmp);
    }
    /// Replaces the queue with `items` (the queue has no reorder call: flush, then add again in order).
    pub fn queue_set(&self, items: &[QItem]) {
        self.queue_remove(&Bits::new(BitsKind::All(true)));
        for q in items {
            if q.placed() {
                self.queue_add(q.pl, q.item);
            } else {
                self.queue_add_handle(&q.handle);
            }
        }
    }
    pub fn play(&self, pl: usize, item: usize) -> bool {
        unsafe { svc!(self.0, 56, (usize, usize) -> bool, pl, item) }
    }
    /// Index of a playlist with this name, creating it if needed.
    pub fn find_or_create(&self, name: &str) -> usize {
        (0..self.count()).find(|&i| self.name(i) == name).unwrap_or_else(|| self.create(name))
    }
}

// ---------- library_manager ----------

pub fn library_items() -> Vec<Ptr> {
    #[repr(C)]
    struct Cb {
        vtbl: *const unsafe extern "system" fn(*mut Cb, *const *mut Service) -> bool,
        out: Vec<Ptr>,
    }
    unsafe extern "system" fn on_item(cb: *mut Cb, h: *const *mut Service) -> bool {
        (*cb).out.push(Ptr::borrow(h));
        true
    }
    static VT: unsafe extern "system" fn(*mut Cb, *const *mut Service) -> bool = on_item;
    let Some(lib) = get(&LIBRARY_MANAGER) else { return Vec::new() };
    let mut cb = Cb { vtbl: &VT, out: Vec::new() };
    unsafe { svc!(lib, 7, (*mut Cb) -> (), &mut cb) };
    cb.out
}

pub fn library_preferences() {
    if let Some(lib) = get(&LIBRARY_MANAGER) {
        crate::win::with_host_dpi(|| unsafe { svc!(lib, 14, () -> ()) });
    }
}

/// Opens foobar2000's Media Library Search window on `query` (library_manager.h:154-156, slot 3: show).
pub fn library_search_show(query: &str) {
    if let (Some(ui), Ok(q)) = (get(&LIBRARY_SEARCH_UI), std::ffi::CString::new(query)) {
        crate::win::with_host_dpi(|| unsafe { svc!(ui, 3, (*const c_char) -> (), q.as_ptr()) });
    }
}

/// Lower-case names of the title-format fields components add (metadb_display_field_provider.h:21-32,
/// slots 3 get_field_count, 4 get_field_name): foo_playcount brings play_count, rating, added, last_played.
pub fn display_fields() -> Vec<String> {
    let mut out = Vec::new();
    let Some(api) = api() else { return out };
    let api = api as *const Api as *mut Api;
    let mut s = PfcStr::new();
    unsafe {
        let v = &*(*api).vtbl;
        let cls = (v.find_class)(api, &DISPLAY_FIELD_PROVIDER);
        for i in 0..(v.get_count)(api, cls) {
            let mut p = Ptr::null();
            if !(v.create)(api, &mut p.0, cls, i) || p.is_null() {
                continue;
            }
            for f in 0..svc!(p, 3, () -> u32) {
                s.clear();
                svc!(p, 4, (u32, *mut c_void) -> (), f, s.ptr());
                out.push(s.as_str().to_ascii_lowercase());
            }
        }
    }
    out
}

// ---------- autoplaylists (autoplaylist.h:104-119) ----------

/// Which of the first `n` playlists are autoplaylists (slot 4: is_client_present).
pub fn autoplaylists(n: usize) -> Vec<bool> {
    let m = get(&AUTOPLAYLIST_MANAGER);
    (0..n).map(|pl| m.as_ref().is_some_and(|m| unsafe { svc!(m, 4, (usize) -> bool, pl) })).collect()
}

/// Slot 7: add_client_simple(query, sort, playlist, flags); flag 1 keeps the playlist sorted.
/// # Safety
/// The core THROWS a C++ exception on a query it cannot parse and on a playlist that is already locked,
/// and an exception that reaches a Rust frame ends the process (docs/MIMARI.md R4). Call it only with a
/// query that crate::smart::check accepted and a playlist created just before.
pub unsafe fn autoplaylist_add(query: &str, sort: &str, pl: usize) -> bool {
    let (Some(m), Ok(q), Ok(s)) = (get(&AUTOPLAYLIST_MANAGER), std::ffi::CString::new(query), std::ffi::CString::new(sort)) else { return false };
    svc!(m, 7, (*const c_char, *const c_char, usize, u32) -> (), q.as_ptr(), s.as_ptr(), pl, !sort.is_empty() as u32);
    true
}

// ---------- visualisation: spectrum ----------

/// audio_chunk implemented in Rust; the core fills it in get_spectrum_absolute.
#[repr(C)]
struct Chunk {
    vtbl: *const ChunkVtbl,
    data: Vec<f64>, // audio_sample is double in 64-bit foobar2000
    srate: u32,
    channels: u32,
    config: u32,
    samples: usize,
}
#[repr(C)]
struct ChunkVtbl {
    get_data_c: unsafe extern "system" fn(*mut Chunk) -> *mut f64,
    get_data: unsafe extern "system" fn(*mut Chunk) -> *mut f64,
    get_data_size: unsafe extern "system" fn(*mut Chunk) -> usize,
    set_data_size: unsafe extern "system" fn(*mut Chunk, usize),
    get_srate: unsafe extern "system" fn(*mut Chunk) -> u32,
    set_srate: unsafe extern "system" fn(*mut Chunk, u32),
    get_channels: unsafe extern "system" fn(*mut Chunk) -> u32,
    get_channel_config: unsafe extern "system" fn(*mut Chunk) -> u32,
    set_channels: unsafe extern "system" fn(*mut Chunk, u32, u32),
    get_sample_count: unsafe extern "system" fn(*mut Chunk) -> usize,
    set_sample_count: unsafe extern "system" fn(*mut Chunk, usize),
}
unsafe extern "system" fn ch_data(c: *mut Chunk) -> *mut f64 {
    (*c).data.as_mut_ptr()
}
unsafe extern "system" fn ch_size(c: *mut Chunk) -> usize {
    (*c).data.len()
}
unsafe extern "system" fn ch_set_size(c: *mut Chunk, n: usize) {
    (*c).data.resize(n, 0.0);
}
unsafe extern "system" fn ch_srate(c: *mut Chunk) -> u32 {
    (*c).srate
}
unsafe extern "system" fn ch_set_srate(c: *mut Chunk, v: u32) {
    (*c).srate = v;
}
unsafe extern "system" fn ch_channels(c: *mut Chunk) -> u32 {
    (*c).channels
}
unsafe extern "system" fn ch_config(c: *mut Chunk) -> u32 {
    (*c).config
}
unsafe extern "system" fn ch_set_channels(c: *mut Chunk, n: u32, cfg: u32) {
    (*c).channels = n;
    (*c).config = cfg;
}
unsafe extern "system" fn ch_samples(c: *mut Chunk) -> usize {
    (*c).samples
}
unsafe extern "system" fn ch_set_samples(c: *mut Chunk, n: usize) {
    (*c).samples = n;
}
static CHUNK_VTBL: ChunkVtbl = ChunkVtbl {
    get_data_c: ch_data,
    get_data: ch_data,
    get_data_size: ch_size,
    set_data_size: ch_set_size,
    get_srate: ch_srate,
    set_srate: ch_set_srate,
    get_channels: ch_channels,
    get_channel_config: ch_config,
    set_channels: ch_set_channels,
    get_sample_count: ch_samples,
    set_sample_count: ch_set_samples,
};

pub struct Spectrum {
    stream: Ptr,
    chunk: Box<Chunk>,
    last: f64, // end of the audio `pcm_new` handed out last, -1 before any
}
/// A reader this many seconds behind (or after a seek) starts fresh instead of getting the whole backlog.
pub const PCM_GAP: f64 = 0.25;
impl Spectrum {
    pub fn new() -> Option<Spectrum> {
        let m = get(&VISUALISATION_MANAGER)?;
        let mut s = Ptr::null();
        unsafe { svc!(m, 3, (*mut *mut Service, u32) -> (), &mut s.0, 0) };
        if s.is_null() {
            return None;
        }
        let chunk = Box::new(Chunk { vtbl: &CHUNK_VTBL, data: Vec::new(), srate: 0, channels: 0, config: 0, samples: 0 });
        Some(Spectrum { stream: s, chunk, last: -1.0 })
    }
    /// Interleaved per-channel data at the playback position: `fft/2` magnitude bins, or with fft 0
    /// `len` seconds of audio. Returns (data, channels, sample rate); None when nothing is playing.
    pub fn raw(&mut self, fft: u32, len: f64) -> Option<(&[f64], usize, u32)> {
        unsafe {
            let mut t = 0.0f64;
            if !svc!(self.stream, 3, (*mut f64) -> bool, &mut t) {
                return None;
            }
            let c: *mut Chunk = &mut *self.chunk;
            let ok = if fft > 0 {
                svc!(self.stream, 5, (*mut Chunk, f64, u32) -> bool, c, t, fft)
            } else {
                svc!(self.stream, 4, (*mut Chunk, f64, f64) -> bool, c, t, len)
            };
            if !ok {
                return None;
            }
        }
        self.filled()
    }

    /// Audio played since the last call, interleaved, with channels and sample rate. After a gap, a seek
    /// or the first call it is the last 33 ms; None when nothing new has played.
    pub fn pcm_new(&mut self) -> Option<(&[f64], usize, u32)> {
        let mut last = self.last;
        let ok = self.fetch_since(&mut last);
        self.last = last;
        if ok { self.filled() } else { None }
    }

    /// Like `pcm_new`, with the caller's own cursor: a second reader (the Loudness view) gets the same
    /// contiguous audio without taking it from the filter bank.
    pub fn pcm_since(&mut self, last: &mut f64) -> Option<(&[f64], usize, u32)> {
        if self.fetch_since(last) { self.filled() } else { None }
    }

    fn fetch_since(&mut self, last: &mut f64) -> bool {
        unsafe {
            let mut t = 0.0f64;
            if !svc!(self.stream, 3, (*mut f64) -> bool, &mut t) {
                *last = -1.0;
                return false;
            }
            if t == *last {
                return false;
            }
            let start = if *last >= 0.0 && t > *last && t - *last < PCM_GAP { *last } else { (t - 0.033).max(0.0) };
            *last = t;
            if t <= start {
                return false;
            }
            let c: *mut Chunk = &mut *self.chunk;
            svc!(self.stream, 4, (*mut Chunk, f64, f64) -> bool, c, start, t - start)
        }
    }

    fn filled(&self) -> Option<(&[f64], usize, u32)> {
        let ch = self.chunk.channels.max(1) as usize;
        let n = self.chunk.samples;
        if self.chunk.data.len() < n * ch || n == 0 {
            return None;
        }
        Some((&self.chunk.data[..n * ch], ch, self.chunk.srate))
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfc_string_roundtrip() {
        let mut s = PfcStr::new();
        unsafe {
            ps_add(&mut s, c"abc".as_ptr(), usize::MAX);
            ps_add(&mut s, c"defgh".as_ptr(), 2);
            assert_eq!(s.as_str(), "abcde");
            ps_truncate(&mut s, 1);
            assert_eq!(s.as_str(), "a");
            let p = ps_lock(&mut s, 3);
            *p = b'x' as c_char;
            *p.add(1) = b'y' as c_char;
            ps_unlock(&mut s);
            assert_eq!(s.as_str(), "xy");
            assert_eq!(ps_len(&s), 2);
            let own = ps_get(&s);
            ps_set(&mut s, own.add(1), usize::MAX); // aliasing own buffer
            assert_eq!(s.as_str(), "y");
        }
    }

    #[test]
    fn key_codes_and_broken_utf8() {
        assert_eq!(key_code(0x4F, false, true, false, false), 0x24F); // Ctrl+O
        assert_eq!(key_code(0x0D, false, false, true, false), 0x40D); // Alt+Enter
        assert_eq!(key_code(0x141, true, false, false, true), 0x941);
        let mut s = PfcStr::new();
        unsafe { ps_add(&mut s, [b'o', b'k', 0xFFu8, b'x', 0].as_ptr().cast(), usize::MAX) };
        assert_eq!(s.as_str(), "ok");
        unsafe { ps_set(&mut s, std::ptr::null(), 5) };
        assert_eq!(s.as_str(), "");
        assert!(!run_menu_path(&[]));
        assert_eq!(track_path(&Ptr::null()), "");
    }

    #[test]
    fn queue_list_as_the_core_uses_it() {
        let q = |i: usize| QItem { handle: Ptr::null(), pl: 0, item: i };
        let src = QList { vtbl: &QLIST_VTBL, items: (0..4).map(q).collect() };
        let mut l = QList { vtbl: &QLIST_VTBL, items: vec![q(9)] };
        let ids = |l: &QList| l.items.iter().map(|q| q.item).collect::<Vec<_>>();
        unsafe {
            // `out = contents`: remove_all (filter_mask with all false), then add_items (insert at SIZE_MAX)
            ql_filter(&mut l, Bits::new(BitsKind::All(false)).ptr());
            assert_eq!(ql_insert(&mut l, &src as *const QList as *const c_void, usize::MAX), 0);
            assert_eq!((ql_count(&l), ids(&l)), (4, vec![0, 1, 2, 3]));
            ql_reorder(&mut l, 1, [2usize, 0, 1].as_ptr(), 3);
            assert_eq!(ids(&l), vec![0, 3, 1, 2]);
            ql_reorder(&mut l, 2, [0usize, 5].as_ptr(), 2); // not a permutation: ignored
            ql_reorder(&mut l, 3, [0usize, 1].as_ptr(), 2); // past the end: ignored
            ql_swap(&mut l, 0, 3);
            ql_swap(&mut l, 0, 7);
            let mut out = RawQ { h: std::ptr::null_mut(), pl: 5, item: 5 };
            ql_get(&l, &mut out, 0);
            assert_eq!((out.pl, out.item), (0, 2));
            ql_get(&l, &mut out, 99);
            ql_swap_with(&mut l, 1, &mut out);
            ql_replace(&mut l, 2, &RawQ { h: std::ptr::null_mut(), pl: 1, item: 8 });
            assert_eq!((ids(&l), out.item), (vec![2, 2, 8, 0], 3));
            ql_filter(&mut l, Bits::new(BitsKind::Set(vec![true, false, true])).ptr());
            assert_eq!(ids(&l), vec![2, 8]);
        }
        assert_eq!(std::mem::size_of::<QListVt>(), 10 * 8);
    }

    #[test]
    fn bit_array_find() {
        let b = Bits::new(BitsKind::Set(vec![false, true, false, true]));
        unsafe {
            assert_eq!(bits_find(&b, true, 0, 4), 1);
            assert_eq!(bits_find(&b, true, 2, 2), 3);
            assert_eq!(bits_find(&b, true, 3, -3), 3);
            assert_eq!(bits_find(&b, false, 1, 0), 1);
        }
    }

    /// The core fills a dsp_chain_config through its vtable: remove_mask(all), then insert_item at the end.
    #[test]
    fn dsp_chain_through_vtable() {
        let g = |n: u32| Guid::new(n, 0, 0, [0; 8]);
        let mut c = Chain { vtbl: &CHAIN_VT, items: Vec::new() };
        unsafe {
            let vt = &*c.vtbl;
            (vt.remove_mask)(&mut c, &Bits::new(BitsKind::All(true)) as *const Bits as *const c_void);
            for n in 1..=3 {
                let src = Preset { vtbl: &PRESET_VT, owner: g(n), data: vec![n as u8; n as usize] }; // stands in for the core's preset
                let at = (vt.get_count)(&c);
                (vt.insert_item)(&mut c, &src as *const Preset as *const c_void, at);
            }
            (vt.remove_mask)(&mut c, &Bits::new(BitsKind::One(1)) as *const Bits as *const c_void);
            assert_eq!((vt.get_count)(&c), 2);
            let mut out = g(0);
            let item = (vt.get_item)(&c, 1);
            ((*(*item).vtbl).get_owner)(item, &mut out);
            assert!(out == g(3));
            // another DSP's settings must survive the round trip
            assert_eq!(bytes(((*(*item).vtbl).get_data)(item), ((*(*item).vtbl).get_data_size)(item)), [3, 3, 3]);
        }
    }
}
