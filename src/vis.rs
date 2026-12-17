//! The Visualizer view: stereo spectrum, spectrogram, peak/RMS meters and oscilloscope.
//! Data comes from foobar2000's visualisation stream on the 33 ms play timer; nothing runs when paused,
//! stopped, minimised or when another view is shown.

use crate::app::App;
use crate::fb::Spectrum;
use crate::gfx::{Align, Color, Rect};
use crate::lang::tr;

pub const BANDS: usize = 64;
const GRAM_W: usize = 240;
const SCOPE_N: usize = 384;
pub const MODES: [&str; 4] = ["Spectrum", "Spectrogram", "Meters", "Scope"];
/// Auto-gain never lifts a frame quieter than this: silence stays flat instead of filling the bars.
pub const SILENCE_DB: f32 = -100.0;

/// How far below the loudest band a band still shows: louder music keeps most bands within ~15 dB of
/// the loudest, so a 36 dB window left every bar 60-80 % high. 26 dB keeps quiet bands visibly low.
const RANGE_DB: f32 = 26.0;

/// Bar height 0..1 of a band at `db` against the auto-gain reference `db_ref` (both dB, tilt included).
pub fn bar_level(db: f32, db_ref: f32) -> f32 {
    ((db - (db_ref.max(SILENCE_DB) - RANGE_DB)) / (RANGE_DB + 4.0)).clamp(0.0, 1.0)
}

/// Smooths one bar: quick rise, steady fall (~1.5 of the height per second at 33 ms frames).
pub fn bar_step(old: f32, x: f32) -> f32 {
    if x > old { old + (x - old) * 0.6 } else { (old - 0.05).max(x) }
}

/// FFT bins of band `b` of `bands` log-spaced bands, 40 Hz .. 16 kHz, for any sample rate,
/// plus a +2 dB/octave tilt because music loses energy toward the treble.
pub fn band_bins(b: usize, bands: usize, srate: u32, bins: usize) -> (usize, usize, f32) {
    let hz = |k: usize| 40.0f32 * 400.0f32.powf(k as f32 / bands as f32);
    let per_bin = srate.max(8000) as f32 / (bins * 2) as f32;
    let i0 = ((hz(b) / per_bin) as usize).min(bins - 1);
    let i1 = ((hz(b + 1) / per_bin).ceil() as usize).clamp(i0 + 1, bins);
    (i0, i1, 2.0 * (hz(b) / 80.0).log2())
}

pub struct Vis {
    pub mode: u32,
    spec: [[f32; BANDS]; 2],
    db_ref: f32,
    peak: [f32; 2],
    rms: [f32; 2],
    hold: [f32; 2],
    hold_age: [u32; 2],
    gram: Vec<u8>, // GRAM_W x BANDS BGRA, newest column on the right
    scope: [Vec<f32>; 2],
}

impl Default for Vis {
    fn default() -> Vis {
        Vis {
            mode: 0,
            spec: [[0.0; BANDS]; 2],
            db_ref: -200.0,
            peak: [0.0; 2],
            rms: [0.0; 2],
            hold: [0.0; 2],
            hold_age: [0; 2],
            gram: vec![0; GRAM_W * BANDS * 4],
            scope: [vec![0.0; SCOPE_N], vec![0.0; SCOPE_N]],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{bar_level, bar_step};

    #[test]
    fn bar_level_spreads_typical_music() {
        // measured on a mastered pop track: bands 6..18 dB under the loudest
        assert!((0.8..0.9).contains(&bar_level(0.0, 0.0)));
        assert!((0.25..0.35).contains(&bar_level(-18.0, 0.0)));
        assert!((0.6..0.7).contains(&bar_level(-6.0, 0.0)));
        assert_eq!(bar_level(-30.0, 0.0), 0.0);
        // silence: the reference never drops below SILENCE_DB, so a quiet frame stays flat
        assert_eq!(bar_level(-140.0, -150.0), 0.0);
        assert!(bar_step(0.0, 1.0) > 0.5 && bar_step(1.0, 0.0) > 0.9);
    }

    #[test]
    fn bands_cover_the_range_at_any_rate() {
        for sr in [44100, 48000, 96000, 192000] {
            let (a, _, _) = super::band_bins(0, 64, sr, 512);
            let (_, z, _) = super::band_bins(63, 64, sr, 512);
            let top_hz = z as f32 * sr as f32 / 1024.0;
            assert!(a <= 1 && (15000.0..17500.0).contains(&top_hz), "{sr}: {a} {top_hz}");
        }
    }
}

impl Vis {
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
    /// One segment of the mode switch; the four sit side by side in one frame.
    pub fn vis_chip(&self, i: u32) -> Rect {
        let m = self.main();
        Rect::xywh(m.r - 24.0 - (4 - i) as f32 * 104.0, m.t + 13.0, 104.0, 26.0)
    }

    pub fn update_visual(&mut self) {
        if self.spec.is_none() {
            self.spec = Spectrum::new();
        }
        let Some(sp) = self.spec.as_mut() else { return };
        let (bg, acc) = (self.theme.bg, self.accent);
        let v = &mut self.vis;
        match v.mode {
            0 | 1 => {
                let Some((d, ch, sr)) = sp.raw(1024, 0.0) else { return };
                let n = d.len() / ch;
                let mut db = [[0.0f32; BANDS]; 2];
                for (c, row) in db.iter_mut().enumerate() {
                    let cc = c.min(ch - 1);
                    for (b, out) in row.iter_mut().enumerate() {
                        let (i0, i1, tilt) = band_bins(b, BANDS, sr, n);
                        let m = (i0..i1).fold(0.0f64, |a, i| a.max(d[i * ch + cc])) as f32;
                        *out = 20.0 * m.max(1e-9).log10() + tilt;
                    }
                }
                let frame_max = db.iter().flatten().fold(f32::MIN, |a, &x| a.max(x));
                v.db_ref = frame_max.max(v.db_ref - 0.07);
                for c in 0..2 {
                    for b in 0..BANDS {
                        v.spec[c][b] = bar_step(v.spec[c][b], bar_level(db[c][b], v.db_ref));
                    }
                }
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
        self.invalidate(self.main());
    }

    pub fn visual(&mut self, dirty: Rect) {
        let t = self.theme();
        let a = self.accent;
        let m = self.main();
        if dirty.intersects(&Rect::new(m.l, m.t, m.r, m.t + 48.0)) {
            self.g.text(tr("Visualizer"), Rect::new(m.l + 24.0, m.t + 8.0, m.l + 240.0, m.t + 44.0), 18.0, crate::draw::BOLD, Align::Left, t.text);
            let (f, l) = (self.vis_chip(0), self.vis_chip(3));
            self.g.round(Rect::new(f.l - 3.0, f.t - 3.0, l.r + 3.0, l.b + 3.0), 7.0, t.panel);
            for i in 0..4u32 {
                let r = self.vis_chip(i);
                let on = self.vis.mode == i;
                if on {
                    self.g.round(r, 5.0, a.alpha(0.22));
                } else if self.hover == crate::app::Hit::VisMode(i) {
                    self.g.round(r, 5.0, t.text.alpha(0.05));
                }
                self.g.text(tr(MODES[i as usize]), r, 12.5, if on { crate::draw::SEMIBOLD } else { crate::draw::NORMAL }, Align::Center, if on { t.text } else { t.dim });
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
                if let Some(bmp) = self.g.bitmap(GRAM_W as u32, BANDS as u32, &v.gram) {
                    self.g.image(&bmp, r, 1.0, None);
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
            _ => {
                let half = r.h() / 2.0;
                for c in 0..2 {
                    let cy = r.t + half * (c as f32 + 0.5);
                    self.g.line(r.l, cy, r.r, cy, t.line, 1.0);
                    let s = &v.scope[c];
                    // auto gain: quiet passages still fill the lane; never more than 4x
                    let amp = half * 0.45 / s.iter().fold(0.25f32, |m, x| m.max(x.abs())).min(1.0);
                    let dx = r.w() / (SCOPE_N - 1) as f32;
                    for k in 1..SCOPE_N {
                        let (y0, y1) = (cy - s[k - 1].clamp(-1.0, 1.0) * amp, cy - s[k].clamp(-1.0, 1.0) * amp);
                        self.g.line(r.l + (k - 1) as f32 * dx, y0, r.l + k as f32 * dx, y1, a, 1.6);
                    }
                    self.g.text(if c == 0 { "L" } else { "R" }, Rect::xywh(r.l, cy - half / 2.0, 20.0, 18.0), 11.0, crate::draw::SEMIBOLD, Align::Left, t.faint);
                }
            }
        }
    }
}
