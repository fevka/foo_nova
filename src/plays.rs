//! Nova's own play counter. It answers %play_count% for the whole of foobar2000 through a
//! metadb_display_field_provider, so columns, sorting, "Most played" and smart playlists need nothing else.
//! When foo_playcount is installed Nova offers no field (two components must not provide the same one)
//! but keeps counting. Kept in profile\nova\plays.txt; music files are never written.
//!
//! plays.txt: "<count>\t<path>" ("<path>|<n>" for track n of a cue sheet); the last line of a track is valid.
//! shortcut: the key is the file path, so a renamed or moved file starts from zero; key by tags if that hurts

use crate::fb::{self, Ptr};
use crate::{service_ptr_assign, static_refcount, Guid, PfcString, Service, ServiceBaseVtbl, Shared};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

const FIELD: &str = "play_count";

#[derive(Default)]
struct Plays {
    map: HashMap<String, u32>,
    file: Option<PathBuf>,
}
static PLAYS: OnceLock<RwLock<Plays>> = OnceLock::new();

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

fn plays() -> &'static RwLock<Plays> {
    PLAYS.get_or_init(|| {
        let file = crate::ui::nova_dir("plays.txt");
        let text = file.as_ref().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        let (map, lines) = parse(&String::from_utf8_lossy(&text));
        if let (true, Some(p)) = (lines > 2 * map.len() + 200, &file) {
            let all: String = map.iter().map(|(k, n)| line(k, *n)).collect();
            let _ = crate::npfile::write_atomic(p, all.as_bytes());
        }
        RwLock::new(Plays { map, file })
    })
}

/// One more play of `track`.
pub fn add(track: &Ptr) {
    let Some((path, sub)) = fb::track_location(track) else { return };
    let Ok(mut p) = plays().write() else { return };
    let k = key(&path, sub);
    let n = p.map.get(k.as_ref()).map_or(1, |n| n.saturating_add(1));
    let l = line(&k, n);
    p.map.insert(k.into_owned(), n);
    if let Some(f) = &p.file {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut f| f.write_all(l.as_bytes()));
    }
}

// ---------- metadb_display_field_provider (SDK metadb_display_field_provider.h:21-32) ----------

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
}
unsafe extern "system" fn query(this: *mut Service, out: *mut *mut Service, g: *const Guid) -> bool {
    let ours = *g == fb::DISPLAY_FIELD_PROVIDER;
    if ours {
        service_ptr_assign(out, this);
    }
    ours
}
unsafe extern "system" fn field_count(_: *mut Service) -> u32 {
    plays(); // read the file here: process_field must not call the core
    let other = crate::gfx::utf16("foo_playcount.dll\0");
    crate::win::GetModuleHandleW(other.as_ptr()).is_null() as u32
}
unsafe extern "system" fn field_name(_: *mut Service, _: u32, out: *mut PfcString) {
    crate::pfc_set(out, FIELD);
}
/// Called from any thread, for every formatted track: one look-up, no core calls but the track's location.
unsafe extern "system" fn process(_: *mut Service, _: u32, track: *mut Service, out: *mut TextOut) -> bool {
    let Some(p) = PLAYS.get() else { return false };
    let Some((path, sub)) = fb::raw_location(track) else { return false };
    let path = CStr::from_ptr(path).to_string_lossy();
    let Some(n) = p.read().ok().and_then(|p| p.map.get(key(&path, sub).as_ref()).copied()) else { return false };
    let s = n.to_string();
    let kind = Guid::new(0, 0, 0, [0; 8]); // anything but titleformat_inputtypes::meta: plain text
    (*(*out).vtbl)(out, &kind, s.as_ptr().cast(), s.len());
    true
}
static VTBL: ProviderVtbl = ProviderVtbl {
    base: ServiceBaseVtbl { release: static_refcount, add_ref: static_refcount, query },
    get_field_count: field_count,
    get_field_name: field_name,
    process_field: process,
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
        assert!(parse("").0.is_empty() && parse("x\tpath\nnotab").0.is_empty());
    }
}
