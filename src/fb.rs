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
    let n = if p.is_null() { 0 } else { strnlen(p, len) };
    let v = std::slice::from_raw_parts(p.cast::<u8>(), n).to_vec();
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
        std::str::from_utf8(&self.buf[..self.buf.len() - 1]).unwrap_or("")
    }
    pub fn ptr(&mut self) -> *mut c_void {
        self as *mut PfcStr as *mut c_void
    }
}

// ---------- GUIDs (SDK guids.cpp) ----------
const PLAYBACK_CONTROL: Guid = Guid::new(0xbf803668, 0x2977, 0x4c71, [0xb9, 0xab, 0x5c, 0x77, 0xc3, 0x38, 0xc9, 0x70]);
const PLAY_CALLBACK_MANAGER: Guid = Guid::new(0x78bcbfa1, 0xdfb9, 0x487f, [0xab, 0x16, 0xcd, 0x82, 0xbf, 0x90, 0xcc, 0xf7]);
const TITLEFORMAT_COMPILER: Guid = Guid::new(0x3f7674ab, 0x044c, 0x4796, [0x88, 0x01, 0x6c, 0x44, 0x3c, 0x24, 0x4d, 0x88]);
const PLAYLIST_MANAGER: Guid = Guid::new(0xd8d51855, 0xd79d, 0x49b8, [0x97, 0xa8, 0x06, 0x57, 0x85, 0xfa, 0x24, 0x26]);
const LIBRARY_MANAGER: Guid = Guid::new(0xfebd85b5, 0xc12d, 0x45b5, [0xb5, 0x5d, 0x0d, 0x3f, 0x43, 0x2b, 0x0c, 0x6b]);
const MAINMENU_MANAGER: Guid = Guid::new(0x350b3ea8, 0x6b3e, 0x4346, [0xb6, 0xd2, 0x79, 0x9e, 0x98, 0xef, 0xc9, 0x20]);
const MENU_ITEM_RESOLVER: Guid = Guid::new(0xac70ecdc, 0x0e1d, 0x4db2, [0x9c, 0xd0, 0xc9, 0xb8, 0xa9, 0xcd, 0x28, 0xfa]);
const CONTEXTMENU_MANAGER: Guid = Guid::new(0xd3bd5f53, 0xa6d6, 0x4346, [0x99, 0x1f, 0xcf, 0x14, 0xdf, 0xad, 0x2b, 0x3a]);
const OUTPUT_MANAGER: Guid = Guid::new(0x6cc5827e, 0x2c89, 0x42ff, [0x83, 0x51, 0x76, 0xa9, 0x2e, 0x2f, 0x34, 0x50]);
const OUTPUT_MANAGER_V2: Guid = Guid::new(0xcc8aa352, 0x7af1, 0x41d2, [0x94, 0x7e, 0xa2, 0x65, 0x17, 0x5b, 0x68, 0x96]);
const VISUALISATION_MANAGER: Guid = Guid::new(0x98b00b13, 0x8c0e, 0x49ff, [0xb1, 0x7c, 0x5e, 0x53, 0x7d, 0x3a, 0xe4, 0xb7]);

pub const CMD_MAIN_EXIT: Guid = Guid::new(0x6d38c73a, 0x15d8, 0x472c, [0x8e, 0x68, 0x6f, 0x94, 0x6b, 0x82, 0xec, 0xb4]);
pub const MENU_GROUPS: [(&str, Guid); 6] = [
    ("File", Guid::new(0x8f487f1f, 0x419f, 0x47a7, [0x8e, 0xcf, 0xec, 0x44, 0xaf, 0x44, 0x49, 0xa3])),
    ("Edit", Guid::new(0x8cda6b10, 0x0613, 0x4cfd, [0x87, 0x30, 0x3b, 0x9c, 0xbf, 0x4c, 0x6a, 0x39])),
    ("View", Guid::new(0xf8be5604, 0x165f, 0x4bb9, [0xb6, 0xa9, 0x15, 0xe5, 0x5e, 0x0e, 0x0d, 0x3a])),
    ("Playback", Guid::new(0x53fa5b8a, 0xfcbc, 0x4296, [0xb9, 0x68, 0x45, 0xba, 0xe6, 0x88, 0x88, 0x45])),
    ("Library", Guid::new(0x15d22753, 0x9d30, 0x4929, [0xaa, 0x14, 0x51, 0x24, 0x01, 0x6f, 0x7e, 0x68])),
    ("Help", Guid::new(0x25dc3db7, 0x996a, 0x4f48, [0xaf, 0x53, 0x71, 0x20, 0x32, 0xef, 0xa0, 0x4f])),
];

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
    let Some((_, guid)) = MENU_GROUPS.iter().find(|(n, _)| *n == path[0]) else { return false };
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
        unsafe { svc!(m, 3, (*const List, u32) -> (), &list, 1) }; // init_context(data, show shortcuts)
        Some(ContextMenu(m))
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
    let m = get(&OUTPUT_MANAGER)?;
    let mut v2 = Ptr::null();
    let ok = unsafe { svc!(m, 2, (*mut *mut Service, *const Guid) -> bool, &mut v2.0, &OUTPUT_MANAGER_V2) }; // service_query
    (ok && !v2.is_null()).then_some(v2)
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
pub fn track_path(track: &Ptr) -> String {
    unsafe {
        let loc: *mut Service = svc!(track, 3, () -> *mut Service);
        let get_path: unsafe extern "system" fn(*mut Service) -> *const c_char = std::mem::transmute(*((*loc).vtbl as *const usize));
        let p = cstr(get_path(loc));
        // local files: "file://C:\..."
        p.strip_prefix("file://").map(str::to_string).unwrap_or(p)
    }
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
    Seek(f64),
    Pause(bool),
    Edited,
    Time(f64),
    Volume(f32),
    DynamicInfo,
    PlaylistChanged,
    PlaylistsChanged,
    LibraryChanged,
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
    if reason != 2 {
        crate::ui::event(Event::Stop);
    }
}
unsafe extern "system" fn pc_seek(_: *mut c_void, t: f64) {
    crate::ui::event(Event::Seek(t));
}
unsafe extern "system" fn pc_pause(_: *mut c_void, p: bool) {
    crate::ui::event(Event::Pause(p));
}
unsafe extern "system" fn pc_edited(_: *mut c_void, t: *mut *mut Service) {
    drop(Ptr(*t));
    crate::ui::event(Event::Edited);
}
unsafe extern "system" fn pc_dyn(_: *mut c_void, _: *const c_void) {
    crate::ui::event(Event::DynamicInfo);
}
unsafe extern "system" fn pc_time(_: *mut c_void, t: f64) {
    crate::ui::event(Event::Time(t));
}
unsafe extern "system" fn pc_volume(_: *mut c_void, v: f32) {
    crate::ui::event(Event::Volume(v));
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
// All 15 methods just mark the view dirty; extra args are ignored (win64: caller cleans the stack).
static PL_CB_VTBL: PlCbVtbl = PlCbVtbl([
    pl_changed, pl_changed, pl_ignore, pl_changed, pl_changed, // added, reordered, removing, removed, selection
    pl_changed, pl_changed, pl_changed, pl_changed, pl_ignore, // focus, modified, modified_fromplayback, replaced, ensure_visible
    pl_changed, pl_changed, pl_changed, pl_changed, pl_changed, // switch, renamed, locked, default_format, order
    pl_changed, pl_changed, pl_changed, pl_changed, // spare: playlist_callback (non-single) has 19 methods
]);
static PL_CB: crate::Shared<*const PlCbVtbl> = crate::Shared(&PL_CB_VTBL);
fn pl_cb_ptr() -> *mut c_void {
    &PL_CB.0 as *const _ as *mut c_void
}

/// Registers play and playlist callbacks.
pub fn register_callbacks() {
    if let Some(m) = get(&PLAY_CALLBACK_MANAGER) {
        // all except on_playback_starting / dynamic_info (stream only), not forwarding status
        let flags = 0x3FF & !1;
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
}
impl Spectrum {
    pub fn new() -> Option<Spectrum> {
        let m = get(&VISUALISATION_MANAGER)?;
        let mut s = Ptr::null();
        unsafe { svc!(m, 3, (*mut *mut Service, u32) -> (), &mut s.0, 0) };
        if s.is_null() {
            return None;
        }
        let chunk = Box::new(Chunk { vtbl: &CHUNK_VTBL, data: Vec::new(), srate: 0, channels: 0, config: 0, samples: 0 });
        Some(Spectrum { stream: s, chunk })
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
        let ch = self.chunk.channels.max(1) as usize;
        let n = self.chunk.samples;
        if self.chunk.data.len() < n * ch || n == 0 {
            return None;
        }
        Some((&self.chunk.data[..n * ch], ch, self.chunk.srate))
    }

    /// Magnitudes (channels averaged), `fft/2` bins, and the sample rate; None when nothing is playing.
    pub fn read(&mut self, fft: u32) -> Option<(&[f64], u32)> {
        let (n, ch, sr) = {
            let (d, ch, sr) = self.raw(fft, 0.0)?;
            (d.len() / ch, ch, sr)
        };
        let d = &mut self.chunk.data;
        if ch > 1 {
            for i in 0..n {
                let s: f64 = d[i * ch..i * ch + ch].iter().sum();
                d[i] = s / ch as f64;
            }
        }
        Some((&d[..n], sr))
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
    fn bit_array_find() {
        let b = Bits::new(BitsKind::Set(vec![false, true, false, true]));
        unsafe {
            assert_eq!(bits_find(&b, true, 0, 4), 1);
            assert_eq!(bits_find(&b, true, 2, 2), 3);
            assert_eq!(bits_find(&b, true, 3, -3), 3);
            assert_eq!(bits_find(&b, false, 1, 0), 1);
        }
    }
}
