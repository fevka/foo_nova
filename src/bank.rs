//! Spectrum analysis without an FFT: one band-pass filter per band (log-spaced, 50 Hz .. 16 kHz),
//! its squared output smoothed into a power envelope, read as dB, tilted, and mapped to 0..1 against
//! a slowly falling running peak. Each band has the time resolution of its own frequency, so bass
//! notes move as they are played instead of being squashed into the first few FFT bins.
//! Idea and tuning numbers from pulsr (github.com/1337raspberry/pulsrweb, MIT); this is our own code.
//! Arithmetic is f64: the narrow bass bands have poles too close to the unit circle for f32.

pub const BANDS: usize = 64;
const LOW_HZ: f64 = 50.0;
const HIGH_HZ: f64 = 16000.0;
const ENVELOPE_HZ: f64 = 20.0;
const POWER_FLOOR: f64 = 1e-10;
// level mapping. pulsr shows 55 dB squeezed by a 0.6 power, which suits its lines; Nova's bars sat at
// 60-100 % with that (a band's neighbours share its skirts), so the window is narrower and nearly linear.
const DB_FLOOR: f32 = -90.0;
const RANGE_DB: f32 = 32.0;
const HEADROOM_DB: f32 = 2.0;
const COMPRESSION: f32 = 0.9;
const PEAK_SEED_DB: f32 = -20.0;
const PEAK_FALL_DB_S: f32 = 6.0;
const PEAK_MIN_DB: f32 = -40.0;
const TILT_DB_OCT: f32 = 1.0;

pub struct Bank {
    sr: u32,
    step: usize, // input samples averaged into one filtered sample (high rates are brought to ~44-48 kHz)
    b0: [f64; BANDS],
    a1: [f64; BANDS],
    a2: [f64; BANDS],
    lp: [f64; 5], // envelope low-pass b0, b1, b2, a1, a2
    st: Vec<[f64; 5]>, // per channel and band: band-pass s1, s2, envelope t1, t2, value
    acc: [f64; 2],
    n_acc: usize,
    buf: [Vec<f64>; 2],
    fed: usize, // filtered samples since the last `levels`
    peak_db: f32,
}

impl Default for Bank {
    fn default() -> Bank {
        Bank {
            sr: 0,
            step: 1,
            b0: [0.0; BANDS],
            a1: [0.0; BANDS],
            a2: [0.0; BANDS],
            lp: [0.0; 5],
            st: vec![[0.0; 5]; 2 * BANDS],
            acc: [0.0; 2],
            n_acc: 0,
            buf: [Vec::new(), Vec::new()],
            fed: 0,
            peak_db: PEAK_SEED_DB,
        }
    }
}

impl Bank {
    fn setup(&mut self, sr: u32) {
        *self = Bank::default();
        self.sr = sr;
        self.step = (sr / 44100).max(1) as usize;
        let fs = sr as f64 / self.step as f64;
        let width = (HIGH_HZ / LOW_HZ).log2() / (BANDS - 1) as f64; // octaves per band
        for k in 0..BANDS {
            let f = (LOW_HZ * 2f64.powf(k as f64 * width)).min(fs * 0.45);
            let w0 = std::f64::consts::TAU * f / fs;
            let alpha = w0.sin() * (std::f64::consts::LN_2 / 2.0 * width * w0 / w0.sin()).sinh();
            let a0 = 1.0 + alpha;
            self.b0[k] = alpha / a0;
            self.a1[k] = -2.0 * w0.cos() / a0;
            self.a2[k] = (1.0 - alpha) / a0;
        }
        let w0 = std::f64::consts::TAU * ENVELOPE_HZ / fs;
        let alpha = w0.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let c = (1.0 - w0.cos()) / a0;
        self.lp = [c / 2.0, c, c / 2.0, -2.0 * w0.cos() / a0, (1.0 - alpha) / a0];
    }

    /// Feeds interleaved audio (`ch` channels; the first two are used, mono is doubled).
    pub fn feed(&mut self, d: &[f64], ch: usize, sr: u32) {
        if sr == 0 || ch == 0 {
            return;
        }
        if sr != self.sr {
            self.setup(sr);
        }
        let right = 1.min(ch - 1);
        let [bl, br] = &mut self.buf;
        bl.clear();
        br.clear();
        for f in d.chunks_exact(ch) {
            let (l, r) = (f[0], f[right]);
            // a sample no sound could make would stop the filters for good: heard as silence
            let ok = l.abs() <= 16.0 && r.abs() <= 16.0;
            self.acc[0] += if ok { l } else { 0.0 };
            self.acc[1] += if ok { r } else { 0.0 };
            self.n_acc += 1;
            if self.n_acc == self.step {
                bl.push(self.acc[0] / self.step as f64);
                br.push(self.acc[1] / self.step as f64);
                self.acc = [0.0; 2];
                self.n_acc = 0;
            }
        }
        self.fed += bl.len();
        let [lb0, lb1, lb2, la1, la2] = self.lp;
        for (c, x) in self.buf.iter().enumerate() {
            for k in 0..BANDS {
                let (b, c1, c2) = (self.b0[k], self.a1[k], self.a2[k]);
                let [mut s1, mut s2, mut t1, mut t2, mut e] = self.st[c * BANDS + k];
                for &v in x {
                    let y = b * v + s1;
                    s1 = s2 - c1 * y;
                    s2 = -b * v - c2 * y;
                    let p = y * y;
                    e = lb0 * p + t1;
                    t1 = lb1 * p - la1 * e + t2;
                    t2 = lb2 * p - la2 * e;
                }
                let s = [s1, s2, t1, t2, e];
                // tiny state is zeroed so silence does not decay into slow subnormals; a broken band restarts
                self.st[c * BANDS + k] = if s.iter().all(|v| v.is_finite()) { s.map(|v| if v.abs() < 1e-30 { 0.0 } else { v }) } else { [0.0; 5] };
            }
        }
    }

    /// Band heights 0..1 per channel now, against the running peak (which falls 6 dB a second).
    pub fn levels(&mut self) -> [[f32; BANDS]; 2] {
        let mut out = [[0.0f32; BANDS]; 2];
        if self.sr == 0 {
            return out;
        }
        let secs = self.fed as f32 * self.step as f32 / self.sr as f32;
        self.fed = 0;
        let mut db = [[DB_FLOOR; BANDS]; 2];
        let mut frame_max = DB_FLOOR;
        for c in 0..2 {
            for k in 0..BANDS {
                let d = 10.0 * self.st[c * BANDS + k][4].max(POWER_FLOOR).log10() as f32;
                let tilt = TILT_DB_OCT * (HIGH_HZ / LOW_HZ).log2() as f32 * (k as f32 / (BANDS - 1) as f32 - 0.5);
                let d = if d > DB_FLOOR { (d + tilt).max(DB_FLOOR) } else { DB_FLOOR };
                db[c][k] = d;
                frame_max = frame_max.max(d);
            }
        }
        self.peak_db = if frame_max > self.peak_db { frame_max } else { (self.peak_db - PEAK_FALL_DB_S * secs).max(frame_max).max(PEAK_MIN_DB) };
        let ceil = self.peak_db + HEADROOM_DB;
        let floor = (ceil - RANGE_DB).max(DB_FLOOR);
        for c in 0..2 {
            for k in 0..BANDS {
                let d = db[c][k];
                out[c][k] = if d <= floor { 0.0 } else { ((d.min(ceil) - floor) / (ceil - floor)).powf(COMPRESSION) };
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, sr: u32, secs: f64, amp: f64) -> Vec<f64> {
        let n = (sr as f64 * secs) as usize;
        (0..n).flat_map(|i| {
            let v = amp * (std::f64::consts::TAU * hz * i as f64 / sr as f64).sin();
            [v, v]
        }).collect()
    }
    fn band_of(hz: f64) -> usize {
        let width = (HIGH_HZ / LOW_HZ).log2() / (BANDS - 1) as f64;
        ((hz / LOW_HZ).log2() / width).round() as usize
    }

    #[test]
    fn a_tone_lights_its_own_band() {
        for (hz, sr) in [(1000.0, 48000), (100.0, 44100), (5000.0, 192000), (80.0, 96000)] {
            let mut b = Bank::default();
            b.feed(&sine(hz, sr, 0.5, 0.5), 2, sr);
            let l = b.levels();
            let top = (0..BANDS).max_by(|&i, &j| l[0][i].total_cmp(&l[0][j])).unwrap();
            assert!(top.abs_diff(band_of(hz)) <= 1, "{hz} Hz at {sr}: band {top}, want {}", band_of(hz));
            assert!(l[0][top] > 0.9, "{hz}: {}", l[0][top]);
            // second-order skirts: a band ~2.5 octaves away is well down, not gone
            let far = if band_of(hz) >= 20 { band_of(hz) - 20 } else { band_of(hz) + 20 };
            assert!(l[0][far] < l[0][top] - 0.15, "{hz}: far {}", l[0][far]);
            assert_eq!(l[0], l[1]);
        }
    }

    #[test]
    fn silence_and_garbage_stay_flat() {
        let mut b = Bank::default();
        b.feed(&vec![0.0; 48000], 2, 48000);
        assert!(b.levels()[0].iter().all(|&v| v == 0.0));
        b.feed(&[f64::NAN, f64::INFINITY, 1e9, -1e9], 2, 48000);
        b.feed(&vec![0.0; 9600], 2, 48000);
        assert!(b.levels()[1].iter().all(|&v| v == 0.0));
    }
}
