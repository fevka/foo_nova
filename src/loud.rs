//! Loudness meter of the Visualizer (ITU-R BS.1770-4 / EBU R 128): momentary (400 ms) and short-term (3 s)
//! loudness, integrated loudness of the track with the two gates, true peak per channel and a VU needle pair.
//! Pure arithmetic on the audio `Spectrum::pcm_since` hands over; it runs only while the Loudness view is shown.
//!
//! Loudness sums all channels with the weights of the standard (surround 1.41, no LFE; mono counts once).
//! True peak and the needles follow the first two channels.

/// 100 ms steps: a 400 ms gating block every step (75 % overlap), 30 steps make the short-term window.
const STEPS: usize = 30;
/// Taps per phase of the 4x oversampling filter (48 taps in all, as in BS.1770-4 Annex 2).
const TAPS: usize = 12;
/// VU: 0 VU is a sine at -18 dBFS RMS (the usual digital alignment); the meter shows -20..+3 VU.
pub const VU_REF_DB: f64 = -18.0;

#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}

/// The two K-weighting stages (shelf, then high-pass) for sample rate `sr`, from the analogue
/// prototype of BS.1770 (same construction as libebur128; at 48 kHz it gives the table of the standard).
fn k_weighting(sr: f64) -> [Biquad; 2] {
    let pi = std::f64::consts::PI;
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (pi * f0 / sr).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    };
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (pi * f0 / sr).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0] };
    [shelf, hp]
}

/// 4x oversampling as three fractional-delay filters: the points 1/4, 2/4 and 3/4 of the way between the
/// two middle samples of the last TAPS, from a Blackman-windowed sinc cut at the original Nyquist frequency,
/// each scaled to unity gain at DC (the fourth phase is the sample itself). shortcut: computed, not the
/// coefficient table of Annex 2; it finds the inter-sample peaks of the tests within 0.3 dB. Use the table
/// if exact conformance is needed.
fn oversampler() -> [[f64; TAPS]; 3] {
    use std::f64::consts::PI;
    let mut h = [[0.0; TAPS]; 3];
    for (p, row) in h.iter_mut().enumerate() {
        let tau = (TAPS / 2 - 1) as f64 + (p + 1) as f64 / 4.0;
        for (k, c) in row.iter_mut().enumerate() {
            let x = k as f64 - tau;
            let w = 0.42 + 0.5 * (2.0 * PI * x / TAPS as f64).cos() + 0.08 * (4.0 * PI * x / TAPS as f64).cos();
            *c = (PI * x).sin() / (PI * x) * w;
        }
        let s: f64 = row.iter().sum();
        row.iter_mut().for_each(|c| *c /= s);
    }
    h
}

/// Channel weights by channel count, in WAVE order. shortcut: the count stands for the layout (6 = 5.1);
/// read the chunk's channel mask if unusual layouts matter.
fn weights(ch: usize) -> &'static [f64] {
    const S: f64 = 1.41;
    match ch {
        1 => &[1.0],
        2 => &[1.0, 1.0],
        3 => &[1.0, 1.0, 1.0],
        4 => &[1.0, 1.0, S, S],                     // L R Ls Rs
        5 => &[1.0, 1.0, 1.0, S, S],                // L R C Ls Rs
        6 | 7 => &[1.0, 1.0, 1.0, 0.0, S, S],       // L R C LFE Ls Rs
        _ => &[1.0, 1.0, 1.0, 0.0, 1.0, 1.0, S, S], // 7.1: only the side pair (60 to 120 degrees) gets 1.41
    }
}

#[derive(Default)]
struct Chan {
    z: [[f64; 2]; 2], // biquad states (transposed direct form II), per stage
    sq: f64,          // K-weighted sum of squares of the current 100 ms step
    hist: [f64; TAPS], // last samples for the oversampler, newest last
    peak: f64,        // true peak of the track so far (linear)
    vu: [f64; 2],     // two-pole VU ballistics on the rectified signal
}

pub struct Loudness {
    sr: u32,
    k: [Biquad; 2],
    os: [[f64; TAPS]; 3],
    ch: [Chan; 8],
    mono: bool,
    step_len: usize,
    step_n: usize,
    /// Mean square (summed over channels) of the last steps, newest last.
    steps: std::collections::VecDeque<f64>,
    /// Power of every 400 ms block of the track. shortcut: grows by 10 values a second (~290 KB an hour);
    /// a histogram of 0.1 LU bins would keep it constant for very long files.
    blocks: Vec<f64>,
    vu_a: f64,
    pub momentary: f64,
    pub short: f64,
    pub integrated: f64,
}

impl Default for Loudness {
    fn default() -> Loudness {
        Loudness { sr: 0, k: [Biquad::default(); 2], os: oversampler(), ch: Default::default(), mono: false, step_len: 1, step_n: 0, steps: Default::default(), blocks: Vec::new(), vu_a: 0.0, momentary: f64::NEG_INFINITY, short: f64::NEG_INFINITY, integrated: f64::NEG_INFINITY }
    }
}

/// LUFS of a mean square summed over channels.
fn lufs(power: f64) -> f64 {
    if power > 0.0 { -0.691 + 10.0 * power.log10() } else { f64::NEG_INFINITY }
}

impl Loudness {
    /// Starts over (new track): integrated loudness and the peaks go back to nothing.
    pub fn reset(&mut self) {
        *self = Loudness { os: self.os, ..Loudness::default() };
    }

    /// The audio stream jumped (seek, view reopened): the sliding windows must not span the jump. The
    /// integrated value and the peaks stay.
    pub fn gap(&mut self) {
        self.steps.clear();
        self.step_n = 0;
        self.ch.iter_mut().for_each(|c| c.sq = 0.0);
        self.momentary = f64::NEG_INFINITY;
        self.short = f64::NEG_INFINITY;
    }

    /// Feeds interleaved audio (`ch` channels at `sr` Hz).
    pub fn feed(&mut self, d: &[f64], ch: usize, sr: u32) {
        if ch == 0 || sr == 0 {
            return;
        }
        if sr != self.sr {
            self.reset();
            self.sr = sr;
            self.k = k_weighting(sr as f64);
            self.step_len = (sr as usize / 10).max(1);
            self.vu_a = (-1.0 / (0.045 * sr as f64)).exp(); // two poles of 45 ms: 99 % of a step in 300 ms
        }
        self.mono = ch == 1;
        let (k, os, vu_a) = (self.k, self.os, self.vu_a);
        let w = weights(ch);
        for frame in d.chunks_exact(ch) {
            for (c, (&x, s)) in frame.iter().zip(&mut self.ch).enumerate().take(w.len()) {
                if w[c] == 0.0 {
                    continue;
                }
                // K-weighting
                let mut y = x;
                for (st, f) in k.iter().enumerate() {
                    let z = &mut s.z[st];
                    let out = f.b[0] * y + z[0];
                    z[0] = f.b[1] * y - f.a[0] * out + z[1];
                    z[1] = f.b[2] * y - f.a[1] * out;
                    y = out;
                }
                s.sq += w[c] * y * y;
                if c >= 2 {
                    continue;
                }
                // true peak: the sample itself and three points between two samples 6 steps back
                s.hist.copy_within(1.., 0);
                s.hist[TAPS - 1] = x;
                let mut pk = x.abs();
                for ph in &os {
                    let v: f64 = ph.iter().zip(&s.hist).map(|(c, h)| c * h).sum();
                    pk = pk.max(v.abs());
                }
                s.peak = s.peak.max(pk);
                s.vu[0] = x.abs() + (s.vu[0] - x.abs()) * vu_a;
                s.vu[1] = s.vu[0] + (s.vu[1] - s.vu[0]) * vu_a;
            }
            self.step_n += 1;
            if self.step_n == self.step_len {
                self.end_step();
            }
        }
    }

    fn end_step(&mut self) {
        let p = self.ch.iter().map(|c| c.sq).sum::<f64>() / self.step_len as f64;
        self.ch.iter_mut().for_each(|c| c.sq = 0.0);
        self.step_n = 0;
        self.steps.push_back(p);
        if self.steps.len() > STEPS {
            self.steps.pop_front();
        }
        let mean = |n: usize| self.steps.iter().rev().take(n).sum::<f64>() / n as f64;
        if self.steps.len() >= 4 {
            let m = mean(4);
            self.momentary = lufs(m);
            self.blocks.push(m);
            self.integrated = gated(&self.blocks);
        }
        if self.steps.len() >= STEPS {
            self.short = lufs(mean(STEPS));
        }
    }

    fn side(&self, c: usize) -> &Chan {
        &self.ch[if self.mono { 0 } else { c }]
    }
    /// True peak of the left / right channel so far, dBTP.
    pub fn peak_db(&self, c: usize) -> f64 {
        20.0 * self.side(c).peak.max(1e-10).log10()
    }
    /// VU reading of a channel (0 = reference level); the rectified average is scaled to read a sine's RMS.
    pub fn vu_db(&self, c: usize) -> f64 {
        20.0 * (self.side(c).vu[1] * std::f64::consts::PI / (2.0 * std::f64::consts::SQRT_2)).max(1e-10).log10() - VU_REF_DB
    }
}

/// Integrated loudness of 400 ms block powers: absolute gate at -70 LUFS, then relative gate 10 LU
/// below the loudness of the blocks that passed the first.
fn gated(blocks: &[f64]) -> f64 {
    let pass = |gate: f64| {
        let gate = 10f64.powf((gate + 0.691) / 10.0); // as a power: no logarithm per block
        let (s, n) = blocks.iter().filter(|&&p| p > gate).fold((0.0, 0usize), |(s, n), p| (s + p, n + 1));
        (n > 0).then(|| s / n as f64)
    };
    let Some(abs) = pass(-70.0) else { return f64::NEG_INFINITY };
    pass(lufs(abs) - 10.0).map_or(f64::NEG_INFINITY, lufs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(sr: u32, hz: f64, amp: f64, secs: f64, phase: f64) -> Vec<f64> {
        let n = (sr as f64 * secs) as usize;
        (0..n).flat_map(|i| {
            let v = amp * (2.0 * std::f64::consts::PI * hz * i as f64 / sr as f64 + phase).sin();
            [v, v]
        }).collect()
    }

    #[test]
    fn k_weighting_matches_the_standard_at_48k() {
        let [s, h] = k_weighting(48000.0);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-8;
        assert!(near(s.b[0], 1.53512485958697) && near(s.b[1], -2.69169618940638) && near(s.b[2], 1.19839281085285));
        assert!(near(s.a[0], -1.69065929318241) && near(s.a[1], 0.73248077421585));
        assert!(near(h.a[0], -1.99004745483398) && near(h.a[1], 0.99007225036621));
    }

    #[test]
    fn sine_at_minus_20_dbfs_reads_minus_20_lufs() {
        // BS.1770: a 0 dBFS 1 kHz sine in one channel reads -3.01 LUFS; -20 dBFS in both channels sums
        // two -23.01 LUFS channels, 3.01 LU louder: -20.0 LUFS.
        for sr in [44100, 48000, 96000] {
            let mut l = Loudness::default();
            l.feed(&sine(sr, 997.0, 0.1, 5.0, 0.0), 2, sr);
            for (name, v) in [("momentary", l.momentary), ("short-term", l.short), ("integrated", l.integrated)] {
                assert!((v + 20.0).abs() < 0.1, "{sr} Hz {name}: {v}");
            }
            assert!((l.peak_db(0) + 20.0).abs() < 0.05, "{}", l.peak_db(0));
            assert!((l.vu_db(1) - (-20.0 - 3.0103 - VU_REF_DB)).abs() < 0.2, "vu {}", l.vu_db(1));
        }
    }

    #[test]
    fn channels_are_weighted() {
        let sr = 48000;
        let run = |ch: usize, on: usize| {
            let d: Vec<f64> = sine(sr, 997.0, 0.1, 2.0, 0.0).chunks(2).flat_map(|f| (0..ch).map(|c| if c == on { f[0] } else { 0.0 }).collect::<Vec<_>>()).collect();
            let mut l = Loudness::default();
            l.feed(&d, ch, sr);
            l
        };
        // one channel at -20 dBFS reads -23.01 LUFS, also as a mono file; surround is 10 log10(1.41) = 1.49 LU up
        let near = |l: &Loudness, want: f64| (l.integrated - want).abs() < 0.1;
        let mono = run(1, 0);
        assert!(near(&mono, -23.01) && mono.peak_db(0) == mono.peak_db(1) && mono.vu_db(0) == mono.vu_db(1));
        assert!(near(&run(2, 0), -23.01) && near(&run(6, 2), -23.01));
        assert!(near(&run(6, 4), -21.52) && near(&run(8, 7), -21.52));
        assert_eq!(run(6, 3).integrated, f64::NEG_INFINITY); // LFE
    }

    #[test]
    fn a_gap_restarts_the_windows_only() {
        let mut l = Loudness::default();
        l.feed(&sine(48000, 997.0, 0.1, 4.0, 0.0), 2, 48000);
        let i = l.integrated;
        l.gap();
        assert_eq!((l.momentary, l.short, l.integrated), (f64::NEG_INFINITY, f64::NEG_INFINITY, i));
        l.feed(&sine(48000, 997.0, 0.01, 0.5, 0.0), 2, 48000);
        assert!((l.momentary + 40.0).abs() < 0.3, "{}", l.momentary); // nothing of the louder part before the gap
    }

    #[test]
    fn gates_and_reset() {
        let mut l = Loudness::default();
        let sr = 48000;
        l.feed(&sine(sr, 997.0, 0.1, 4.0, 0.0), 2, sr);
        l.feed(&vec![0.0; sr as usize * 2 * 20], 2, sr); // 20 s of silence: below the absolute gate
        // 37 whole sine blocks plus the three that reach into the silence (3/4, 2/4, 1/4 of the power,
        // all within 10 LU so they count): -20 + 10 log10(38.5 / 40) = -20.17
        let want = -20.0 + 10.0 * (38.5f64 / 40.0).log10();
        assert!((l.integrated - want).abs() < 0.05, "silence counted: {}", l.integrated);
        assert_eq!(l.momentary, f64::NEG_INFINITY);
        l.feed(&sine(sr, 997.0, 0.001, 20.0, 0.0), 2, sr); // -60 dBFS: above -70 but 40 LU under: relative gate
        assert!((l.integrated - want).abs() < 0.05, "quiet part counted: {}", l.integrated);
        l.reset();
        assert_eq!(l.integrated, f64::NEG_INFINITY);
        assert!(l.peak_db(0) < -150.0);
    }

    #[test]
    fn true_peak_finds_the_peak_between_samples() {
        // fs/4 with a 45° phase: every sample sits at ±0.707 while the wave reaches 1.0 between them
        let sr = 48000;
        let mut l = Loudness::default();
        l.feed(&sine(sr, 12000.0, 1.0, 0.5, std::f64::consts::FRAC_PI_4), 2, sr);
        assert!(l.peak_db(0).abs() < 0.3, "true peak {}", l.peak_db(0));
        let mut l = Loudness::default();
        l.feed(&sine(44100, 997.0, 0.5, 0.5, 0.3), 2, 44100);
        assert!((l.peak_db(1) + 6.02).abs() < 0.1, "{}", l.peak_db(1));
    }
}
