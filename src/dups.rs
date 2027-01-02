//! Duplicate tracks: the same file, or the same artist and title with lengths at most 2 seconds apart.
//! The Library's Health tab lists them (files are only shown), a playlist's menu removes the later copies from it.

use crate::app::{Album, App};
use crate::fb::{self, Bits, BitsKind, PfcStr, Ptr, Script};
use crate::lang::tr;
use crate::palette::fold;
use std::collections::HashMap;

const SECS: f64 = 2.0;
/// Fields that make a song; the title without foobar2000's fall-back to the file name.
pub const FIELDS: &str = "[%artist%]\t[$meta(title)]\t[%length_seconds_fp%]";
/// Album page row of a duplicate: what it is, then what tells the copies apart.
pub const ROW: &str = "\t[%artist% - ]%title%$char(1)[%codec%][ · %bitrate% kbps]  ·  $directory(%path%,2)\\$directory(%path%)\t[%length%]";

/// A track's song (artist and title folded as in the search; empty without either of them) and its length.
pub fn song(fields: &str) -> (String, f64) {
    let mut f = fields.split('\t').map(str::trim);
    let (a, t) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
    let secs = f.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    (if a.is_empty() || t.is_empty() { String::new() } else { format!("{}\u{1}{}", fold(a), fold(t)) }, secs)
}

/// For each (file, song, seconds) the index of its first copy, its own when it is the first; an empty file or song
/// is like no other. Lengths fall into 2 second bins, so a track is compared with three others at most.
pub fn first_copies(items: impl Iterator<Item = (String, String, f64)>) -> Vec<usize> {
    let (mut files, mut songs, mut bins) = (HashMap::new(), HashMap::new(), HashMap::<(usize, i64), (f64, usize)>::new());
    let mut out = Vec::new();
    for (i, (file, name, secs)) in items.enumerate() {
        let mut first = if file.is_empty() { i } else { *files.entry(file).or_insert(i) };
        if first == i && !name.is_empty() && secs > 0.0 {
            let n = songs.len();
            let id = *songs.entry(name).or_insert(n);
            let bin = (secs / SECS) as i64;
            match (bin - 1..=bin + 1).filter_map(|b| bins.get(&(id, b))).filter(|b| (b.0 - secs).abs() <= SECS).map(|b| b.1).min() {
                Some(f) => first = f,
                None => _ = bins.insert((id, bin), (secs, i)),
            }
        }
        out.push(first);
    }
    out
}

/// The tracks of `songs` (album, track, song, seconds) that have a copy, copies together: (number of the group, album, track).
pub fn groups(songs: Vec<(u32, u32, String, f64)>) -> Vec<(u32, u32, u32)> {
    let at: Vec<(u32, u32)> = songs.iter().map(|s| (s.0, s.1)).collect();
    let first = first_copies(songs.into_iter().map(|(_, _, name, secs)| (String::new(), name, secs)));
    let mut many = vec![false; first.len()];
    for (i, &f) in first.iter().enumerate() {
        many[f] |= f != i;
    }
    let mut v: Vec<(usize, usize)> = first.iter().enumerate().filter(|(_, &f)| many[f]).map(|(i, &f)| (f, i)).collect();
    v.sort_unstable();
    let mut n = 0;
    v.iter().enumerate().map(|(k, &(f, i))| {
        n += (k == 0 || v[k - 1].0 != f) as u32;
        (n, at[i].0, at[i].1)
    }).collect()
}

impl App {
    /// The duplicates of the library (Health) as one more album, opened as a page; copies follow each other.
    pub fn lib_open_dups(&mut self) {
        let dups = std::mem::take(&mut self.health.dups);
        let tracks: Vec<(String, Ptr)> = dups.iter().map(|&(_, a, t)| (String::new(), self.lib.albums[a as usize].tracks[t as usize].1.clone())).collect();
        let path = tracks.first().map(|t| fb::track_path(&t.1)).unwrap_or_default();
        self.lib.albums.push(Album { artist: String::new(), title: tr("Duplicates").to_string(), year: String::new(), path, tracks, genres: Vec::new(), added: String::new() });
        self.open_album(self.lib.real);
        let mut last = 0;
        for (row, d) in self.lib.rows.iter_mut().zip(&dups) {
            if d.0 != last {
                last = d.0;
                row.0 = last.to_string(); // the number stands at the first copy
            }
        }
        self.health.dups = dups;
    }

    /// Removes the later copies of every track from playlist `i`; Ctrl+Z brings them back.
    pub fn pl_remove_dups(&mut self, i: usize) {
        let (Some(p), Some(tf)) = (&self.pls, Script::compile(FIELDS)) else { return };
        if i >= p.count() {
            return;
        }
        let mut s = PfcStr::new();
        let first = first_copies(p.items(i).into_iter().map(|r| {
            tf.format(&r.handle, &mut s);
            let (name, secs) = song(s.as_str());
            let file = fb::track_location(&r.handle).map(|(f, n)| crate::plays::key(&f, n).into_owned()).unwrap_or_default();
            (file, name, secs)
        }));
        let later: Vec<bool> = first.iter().enumerate().map(|(k, &f)| f != k).collect();
        let before = p.item_count(i);
        if later.contains(&true) {
            p.undo_backup(i);
            p.remove(i, &Bits::new(BitsKind::Set(later)));
        }
        let gone = before - p.item_count(i); // counted: another component can have locked the playlist
        self.status = tr("Duplicates removed: {n}").replace("{n}", &gone.to_string());
        self.pl_changed();
        self.invalidate_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_copies() {
        let t = |file: &str, fields: &str| {
            let (name, secs) = song(fields);
            (file.to_string(), name, secs)
        };
        let v = vec![
            t("a", "Sigur Rós\tHoppípolla\t268.0"),
            t("b", "sigur ros\tHOPPIPOLLA\t269.9"), // the same song in another file
            t("c", "Sigur Rós\tHoppípolla\t270.1"), // over 2 seconds longer than the first: another version
            t("a", "x\ty\t5"),                       // the same file
            t("d", "\tHoppípolla\t268"),             // no artist: unknown, never a copy
            t("e", "\tHoppípolla\t268"),
            t("", "s\tt\t0"), // no length (a stream)
            t("", "s\tt\t0"),
        ];
        assert_eq!(first_copies(v.into_iter()), [0, 0, 2, 0, 4, 5, 6, 7]);
        let s = |a, t, n: &str, secs| (a, t, n.to_string(), secs);
        assert_eq!(groups(vec![s(0, 0, "x", 9.0), s(0, 1, "y", 9.0), s(1, 0, "y", 10.0), s(2, 3, "x", 8.0), s(3, 0, "z", 9.0)]), [(1, 0, 0), (1, 2, 3), (2, 0, 1), (2, 1, 0)]);
    }
    #[test]
    fn big_lists_stay_fast() {
        // the worst case: 50,000 tracks that all have the same name
        let t = std::time::Instant::now();
        let f = first_copies((0..50_000).map(|i| (i.to_string(), "a\u{1}b".to_string(), 1.0 + i as f64)));
        assert!(f.len() == 50_000 && t.elapsed().as_secs() < 2, "{:?}", t.elapsed());
    }
}
