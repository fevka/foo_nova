//! Waveform seek bar (Settings > Appearance, off by default).
//!
//! Why the track is not decoded ahead of time: foobar2000's decoding API (input_entry::g_open_for_decoding,
//! input_decoder::initialize / run, SDK input.h:80-86, and the file objects under it) reports every
//! failure, including abort (abort_callback.h:16-40), by throwing a C++ exception. Rust has no way to
//! catch one, and an exception that unwinds through a Rust frame is undefined behaviour; with
//! panic=abort it takes foobar2000 down on the first unreadable or damaged file (docs/MIMARI.md, R4).
//! So the peaks come from the visualisation stream instead: while a track plays, the audio around the
//! play position is folded into 600 min/max pairs, at most five times a second. The result is saved to
//! profile\nova\waveforms\<hash>.bin; a track that was heard once in full shows its whole waveform at
//! once the next time, and then costs nothing but the drawing.
//! shortcut: a track never played to the end keeps gaps (drawn as a flat line); decode in a helper
//! process, or through a C++ shim that catches the exceptions, if a full waveform is wanted up front.

use crate::app::App;
use crate::gfx::{Com, Rect};
use std::path::PathBuf;

/// Peak pairs per track.
pub const N: usize = 600;
/// A bucket nothing was heard of yet (min above max).
const UNKNOWN: (i8, i8) = (127, -128);
const MAGIC: &[u8; 4] = b"NWV1";
/// Upper bound of the cache folder; the files written longest ago go first.
const CACHE_MAX: u64 = 50 << 20;
/// Seconds of audio taken from the visualisation stream per sample.
const WINDOW: f64 = 0.3;

pub struct Wave {
    pub on: bool,
    /// Cache file name of the track the peaks belong to; empty: none.
    name: String,
    peaks: Vec<(i8, i8)>,
    known: usize,
    /// Peaks changed since they were loaded: worth saving.
    dirty: bool,
    /// Track position of the last sample taken.
    sampled: f64,
    version: u32,
    /// The drawn shape, kept until the peaks or the bar's place change.
    geo: Option<(Com, Rect, u32)>,
}
impl Default for Wave {
    fn default() -> Self {
        Wave { on: false, name: String::new(), peaks: vec![UNKNOWN; N], known: 0, dirty: false, sampled: -1.0, version: 0, geo: None }
    }
}

/// Cache file name of a track: FNV-1a of its path and length.
/// shortcut: tracks of one file (cue sheets, chapters) are told apart by length only; hash the subsong index if two collide.
pub fn file_name(path: &str, length: f64) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.bytes().chain(((length * 10.0) as u64).to_le_bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}.bin")
}

/// Folds interleaved samples (`ch` channels at `sr` Hz, the first at track position `pos0`) into the
/// peaks of a track `length` seconds long. Returns the number of buckets that became known.
pub fn fold(peaks: &mut [(i8, i8)], data: &[f64], ch: usize, sr: u32, pos0: f64, length: f64) -> usize {
    if ch == 0 || sr == 0 || length <= 0.0 || peaks.is_empty() {
        return 0;
    }
    let per_frame = peaks.len() as f64 / length / sr as f64; // buckets per frame
    let start = pos0 * peaks.len() as f64 / length;
    let mut new = 0;
    for (i, frame) in data.chunks_exact(ch).enumerate() {
        let b = start + i as f64 * per_frame;
        if b < 0.0 || b >= peaks.len() as f64 {
            continue;
        }
        let (lo, hi) = frame.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        // NaN and out-of-range samples clamp: `as` saturates
        let (lo, hi) = ((lo * 127.0).clamp(-127.0, 127.0) as i8, (hi * 127.0).clamp(-127.0, 127.0) as i8);
        let p = &mut peaks[b as usize];
        if p.0 > p.1 {
            new += 1;
            *p = (lo, hi);
        } else {
            *p = (p.0.min(lo), p.1.max(hi));
        }
    }
    new
}

pub fn encode(peaks: &[(i8, i8)]) -> Vec<u8> {
    let mut v = MAGIC.to_vec();
    v.extend(peaks.iter().flat_map(|p| [p.0 as u8, p.1 as u8]));
    v
}
pub fn decode(b: &[u8]) -> Option<Vec<(i8, i8)>> {
    let body = b.strip_prefix(MAGIC).filter(|r| r.len() == N * 2)?;
    Some(body.chunks_exact(2).map(|c| (c[0] as i8, c[1] as i8)).collect())
}

/// Outline of the waveform inside `r`: the upper edge left to right, the lower edge back. Unknown
/// buckets are a hairline on the centre line.
pub fn outline(peaks: &[(i8, i8)], r: Rect) -> Vec<(f32, f32)> {
    let n = peaks.len().max(1) as f32;
    let (cy, half) = (r.cy(), r.h() / 2.0);
    let y = |v: i8| v as f32 / 127.0 * half;
    let x = |i: usize| r.l + (i as f32 + 0.5) / n * r.w();
    let amp = |p: &(i8, i8)| if p.0 > p.1 { (0.5, 0.5) } else { (y(p.1).max(0.5), (-y(p.0)).max(0.5)) };
    let mut pts = Vec::with_capacity(peaks.len() * 2);
    pts.extend(peaks.iter().enumerate().map(|(i, p)| (x(i), cy - amp(p).0)));
    pts.extend(peaks.iter().enumerate().rev().map(|(i, p)| (x(i), cy + amp(p).1)));
    pts
}

/// Names to delete so that the cache holds at most `cap` bytes: the files written longest ago.
pub fn prune(mut files: Vec<(String, u64, u64)>, cap: u64) -> Vec<String> {
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.2); // (name, size, modified)
    files.into_iter().take_while(|f| total > cap && { total -= f.1; true }).map(|f| f.0).collect()
}

fn dir() -> Option<PathBuf> {
    crate::ui::nova_dir("waveforms")
}

/// Writes one cache file on a background thread, then trims the folder now and then. `wait`: until it is written.
fn save(name: String, bytes: Vec<u8>, wait: bool) {
    static SAVES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let Some(dir) = dir() else { return };
    let work = move || {
        let _ = std::fs::create_dir_all(&dir);
        let _ = crate::npfile::write_atomic(&dir.join(name), &bytes);
        // listing a full cache (tens of thousands of files) is the costly part: the first save, then every 64th
        if SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 64 != 0 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let files = rd
            .flatten()
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                let age = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
                Some((e.file_name().to_string_lossy().into_owned(), m.len(), age))
            })
            .filter(|f| f.0.ends_with(".bin"))
            .collect();
        for name in prune(files, CACHE_MAX) {
            let _ = std::fs::remove_file(dir.join(name));
        }
    };
    if let (Ok(h), true) = (std::thread::Builder::new().name("nova-wave".into()).spawn(work), wait) {
        let _ = h.join();
    }
}

impl App {
    pub fn wave_set(&mut self, on: bool) {
        self.wave_flush(false);
        self.wave = Wave { on, ..Default::default() };
        self.wave_track();
        self.invalidate(self.bottom());
    }

    /// Saves the peaks heard so far, if any are new. `wait`: foobar2000 is closing, the write must finish first.
    pub fn wave_flush(&mut self, wait: bool) {
        if std::mem::take(&mut self.wave.dirty) && !self.wave.name.is_empty() {
            save(self.wave.name.clone(), encode(&self.wave.peaks), wait);
        }
    }

    /// The playing track changed: keep what was heard of the old one, load what is known of the new one.
    pub fn wave_track(&mut self) {
        if !self.wave.on {
            return;
        }
        let name = if self.np.valid && self.np.length > 0.0 { file_name(&self.np.path, self.np.length) } else { String::new() };
        if name == self.wave.name {
            return;
        }
        self.wave_flush(false);
        // one small read (1.2 KB) per track change
        let peaks = dir().and_then(|d| std::fs::read(d.join(&name)).ok()).and_then(|b| decode(&b)).unwrap_or_else(|| vec![UNKNOWN; N]);
        let known = peaks.iter().filter(|p| p.0 <= p.1).count();
        let version = self.wave.version.wrapping_add(1);
        self.wave = Wave { on: true, name, peaks, known, dirty: false, sampled: -1.0, version, geo: None };
    }

    /// Timer tick while playing: folds the audio at the play position into the peaks.
    pub fn wave_sample(&mut self) {
        let w = &self.wave;
        if !w.on || w.name.is_empty() || w.known >= N || self.np.length <= 0.0 {
            return;
        }
        let pos = self.pos;
        if (pos - w.sampled).abs() < 0.2 {
            return; // at most five samples a second, whatever the timer's rate
        }
        self.wave.sampled = pos;
        if self.spec.is_none() {
            self.spec = crate::fb::Spectrum::new();
        }
        let Some(sp) = self.spec.as_mut() else { return };
        // an output with a short buffer has less audio ahead of the play position: take what there is
        let len = if sp.raw(0, WINDOW).is_some() { WINDOW } else { 0.05 };
        let Some((data, ch, sr)) = sp.raw(0, len) else { return };
        self.wave.known += fold(&mut self.wave.peaks, data, ch, sr, pos, self.np.length);
        self.wave.dirty = true;
        self.wave.version = self.wave.version.wrapping_add(1);
    }

    /// Height the seek bar takes in the bottom bar: taller when it shows a waveform.
    pub fn wave_seek_rect(&self, bar: Rect) -> Rect {
        if self.wave.on { Rect::new(bar.l, self.h - 33.0, bar.r, self.h - 7.0) } else { bar }
    }

    /// Draws the waveform as the seek bar, the played part `f` (0..1) in the accent colour. False
    /// when there is nothing to draw yet and the plain bar should be shown.
    pub fn wave_draw(&mut self, s: Rect, f: f32) -> bool {
        if !self.wave.on || self.wave.known == 0 {
            return false;
        }
        let (t, a, v) = (self.theme(), self.accent, self.wave.version);
        if !self.wave.geo.as_ref().is_some_and(|g| g.1 == s && g.2 == v) {
            self.wave.geo = self.g.geometry(&outline(&self.wave.peaks, s)).map(|g| (g, s, v));
        }
        let Some((geo, ..)) = &self.wave.geo else { return false };
        let x = s.l + s.w() * f;
        for (clip, c) in [(Rect::new(s.l, s.t, x, s.b), a), (Rect::new(x, s.t, s.r, s.b), t.dim.alpha(0.55))] {
            if clip.w() > 0.0 {
                self.g.clip(clip);
                self.g.fill_geometry(geo, c);
                self.g.unclip();
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_fold_and_gaps() {
        let mut p = vec![UNKNOWN; 10];
        // 10 s track, 10 buckets, 4 Hz stereo: one second of audio from 2.0 s
        let data = [0.5, -0.25, 1.5, 0.0, -2.0, 0.1, f64::NAN, 0.2];
        assert_eq!(fold(&mut p, &data, 2, 4, 2.0, 10.0), 1);
        assert_eq!(p[2], (-127, 127));
        assert_eq!(p[1], UNKNOWN);
        // the same second again: nothing new, the peaks stay
        assert_eq!(fold(&mut p, &data, 2, 4, 2.0, 10.0), 0);
        assert_eq!(p[2], (-127, 127));
        // audio that runs past the end of the track is dropped
        assert_eq!(fold(&mut p, &[0.1; 16], 2, 4, 9.5, 10.0), 1);
        assert_eq!(p[9], (12, 12));
        assert_eq!(fold(&mut p, &data, 0, 4, 0.0, 10.0) + fold(&mut p, &data, 2, 4, 0.0, 0.0), 0);
        // mono, across a bucket border
        let mut q = vec![UNKNOWN; 10];
        assert_eq!(fold(&mut q, &[0.25, 0.25, -0.5, -0.5], 1, 4, 0.5, 10.0), 2);
        assert_eq!((q[0], q[1], q[2]), ((31, 31), (-63, -63), UNKNOWN));
    }

    #[test]
    fn wave_file_roundtrip() {
        let mut p = vec![UNKNOWN; N];
        p[7] = (-100, 90);
        let b = encode(&p);
        assert_eq!(b.len(), 4 + N * 2);
        assert_eq!(decode(&b), Some(p));
        assert_eq!(decode(&b[..100]), None);
        assert_eq!(decode(b"XXXX"), None);
        assert_ne!(file_name("a.flac", 10.0), file_name("a.flac", 11.0));
        assert_eq!(file_name("a.flac", 10.0), file_name("a.flac", 10.04));
        assert!(file_name("", 0.0).ends_with(".bin") && file_name("", 0.0).len() == 20);
    }

    #[test]
    fn wave_outline_and_cache_limit() {
        let o = outline(&[(-127, 127), UNKNOWN], Rect::new(0.0, 0.0, 20.0, 10.0));
        assert_eq!(o, vec![(5.0, 0.0), (15.0, 4.5), (15.0, 5.5), (5.0, 10.0)]);
        let files = vec![("new".to_string(), 40, 30), ("old".to_string(), 40, 10), ("mid".to_string(), 40, 20)];
        assert_eq!(prune(files.clone(), 100), vec!["old"]);
        assert_eq!(prune(files.clone(), 30), vec!["old", "mid", "new"]);
        assert!(prune(files, 120).is_empty());
    }
}
