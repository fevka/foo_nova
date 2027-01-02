//! A-B repeat: two marks in the playing track, the part between them plays over and over. Ctrl+B sets A, then
//! B, then clears; so does a right-click on the seek bar, which sets the marks where the mouse is.

use crate::app::App;
use crate::gfx::Rect;

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Ab {
    pub a: Option<f64>,
    pub b: Option<f64>,
}
impl Ab {
    /// The next of: nothing, A, A and B, nothing. B before A swaps them; a part under half a second is not taken.
    pub fn mark(self, at: f64) -> Ab {
        match self {
            Ab { a: None, .. } => Ab { a: Some(at), b: None },
            Ab { a: Some(a), b: None } if (at - a).abs() >= 0.5 => Ab { a: Some(a.min(at)), b: Some(a.max(at)) },
            Ab { b: None, .. } => self,
            _ => Ab::default(),
        }
    }
    /// Where to jump to when playback is at `pos`.
    pub fn jump(self, pos: f64) -> Option<f64> {
        self.b.filter(|b| pos >= *b).and(self.a)
    }
}

impl App {
    pub fn ab_mark(&mut self, at: f64) {
        if self.playing && self.np.length > 0.0 && self.pb.as_ref().is_some_and(|p| p.can_seek()) {
            self.ab = self.ab.mark(at);
            self.update_timer();
            self.invalidate(self.bottom());
        }
    }
    /// Called with every position update.
    pub fn ab_tick(&mut self) {
        if let (Some(a), Some(pb)) = (self.ab.jump(self.pos), &self.pb) {
            pb.seek(a);
            self.pos = a;
        }
    }
    /// The marks on the seek bar `s`: cue sheet tracks, then the repeated part tinted, a line at each end.
    pub fn ab_marks(&mut self, s: Rect) {
        let len = self.np.length;
        if len <= 0.0 || !self.playing {
            return;
        }
        let x = |t: f64| s.l + s.w() * (t / len).clamp(0.0, 1.0) as f32;
        let (top, bot, c) = (s.cy() - s.h().max(10.0) / 2.0 - 3.0, s.cy() + s.h().max(10.0) / 2.0 + 3.0, self.theme().text);
        for &m in self.cue.iter().filter(|m| **m < len) {
            self.g.line(x(m), top + 2.0, x(m), bot - 2.0, c.alpha(0.55), 1.0);
        }
        if let (Some(a), Some(b)) = (self.ab.a, self.ab.b) {
            self.g.fill(Rect::new(x(a), top, x(b), bot), self.accent.alpha(0.22));
        }
        for m in [self.ab.a, self.ab.b].into_iter().flatten() {
            self.g.line(x(m), top, x(m), bot, c, 1.5);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marks_cycle() {
        let x = Ab::default().mark(30.0);
        assert_eq!(x.jump(99.0), None);
        assert_eq!(x.mark(30.2), x); // too short to be meant
        let x = x.mark(10.0);
        assert_eq!(x, Ab { a: Some(10.0), b: Some(30.0) });
        assert_eq!((x.jump(29.9), x.jump(30.0)), (None, Some(10.0)));
        assert_eq!(x.mark(50.0), Ab::default());
    }
}
