//! Library health: albums with something to fix (no cover, no ReplayGain, no year, no genre, low quality) as
//! groups of the Library, and the tracks that are there twice (dups.rs). It only looks: no file is changed. Tags are read through title formatting when the
//! tab is opened; whether an album has a cover takes reading files, so that runs on its own thread.

use crate::app::{Album, App};
use crate::fb::{track_path, PfcStr, Script};
use crate::lang::tr;
use crate::library::{year_of, GroupRow, LibTab};
use std::sync::mpsc::{channel, Receiver};

pub const WM_ART_SCANNED: u32 = 0x8000 + 14;
const FORMAT: &str = "$if2([%replaygain_track_gain%],[%replaygain_album_gain%])\t[%date%]\t[%genre%]\t[%__encoding%]\t[%__bitrate%]";
/// Lossy files below this many kbps count as low quality.
const LOW_KBPS: u32 = 192;
const LABELS: [&str; 5] = ["No cover", "No ReplayGain", "No year", "No genre", "Low quality (lossy, under 192 kbps)"];

/// What belongs to the albums on screen; a rebuilt library starts a new one.
#[derive(Default)]
pub struct Health {
    /// Albums without a cover, once the scan is done.
    bare: Option<Vec<u32>>,
    scan: Option<Receiver<Vec<u32>>>,
    /// Tracks with a copy: (number of the group, album, track).
    pub dups: Vec<(u32, u32, u32)>,
}
/// Key of the "Duplicates" row, which opens a page of tracks instead of the album grid.
pub const DUPS: &str = "5";

/// Which of LABELS[1..] a track's FORMAT line is a case of.
fn faults(line: &str) -> [bool; 4] {
    let f: Vec<&str> = line.split('\t').map(str::trim).collect();
    let get = |i: usize| f.get(i).copied().unwrap_or("");
    let kbps = get(4).parse::<u32>().unwrap_or(0);
    [get(0).is_empty(), year_of(get(1)).is_empty(), get(2).is_empty(), get(3) == "lossy" && kbps > 0 && kbps < LOW_KBPS]
}

fn rows(found: [(Vec<u32>, u32); 5], scanning: bool) -> Vec<GroupRow> {
    let mut out = Vec::new();
    for (i, (albums, tracks)) in found.into_iter().enumerate() {
        let wait = i == 0 && scanning;
        if wait || !albums.is_empty() {
            let name = if wait { format!("{}  ({})", tr(LABELS[i]), tr("checking…")) } else { tr(LABELS[i]).to_string() };
            out.push(GroupRow { key: i.to_string(), name, depth: 0, albums, tracks });
        }
    }
    out
}

impl App {
    /// The groups of the Health tab; starts the cover scan the first time.
    pub fn health_groups(&mut self) -> Vec<GroupRow> {
        let (Some(tf), Some(song)) = (Script::compile(FORMAT), Script::compile(crate::dups::FIELDS)) else { return Vec::new() };
        let mut songs = Vec::with_capacity(self.lib.item_count);
        let albums: &[Album] = &self.lib.albums[..self.lib.real];
        let mut found: [(Vec<u32>, u32); 5] = Default::default();
        let mut s = PfcStr::new();
        for (ai, a) in albums.iter().enumerate() {
            for (ti, (_, h)) in a.tracks.iter().enumerate() {
                song.format(h, &mut s);
                let (name, secs) = crate::dups::song(s.as_str());
                songs.push((ai as u32, ti as u32, name, secs));
                tf.format(h, &mut s);
                for (bad, f) in faults(s.as_str()).into_iter().zip(&mut found[1..]) {
                    if bad {
                        f.1 += 1;
                        if f.0.last() != Some(&(ai as u32)) {
                            f.0.push(ai as u32);
                        }
                    }
                }
            }
        }
        if let Some(b) = &self.health.bare {
            found[0] = (b.clone(), b.iter().map(|&i| albums[i as usize].tracks.len() as u32).sum());
        } else if self.health.scan.is_none() {
            let files: Vec<String> = albums.iter().map(|a| a.tracks.first().map(|t| track_path(&t.1)).unwrap_or_default()).collect();
            let (tx, rx) = channel();
            let h = self.hwnd as usize;
            let spawned = std::thread::Builder::new().name("nova-health".into()).spawn(move || {
                let mut bare = Vec::new();
                for (i, f) in files.iter().enumerate() {
                    if !crate::img::has_art(f) {
                        bare.push(i as u32);
                    }
                }
                // a library rebuilt in the meantime dropped the receiver: nobody waits for this any more
                if tx.send(bare).is_ok() {
                    unsafe { crate::win::PostMessageW(h as _, WM_ART_SCANNED, 0, 0) };
                }
            });
            self.health.scan = spawned.ok().map(|_| rx);
        }
        let mut out = rows(found, self.health.bare.is_none() && self.health.scan.is_some());
        self.health.dups = crate::dups::groups(songs);
        if !self.health.dups.is_empty() {
            let mut albums: Vec<u32> = self.health.dups.iter().map(|d| d.1).collect();
            albums.sort_unstable();
            albums.dedup();
            out.push(GroupRow { key: DUPS.to_string(), name: tr("Duplicates").to_string(), depth: 0, albums, tracks: self.health.dups.len() as u32 });
        }
        out
    }

    /// The cover scan is done: puts its result into the list on screen, wherever in it the user is.
    pub fn art_scanned(&mut self) {
        let Some(bare) = self.health.scan.as_ref().and_then(|r| r.try_recv().ok()) else { return };
        self.health.scan = None;
        self.health.bare = Some(bare);
        if self.lib.tab != LibTab::Health {
            if self.lib.groups_of == Some(LibTab::Health) {
                self.lib.groups_of = None;
            }
            return;
        }
        let key = self.lib_group_key();
        self.lib.groups = self.health_groups();
        self.lib.groups_of = Some(LibTab::Health);
        self.lib.group = key.and_then(|k| self.lib.groups.iter().position(|g| g.key == k));
        if self.lib.open.is_none() {
            self.lib_refilter();
        }
        self.invalidate(self.main());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_faults() {
        assert_eq!(faults("-7.10 dB\t2001-05-02\tRock\tlossless\t900"), [false; 4]);
        assert_eq!(faults("\t\t\tlossy\t128"), [true; 4]);
        assert_eq!(faults("-1 dB\t19\tPop\tlossy\t192"), [false, true, false, false]);
        assert_eq!(faults(""), [true, true, true, false]);
        let r = rows([(vec![], 0), (vec![3], 2), (vec![], 0), (vec![], 0), (vec![], 0)], true);
        assert_eq!(r.iter().map(|g| (g.key.as_str(), g.tracks)).collect::<Vec<_>>(), [("0", 0), ("1", 2)]);
    }
}
