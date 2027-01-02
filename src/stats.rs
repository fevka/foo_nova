//! Ratings and play statistics, read through title formatting (%rating%, %play_count%, %added%).
//! foo_playcount answers them when it is installed, and a rating is then set with its own context menu commands, so
//! its database, its tag writing option and other components all see the change. Otherwise Nova's own numbers
//! (plays.rs) answer %play_count% and %rating%; a track the user did not rate shows its RATING tag.

use crate::app::{App, Hit, LineKind};
use crate::fb::{self, ContextMenu, PfcStr, Ptr};
use crate::gfx::{Color, Rect};
use crate::plays;

/// foo_playcount's context menu: Playback Statistics > Rating > 1..5 and "<not set>".
const RATE_MENU: [&str; 2] = ["Playback Statistics", "Rating"];
pub const STAR_W: f32 = 15.0;

pub struct Stats {
    /// %play_count% and %added% are answered (the Library's "Most played" and "Recently added").
    pub plays: bool,
    pub added: bool,
    /// The rating commands exist; None until a track was there to ask the context menu with.
    rate: Option<bool>,
}
impl Stats {
    pub fn detect() -> Stats {
        let f = fb::display_fields();
        let has = |n: &str| f.iter().any(|x| x == n);
        Stats { plays: has("play_count"), added: has("added"), rate: if plays::own() { Some(true) } else { None } }
    }
    pub fn can_rate(&self) -> bool {
        self.rate == Some(true)
    }
    /// Looks for the rating commands, once, in the full context menu of `h`.
    pub fn probe(&mut self, h: &Ptr) {
        if self.rate.is_none() && !h.is_null() {
            self.rate = Some(ContextMenu::for_tracks_flags(std::slice::from_ref(h), 8).is_some_and(|c| c.run_path(&[RATE_MENU[0], RATE_MENU[1], "5"], false)));
        }
    }
}

/// Stars (0..=5) of a %rating% value: foo_playcount's 1..5, or a RATING tag on a 0..10, 0..100 or 0..255 scale.
pub fn stars(s: &str) -> u8 {
    let v: f32 = s.trim().parse().unwrap_or(0.0);
    let n = match v {
        v if v.is_nan() || v <= 0.0 => 0.0,
        v if v <= 5.0 => v,
        v if v <= 10.0 => v / 2.0,
        v if v <= 100.0 => v / 20.0,
        v => v / 51.0,
    };
    (n.round() as u8).clamp(if v > 0.0 { 1 } else { 0 }, 5)
}

/// Corners of a star around (cx, cy), `f` times the size of the rating stars.
pub fn star_shape(cx: f32, cy: f32, f: f32) -> [(f32, f32); 10] {
    std::array::from_fn(|k| {
        let (rad, ang) = (if k % 2 == 0 { 6.0 * f } else { 2.6 * f }, k as f32 * std::f32::consts::PI / 5.0);
        (cx + rad * ang.sin(), cy - rad * ang.cos())
    })
}

/// Star 1..=5 under x in a row of five starting at `r.l`.
pub fn star_at(r: Rect, x: f32) -> u8 {
    (((x - r.l) / STAR_W).floor() as i32 + 1).clamp(1, 5) as u8
}

impl App {
    /// Sets the rating of `h` to `n` stars, or clears it when it already has `n`; returns the rating it has then.
    pub fn rate(&mut self, h: &Ptr, n: u8, cur: u8) -> u8 {
        let n = if n == cur { 0 } else { n };
        let name = if n == 0 { "<not set>".to_string() } else { n.to_string() };
        if plays::own() {
            plays::RATINGS.set(h, |_| n as u32);
            fb::refresh_track(h);
        } else if let Some(c) = ContextMenu::for_tracks_flags(std::slice::from_ref(h), 8) {
            c.run_path(&[RATE_MENU[0], RATE_MENU[1], &name], true);
        }
        // read back instead of assuming: the command can be missing or refused
        let mut s = PfcStr::new();
        if let Some(tf) = self.script("[%rating%]") {
            tf.format(h, &mut s);
        }
        stars(s.as_str())
    }

    /// The star cell of playlist row `r` (its rect in the window), when the row shows one.
    pub fn row_stars(&self, row: Rect, rating: u8) -> Option<Rect> {
        ((self.stats.can_rate() || rating > 0) && row.w() > 560.0).then(|| Rect::xywh(row.r - 76.0 - 5.0 * STAR_W, row.t, 5.0 * STAR_W, row.h()))
    }
    /// Stars under the now-playing text; the info block grows by this row when it is shown.
    pub fn np_stars(&self) -> Option<Rect> {
        let c = self.cover_rect();
        (self.np.valid && (self.stats.can_rate() || self.np.rating > 0)).then(|| Rect::xywh(c.cx() - 2.5 * STAR_W, c.b + 112.0, 5.0 * STAR_W, 22.0))
    }
    /// Hit test of the playlist star cell: Hit::Rate(line, star) on a row that can be rated.
    pub fn rate_hit(&self, line: usize, x: f32) -> Option<Hit> {
        if !self.stats.can_rate() {
            return None;
        }
        let ln = self.pl.lines.get(line)?;
        let LineKind::Row(r) = ln.kind else { return None };
        let l = self.list();
        let cell = self.row_stars(Rect::new(l.l, 0.0, l.r, ln.h), self.pl.rows.get(r)?.rating)?;
        (x >= cell.l && x < cell.r).then(|| Hit::Rate(line, star_at(cell, x)))
    }
    /// A click on a star of playlist line `line`.
    pub fn rate_line(&mut self, line: usize, n: u8) {
        let Some(LineKind::Row(r)) = self.pl.lines.get(line).map(|l| l.kind) else { return };
        let Some((h, cur)) = self.pl.rows.get(r).map(|r| (r.handle.clone(), r.rating)) else { return };
        let now = self.rate(&h, n, cur);
        if let Some(row) = self.pl.rows.get_mut(r) {
            row.rating = now;
        }
        if fb::track_path(&h) == self.np.path {
            self.np.rating = now;
            self.invalidate(self.side());
        }
        self.invalidate(self.list());
    }
    /// A click on a star in the now-playing panel.
    pub fn rate_playing(&mut self, n: u8) {
        let Some(h) = self.pb.as_ref().and_then(|p| p.now_playing()) else { return };
        self.np.rating = self.rate(&h, n, self.np.rating);
        self.pl.dirty = true; // the playing row shows the same rating
        self.invalidate(self.side());
        self.invalidate(self.list());
    }

    /// Five stars in `r`: `value` filled, `preview` (a hovered star) outlines what a click would set.
    /// An unrated row that is not hovered gets five dots: no path geometry for most of a long list.
    pub fn draw_stars(&mut self, r: Rect, value: u8, preview: Option<u8>, dim: Color) {
        let a = self.accent;
        let shown = preview.unwrap_or(value);
        for i in 0..5u8 {
            let (cx, cy) = (r.l + (i as f32 + 0.5) * STAR_W, r.cy());
            if shown == 0 {
                self.g.circle(cx, cy, 1.5, dim.alpha(0.5));
                continue;
            }
            let on = i < shown;
            self.g.poly(&star_shape(cx, cy, 1.0), if !on { dim.alpha(0.3) } else if preview.is_some() { a.alpha(0.6) } else { a });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rating_scales() {
        assert_eq!(["", "0", "x", "1", "3", "5", "4.6"].map(stars), [0, 0, 0, 1, 3, 5, 5]);
        assert_eq!(["8", "10", "40", "100", "1", "128", "255", "999"].map(stars), [4, 5, 2, 5, 1, 3, 5, 5]);
        assert_eq!(stars("0.2"), 1); // any rating at all shows a star
    }

    #[test]
    fn star_under_the_mouse() {
        let r = Rect::xywh(100.0, 0.0, 5.0 * STAR_W, 30.0);
        assert_eq!([100.0, 114.9, 115.0, 174.0, 90.0, 500.0].map(|x| star_at(r, x)), [1, 1, 2, 5, 1, 5]);
    }
}
