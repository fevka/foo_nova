//! Cover art: find (embedded tag or folder image), decode with WIC on a worker thread,
//! downscale to the size actually drawn, and pick an accent colour.

use crate::gfx::{vcall, Com, Guid, HRESULT};
use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::mpsc::{channel, Receiver, Sender};

/// The cover's most vivid colour (the accent), then the next two (equal to it on a one-colour cover).
pub type Pal = [[f32; 3]; 3];

/// Decoded, premultiplied BGRA image.
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    pub accent: Option<Pal>,
}

pub struct Job {
    pub key: String,      // cache key (album folder or file)
    pub path: String,     // audio file path
    pub size: u32,        // max edge in pixels
    pub accent: bool,     // compute accent colour
}
pub struct Done {
    pub key: String,
    pub size: u32,
    pub img: Option<Image>,
}

const CLSID_WIC: Guid = Guid(0xcacaf262, 0x9370, 0x4615, [0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a]);
const IID_WIC: Guid = Guid(0xec5ec8a9, 0xc395, 0x4314, [0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70]);
const PBGRA: Guid = Guid(0x6fddc324, 0x4e03, 0x4bfe, [0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x10]);

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(r: *mut c_void, model: u32) -> HRESULT;
    fn CoCreateInstance(cls: *const Guid, outer: *mut c_void, ctx: u32, iid: *const Guid, out: *mut *mut c_void) -> HRESULT;
}
#[link(name = "user32")]
extern "system" {
    fn PostMessageW(h: *mut c_void, m: u32, w: usize, l: isize) -> i32;
}

pub const WM_COVER_READY: u32 = 0x8000 + 1; // WM_APP + 1

/// Starts the decoder thread. Results are sent back and the window is poked with WM_COVER_READY.
static LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
static NOCOVER_PNG: &[u8] = include_bytes!("../assets/nocover.jpg");

pub fn start(hwnd: *mut c_void) -> (Sender<Job>, Receiver<Done>) {
    let (job_tx, job_rx) = channel::<Job>();
    let (done_tx, done_rx) = channel::<Done>();
    let hwnd = hwnd as usize;
    std::thread::Builder::new()
        .name("nova-cover".into())
        .stack_size(256 * 1024)
        .spawn(move || unsafe {
            CoInitializeEx(null_mut(), 0); // MTA
            let mut f = null_mut();
            if CoCreateInstance(&CLSID_WIC, null_mut(), 1, &IID_WIC, &mut f) < 0 {
                return;
            }
            let wic = Com::from(f).unwrap();
            while let Ok(job) = job_rx.recv() {
                let img = load(&wic, &job);
                if done_tx.send(Done { key: job.key, size: job.size, img }).is_err() {
                    break;
                }
                PostMessageW(hwnd as *mut c_void, WM_COVER_READY, 0, 0);
            }
        })
        .ok();
    (job_tx, done_rx)
}

unsafe fn load(wic: &Com, job: &Job) -> Option<Image> {
    let bytes = match job.path.as_str() {
        // artwork shipped inside the DLL
        "nova:logo" => LOGO_PNG.to_vec(),
        "nova:nocover" => NOCOVER_PNG.to_vec(),
        // theme background pictures; a size cap keeps a wrong file from eating memory
        p if p.starts_with("file:") => {
            let f = &p[5..];
            if std::fs::metadata(f).ok()?.len() > MAX_ART {
                return None;
            }
            std::fs::read(f).ok()?
        }
        p => embedded_art(Path::new(p)).or_else(|| folder_art(Path::new(p), true))?,
    };
    decode(wic, &bytes, job.size, job.accent)
}

unsafe fn decode(wic: &Com, bytes: &[u8], max: u32, want_accent: bool) -> Option<Image> {
    let mut s = null_mut();
    vcall!(wic, 14, (*mut *mut c_void) -> HRESULT, &mut s);
    let stream = Com::from(s)?;
    if vcall!(stream, 16, (*const u8, u32) -> HRESULT, bytes.as_ptr(), bytes.len() as u32) < 0 {
        return None;
    }
    let mut d = null_mut();
    if vcall!(wic, 4, (*mut c_void, *const Guid, u32, *mut *mut c_void) -> HRESULT, stream.raw(), std::ptr::null(), 0, &mut d) < 0 {
        return None;
    }
    let dec = Com::from(d)?;
    let mut fr = null_mut();
    vcall!(dec, 13, (u32, *mut *mut c_void) -> HRESULT, 0, &mut fr);
    let frame = Com::from(fr)?;
    let (mut w, mut h) = (0u32, 0u32);
    vcall!(frame, 3, (*mut u32, *mut u32) -> HRESULT, &mut w, &mut h);
    if w == 0 || h == 0 {
        return None;
    }
    let k = (max as f32 / w.max(h) as f32).min(1.0);
    let (tw, th) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
    let src = scaled(wic, &frame, tw, th)?;
    let px = pixels(&src, tw, th)?;
    let accent = if want_accent {
        let small = scaled(wic, &frame, 24, 24).and_then(|s| pixels(&s, 24, 24));
        small.map(|p| accent_of(&p))
    } else {
        None
    };
    Some(Image { w: tw, h: th, px, accent })
}

/// Frame -> scaler (Fant: good quality when shrinking) -> PBGRA converter.
/// The WIC factory; the calling thread must have COM set up (foobar2000's main thread has).
fn factory() -> Option<Com> {
    let mut f = null_mut();
    unsafe {
        if cfg!(test) {
            CoInitializeEx(null_mut(), 0);
        }
        CoCreateInstance(&CLSID_WIC, null_mut(), 1, &IID_WIC, &mut f);
        Com::from(f)
    }
}
/// Decodes the cover of `path` (or a picture inside the DLL) right now, with its colours.
pub fn load_now(path: &str, size: u32) -> Option<Image> {
    let job = Job { key: String::new(), path: path.to_string(), size, accent: true };
    unsafe { load(&factory()?, &job) }
}
/// An empty picture in memory to draw into (Gfx::draw_to).
pub fn canvas(w: u32, h: u32) -> Option<Com> {
    let mut b = null_mut();
    unsafe { vcall!(factory()?, 17, (u32, u32, *const Guid, u32, *mut *mut c_void) -> HRESULT, w, h, &PBGRA, 2 /*WICBitmapCacheOnLoad*/, &mut b) };
    unsafe { Com::from(b) }
}
/// Writes a canvas as a PNG file.
pub fn save_png(bmp: &Com, w: u32, h: u32, file: &Path) -> Option<()> {
    const PNG: Guid = Guid(0x1b7cfaf4, 0x713f, 0x473c, [0xbb, 0xcd, 0x61, 0x37, 0x42, 0x5f, 0xae, 0xaf]);
    let ok = |hr: HRESULT| (hr >= 0).then_some(());
    let name: Vec<u16> = file.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let wic = factory()?;
        let (mut s, mut e, mut f) = (null_mut(), null_mut(), null_mut());
        vcall!(wic, 14, (*mut *mut c_void) -> HRESULT, &mut s);
        let stream = Com::from(s)?;
        ok(vcall!(stream, 15, (*const u16, u32) -> HRESULT, name.as_ptr(), 0x4000_0000 /*GENERIC_WRITE*/))?;
        vcall!(wic, 8, (*const Guid, *const Guid, *mut *mut c_void) -> HRESULT, &PNG, std::ptr::null(), &mut e);
        let enc = Com::from(e)?;
        ok(vcall!(enc, 3, (*mut c_void, u32) -> HRESULT, stream.raw(), 2 /*WICBitmapEncoderNoCache*/))?;
        ok(vcall!(enc, 10, (*mut *mut c_void, *mut *mut c_void) -> HRESULT, &mut f, null_mut()))?;
        let frame = Com::from(f)?;
        ok(vcall!(frame, 3, (*mut c_void) -> HRESULT, null_mut()))?;
        ok(vcall!(frame, 4, (u32, u32) -> HRESULT, w, h))?;
        let mut pf = PBGRA; // the encoder answers with the nearest format it has; WriteSource converts
        ok(vcall!(frame, 6, (*mut Guid) -> HRESULT, &mut pf))?;
        ok(vcall!(frame, 11, (*mut c_void, *const c_void) -> HRESULT, bmp.raw(), std::ptr::null()))?;
        ok(vcall!(frame, 12, () -> HRESULT))?;
        ok(vcall!(enc, 11, () -> HRESULT))
    }
}
/// The track at `path` has a cover Nova would show. Files that are not on a local path count as covered.
pub fn has_art(path: &str) -> bool {
    path.contains("://") || embedded_art(Path::new(path)).is_some() || folder_art(Path::new(path), true).is_some()
}

unsafe fn scaled(wic: &Com, frame: &Com, w: u32, h: u32) -> Option<Com> {
    let mut sc = null_mut();
    vcall!(wic, 11, (*mut *mut c_void) -> HRESULT, &mut sc);
    let scaler = Com::from(sc)?;
    if vcall!(scaler, 8, (*mut c_void, u32, u32, u32) -> HRESULT, frame.raw(), w, h, 3) < 0 {
        return None;
    }
    let mut cv = null_mut();
    vcall!(wic, 10, (*mut *mut c_void) -> HRESULT, &mut cv);
    let conv = Com::from(cv)?;
    if vcall!(conv, 8, (*mut c_void, *const Guid, u32, *mut c_void, f64, u32) -> HRESULT, scaler.raw(), &PBGRA, 0, null_mut(), 0.0, 0) < 0 {
        return None;
    }
    Some(conv)
}

unsafe fn pixels(src: &Com, w: u32, h: u32) -> Option<Vec<u8>> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let hr = vcall!(src, 7, (*const c_void, u32, u32, *mut u8) -> HRESULT, std::ptr::null(), w * 4, px.len() as u32, px.as_mut_ptr());
    (hr >= 0).then_some(px)
}

/// Most vivid reasonably bright colours of a small thumbnail, weighted by saturation.
pub fn accent_of(px: &[u8]) -> Pal {
    // bucket hues so one dominant vivid area wins over scattered pixels
    let mut buckets = [(0.0f32, [0.0f32; 3]); 12];
    for p in px.chunks_exact(4) {
        let (b, g, r) = (p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        if mx < 0.25 || sat < 0.2 {
            continue;
        }
        let hue = if mx == r { (g - b) / (mx - mn) } else if mx == g { 2.0 + (b - r) / (mx - mn) } else { 4.0 + (r - g) / (mx - mn) };
        let idx = (((hue / 6.0).rem_euclid(1.0)) * 12.0) as usize % 12;
        let w = sat * mx;
        buckets[idx].0 += w;
        buckets[idx].1[0] += r * w;
        buckets[idx].1[1] += g * w;
        buckets[idx].1[2] += b * w;
    }
    buckets.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = [[0.55f32, 0.6, 0.9]; 3];
    for i in 0..3 {
        let (w, c) = buckets[i];
        if w <= 0.0 {
            out[i] = out[i.saturating_sub(1)];
            continue;
        }
        // keep it readable on dark backgrounds
        let k = (0.7 / (c[0].max(c[1]).max(c[2]) / w)).max(1.0) / w;
        out[i] = c.map(|v| v * k);
    }
    out
}

// ---------- art lookup ----------

const ART_NAMES: [&str; 6] = ["cover", "folder", "front", "album", "albumart", "albumartsmall"];

/// No picture is read past this: sizes come from untrusted files and a wrong one must not eat memory.
const MAX_ART: u64 = 32 << 20;

/// cover.jpg / folder.png / ... next to the file, else (`any`) any image in the folder.
/// The web server and stream files pass `any = false`: a stray personal photo must not go on stream.
pub fn folder_art(file: &Path, any: bool) -> Option<Vec<u8>> {
    let dir = file.parent()?;
    let mut fallback: Option<PathBuf> = None;
    let mut named: Option<(usize, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp") {
            continue;
        }
        let stem = p.file_stem().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        if let Some(rank) = ART_NAMES.iter().position(|n| *n == stem) {
            if named.as_ref().is_none_or(|(r, _)| rank < *r) {
                named = Some((rank, p));
            }
        } else if fallback.is_none() {
            fallback = Some(p);
        }
    }
    let p = named.map(|(_, p)| p).or(fallback.filter(|_| any))?;
    if std::fs::metadata(&p).ok()?.len() > MAX_ART {
        return None;
    }
    std::fs::read(p).ok()
}

/// Front cover embedded in FLAC, MP3 (ID3v2) or MP4/M4A, reading only the tag area.
pub fn embedded_art(file: &Path) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(file).ok()?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).ok()?;
    match &magic {
        b"fLaC" => flac_picture(&mut f),
        [b'I', b'D', b'3', major] => id3_apic(&mut f, *major),
        _ => {
            let mut head = [0u8; 4];
            f.read_exact(&mut head).ok()?;
            if &head == b"ftyp" {
                f.seek(SeekFrom::Start(0)).ok()?;
                mp4_covr(&mut f)
            } else {
                None
            }
        }
    }
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn flac_picture(f: &mut std::fs::File) -> Option<Vec<u8>> {
    let mut best: Option<(bool, Vec<u8>)> = None;
    loop {
        let mut h = [0u8; 4];
        f.read_exact(&mut h).ok()?;
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7f;
        let len = u32::from_be_bytes([0, h[1], h[2], h[3]]) as usize; // 24 bits: 16 MB at most, under MAX_ART
        if kind == 6 {
            let mut b = vec![0u8; len];
            f.read_exact(&mut b).ok()?;
            if let Some((ptype, data)) = parse_flac_picture(&b) {
                let front = ptype == 3;
                if best.as_ref().is_none_or(|(bf, _)| front && !bf) {
                    best = Some((front, data.to_vec()));
                }
                if front {
                    break;
                }
            }
        } else {
            f.seek(SeekFrom::Current(len as i64)).ok()?;
        }
        if last {
            break;
        }
    }
    best.map(|(_, d)| d)
}

fn parse_flac_picture(b: &[u8]) -> Option<(u32, &[u8])> {
    let ptype = be32(b.get(0..4)?);
    let mut o = 4;
    let ml = be32(b.get(o..o + 4)?) as usize;
    o += 4 + ml;
    let dl = be32(b.get(o..o + 4)?) as usize;
    o += 4 + dl + 16; // description, width, height, depth, colours
    let len = be32(b.get(o..o + 4)?) as usize;
    o += 4;
    Some((ptype, b.get(o..o + len)?))
}

/// Called after "ID3" + major version byte were consumed.
fn id3_apic(f: &mut std::fs::File, major: u8) -> Option<Vec<u8>> {
    let mut h = [0u8; 6]; // minor, flags, syncsafe size
    f.read_exact(&mut h).ok()?;
    let flags = h[1];
    // the size is the file's own claim (up to 256 MB): never allocate more than the file holds
    let rest = f.metadata().ok()?.len().saturating_sub(10);
    let size = (syncsafe(&h[2..6]) as u64).min(rest).min(MAX_ART) as usize;
    let mut tag = vec![0u8; size];
    f.read_exact(&mut tag).ok()?;
    if flags & 0x80 != 0 {
        tag = unsync(&tag);
    }
    let mut o = 0usize;
    if flags & 0x40 != 0 && tag.len() >= 4 {
        let ext = if major == 4 { syncsafe(&tag[0..4]) as usize } else { be32(&tag[0..4]) as usize + 4 };
        o = ext;
    }
    let mut best: Option<(bool, Vec<u8>)> = None;
    while o + 10 <= tag.len() {
        let (id, fsz) = if major == 2 {
            if o + 6 > tag.len() {
                break;
            }
            (&tag[o..o + 3], u32::from_be_bytes([0, tag[o + 3], tag[o + 4], tag[o + 5]]) as usize)
        } else {
            let sz = if major == 4 { syncsafe(&tag[o + 4..o + 8]) } else { be32(&tag[o + 4..o + 8]) } as usize;
            (&tag[o..o + 4], sz)
        };
        let hdr = if major == 2 { 6 } else { 10 };
        if id[0] == 0 || fsz == 0 || o + hdr + fsz > tag.len() {
            break;
        }
        let body = &tag[o + hdr..o + hdr + fsz];
        if id == b"APIC" || id == b"PIC" {
            if let Some((ptype, data)) = parse_apic(body, major == 2) {
                let front = ptype == 3;
                if best.as_ref().is_none_or(|(bf, _)| front && !bf) {
                    best = Some((front, data.to_vec()));
                }
            }
        }
        o += hdr + fsz;
    }
    best.map(|(_, d)| d)
}

fn parse_apic(b: &[u8], v22: bool) -> Option<(u8, &[u8])> {
    let enc = *b.first()?;
    let mut o = 1;
    if v22 {
        o += 3;
    } else {
        o += b[o..].iter().position(|&c| c == 0)? + 1; // mime
    }
    let ptype = *b.get(o)?;
    o += 1;
    // description, terminated by 0 (latin1/utf8) or 00 00 (utf16)
    if enc == 1 || enc == 2 {
        while o + 1 < b.len() && !(b[o] == 0 && b[o + 1] == 0) {
            o += 2;
        }
        o += 2;
    } else {
        o += b.get(o..)?.iter().position(|&c| c == 0)? + 1;
    }
    Some((ptype, b.get(o..)?))
}

fn syncsafe(b: &[u8]) -> u32 {
    (b[0] as u32 & 0x7f) << 21 | (b[1] as u32 & 0x7f) << 14 | (b[2] as u32 & 0x7f) << 7 | (b[3] as u32 & 0x7f)
}
fn unsync(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        out.push(b[i]);
        if b[i] == 0xff && b.get(i + 1) == Some(&0) {
            i += 1;
        }
        i += 1;
    }
    out
}

/// moov/udta/meta/ilst/covr/data
fn mp4_covr(f: &mut std::fs::File) -> Option<Vec<u8>> {
    let end = f.seek(SeekFrom::End(0)).ok()?;
    f.seek(SeekFrom::Start(0)).ok()?;
    let path: [&[u8; 4]; 5] = [b"moov", b"udta", b"meta", b"ilst", b"covr"];
    let (mut start, mut stop) = (0u64, end);
    for (depth, want) in path.iter().enumerate() {
        let mut pos = start;
        let mut found = None;
        while pos + 8 <= stop {
            f.seek(SeekFrom::Start(pos)).ok()?;
            let mut h = [0u8; 8];
            f.read_exact(&mut h).ok()?;
            let mut size = be32(&h[0..4]) as u64;
            let mut hdr = 8;
            if size == 1 {
                let mut big = [0u8; 8];
                f.read_exact(&mut big).ok()?;
                size = u64::from_be_bytes(big);
                hdr = 16;
            } else if size == 0 {
                size = stop - pos;
            }
            if size < hdr {
                return None;
            }
            // a 64-bit size from the file can wrap; a box never reaches past its parent
            let next = pos.checked_add(size).filter(|n| *n <= stop)?;
            if &h[4..8] == *want {
                // "meta" is a full box: 4 bytes version/flags before children
                let extra = if depth == 2 { 4 } else { 0 };
                found = Some((pos + hdr + extra, next));
                break;
            }
            pos = next;
        }
        (start, stop) = found?;
    }
    // first "data" child of covr: 8 header + 8 type/locale
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut h = [0u8; 16];
    f.read_exact(&mut h).ok()?;
    if &h[4..8] != b"data" {
        return None;
    }
    let len = covr_len(be32(&h[0..4]), start, stop)?;
    let mut b = vec![0u8; len];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

/// Payload length of a "data" box of `size` bytes at `start` inside a covr box ending at `stop`.
fn covr_len(size: u32, start: u64, stop: u64) -> Option<usize> {
    let len = (size as u64).checked_sub(16)?;
    (len <= MAX_ART && start.checked_add(16 + len)? <= stop).then_some(len as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covr_length_stays_inside_the_box() {
        assert_eq!(covr_len(16 + 7, 100, 123), Some(7));
        assert_eq!(covr_len(16 + 8, 100, 123), None); // past the parent
        assert_eq!(covr_len(8, 100, 200), None); // smaller than its own header
        assert_eq!(covr_len(u32::MAX, 0, u64::MAX), None); // over the 32 MB cap
    }

    #[test]
    fn folder_art_named_only_for_stream() {
        let dir = std::env::temp_dir().join(format!("nova-art-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let track = dir.join("song.mp3");
        std::fs::write(dir.join("holiday.jpg"), b"photo").unwrap();
        assert_eq!(folder_art(&track, true).as_deref(), Some(&b"photo"[..]));
        assert_eq!(folder_art(&track, false), None);
        std::fs::write(dir.join("Cover.PNG"), b"cover").unwrap();
        assert_eq!(folder_art(&track, false).as_deref(), Some(&b"cover"[..]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flac_picture_block() {
        // type=3, mime "image/png", desc "", 16 bytes dims, data "PNGDATA"
        let mut b = vec![];
        b.extend(3u32.to_be_bytes());
        b.extend(9u32.to_be_bytes());
        b.extend(b"image/png");
        b.extend(0u32.to_be_bytes());
        b.extend([0u8; 16]);
        b.extend(7u32.to_be_bytes());
        b.extend(b"PNGDATA");
        let (t, d) = parse_flac_picture(&b).unwrap();
        assert_eq!((t, d), (3, &b"PNGDATA"[..]));
    }

    #[test]
    fn apic_frame() {
        let mut b = vec![0u8];
        b.extend(b"image/jpeg\0");
        b.push(3);
        b.extend(b"desc\0");
        b.extend(b"JPG");
        assert_eq!(parse_apic(&b, false), Some((3, &b"JPG"[..])));
    }

    #[test]
    fn accent_prefers_vivid() {
        // 3 grey pixels + 1 red: red must win
        let px = [128, 128, 128, 255, 128, 128, 128, 255, 128, 128, 128, 255, 0, 0, 230, 255];
        let [a, b, _] = accent_of(&px);
        assert_eq!(a, b); // one hue only: the others repeat it
        assert!(a[0] > 0.6 && a[1] < 0.1 && a[2] < 0.1, "{a:?}");
    }
}
