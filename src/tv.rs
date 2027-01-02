//! TV mode (F11): the full-screen view for a second monitor or a television. Cover or a turning record, big
//! type, as many lyric lines as fit, over slowly moving colours taken from the cover, the cover itself or one
//! of the visuals. Everything that moves is drawn only while a track plays; Settings > Appearance chooses.

use crate::app::{fmt_time, App, Hit};
use crate::draw::{BOLD, NORMAL, SEMIBOLD};
use crate::gfx::{Align, Color, Com, Icon, Rect};
use crate::lang::tr;
use crate::theme::Theme;
use crate::vis::{Vis, GALAXY, NOVA, TUNNEL};

/// The moving colours are a tiny picture stretched over the screen: the GPU's filter does the blur.
const BW: usize = 40;
const BH: usize = 24;
pub const SIZE: (usize, usize) = (BW, BH);
/// Turns of a 33 1/3 record, in radians per second.
const SPIN: f32 = 3.49;

pub struct Tv {
    pub vinyl: bool,
    /// What is behind it all: one of BACKS.
    pub back: u32,
    /// State of the visual, apart from the Visualizer view's: that one may show another. Made when needed.
    vis: Option<Box<Vis>>,
    /// Seconds of music since the mode was opened: drives both movements, stands still on pause.
    clock: f32,
    last: Option<std::time::Instant>,
    /// Clock of the last full repaint for the moving colours.
    painted: f32,
    pub bmp: Option<(u32, Com)>,
}
impl Default for Tv {
    fn default() -> Tv {
        Tv { vinyl: false, back: COLORS, vis: None, clock: 0.0, last: None, painted: 0.0, bmp: None }
    }
}
/// Backgrounds: the cover's colours, the blurred cover, or the number of a visual (vis::MODES).
pub const COLORS: u32 = 0;
pub const COVER: u32 = 1;
pub const BACKS: [(u32, &str); 5] = [(COLORS, "Colours"), (COVER, "Cover"), (NOVA, "Nova"), (TUNNEL, "Tunnel"), (GALAXY, "Galaxy")];
impl Tv {
    /// The background is one of the visuals.
    pub fn visual(&self) -> bool {
        self.back > COVER
    }
    pub fn set_back(&mut self, v: u32) {
        self.back = if BACKS.iter().any(|b| b.0 == v) { v } else { COLORS };
        self.vis = None;
    }
    /// Timer interval while playing, in ms.
    pub fn interval(&self) -> u32 {
        if self.vinyl || self.visual() { 33 } else if self.back == COLORS { 100 } else { 250 }
    }
    pub fn pause(&mut self) {
        self.last = None;
    }
    /// TV mode is closed or nothing plays.
    pub fn rest(&mut self) {
        self.vis = None;
    }
    fn vis(&mut self) -> Box<Vis> {
        self.vis.take().unwrap_or_else(|| {
            let mut v = Box::new(Vis::default());
            v.mode = self.back;
            v
        })
    }
}

/// BGRA picture of three soft lights of the cover's colours drifting over the background colour.
pub fn lights(clock: f32, bg: Color, pal: &[Color; 3]) -> Vec<u8> {
    let mut px = Vec::with_capacity(BW * BH * 4);
    // (speed x, speed y, phase, size): slow, never in step
    const MOVE: [(f32, f32, f32, f32); 3] = [(0.11, 0.083, 0.0, 0.62), (0.071, 0.13, 2.1, 0.55), (0.093, 0.059, 4.4, 0.48)];
    let at: Vec<(f32, f32, f32)> = MOVE.iter().map(|m| (0.5 + 0.42 * (clock * m.0 + m.2).sin(), 0.5 + 0.42 * (clock * m.1 + m.2 * 1.7).cos(), 1.0 / (m.3 * m.3))).collect();
    for y in 0..BH {
        for x in 0..BW {
            let (u, v) = (x as f32 / (BW - 1) as f32, y as f32 / (BH - 1) as f32);
            let mut c = [bg.r, bg.g, bg.b];
            for ((cx, cy, k), p) in at.iter().zip(pal) {
                let d = ((u - cx) * (u - cx) * 1.8 + (v - cy) * (v - cy)) * k * 3.0;
                let w = 0.42 * (-d).exp();
                for (c, p) in c.iter_mut().zip([p.r, p.g, p.b]) {
                    *c += (p - *c) * w;
                }
            }
            px.extend([c[2], c[1], c[0], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8));
        }
    }
    px
}

/// Size of the title in a view `h` high; the other texts follow it.
pub fn big(h: f32) -> f32 {
    (h * 0.062).clamp(26.0, 96.0)
}
/// Where the cover or record is in a view of w x h.
pub fn disc(w: f32, h: f32) -> Rect {
    let size = (h * 0.56).min(w * 0.38);
    Rect::xywh(w * 0.08, (h * 0.86 - size) / 2.0, size, size)
}

impl App {
    /// One timer tick of a playing track.
    pub fn tv_tick(&mut self) {
        let now = std::time::Instant::now();
        let dt = self.tv.last.replace(now).map_or(0.0, |l| (now - l).as_secs_f32().min(0.5));
        self.tv.clock += dt;
        if self.tv.visual() {
            self.tv_dirty(); // painted after tv_visual has moved it on
        } else if self.tv.back == COLORS && self.tv.clock - self.tv.painted >= 0.095 {
            self.tv.painted = self.tv.clock;
            self.tv_dirty();
        } else if self.tv.vinyl && self.tv.back != COLORS && self.tvwin.is_some() {
            self.tvwin_dirty_disc();
        } else if self.tv.vinyl {
            self.tv_dirty();
        }
    }
    /// Moves the visual behind the lyrics on with the newest bands.
    pub fn tv_visual(&mut self) {
        let mut v = self.tv.vis();
        v.step(&self.levels);
        self.tv.vis = Some(v);
    }
    fn tv_dirty(&self) {
        if self.mode == crate::app::Mode::Tv {
            self.invalidate_all();
        } else {
            self.tvwin_dirty();
        }
    }

    fn tv_background(&mut self, t: Theme, full: Rect) {
        let (w, h) = (full.w(), full.h());
        if self.tv.visual() && self.playing {
            let mut v = self.tv.vis();
            self.visual_in(&mut v, full);
            self.tv.vis = Some(v);
            // the texts stay easy to read; Nova has a bright middle, the others are thin lines and points
            self.g.fill(full, t.bg.alpha(if self.tv.back == NOVA { 0.7 } else { 0.42 }));
            return;
        }
        if self.tv.back == COLORS && self.np.valid {
            let px = lights(self.tv.clock, t.bg, &self.cover_pal);
            let gen = self.g.generation();
            let ok = matches!(&self.tv.bmp, Some((g, b)) if *g == gen && self.g.bitmap_update(b, BW as u32, &px));
            if !ok {
                self.tv.bmp = self.g.bitmap(BW as u32, BH as u32, &px).map(|b| (gen, b));
            }
            if let Some((_, b)) = &self.tv.bmp {
                self.g.image(b, full, 1.0, None);
            }
            return;
        }
        let path = self.np.path.clone();
        if let Some(b) = self.cover(&path, &path, 8) {
            self.g.image(&b, full.inset(-w * 0.15, -h * 0.15), 1.0, Some(Rect::new(1.0, 1.0, 7.0, 7.0)));
            self.g.fill(full, t.bg.alpha(0.70));
        }
    }

    /// The cover as a turning picture disc in a black record.
    fn tv_record(&mut self, c: Rect, t: Theme) {
        let (x, y, r) = (c.cx(), c.cy(), c.w() / 2.0);
        self.g.circle(x, y, r + 3.0, Color::hex(0).alpha(0.35));
        self.g.circle(x, y, r, Color::hex(0x101014));
        for k in 0..9 {
            let q = r * (0.97 - k as f32 * 0.035);
            self.g.circle(x, y, q, if k % 2 == 0 { Color::hex(0x1B1B21) } else { Color::hex(0x101014) });
        }
        // light on the grooves: two thin wedges that stand still while the record turns
        for s in [1.0f32, -1.0] {
            let p = |a: f32| (x + s * r * 0.97 * a.cos(), y + s * r * 0.97 * a.sin());
            self.g.poly(&[(x, y), p(-0.95), p(-0.85), p(-0.75), p(-0.65)], Color::hex(0xFFFFFF).alpha(0.07));
        }
        let path = self.np.path.clone();
        let label = r * 0.66;
        let px = self.cover_px(label * 2.0);
        match self.cover(&path, &path, px) {
            Some(b) => self.g.disc(&b, x, y, label, self.tv.clock * SPIN),
            None => self.g.circle(x, y, label, t.panel),
        }
        self.g.circle(x, y, r * 0.035, t.bg);
        self.g.circle(x, y, r * 0.018, Color::hex(0x08080A));
    }

    pub fn tv(&mut self) {
        let t = self.theme();
        let a = self.accent;
        let (w, h) = (self.w, self.h);
        let full = Rect::new(0.0, 0.0, w, h);
        self.g.clear(t.bg);
        self.tv_background(t, full);
        let c = disc(w, h);
        let path = self.np.path.clone();
        if self.tv.vinyl && self.np.valid {
            self.tv_record(c, t);
        } else {
            self.g.round(c.inset(-3.0, -3.0), 14.0, Color::hex(0).alpha(0.4));
            let px = self.cover_px(c.w());
            match self.cover(&path, &path, px) {
                Some(b) => self.g.image(&b, c, 1.0, None),
                None => self.placeholder(c, &self.np.album.clone()),
            }
        }
        let np = self.np.clone();
        let x0 = c.r + w * 0.05;
        let x1 = w * 0.92;
        let synced = self.lyrics.synced && !self.lyrics.lines.is_empty();
        // with lyrics the title moves up and they take the room below it
        let mut y = if synced { h * 0.10 } else { c.t + c.h() * 0.08 };
        let big = big(h);
        let title = if np.valid { np.title.as_str() } else { tr("Nothing playing yet") };
        self.g.text(title, Rect::new(x0, y, x1, y + big * 1.3), big, BOLD, Align::Left, t.text);
        y += big * 1.35;
        self.g.text(&np.artist, Rect::new(x0, y, x1, y + big * 0.8), big * 0.58, SEMIBOLD, Align::Left, a);
        y += big * 0.85;
        let alb = if np.year.is_empty() { np.album.clone() } else { format!("{}  ·  {}", np.album, np.year) };
        self.g.text(&alb, Rect::new(x0, y, x1, y + big * 0.6), big * 0.4, NORMAL, Align::Left, t.dim);
        let s = self.seek_rect();
        if let Some(rows) = self.lyric_rows().filter(|_| synced) {
            let cur = self.lyrics.current.map_or(-1, |c| c as i32);
            for i in rows.first()..self.lyrics.lines.len() {
                let row = rows.row(i);
                if row.t > rows.area.b {
                    break;
                }
                let d = i as i32 - cur;
                let on = d == 0;
                if !on && !rows.whole(i) {
                    continue;
                }
                let line = self.lyrics.lines[i].1.clone();
                let hot = self.hover == Hit::Lyric(i);
                let (weight, max) = if on { (BOLD, big * 0.62) } else { (SEMIBOLD, big * 0.46) };
                // a long line gets smaller instead of losing its end
                let size = max * ((x1 - x0) / self.g.measure(&line, max, weight, 10_000.0, false).0.max(1.0)).clamp(0.5, 1.0);
                let col = if on || hot { t.text } else { t.text.alpha((0.62 - 0.09 * d.abs() as f32).max(0.12)) };
                if hot {
                    self.g.round(row.inset(-big * 0.2, 0.0), 8.0, t.text.alpha(0.08));
                }
                let (row, below) = rows.parts(i);
                if let (Some(r), Some(text)) = (below, self.lyric_trans(i).map(String::from)) {
                    let max = big * 0.36;
                    let size = max * ((x1 - x0) / self.g.measure(&text, max, NORMAL, 10_000.0, false).0.max(1.0)).clamp(0.5, 1.0);
                    self.g.text(&text, r, size, NORMAL, Align::Left, if on { t.text.alpha(0.7) } else { col.fade(0.75) });
                }
                if on && self.lyrics.words.get(i).is_some_and(|w| !w.is_empty()) {
                    self.g.text_split(&line, self.lyrics.sung, row, size, weight, Align::Left, t.text.mix(a, 0.6), t.text.alpha(0.4));
                } else {
                    self.g.text(&line, row, size, weight, Align::Left, col);
                }
            }
        }
        self.seek_line(s, t, a);
        let small = (h * 0.024).clamp(12.0, 30.0);
        if self.playing {
            let pos = self.seek_preview.unwrap_or(self.pos);
            self.g.text(&fmt_time(pos), Rect::new(s.l, s.b + 8.0, s.l + 200.0, s.b + 8.0 + small * 1.5), small, NORMAL, Align::Left, t.dim);
            self.g.text(&format!("-{}", fmt_time(np.length - pos)), Rect::new(s.r - 200.0, s.b + 8.0, s.r, s.b + 8.0 + small * 1.5), small, NORMAL, Align::Right, t.dim);
        }
        let r = self.btn(Hit::ModeFull);
        let hot = self.hover == Hit::ModeFull;
        if hot {
            self.g.round(r, 8.0, t.panel);
        }
        self.g.icon(Icon::Shrink, r.inset(10.0, 10.0), if hot { t.text } else { t.faint });
        if hot {
            self.g.text(tr("Esc: exit   Space: play/pause   ↑↓: track   ←→: seek"), Rect::new(r.l - 520.0, r.t, r.l - 12.0, r.b), 11.5, NORMAL, Align::Right, t.dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backgrounds() {
        for (v, name) in BACKS.into_iter().filter(|b| b.0 > COVER) {
            assert_eq!(crate::vis::MODES[v as usize], name);
        }
        let mut tv = Tv::default();
        assert!(tv.back == COLORS && !tv.visual() && tv.interval() == 100);
        tv.set_back(GALAXY);
        assert!(tv.visual() && tv.vis().mode == GALAXY && tv.vis().uses_bands() && tv.interval() == 33);
        tv.set_back(7); // not one of them
        assert_eq!(tv.back, COLORS);
    }
    #[test]
    fn lights_move_and_stay_opaque() {
        let pal = [Color::hex(0xFF0000), Color::hex(0x00FF00), Color::hex(0x0000FF)];
        let a = lights(0.0, Color::hex(0x101010), &pal);
        assert_eq!(a.len(), BW * BH * 4);
        assert!(a.chunks(4).all(|p| p[3] == 255));
        assert_ne!(a, lights(5.0, Color::hex(0x101010), &pal));
    }
}
