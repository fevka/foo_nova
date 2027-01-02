//! Small value animations for immediate-mode pages: every paint asks for each value by name and gets it a
//! step closer to where it should be. A value that was not asked for is forgotten, and nothing runs at rest.

/// How fast a value closes in: 95 % of the way after 3 x TAU.
const TAU: f32 = 0.060;
const NEAR: f32 = 0.01;

struct Value<K> {
    key: K,
    part: u8,
    v: f32,
    used: bool,
}
pub struct Anims<K> {
    values: Vec<Value<K>>,
    step: f32,
    busy: bool,
    last: Option<std::time::Instant>,
}
impl<K: PartialEq + Clone> Anims<K> {
    pub fn new() -> Self {
        Anims { values: Vec::new(), step: 1.0, busy: false, last: None }
    }
    /// Starts a frame. `on` false (Windows "Animation effects" off): values jump.
    pub fn begin(&mut self, on: bool) {
        let now = std::time::Instant::now();
        // after a rest the first step is one frame long, not the whole pause
        let dt = self.last.filter(|_| self.busy).map_or(0.016, |l| (now - l).as_secs_f32().min(0.05));
        self.advance(if on { dt } else { f32::INFINITY });
        self.last = Some(now);
    }
    fn advance(&mut self, dt: f32) {
        self.step = 1.0 - (-dt / TAU).exp();
        self.busy = false;
        self.values.iter_mut().for_each(|v| v.used = false);
    }
    /// Value `part` of `key` on its way to `to`. A new one starts at `to`: a page opens at rest.
    pub fn to(&mut self, key: &K, part: u8, to: f32) -> f32 {
        self.from(key, part, to, to)
    }
    /// Like `to`, but a new one starts at `start`.
    pub fn from(&mut self, key: &K, part: u8, to: f32, start: f32) -> f32 {
        let i = self.values.iter().position(|v| v.part == part && v.key == *key).unwrap_or_else(|| {
            self.values.push(Value { key: key.clone(), part, v: start, used: false });
            self.values.len() - 1
        });
        let v = &mut self.values[i];
        if !v.used {
            v.used = true;
            v.v += (to - v.v) * self.step;
            if (to - v.v).abs() < NEAR {
                v.v = to;
            }
        }
        self.busy |= v.v != to;
        v.v
    }
    /// Ends the frame. True: paint again soon.
    pub fn end(&mut self) -> bool {
        self.values.retain(|v| v.used);
        self.busy
    }
}

/// Windows Settings > Accessibility > Visual effects > Animation effects.
pub fn wanted() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, n: u32, out: *mut i32, flags: u32) -> i32;
    }
    let mut on = 1;
    unsafe { SystemParametersInfoW(0x1042 /*SPI_GETCLIENTAREAANIMATION*/, 0, &mut on, 0) };
    on != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settles_and_forgets() {
        let mut a = Anims::new();
        a.advance(0.016);
        assert_eq!(a.to(&"x", 0, 0.0), 0.0); // opens at rest
        assert!(!a.end());
        let mut frames = 0;
        loop {
            a.advance(0.016);
            let v = a.to(&"x", 0, 1.0);
            assert_eq!(a.to(&"x", 0, 1.0), v); // one step a frame, however often it is asked
            frames += 1;
            if !a.end() {
                break;
            }
            assert!(v > 0.0 && v < 1.0 && frames < 60);
        }
        assert!(frames > 5);
        a.advance(0.016);
        assert!(!a.end()); // not asked for: gone
        assert!(a.values.is_empty());
        a.to(&"x", 0, 0.0);
        a.advance(f32::INFINITY);
        assert_eq!(a.to(&"x", 0, 1.0), 1.0); // animations off
    }
}
