//! The Visualizer view: stereo spectrum, spectrogram, peak/RMS meters, oscilloscope, Nova, ridges, tunnel,
//! loudness (the arithmetic is in loud.rs), galaxy and horizon.
//! Band modes read the filter bank (bank.rs) through `App::levels`.
//! Data comes from foobar2000's visualisation stream on the 33 ms play timer; nothing runs when paused,
//! stopped, minimised or when another view is shown.

use crate::app::App;
use crate::fb::Spectrum;
use crate::gfx::{Align, Color, Rect};
use crate::lang::tr;

pub const BANDS: usize = crate::bank::BANDS;
const GRAM_W: usize = 240;
const SCOPE_N: usize = 384;
pub const MODES: [&str; 10] = ["Spectrum", "Spectrogram", "Meters", "Scope", "Nova", "Ridges", "Tunnel", "Loudness", "Galaxy", "Horizon"];
pub const NOVA: u32 = 4;
pub const TUNNEL: u32 = 6;
const LOUDNESS: u32 = 7;
pub const GALAXY: u32 = 8;
const HORIZON: u32 = 9;
/// Stars of the Galaxy mode, one draw call each.
const STARS: usize = 420;
/// Echo rings the Nova mode keeps (one every 3 frames: ~1.3 s of trail).
const RINGS: usize = 13;
/// Ridges and tunnel: past spectra kept (one every 2 frames: ~2.4 s).
const RIDGES: usize = 36;

pub struct Vis {
    pub mode: u32,
    spec: [[f32; BANDS]; 2],
    hist: std::collections::VecDeque<[f32; BANDS]>, // ridges / tunnel, newest first
    peak: [f32; 2],
    rms: [f32; 2],
    hold: [f32; 2],
    hold_age: [u32; 2],
    gram: Vec<u8>, // GRAM_W x BANDS BGRA, newest column on the right
    gram_bmp: Option<(u32, crate::gfx::Com)>, // device bitmap of `gram` and the Gfx generation it belongs to
    scope: [Vec<f32>; 2],
    // Nova mode: past spectra drifting outward, beat sparks, slow spin
    rings: std::collections::VecDeque<[f32; BANDS]>,
    sparks: Vec<[f32; 5]>, // x, y, vx, vy, life; in orb radii from the centre
    spin: f32,
    bass: f32,
    bass_avg: f32,
    seed: u32,
    tick: u32,
    // Loudness mode, with its own cursor into the audio stream (the filter bank keeps its own)
    pub loud: crate::loud::Loudness,
    loud_last: f64,
}

impl Default for Vis {
    fn default() -> Vis {
        Vis {
            mode: 0,
            spec: [[0.0; BANDS]; 2],
            hist: Default::default(),
            peak: [0.0; 2],
            rms: [0.0; 2],
            hold: [0.0; 2],
            hold_age: [0; 2],
            gram: vec![0; GRAM_W * BANDS * 4],
            gram_bmp: None,
            scope: [vec![0.0; SCOPE_N], vec![0.0; SCOPE_N]],
            rings: Default::default(),
            sparks: Vec::new(),
            spin: 0.0,
            bass: 0.0,
            bass_avg: 0.0,
            seed: 0x9E37_79B9,
            tick: 0,
            loud: Default::default(),
            loud_last: -1.0,
        }
    }
}


impl Vis {
    /// Modes drawn from the filter-bank bands (the others read raw audio themselves).
    pub fn uses_bands(&self) -> bool {
        matches!(self.mode, 0 | 1 | 4 | 5 | 6 | GALAXY | HORIZON)
    }

    /// Advances a mode drawn from the bands by one frame.
    pub fn step(&mut self, levels: &[[f32; BANDS]; 2]) {
        self.spec = *levels;
        if self.mode == NOVA {
            self.nova_step();
        }
        if self.mode >= GALAXY {
            self.drift();
        } else if self.mode >= 5 {
            self.tick = self.tick.wrapping_add(1);
            if self.tick % 2 == 0 {
                self.hist.push_front(std::array::from_fn(|b| (self.spec[0][b] + self.spec[1][b]) * 0.5));
                self.hist.truncate(RIDGES);
            }
        }
    }

    /// Advances the Nova mode one frame from the smoothed spectrum.
    fn nova_step(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        let mono: [f32; BANDS] = std::array::from_fn(|b| (self.spec[0][b] + self.spec[1][b]) * 0.5);
        let bass = mono[..6].iter().sum::<f32>() / 6.0;
        let level = mono.iter().sum::<f32>() / BANDS as f32;
        self.spin += 0.003 + level * 0.018;
        if self.tick % 3 == 0 {
            self.rings.push_front(mono);
            self.rings.truncate(RINGS);
        }
        // a kick well above the running bass level throws a burst of sparks
        if bass > 0.45 && bass > self.bass_avg * 1.18 && self.sparks.len() < 150 {
            for _ in 0..16 {
                let ang = self.rand() * std::f32::consts::TAU;
                let speed = 0.035 + self.rand() * 0.06;
                self.sparks.push([ang.cos() * 1.05, ang.sin() * 1.05, ang.cos() * speed, ang.sin() * speed, 1.0]);
            }
        }
        self.bass_avg += (bass - self.bass_avg) * 0.08;
        self.bass += (bass - self.bass) * 0.5;
        for s in &mut self.sparks {
            s[0] += s[2];
            s[1] += s[3];
            s[2] *= 0.985;
            s[3] *= 0.985;
            s[4] -= 0.016;
        }
        self.sparks.retain(|s| s[4] > 0.0);
    }
    /// Advances Galaxy and Horizon: turning / driving follows the music, bass is smoothed for the pulse.
    fn drift(&mut self) {
        let sum = |b: std::ops::Range<usize>, s: &[[f32; BANDS]; 2]| s.iter().map(|c| c[b.clone()].iter().sum::<f32>()).sum::<f32>() / (2 * b.len()) as f32;
        let (bass, level) = (sum(0..6, &self.spec), sum(0..BANDS, &self.spec));
        self.bass += (bass - self.bass) * 0.4;
        self.spin += 0.004 + level * 0.03;
    }
    fn rand(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / (1u32 << 24) as f32
    }

    pub fn clear(&mut self) {
        let mode = self.mode;
        *self = Vis { mode, ..Vis::default() };
    }
}

/// Level in 0..1 on a 60 dB scale.
fn level(x: f64) -> f32 {
    ((20.0 * x.max(1e-9).log10() as f32 + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Spectrogram colour: background → accent → white as the value rises.
fn heat(v: f32, bg: Color, acc: Color) -> [u8; 4] {
    let c = if v < 0.75 { bg.mix(acc, (v / 0.75).powf(1.4)) } else { acc.mix(Color::hex(0xFFFFFF), (v - 0.75) / 0.25) };
    let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0) as u8;
    [b(c.b), b(c.g), b(c.r), 255]
}

impl App {
    /// One segment of the mode switch; they sit side by side in one frame.
    pub fn vis_chip(&self, i: u32) -> Rect {
        let m = self.main();
        let n = MODES.len() as f32;
        let w = ((m.w() - 108.0) / n).clamp(58.0, 84.0); // ten chips: narrower before they run into the side panel
        Rect::xywh(m.r - 24.0 - (n - i as f32) * w, m.t + 13.0, w, 26.0)
    }

    pub fn update_visual(&mut self, fed: bool) {
        if self.spec.is_none() {
            self.spec = Spectrum::new();
        }
        let Some(sp) = self.spec.as_mut() else { return };
        let (bg, acc) = (self.theme.bg, self.accent);
        let v = &mut self.vis;
        match v.mode {
            0 | 1 | 4 | 5 | 6 | GALAXY | HORIZON => {
                if !fed {
                    return;
                }
                v.step(&self.levels);
                if v.mode == 1 {
                    let stride = GRAM_W * 4;
                    for b in 0..BANDS {
                        let row = &mut v.gram[(BANDS - 1 - b) * stride..(BANDS - b) * stride];
                        row.copy_within(4.., 0);
                        row[stride - 4..].copy_from_slice(&heat((v.spec[0][b] + v.spec[1][b]) * 0.5, bg, acc));
                    }
                }
            }
            2 => {
                let Some((d, ch, _)) = sp.raw(0, 0.05) else { return };
                let n = d.len() / ch;
                for c in 0..2 {
                    let cc = c.min(ch - 1);
                    let (mut pk, mut sq) = (0.0f64, 0.0f64);
                    for i in 0..n {
                        let s = d[i * ch + cc];
                        pk = pk.max(s.abs());
                        sq += s * s;
                    }
                    let (p, r) = (level(pk), level((sq / n.max(1) as f64).sqrt()));
                    v.peak[c] = if p > v.peak[c] { p } else { (v.peak[c] - 0.02).max(p) };
                    v.rms[c] += (r - v.rms[c]) * 0.35;
                    if p >= v.hold[c] {
                        v.hold[c] = p;
                        v.hold_age[c] = 0;
                    } else {
                        v.hold_age[c] += 1;
                        if v.hold_age[c] > 45 {
                            v.hold[c] = (v.hold[c] - 0.01).max(v.peak[c]); // held ~1.5 s, then falls
                        }
                    }
                }
            }
            LOUDNESS => {
                let before = v.loud_last;
                let Some((d, ch, sr)) = sp.pcm_since(&mut v.loud_last) else { return };
                if !(0.0..crate::fb::PCM_GAP).contains(&(v.loud_last - before)) {
                    v.loud.gap();
                }
                v.loud.feed(d, ch, sr);
            }
            _ => {
                let Some((d, ch, _)) = sp.raw(0, 0.03) else { return };
                let n = d.len() / ch;
                if n == 0 {
                    return;
                }
                for c in 0..2 {
                    let cc = c.min(ch - 1);
                    for (k, out) in v.scope[c].iter_mut().enumerate() {
                        *out = d[(k * n / SCOPE_N) * ch + cc] as f32;
                    }
                }
            }
        }
        self.invalidate(self.list()); // the title and mode chips above it do not change per frame
    }

    /// Nova, Tunnel or Galaxy over all of `r`, from the state of `vis` instead of the Visualizer view's own.
    pub fn visual_in(&mut self, vis: &mut Vis, r: Rect) {
        std::mem::swap(&mut self.vis, vis);
        match self.vis.mode {
            NOVA => self.nova_vis(r),
            TUNNEL => self.tunnel_vis(r),
            _ => self.galaxy_vis(r),
        }
        std::mem::swap(&mut self.vis, vis);
    }

    pub fn visual(&mut self, dirty: Rect) {
        let t = self.theme();
        let a = self.accent;
        let m = self.main();
        if dirty.intersects(&Rect::new(m.l, m.t, m.r, m.t + 48.0)) {
            let (f, l) = (self.vis_chip(0), self.vis_chip(MODES.len() as u32 - 1));
            let title_r = (m.l + 240.0).min(f.l - 14.0);
            if title_r - (m.l + 24.0) >= 60.0 {
                // narrow panel: the title gives way to the chips
                self.g.text(tr("Visualizer"), Rect::new(m.l + 24.0, m.t + 8.0, title_r, m.t + 44.0), 18.0, crate::draw::BOLD, Align::Left, t.text);
            }
            self.g.round(Rect::new(f.l - 3.0, f.t - 3.0, l.r + 3.0, l.b + 3.0), 7.0, t.panel);
            for i in 0..MODES.len() as u32 {
                let r = self.vis_chip(i);
                let on = self.vis.mode == i;
                if on {
                    self.g.round(r, 5.0, a.alpha(0.22));
                } else if self.hover == crate::app::Hit::VisMode(i) {
                    self.g.round(r, 5.0, t.text.alpha(0.05));
                }
                self.g.text(tr(MODES[i as usize]), r, if r.w() < 76.0 { 11.0 } else { 12.5 }, if on { crate::draw::SEMIBOLD } else { crate::draw::NORMAL }, Align::Center, if on { t.text } else { t.dim });
            }
        }
        let r = self.list().inset(16.0, 12.0);
        if !self.playing {
            self.g.text(tr("Play something to see the visuals"), r, 14.0, crate::draw::NORMAL, Align::Center, t.faint);
            return;
        }
        let v = &self.vis;
        match v.mode {
            0 => {
                // left channel grows up from the centre line, right channel down
                let bw = r.w() / BANDS as f32;
                let cy = r.cy();
                let half = r.h() / 2.0 - 4.0;
                self.g.line(r.l, cy, r.r, cy, t.line, 1.0);
                for b in 0..BANDS {
                    let x = r.l + b as f32 * bw;
                    for (c, dir) in [(0usize, -1.0f32), (1, 1.0)] {
                        let val = v.spec[c][b];
                        let h = (val * half).max(1.5);
                        let col = a.mix(t.text, 0.25 * (1.0 - val)).alpha(0.3 + 0.7 * val);
                        let (y0, y1) = if dir < 0.0 { (cy - 1.0 - h, cy - 1.0) } else { (cy + 1.0, cy + 1.0 + h) };
                        self.spec_bar(Rect::new(x + 1.5, y0, x + bw - 1.5, y1), dir < 0.0, col);
                    }
                }
                self.g.text("L", Rect::xywh(r.l, r.t, 20.0, 18.0), 11.0, crate::draw::SEMIBOLD, Align::Left, t.faint);
                self.g.text("R", Rect::xywh(r.l, r.b - 18.0, 20.0, 18.0), 11.0, crate::draw::SEMIBOLD, Align::Left, t.faint);
            }
            1 => {
                // one bitmap for the life of the device, refilled each frame instead of created and released
                let (g, vis) = (&self.g, &mut self.vis);
                let gen = g.generation();
                if !vis.gram_bmp.as_ref().is_some_and(|(n, b)| *n == gen && g.bitmap_update(b, GRAM_W as u32, &vis.gram)) {
                    vis.gram_bmp = g.bitmap(GRAM_W as u32, BANDS as u32, &vis.gram).map(|b| (gen, b));
                }
                if let Some((_, bmp)) = &vis.gram_bmp {
                    g.image(bmp, r, 1.0, None);
                }
                self.g.round_stroke(r, 6.0, t.line, 1.0);
            }
            2 => {
                let bar_h = (r.h() / 6.0).clamp(18.0, 48.0);
                let y0 = r.cy() - bar_h - 14.0;
                let x0 = r.l + 28.0;
                let w = r.w() - 28.0;
                let (peak, rms, hold) = (v.peak, v.rms, v.hold);
                for c in 0..2 {
                    let y = y0 + c as f32 * (bar_h + 28.0);
                    let track = Rect::new(x0, y, x0 + w, y + bar_h);
                    self.g.text(if c == 0 { "L" } else { "R" }, Rect::new(r.l, y, x0 - 8.0, y + bar_h), 14.0, crate::draw::BOLD, Align::Left, t.dim);
                    self.g.round(track, 6.0, t.panel);
                    self.g.round(Rect::new(x0, y, x0 + w * rms[c], y + bar_h), 6.0, a.alpha(0.45));
                    self.g.round(Rect::new(x0, y + bar_h * 0.3, x0 + w * peak[c], y + bar_h * 0.7), 3.0, a);
                    let hx = x0 + w * hold[c];
                    self.g.line(hx, y - 3.0, hx, y + bar_h + 3.0, if hold[c] > 0.98 { Color::hex(0xFF4D4D) } else { t.text }, 2.0);
                }
                let ty = y0 + 2.0 * (bar_h + 28.0) - 14.0;
                for k in 0..=6 {
                    let x = x0 + w * k as f32 / 6.0;
                    self.g.line(x, ty, x, ty + 5.0, t.faint, 1.0);
                    self.g.text(&format!("{}", k * 10 - 60), Rect::xywh(x - 20.0, ty + 6.0, 40.0, 16.0), 11.0, crate::draw::NORMAL, Align::Center, t.faint);
                }
                self.g.text(tr("dB · bar: RMS · line: peak · marker: peak hold"), Rect::new(x0, ty + 26.0, x0 + w, ty + 44.0), 11.5, crate::draw::NORMAL, Align::Left, t.faint);
            }
            4 => {
                // rings and sparks fly past `r`: keep them inside the area each frame repaints
                self.g.clip(self.list());
                self.nova_vis(r);
                self.g.unclip();
            }
            5 => self.ridges_vis(r),
            6 => {
                self.g.clip(self.list());
                self.tunnel_vis(r);
                self.g.unclip();
            }
            LOUDNESS => self.loudness_vis(r),
            GALAXY | HORIZON => {
                self.g.clip(self.list());
                if v.mode == GALAXY { self.galaxy_vis(r) } else { self.horizon_vis(r) }
                self.g.unclip();
            }
            _ => {
                let half = r.h() / 2.0;
                for c in 0..2 {
                    let cy = r.t + half * (c as f32 + 0.5);
                    self.g.line(r.l, cy, r.r, cy, t.line, 1.0);
                    let s = &v.scope[c];
                    // auto gain: quiet passages still fill the lane; never more than 4x
                    let amp = half * 0.45 / s.iter().fold(0.25f32, |m, x| m.max(x.abs())).min(1.0);
                    let dx = r.w() / (SCOPE_N - 1) as f32;
                    let pts: [(f32, f32); SCOPE_N] = std::array::from_fn(|k| (r.l + k as f32 * dx, cy - s[k].clamp(-1.0, 1.0) * amp));
                    self.g.polyline(&pts, a, 1.6);
                    self.g.text(if c == 0 { "L" } else { "R" }, Rect::xywh(r.l, cy - half / 2.0, 20.0, 18.0), 11.0, crate::draw::SEMIBOLD, Align::Left, t.faint);
                }
            }
        }
    }

    /// Loudness: a pair of analogue VU needles over four read-outs (momentary, short-term, integrated, true peak).
    fn loudness_vis(&mut self, r: Rect) {
        use crate::draw::{BOLD, NORMAL, SEMIBOLD};
        let t = self.theme();
        let a = self.accent;
        let red = Color::hex(0xFF4D4D);
        let foot = 20.0;
        let tiles_h = (r.h() * 0.26).clamp(64.0, 96.0);
        let meters = Rect::new(r.l, r.t, r.r, r.b - tiles_h - foot - 16.0);
        // VU scale: needle travel follows the voltage, as on the real dial
        let pos = |db: f64| ((10f64.powf(db / 20.0) - 0.1) / (10f64.powf(0.15) - 0.1)).clamp(-0.02, 1.03) as f32;
        let span = 48f32.to_radians();
        for c in 0..2 {
            let w = (meters.w() - 16.0) / 2.0;
            let m = Rect::xywh(meters.l + c as f32 * (w + 16.0), meters.t, w, meters.h());
            if m.h() < 60.0 {
                break;
            }
            self.g.round(m, 10.0, t.panel);
            let (px, py) = (m.cx(), m.b - 14.0);
            let rad = ((m.w() - 40.0) / (2.0 * span.sin())).min(m.h() - 48.0).max(20.0);
            let at = |f: f32, rr: f32| {
                let ang = -span + 2.0 * span * f;
                (px + ang.sin() * rr, py - ang.cos() * rr)
            };
            let arc = |f0: f32, f1: f32, rr: f32| -> Vec<(f32, f32)> { (0..=24).map(|k| at(f0 + (f1 - f0) * k as f32 / 24.0, rr)).collect() };
            self.g.polyline(&arc(0.0, pos(0.0), rad), t.dim, 1.5);
            self.g.polyline(&arc(pos(0.0), 1.0, rad), red, 4.0);
            for db in [-20.0, -10.0, -7.0, -5.0, -3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0] {
                let f = pos(db);
                let (x0, y0) = at(f, rad);
                let (x1, y1) = at(f, rad - if db == 0.0 { 12.0 } else { 7.0 });
                self.g.line(x0, y0, x1, y1, if db > 0.0 { red } else { t.dim }, 1.5);
                if [-20.0, -10.0, -5.0, -3.0, 0.0, 3.0].contains(&db) {
                    let (lx, ly) = at(f, rad + 13.0);
                    let s = if db > 0.0 { format!("+{db}") } else { format!("{db}") };
                    self.g.text(&s, Rect::xywh(lx - 18.0, ly - 9.0, 36.0, 18.0), 11.0, NORMAL, Align::Center, if db > 0.0 { red } else { t.faint });
                }
            }
            self.g.text(if c == 0 { "VU · L" } else { "VU · R" }, Rect::new(m.l, py - rad * 0.45, m.r, py - rad * 0.45 + 20.0), 12.0, SEMIBOLD, Align::Center, t.faint);
            let (nx, ny) = at(pos(self.vis.loud.vu_db(c)), rad + 4.0);
            self.g.line(px, py, nx, ny, a.mix(t.text, 0.35), 2.0);
            self.g.circle(px, py, 6.0, t.text.alpha(0.85));
        }
        let l = &self.vis.loud;
        let db = |v: f64| if v.is_finite() { format!("{v:.1}") } else { "–".to_string() };
        let tiles = [
            (tr("Momentary"), db(l.momentary), "LUFS"),
            (tr("Short-term"), db(l.short), "LUFS"),
            (tr("Integrated"), db(l.integrated), "LUFS"),
            (tr("True peak"), format!("{} / {}", db(l.peak_db(0)), db(l.peak_db(1))), "dBTP"),
        ];
        let over = l.peak_db(0).max(l.peak_db(1)) > -1.0; // above the usual -1 dBTP ceiling
        let ty = r.b - tiles_h - foot - 6.0;
        let tw = (r.w() - 3.0 * 12.0) / 4.0;
        for (i, (label, val, unit)) in tiles.into_iter().enumerate() {
            let b = Rect::xywh(r.l + i as f32 * (tw + 12.0), ty, tw, tiles_h);
            self.g.round(b, 10.0, t.panel);
            self.g.text(label, Rect::new(b.l + 12.0, b.t + 8.0, b.r - 8.0, b.t + 26.0), 11.5, SEMIBOLD, Align::Left, t.faint);
            let col = if i == 3 && over { red } else if i == 2 { a } else { t.text };
            self.g.text(&val, Rect::new(b.l + 12.0, b.t + 26.0, b.r - 8.0, b.b - 18.0), if i == 3 { 18.0 } else { 24.0 }, BOLD, Align::Left, col);
            self.g.text(unit, Rect::new(b.l + 12.0, b.b - 22.0, b.r - 8.0, b.b - 6.0), 11.0, NORMAL, Align::Left, t.faint);
        }
        self.g.text(tr("ITU-R BS.1770 · integrated: this track, while this view is shown · 0 VU = -18 dBFS"), Rect::new(r.l, r.b - foot, r.r, r.b), 11.0, NORMAL, Align::Left, t.faint);
    }

    /// Ridges: the last ~2.4 s of spectra stacked into a mountain range, newest at the front; each line
    /// hides the ones behind it. Bass sits in the middle and the edges flatten out. 2 draw calls a line.
    fn ridges_vis(&mut self, r: Rect) {
        const PTS: usize = 96;
        let t = self.theme();
        let a = self.accent;
        let c2 = Color { r: a.b, g: a.r, b: a.g, a: 1.0 };
        let n = self.vis.hist.len();
        let depth = r.h() * 0.5; // how far up the oldest line sits
        for i in (0..n).rev() {
            let f = i as f32 / RIDGES as f32; // 0 front .. 1 back
            let w = r.w() * (0.92 - 0.3 * f);
            let (x0, base) = (r.cx() - w / 2.0, r.b - 6.0 - depth * f);
            let amp = r.h() * 0.42 * (1.0 - 0.45 * f);
            let bands = &self.vis.hist[i];
            let mut pts: Vec<(f32, f32)> = (0..PTS)
                .map(|k| {
                    let u = k as f32 / (PTS - 1) as f32;
                    let b = (((u - 0.5).abs() * 2.0) * (BANDS - 1) as f32) as usize; // bass in the middle
                    // max(0): sin(PI) is a hair below zero in f32, and its 0.6th power is NaN, which voids the path
                    let taper = (u * std::f32::consts::PI).sin().max(0.0).powf(0.6);
                    (x0 + u * w, base - bands[b.min(BANDS - 1)] * amp * taper)
                })
                .collect();
            pts.push((x0 + w, r.b));
            pts.push((x0, r.b));
            // drawn back to front: each filled line hides the lines behind it
            self.g.poly(&pts[..], t.bg.alpha(0.86));
            self.g.polyline(&pts[..PTS], a.mix(c2, f).alpha(0.95 - 0.75 * f), 1.6 - 0.8 * f);
        }
    }

    /// Tunnel: past spectra as rings flying away into the centre, four-fold mirrored, slowly turning.
    fn tunnel_vis(&mut self, r: Rect) {
        use std::f32::consts::TAU;
        const PTS: usize = 128;
        let a = self.accent;
        let c2 = Color { r: a.b, g: a.r, b: a.g, a: 1.0 };
        let v = &self.vis;
        let (cx, cy) = (r.cx(), r.cy());
        let big = r.w().max(r.h()) * 0.62;
        let spin = v.tick as f32 * 0.004;
        for (i, bands) in v.hist.iter().enumerate().rev() {
            let f = i as f32 / RIDGES as f32;
            let rad = big / (1.0 + i as f32 * 0.22);
            let rot = spin + f * 1.2;
            let pts: Vec<(f32, f32)> = (0..PTS)
                .map(|k| {
                    let q = (k % (PTS / 4)) as f32 / (PTS / 4) as f32; // four mirrored quarters
                    let b = ((1.0 - (q - 0.5).abs() * 2.0) * (BANDS - 1) as f32) as usize;
                    let ang = rot + k as f32 / PTS as f32 * TAU;
                    let rr = rad * (1.0 + bands[b.min(BANDS - 1)] * 0.32);
                    (cx + ang.cos() * rr, cy + ang.sin() * rr)
                })
                .collect();
            self.g.poly_stroke(&pts, a.mix(c2, f).alpha((1.0 - f).powf(1.5) * 0.9), 0.8 + 2.2 * (1.0 - f));
        }
    }

    /// Galaxy: stars on two spiral arms, each tuned to one band: bass in the core, treble outside. A loud band
    /// lights its stars up and pushes them out. Seen from above at an angle.
    fn galaxy_vis(&mut self, r: Rect) {
        use std::f32::consts::{PI, TAU};
        let a = self.accent;
        let v = &self.vis;
        let c2 = Color { r: a.b, g: a.r, b: a.g, a: 1.0 };
        let white = Color::hex(0xFFFFFF);
        let (cx, cy) = (r.cx(), r.cy());
        let big = (r.w() * 0.47).min(r.h() * 0.8);
        // core: many faint discs add up to a soft glow
        for k in 0..30 {
            let q = 1.0 - k as f32 / 30.0;
            self.g.circle(cx, cy, big * 0.28 * q.powf(1.6) * (1.0 + v.bass * 0.5), a.mix(white, 1.0 - q).alpha(0.012 + 0.09 * (1.0 - q) * (1.0 - q)));
        }
        let noise = |i: usize, k: u32| {
            let mut h = (i as u32 + 1).wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA6B);
            h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
            h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
            ((h ^ (h >> 15)) >> 8) as f32 / (1u32 << 24) as f32
        };
        for i in 0..STARS {
            let f = (i as f32 + 0.5) / STARS as f32; // 0 core .. 1 rim
            let band = ((f * BANDS as f32) as usize).min(BANDS - 1);
            let e = v.spec[i % 2][band];
            let spread = (noise(i, 7) + noise(i, 8) - 1.0) * (1.5 - 0.7 * f);
            let ang = (i % 2) as f32 * PI + f.sqrt() * TAU * 0.9 + spread - v.spin * (1.5 - f);
            let rad = big * (0.06 + 0.84 * f.powf(0.8) + 0.10 * (noise(i, 9) - 0.5)) * (1.0 + e * 0.16);
            let (x, y) = (cx + ang.cos() * rad, cy + ang.sin() * rad * 0.52);
            let size = 0.7 + 1.3 * noise(i, 99) + e * (1.0 + 2.6 * noise(i, 5));
            let col = a.mix(c2, f).mix(white, e * 0.5);
            if e > 0.35 {
                self.g.circle(x, y, size * 2.4, col.alpha(e * 0.10));
            }
            self.g.circle(x, y, size, col.alpha(0.28 + 0.7 * e));
        }
    }

    /// Horizon: a sun over a grid that drives towards the viewer, with the spectrum as hills on the skyline.
    fn horizon_vis(&mut self, r: Rect) {
        let t = self.theme();
        let a = self.accent;
        let v = &self.vis;
        let c2 = Color { r: a.b, g: a.r, b: a.g, a: 1.0 };
        let sky = r.t + r.h() * 0.56;
        let rad = r.h() * 0.26 * (1.0 + v.bass * 0.10);
        let sun = sky - rad * 0.45;
        for k in 0..4 {
            self.g.circle(r.cx(), sun, rad * (1.5 - k as f32 * 0.12), a.alpha(0.03));
        }
        // the sun in slices: whole at the top, cut by wider and wider gaps towards the horizon
        for k in 0..30 {
            let y = sun - rad + rad * 2.0 * k as f32 / 30.0;
            let h = rad * 2.0 / 30.0 * if k < 12 { 1.06 } else { 1.0 - (k - 11) as f32 * 0.05 };
            let half = |y: f32| (rad * rad - (y - sun) * (y - sun)).max(0.0).sqrt();
            if y < sky {
                let y1 = (y + h).min(sky);
                let edge = |s: f32, i: usize| {
                    let q = y + (y1 - y) * (i as f32 / 6.0).powi(2); // closer together where the top is flat
                    (r.cx() + s * half(q), q)
                };
                let pts: Vec<(f32, f32)> = (0..=6).map(|i| edge(1.0, i)).chain((0..=6).rev().map(|i| edge(-1.0, i))).collect();
                self.g.poly(&pts, a.mix(c2, k as f32 / 30.0).mix(Color::hex(0xFFFFFF), 0.12));
            }
        }
        // hills: bass in the middle, left channel to the left
        let mut hills: Vec<(f32, f32)> = vec![(r.l - 40.0, sky)];
        for k in 0..BANDS * 2 {
            let (c, b) = if k < BANDS { (0, BANDS - 1 - k) } else { (1, k - BANDS) };
            hills.push((r.l - 16.0 + (r.w() + 32.0) * (k as f32 + 0.5) / (BANDS * 2) as f32, sky - v.spec[c][b] * r.h() * 0.34));
        }
        hills.push((r.r + 40.0, sky));
        self.g.poly(&hills, t.bg.alpha(0.82));
        self.g.polyline(&hills, c2.mix(Color::hex(0xFFFFFF), 0.25), 1.8);
        // floor: lines to the vanishing point, and cross lines that come closer with the music
        let (floor, bottom) = (r.h() * 0.44 + 14.0, r.b + 14.0);
        let l = self.list();
        self.g.fill(Rect::new(l.l, sky, l.r, bottom), t.bg.alpha(0.55));
        for k in -14i32..=14 {
            let x = k as f32 / 14.0;
            self.g.line(r.cx() + x * r.w() * 0.55, sky, r.cx() + x * r.w() * 2.6, bottom, a.alpha(0.34), 1.0);
        }
        let step = (v.spin * 2.5).fract();
        for k in 0..16 {
            let z = (k as f32 + 1.0 - step) / 2.0; // distance
            let y = sky + floor / (1.0 + z * 1.6);
            let near = (y - sky) / floor;
            self.g.line(l.l, y, l.r, y, a.alpha(0.12 + 0.6 * near), 0.8 + 1.4 * near);
        }
        self.g.line(l.l, sky, l.r, sky, a.mix(Color::hex(0xFFFFFF), 0.3), 1.6);
    }

    /// Nova: the spectrum as a mirrored ring round a pulsing orb; older rings drift outward and fade
    /// into the second colour, kicks throw sparks. Every ring is one path: about 20 draw calls a frame.
    fn nova_vis(&mut self, r: Rect) {
        use std::f32::consts::{FRAC_PI_2, TAU};
        let a = self.accent;
        let v = &self.vis;
        let c2 = Color { r: a.b, g: a.r, b: a.g, a: 1.0 }; // accent with its hue turned
        let white = Color::hex(0xFFFFFF);
        let (cx, cy) = (r.cx(), r.cy());
        let base = r.w().min(r.h()) * 0.15;
        let pulse = 1.0 + v.bass * 0.3;
        // kaleidoscope: six sectors, each mirrored, 16 points a sector (every 4th band)
        const SECT: usize = 16;
        let ring = |bands: &[f32; BANDS], r0: f32, amp: f32, rot: f32| -> Vec<(f32, f32)> {
            (0..SECT * 6)
                .map(|i| {
                    let (sec, k) = (i / SECT, i % SECT);
                    let b = if sec % 2 == 0 { k } else { SECT - 1 - k } * (BANDS / SECT);
                    let ang = rot + i as f32 / (SECT * 6) as f32 * TAU - FRAC_PI_2;
                    let rr = r0 + bands[b] * amp;
                    (cx + ang.cos() * rr, cy + ang.sin() * rr)
                })
                .collect()
        };
        for k in 0..4 {
            self.g.circle(cx, cy, base * (2.4 - k as f32 * 0.45) * pulse, a.alpha(0.03 + k as f32 * 0.012));
        }
        for (age, bands) in v.rings.iter().enumerate().rev() {
            let f = age as f32 / RINGS as f32;
            let scale = 1.0 + f * 1.7;
            let col = a.mix(c2, f).alpha((1.0 - f) * (1.0 - f) * 0.6);
            let pts = ring(bands, base * scale, base * 0.8 * (1.0 - f * 0.4), v.spin - f * 0.9);
            self.g.poly_stroke(&pts, col, 1.0 + (1.0 - f) * 1.2);
        }
        let now: [f32; BANDS] = std::array::from_fn(|b| (v.spec[0][b] + v.spec[1][b]) * 0.5);
        // a second, counter-rotating ring of the upper bands in the turned colour
        let high: [f32; BANDS] = std::array::from_fn(|b| now[(b / 2 + BANDS / 2).min(BANDS - 1)]);
        let inner = ring(&high, base * 0.72 * pulse, base * 0.7, -v.spin * 1.6);
        self.g.poly_stroke(&inner, c2.mix(white, 0.2).alpha(0.75), 1.4);
        let pts = ring(&now, base * pulse, base * 1.05, v.spin);
        self.g.poly(&pts, a.alpha(0.16));
        self.g.poly_stroke(&pts, a.mix(white, 0.25), 2.2);
        self.g.circle(cx, cy, base * 0.62 * pulse, c2.alpha(0.22));
        self.g.circle(cx, cy, base * 0.44 * pulse, a.alpha(0.9));
        self.g.circle(cx, cy, base * 0.2 * pulse, white.alpha(0.85));
        for s in &v.sparks {
            let life = s[4];
            self.g.circle(cx + s[0] * base, cy + s[1] * base, 1.0 + 2.2 * life, a.mix(c2, 1.0 - life).mix(white, life * 0.3).alpha(life));
        }
    }
}
