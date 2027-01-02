//! foo_nova: foobar2000 x64 component written in Rust, no C++ and no SDK linked.
//! The C++ ABI below mirrors foobar2000 SDK 2026-12-03 headers (read only as reference):
//! component.h (foobar2000_client), service.h (service_base, service_factory_base),
//! componentversion.h, pfc/string-interface.h (pfc::string_base).
//! MSVC x64: `this` is the first argument and the calling convention is win64 ("system").

use std::cell::UnsafeCell;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::OnceLock;

pub const NAME: &str = "Nova";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const ABOUT: &str = "Nova - native Rust user interface for foobar2000.";

/// FOOBAR2000_TARGET_VERSION for foobar2000 v2.x (SDK/foobar2000-versions.h).
const CLIENT_VERSION: u32 = 81;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}
impl Guid {
    pub const fn new(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Self {
        Guid { d1, d2, d3, d4 }
    }
}

mod a11y;
mod api;
mod backup;
mod designer;
mod discord;
mod stream;
mod lang;
mod library;
mod ftree;
mod smart;
mod stats;
mod cols;
mod cover;
mod lyrics;
mod lrc;
mod lyrui;
mod net;
mod scrobble;
mod radio;
mod services;
mod update;
mod hub;
mod anim;
mod dialog;
mod eq;
mod diary;
mod dups;
mod endless;
mod abloop;
mod card;
mod cue;
mod desklyr;
mod health;
mod palette;
mod find;
mod tv;
mod tvwin;
mod plays;
mod profile;
mod plman;
mod folders;
mod guest;
mod queue;
mod quick;
mod sleep;
mod wave;
mod npfile;
mod settings;
mod app;
mod draw;
mod vis;
mod loud;
mod bio;
mod bank;
mod fb;
mod gfx;
mod qr;
mod taskbar;
mod img;
mod theme;
mod tray;
mod ui;
mod web;
mod win;

// {10BB3EBD-DDF7-4975-A3CC-23084829453E} SDK/guids.cpp
pub const COMPONENTVERSION_GUID: Guid = Guid {
    d1: 0x10bb3ebd,
    d2: 0xddf7,
    d3: 0x4975,
    d4: [0xa3, 0xcc, 0x23, 0x08, 0x48, 0x29, 0x45, 0x3e],
};

/// Statics holding raw pointers; they are immutable after load.
#[repr(transparent)]
pub(crate) struct Shared<T>(pub T);
unsafe impl<T> Sync for Shared<T> {}

// ---------- pfc::string_base (only the slots we call) ----------
// vtable order: add_string, get_ptr, set_string, truncate, get_length, lock_buffer, unlock_buffer
#[repr(C)]
pub struct PfcStringVtbl {
    pub add_string: unsafe extern "system" fn(*mut PfcString, *const c_char, usize),
    pub get_ptr: unsafe extern "system" fn(*const PfcString) -> *const c_char,
    pub set_string: usize,
    pub truncate: unsafe extern "system" fn(*mut PfcString, usize),
}
#[repr(C)]
pub struct PfcString {
    pub vtbl: *const PfcStringVtbl,
}

unsafe fn pfc_set(out: *mut PfcString, s: &str) {
    let v = &*(*out).vtbl;
    (v.truncate)(out, 0);
    (v.add_string)(out, s.as_ptr().cast(), s.len());
}

// ---------- service_base ----------
/// Any foobar2000 service object: first field is a vtable starting with the service_base slots.
#[repr(C)]
pub struct Service {
    pub vtbl: *const ServiceBaseVtbl,
}
#[repr(C)]
pub struct ServiceBaseVtbl {
    pub release: unsafe extern "system" fn(*mut Service) -> i32,
    pub add_ref: unsafe extern "system" fn(*mut Service) -> i32,
    pub query: unsafe extern "system" fn(*mut Service, *mut *mut Service, *const Guid) -> bool,
}

/// `service_ptr_t<T>& out = obj;` semantics: add_ref new, release old.
pub(crate) unsafe fn service_ptr_assign(out: *mut *mut Service, obj: *mut Service) {
    ((*(*obj).vtbl).add_ref)(obj);
    let old = *out;
    *out = obj;
    if !old.is_null() {
        ((*(*old).vtbl).release)(old);
    }
}

// Static singletons never die, like SDK service_factory_single_t.
pub(crate) unsafe extern "system" fn static_refcount(_: *mut Service) -> i32 {
    1
}

// ---------- componentversion ----------
#[repr(C)]
pub struct ComponentVersionVtbl {
    pub base: ServiceBaseVtbl,
    pub get_file_name: unsafe extern "system" fn(*mut Service, *mut PfcString),
    pub get_component_name: unsafe extern "system" fn(*mut Service, *mut PfcString),
    pub get_component_version: unsafe extern "system" fn(*mut Service, *mut PfcString),
    pub get_about_message: unsafe extern "system" fn(*mut Service, *mut PfcString),
}

unsafe extern "system" fn cv_query(this: *mut Service, out: *mut *mut Service, g: *const Guid) -> bool {
    // service_query_walk: only the interface's own GUID matches, not service_base.
    if *g == COMPONENTVERSION_GUID {
        service_ptr_assign(out, this);
        true
    } else {
        false
    }
}
unsafe extern "system" fn cv_file_name(_: *mut Service, out: *mut PfcString) {
    pfc_set(out, LIB_NAME.get().map_or("foo_nova", String::as_str));
}
unsafe extern "system" fn cv_name(_: *mut Service, out: *mut PfcString) {
    pfc_set(out, NAME);
}
unsafe extern "system" fn cv_version(_: *mut Service, out: *mut PfcString) {
    pfc_set(out, VERSION);
}
unsafe extern "system" fn cv_about(_: *mut Service, out: *mut PfcString) {
    pfc_set(out, ABOUT);
}

static CV_VTBL: ComponentVersionVtbl = ComponentVersionVtbl {
    base: ServiceBaseVtbl { release: static_refcount, add_ref: static_refcount, query: cv_query },
    get_file_name: cv_file_name,
    get_component_name: cv_name,
    get_component_version: cv_version,
    get_about_message: cv_about,
};
static CV_OBJ: Shared<Service> = Shared(Service { vtbl: &CV_VTBL.base });

// ---------- service_factory_base ----------
// layout: vtable, __internal__next, const GUID& m_guid ; vtable: instance_create
#[repr(C)]
pub struct Factory {
    pub vtbl: *const FactoryVtbl,
    pub next: *const Factory,
    pub guid: *const Guid,
    instance: *const Service, // ours, after the SDK fields
}
#[repr(C)]
pub struct FactoryVtbl {
    pub instance_create: unsafe extern "system" fn(*const Factory, *mut *mut Service),
}
unsafe extern "system" fn factory_create(this: *const Factory, out: *mut *mut Service) {
    service_ptr_assign(out, (*this).instance as *mut Service);
}
static FACTORY_VTBL: FactoryVtbl = FactoryVtbl { instance_create: factory_create };

// Linked list head; add new services by chaining `next`.
// UnsafeCell keeps it in writable memory: the core rewrites `next` to chain all components' lists.
static CV_FACTORY: Shared<UnsafeCell<Factory>> = Shared(UnsafeCell::new(Factory {
    vtbl: &FACTORY_VTBL,
    next: &raw const UI_FACTORY as *const Factory, // repr(transparent) chain: same address
    guid: &COMPONENTVERSION_GUID,
    instance: &CV_OBJ.0,
}));
static UI_FACTORY: Shared<UnsafeCell<Factory>> = Shared(UnsafeCell::new(Factory {
    vtbl: &FACTORY_VTBL,
    next: &raw const LIB_CB_FACTORY as *const Factory,
    guid: &ui::USER_INTERFACE_GUID,
    instance: &ui::UI_OBJ.0,
}));
// Media Library and playback queue notifications: the core calls every registered service of these classes.
static LIB_CB_FACTORY: Shared<UnsafeCell<Factory>> = Shared(UnsafeCell::new(Factory {
    vtbl: &FACTORY_VTBL,
    next: &raw const QUEUE_CB_FACTORY as *const Factory,
    guid: &fb::LIBRARY_CALLBACK,
    instance: &fb::LIB_CB_OBJ.0,
}));
static QUEUE_CB_FACTORY: Shared<UnsafeCell<Factory>> = Shared(UnsafeCell::new(Factory {
    vtbl: &FACTORY_VTBL,
    next: &raw const PLAYS_FACTORY as *const Factory,
    guid: &fb::PLAYBACK_QUEUE_CALLBACK,
    instance: &fb::QUEUE_CB_OBJ.0,
}));
static PLAYS_FACTORY: Shared<UnsafeCell<Factory>> = Shared(UnsafeCell::new(Factory {
    vtbl: &FACTORY_VTBL,
    next: std::ptr::null(),
    guid: &fb::DISPLAY_FIELD_PROVIDER,
    instance: &plays::OBJ.0,
}));

// ---------- foobar2000_client ----------
#[repr(C)]
pub struct Client {
    pub vtbl: *const ClientVtbl,
}
#[repr(C)]
pub struct ClientVtbl {
    pub get_version: unsafe extern "system" fn(*mut Client) -> u32,
    pub get_service_list: unsafe extern "system" fn(*mut Client) -> *const Factory,
    pub get_config: unsafe extern "system" fn(*mut Client, *mut c_void, *mut c_void),
    pub set_config: unsafe extern "system" fn(*mut Client, *mut c_void, *mut c_void),
    pub set_library_path: unsafe extern "system" fn(*mut Client, *const c_char, *const c_char),
    pub services_init: unsafe extern "system" fn(*mut Client, bool),
    pub is_debug: unsafe extern "system" fn(*mut Client) -> bool,
}

pub(crate) static API: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static SERVICES_READY: AtomicBool = AtomicBool::new(false);
static LIB_NAME: OnceLock<String> = OnceLock::new();

unsafe extern "system" fn cl_version(_: *mut Client) -> u32 {
    CLIENT_VERSION
}
unsafe extern "system" fn cl_services(_: *mut Client) -> *const Factory {
    CV_FACTORY.0.get()
}
unsafe extern "system" fn cl_config_noop(_: *mut Client, _: *mut c_void, _: *mut c_void) {}
unsafe extern "system" fn cl_library_path(_: *mut Client, _path: *const c_char, name: *const c_char) {
    if !name.is_null() {
        let _ = LIB_NAME.set(CStr::from_ptr(name).to_string_lossy().into_owned());
    }
}
unsafe extern "system" fn cl_services_init(_: *mut Client, ready: bool) {
    SERVICES_READY.store(ready, Ordering::Release);
}
unsafe extern "system" fn cl_is_debug(_: *mut Client) -> bool {
    false
}

static CLIENT_VTBL: ClientVtbl = ClientVtbl {
    get_version: cl_version,
    get_service_list: cl_services,
    get_config: cl_config_noop,
    set_config: cl_config_noop,
    set_library_path: cl_library_path,
    services_init: cl_services_init,
    is_debug: cl_is_debug,
};
static CLIENT: Shared<Client> = Shared(Client { vtbl: &CLIENT_VTBL });

/// DLL entry point foobar2000 looks up by name.
#[no_mangle]
pub unsafe extern "C" fn foobar2000_get_interface(api: *mut c_void, _hinstance: *mut c_void) -> *const Client {
    API.store(api, Ordering::Release);
    // panic=abort: leave the reason next to the crash report before foobar2000 goes down
    std::panic::set_hook(Box::new(|info| {
        if let Some(dir) = fb::profile_path() {
            let msg = format!("{info}\n");
            let _ = std::fs::write(std::path::Path::new(&dir).join("nova-panic.log"), msg);
        }
    }));
    &CLIENT.0
}

#[cfg(test)]
mod tests {
    use super::*;

    // Minimal stand-in for pfc::string8 to check our vtable calls.
    #[repr(C)]
    struct FakeStr {
        base: PfcString,
        buf: String,
    }
    unsafe extern "system" fn f_add(s: *mut PfcString, p: *const c_char, n: usize) {
        let b = std::slice::from_raw_parts(p.cast::<u8>(), n);
        (*(s as *mut FakeStr)).buf.push_str(std::str::from_utf8(b).unwrap());
    }
    unsafe extern "system" fn f_get(_: *const PfcString) -> *const c_char {
        std::ptr::null()
    }
    unsafe extern "system" fn f_trunc(s: *mut PfcString, n: usize) {
        (*(s as *mut FakeStr)).buf.truncate(n);
    }
    static FAKE_VTBL: PfcStringVtbl = PfcStringVtbl { add_string: f_add, get_ptr: f_get, set_string: 0, truncate: f_trunc };

    #[test]
    fn client_exposes_componentversion() {
        unsafe {
            let c = foobar2000_get_interface(std::ptr::null_mut(), std::ptr::null_mut()) as *mut Client;
            assert_eq!(((*(*c).vtbl).get_version)(c), 81);
            let f = ((*(*c).vtbl).get_service_list)(c);
            assert!(*(*f).guid == COMPONENTVERSION_GUID);
            let u = (*f).next;
            assert!(*(*u).guid == ui::USER_INTERFACE_GUID);
            let l = (*u).next;
            assert!(*(*l).guid == fb::LIBRARY_CALLBACK);
            let q = (*l).next;
            assert!(*(*q).guid == fb::PLAYBACK_QUEUE_CALLBACK);
            let p = (*q).next;
            assert!(*(*p).guid == fb::DISPLAY_FIELD_PROVIDER && (*p).next.is_null());
            for f in [l, q, p] {
                let mut o: *mut Service = std::ptr::null_mut();
                ((*(*f).vtbl).instance_create)(f, &mut o);
                let mut out: *mut Service = std::ptr::null_mut();
                assert!(((*(*o).vtbl).query)(o, &mut out, (*f).guid) && out == o);
                assert!(!((*(*o).vtbl).query)(o, &mut out, &COMPONENTVERSION_GUID));
            }

            let mut obj: *mut Service = std::ptr::null_mut();
            ((*(*f).vtbl).instance_create)(f, &mut obj);
            let mut q: *mut Service = std::ptr::null_mut();
            assert!(((*(*obj).vtbl).query)(obj, &mut q, &COMPONENTVERSION_GUID));

            let mut s = FakeStr { base: PfcString { vtbl: &FAKE_VTBL }, buf: "old".into() };
            let cv = &*((*obj).vtbl as *const ComponentVersionVtbl);
            (cv.get_component_name)(obj, &mut s.base);
            assert_eq!(s.buf, NAME);
        }
    }
}
