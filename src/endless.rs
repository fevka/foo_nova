//! Endless play (off by default): when the last track of a list ends by itself, similar tracks go on in the
//! "Nova" playlist. The choice of tracks is the one of the palette's "Radio: more like this track".
//! Nothing is kept or computed while it is off.

use crate::app::App;
use crate::fb::Ptr;
use crate::lang::tr;
use std::collections::HashMap;

const COUNT: usize = 50;

#[derive(Default)]
pub struct Endless {
    pub on: bool,
    /// The track that plays or just ended, and from when on (GetTickCount64) it counts as played.
    last: Option<Ptr>,
    due: u64,
    /// A track of this list was played: a list of files that are all missing must not start the next one.
    real: bool,
    /// Tracks played since it was switched on, by address; holding them keeps the addresses theirs.
    heard: HashMap<usize, Ptr>,
}

/// The candidates of the best kind there is: alike and not heard, then not heard, then alike, then any.
fn pick<T>(all: impl Iterator<Item = (T, bool, bool)>) -> Vec<T> {
    let (mut best, mut out) = (u8::MAX, Vec::new());
    for (t, alike, heard) in all {
        let rank = heard as u8 * 2 + !alike as u8;
        if rank < best {
            best = rank;
            out.clear();
        }
        if rank == best {
            out.push(t);
        }
    }
    out
}

impl App {
    /// Up to 50 random library tracks that share a genre (without one: the artist) with `now`, which is left out.
    /// Without `now`: starts from a random album. Nothing alike in the library: any tracks.
    pub fn similar(&mut self, now: Option<Ptr>) -> Vec<Ptr> {
        let now = now.map_or(std::ptr::null_mut(), |p| p.0);
        self.build_library();
        let lib = &self.lib.albums[..self.lib.real];
        let seed = crate::discord::now_ms();
        let Some(a) = lib.iter().find(|a| a.tracks.iter().any(|t| t.1 .0 == now)).or_else(|| lib.get(seed as usize % lib.len().max(1))) else { return Vec::new() };
        let heard = &self.endless.heard;
        let all = lib.iter().flat_map(|b| {
            let alike = if a.genres.is_empty() { a.artist == b.artist } else { a.genres.iter().any(|g| b.genres.iter().any(|x| x.eq_ignore_ascii_case(g))) };
            b.tracks.iter().filter(|t| t.1 .0 != now).map(move |t| (&t.1, alike, heard.contains_key(&(t.1 .0 as usize))))
        });
        let mut pool = pick(all);
        crate::palette::shuffle(&mut pool, seed);
        pool.into_iter().take(COUNT).cloned().collect()
    }

    pub fn endless_toggle(&mut self) {
        self.endless = Endless { on: !self.endless.on, ..Default::default() };
        self.endless_note();
        self.status = tr(if self.endless.on { "Endless play is on" } else { "Endless play is off" }).to_string();
        self.save_config();
        self.invalidate_all();
    }
    fn endless_note(&mut self) {
        let now = unsafe { crate::win::GetTickCount64() };
        self.endless.real |= self.endless.last.is_some() && now >= self.endless.due;
        self.endless.due = now + (self.np.length * 500.0).clamp(0.0, 10_000.0) as u64; // half of it, at most 10 s
        if let (true, Some(h)) = (self.endless.on, self.pb.as_ref().and_then(|p| p.now_playing())) {
            self.endless.heard.insert(h.0 as usize, h.clone());
            self.endless.last = Some(h);
        }
    }
    /// Playback events (ui::ev flags). ENDED is set only when the core ran out of tracks: not for the user's stop,
    /// the sleep timer or "stop after current" (fb::pc_stop).
    pub fn endless_events(&mut self, flags: u32) {
        use crate::ui::ev::*;
        if !self.endless.on {
            return;
        }
        if flags & (NEW_TRACK | ENDED) != 0 {
            self.endless_note();
        }
        let stream = self.np.length <= 0.0 || self.np.path.starts_with("http");
        if flags & ENDED == 0 || stream || self.order_name.starts_with("Repeat") || self.pb.as_ref().is_none_or(|p| p.is_playing()) {
            return;
        }
        let (Some(last), true) = (self.endless.last.clone(), std::mem::take(&mut self.endless.real)) else { return };
        let next = self.similar(Some(last));
        if !next.is_empty() {
            self.play_tracks(&next, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_the_best_kind_left() {
        let of = |v: &[(u32, bool, bool)]| pick(v.iter().copied());
        assert_eq!(of(&[(1, false, false), (2, true, true), (3, true, false), (4, true, false)]), [3, 4]);
        assert_eq!(of(&[(2, true, true), (1, false, false)]), [1]); // everything alike was heard: something new
        assert_eq!(of(&[(1, false, true), (2, true, true)]), [2]); // everything was heard: alike again
        assert!(of(&[]).is_empty());
    }
}
