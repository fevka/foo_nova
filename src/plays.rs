//! Nova's own play counter and star ratings. They answer %play_count% and %rating% for the whole of foobar2000
//! through a metadb_display_field_provider, so columns, sorting, "Most played" and smart playlists need nothing else.
//! When foo_playcount is installed Nova offers no field (two components must not provide the same one)
//! but keeps counting. Kept in profile\nova\plays.txt and ratings.txt; music files are never written.
//!
//! Both files: "<number>\t<path>" ("<path>|<n>" for track n of a cue sheet); the last line of a track is valid.
//! shortcut: the key is the file path, so a renamed or moved file starts from zero; key by tags if that hurts

use crate::fb::{self, Ptr};
use crate::{service_ptr_assign, static_refcount, Guid, PfcString, Service, ServiceBaseVtbl, Shared};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

const FIELDS: [&str; 2] = ["play_count", "rating"];

struct Plays {
    map: HashMap<String, u32>,
    file: Option<PathBuf>,
}
pub struct Store {
    name: &'static str,
    data: OnceLock<RwLock<Plays>>,
}
pub static PLAYS: Store = Store { name: "plays.txt", data: OnceLock::new() };
/// Stars 1..=5; 0 = cleared by the user, which also hides a RATING tag in the file.
pub static RATINGS: Store = Store { name: "ratings.txt", data: OnceLock::new() };

/// The counts in a plays.txt text and how many lines it has. Broken lines are ignored.
fn parse(text: &str) -> (HashMap<String, u32>, usize) {
    let (mut map, mut lines) = (HashMap::new(), 0);
    for l in text.lines().filter(|l| !l.is_empty()) {
        lines += 1;
        if let Some((n, key)) = l.split_once('\t') {
            if let (Ok(n), false) = (n.parse(), key.is_empty()) {
                map.insert(key.to_string(), n);
            }
        }
    }
    (map, lines)
}
/// A line starts with its line break, so a line cut short by a power loss cannot spoil the next one.
fn line(key: &str, n: u32) -> String {
    format!("\n{n}\t{key}")
}
pub fn key(path: &str, subsong: u32) -> Cow<'_, str> {
    if subsong == 0 { Cow::Borrowed(path) } else { Cow::Owned(format!("{path}|{subsong}")) }
}

impl Store {
    fn load(&self) -> &RwLock<Plays> {
        self.data.get_or_init(|| {
            let file = crate::ui::nova_dir(self.name);
            let text = file.as_ref().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
            let (map, lines) = parse(&String::from_utf8_lossy(&text));
            if let (true, Some(p)) = (lines > 2 * map.len() + 200, &file) {
                let all: String = map.iter().map(|(k, n)| line(k, *n)).collect();
                let _ = crate::npfile::write_atomic(p, all.as_bytes());
            }
            RwLock::new(Plays { map, file })
        })
    }
    /// Stores what `f` makes of the number of `track` (None: it has none).
    pub fn set(&self, track: &Ptr, f: impl FnOnce(Option<u32>) -> u32) {
        let Some((path, sub)) = fb::track_location(track) else { return };
        let Ok(mut p) = self.load().write() else { return };
        let k = key(&path, sub);
        let n = f(p.map.get(k.as_ref()).copied());
        let l = line(&k, n);
        p.map.insert(k.into_owned(), n);
        if let Some(f) = &p.file {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut f| f.write_all(l.as_bytes()));
        }
    }
}

/// One more play of `track`.
pub fn add(track: &Ptr) {
    PLAYS.set(track, |n| n.map_or(1, |n| n.saturating_add(1)));
}

/// Nova's numbers are the ones %play_count% and %rating% show: foo_playcount is not installed.
pub fn own() -> bool {
    let other = crate::gfx::utf16("foo_playcount.dll\0");
    unsafe { crate::win::GetModuleHandleW(other.as_ptr()).is_null() }
}

// ---------- metadb_display_field_provider_v2 (SDK metadb_display_field_provider.h:21-45) ----------

/// titleformat_text_out (titleformat.h:9): write(const GUID&, const char*, size_t)
#[repr(C)]
struct TextOut {
    vtbl: *const unsafe extern "system" fn(*mut TextOut, *const Guid, *const c_char, usize),
}
#[repr(C)]
struct ProviderVtbl {
    base: ServiceBaseVtbl,
    get_field_count: unsafe extern "system" fn(*mut Service) -> u32,
    get_field_name: unsafe extern "system" fn(*mut Service, u32, *mut PfcString),
    process_field: unsafe extern "system" fn(*mut Service, u32, *mut Service, *mut TextOut) -> bool,
    process_field_v2: unsafe extern "system" fn(*mut Service, u32, *mut Service, *const Record, *mut TextOut) -> bool,
}
const PROVIDER_V2: Guid = Guid::new(0xd8d7e90d, 0x7a88, 0x4624, [0xaf, 0x96, 0xee, 0xb7, 0xb6, 0x30, 0x11, 0x8f]);
/// metadb_v2_rec_t (metadb_handle.h:29); a null `info`: nothing is known about the track.
#[repr(C)]
struct Record {
    info: *mut Service,
}
unsafe extern "system" fn query(this: *mut Service, out: *mut *mut Service, g: *const Guid) -> bool {
    let ours = *g == fb::DISPLAY_FIELD_PROVIDER || *g == PROVIDER_V2;
    if ours {
        service_ptr_assign(out, this);
    }
    ours
}
unsafe extern "system" fn field_count(_: *mut Service) -> u32 {
    if !own() {
        return 0;
    }
    PLAYS.load(); // read the files here: process_field must not call the core
    RATINGS.load();
    FIELDS.len() as u32
}
unsafe extern "system" fn field_name(_: *mut Service, i: u32, out: *mut PfcString) {
    crate::pfc_set(out, FIELDS[(i as usize).min(1)]);
}
/// The RATING tag of a track: metadb_info_container slot 3 (info), then file_info slots 4 meta_get_count,
/// 5 meta_enum_name, 7 meta_enum_value (file_info.h:128-134).
unsafe fn rating_tag<'a>(rec: *const Record) -> Option<&'a CStr> {
    let c = rec.as_ref().map(|r| r.info).filter(|c| !c.is_null())?;
    let info: unsafe extern "system" fn(*mut Service) -> *mut Service = std::mem::transmute(*((*c).vtbl as *const usize).add(3));
    let f = info(c);
    let v = (*f).vtbl as *const usize;
    let count: unsafe extern "system" fn(*mut Service) -> usize = std::mem::transmute(*v.add(4));
    let name: unsafe extern "system" fn(*mut Service, usize) -> *const c_char = std::mem::transmute(*v.add(5));
    let value: unsafe extern "system" fn(*mut Service, usize, usize) -> *const c_char = std::mem::transmute(*v.add(7));
    let i = (0..count(f)).find(|&i| CStr::from_ptr(name(f, i)).to_bytes().eq_ignore_ascii_case(b"rating"))?;
    Some(CStr::from_ptr(value(f, i, 0)))
}
/// Called from any thread, for every formatted track: one look-up, no core calls but the track's location.
/// Saying no does not make the core look for a tag of that name, so an unrated track's tag is answered here.
unsafe extern "system" fn process_v2(_: *mut Service, i: u32, track: *mut Service, rec: *const Record, out: *mut TextOut) -> bool {
    let Some(p) = (if i == 0 { &PLAYS } else { &RATINGS }).data.get() else { return false };
    let Some((path, sub)) = fb::raw_location(track) else { return false };
    let path = CStr::from_ptr(path).to_string_lossy();
    let n = p.read().ok().and_then(|p| p.map.get(key(&path, sub).as_ref()).copied());
    let s = match n {
        Some(0) => return false,
        Some(n) => Cow::Owned(n.to_string().into_bytes()),
        None if i == 1 => match rating_tag(rec) {
            Some(t) => Cow::Borrowed(t.to_bytes()),
            None => return false,
        },
        None => return false,
    };
    let kind = Guid::new(0, 0, 0, [0; 8]); // anything but titleformat_inputtypes::meta: plain text
    (*(*out).vtbl)(out, &kind, s.as_ptr().cast(), s.len());
    true
}
unsafe extern "system" fn process(this: *mut Service, i: u32, track: *mut Service, out: *mut TextOut) -> bool {
    process_v2(this, i, track, std::ptr::null(), out)
}
static VTBL: ProviderVtbl = ProviderVtbl {
    base: ServiceBaseVtbl { release: static_refcount, add_ref: static_refcount, query },
    get_field_count: field_count,
    get_field_name: field_name,
    process_field: process,
    process_field_v2: process_v2,
};
pub static OBJ: Shared<Service> = Shared(Service { vtbl: &VTBL.base });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_roundtrip() {
        let a = key("file://C:\\Müzik\\a.flac", 0).into_owned();
        let b = key("file://C:\\x.cue", 3).into_owned();
        assert_eq!(b, "file://C:\\x.cue|3");
        // a line cut short, then normal ones: only the torn one is lost, the newest count wins
        let text = format!("{}{}\n7\t{}{}", line(&a, 1), line(&b, 9), "", line(&a, 2));
        let (m, lines) = parse(&text);
        assert_eq!((m[&a], m[&b], m.len(), lines), (2, 9, 2, 4));
        assert_eq!(parse(&format!("{}{}", line(&a, 4), line(&a, 0))).0[&a], 0); // a cleared rating stays known
        assert!(parse("").0.is_empty() && parse("x\tpath\nnotab").0.is_empty());
    }
}
