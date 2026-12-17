//! Sleep timer: stop after some minutes, at the end of the current track or after N more tracks, with an
//! optional fade-out over the last 10 seconds. One one-shot timer while armed (re-armed for the minute
//! shown next to the order button and for the fade steps); nothing runs when it is off.

use crate::app::App;
use crate::lang::tr;
use crate::win::{GetTickCount64, KillTimer, SetTimer};

pub const TIMER_SLEEP: usize = 40;
pub const FADE_MS: u64 = 10_000;
/// Choices in menu order: off, minutes, end of the current track, after N more tracks.
pub const MINUTES: [u64; 5] = [15, 30, 45, 60, 90];
pub const CHOICES: usize = 12;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode {
    #[default]
    Off,
    /// GetTickCount64 value at which playback stops.
    Until(u64),
    /// Track ends left, the playing one included: 1 = stop at the end of this track.
    Tracks(u32),
}

#[derive(Default)]
pub struct Sleep {
    pub mode: Mode,
    /// The picked entry of CHOICES, for the check mark.
    pub choice: usize,
    pub fade: bool,
    /// Fading: (volume to give back, tick at which the fade began).
    fading: Option<(f32, u64)>,
    /// Nova switched the core's "stop after current" on and takes it back when cancelled.
    set_sac: bool,
}

pub fn mode_of(choice: usize, now: u64) -> Mode {
    match choice {
        1..=5 => Mode::Until(now + MINUTES[choice - 1] * 60_000),
        6..=11 => Mode::Tracks(choice as u32 - 5),
        _ => Mode::Off,
    }
}

pub fn label(choice: usize) -> String {
    match choice {
        1..=5 => tr("{n} min").replace("{n}", &MINUTES[choice - 1].to_string()),
        6 => tr("End of current track").to_string(),
        7 => tr("After 1 more track").to_string(),
        8..=11 => tr("After {n} more tracks").replace("{n}", &(choice - 6).to_string()),
        _ => tr("Off").to_string(),
    }
}

/// Volume `elapsed` ms into the fade: 45 dB down over FADE_MS, linear in dB.
pub fn fade_db(start: f32, elapsed: u64) -> f32 {
    (start - 45.0 * (elapsed.min(FADE_MS) as f32 / FADE_MS as f32)).max(-100.0)
}

/// What the timer does next.
#[derive(PartialEq, Debug)]
pub enum Step {
    /// No timer: playback events move a track count on.
    Idle,
    /// Nothing to do yet: look again in this many ms.
    Wait(u32),
    /// Lower the volume now.
    Fade,
    /// Stop playback and switch the timer off.
    Stop,
}

/// `left`: seconds to the end of the playing track, None when nothing is audibly playing.
pub fn step(mode: Mode, fade: bool, now: u64, left: Option<f64>) -> Step {
    match mode {
        Mode::Off => Step::Idle,
        Mode::Until(end) if now >= end => Step::Stop,
        Mode::Until(end) => {
            let rest = end - now;
            if fade && left.is_some() && rest <= FADE_MS {
                return Step::Fade;
            }
            // wake for the fade, the end, or the next minute the countdown shows, whichever is first
            let minute = if rest % 60_000 == 0 { 60_000 } else { rest % 60_000 };
            let to_fade = if fade && rest > FADE_MS { rest - FADE_MS } else { rest };
            Step::Wait(minute.min(to_fade).max(10) as u32)
        }
        Mode::Tracks(1) if fade => match left {
            Some(l) if l * 1000.0 <= FADE_MS as f64 => Step::Fade,
            Some(l) => Step::Wait((l * 1000.0 - FADE_MS as f64).clamp(10.0, 3.0e9) as u32),
            None => Step::Idle,
        },
        Mode::Tracks(_) => Step::Idle,
    }
}

impl App {
    /// Seconds left of the playing track; None when stopped, paused or of unknown length.
    fn sleep_left(&self) -> Option<f64> {
        let pb = self.pb.as_ref()?;
        (pb.is_playing() && !pb.is_paused() && self.np.length > 0.0).then(|| (self.np.length - pb.position()).max(0.0))
    }

    /// Picks entry `choice` of the sleep menu (0 = off).
    pub fn sleep_set(&mut self, choice: usize) {
        self.sleep_cancel();
        let mode = mode_of(choice, unsafe { GetTickCount64() });
        self.sleep.mode = mode;
        self.sleep.choice = if mode == Mode::Off { 0 } else { choice };
        self.sleep_sac();
        self.sleep_arm();
    }

    pub fn sleep_toggle_fade(&mut self) {
        self.sleep.fade = !self.sleep.fade;
        self.sleep_unfade();
        self.save_config();
        self.sleep_arm();
    }

    /// Switches the timer off and gives back what it changed (volume, the core's stop-after-current).
    pub fn sleep_cancel(&mut self) {
        self.sleep_unfade();
        if std::mem::take(&mut self.sleep.set_sac) {
            if let Some(pb) = &self.pb {
                pb.set_stop_after_current(false);
            }
        }
        self.sleep.mode = Mode::Off;
        self.sleep.choice = 0;
        unsafe { KillTimer(self.hwnd, TIMER_SLEEP) };
        self.invalidate(self.bottom());
    }

    fn sleep_unfade(&mut self) {
        if let (Some((vol, _)), Some(pb)) = (self.sleep.fading.take(), &self.pb) {
            pb.set_volume(vol);
        }
    }

    /// On the last track the core itself stops at the track's end: exact, with no timer.
    fn sleep_sac(&mut self) {
        if let (Mode::Tracks(1), Some(pb)) = (self.sleep.mode, &self.pb) {
            if !pb.stop_after_current() {
                pb.set_stop_after_current(true);
                self.sleep.set_sac = true;
            }
        }
    }

    /// Sets or clears the one-shot timer for the current state.
    fn sleep_arm(&mut self) {
        let now = unsafe { GetTickCount64() };
        let ms = match step(self.sleep.mode, self.sleep.fade, now, self.sleep_left()) {
            Step::Idle => 0,
            Step::Wait(ms) => ms,
            Step::Fade => 200,
            Step::Stop => 10,
        };
        unsafe {
            if ms > 0 {
                SetTimer(self.hwnd, TIMER_SLEEP, ms, std::ptr::null());
            } else {
                KillTimer(self.hwnd, TIMER_SLEEP);
            }
        }
        self.invalidate(self.bottom());
    }

    /// TIMER_SLEEP fired.
    pub fn sleep_timer(&mut self) {
        unsafe { KillTimer(self.hwnd, TIMER_SLEEP) };
        let now = unsafe { GetTickCount64() };
        match step(self.sleep.mode, self.sleep.fade, now, self.sleep_left()) {
            Step::Stop => {
                if let Some(pb) = &self.pb {
                    pb.stop();
                }
                self.sleep_cancel(); // after the stop: the volume comes back in silence
            }
            Step::Fade => {
                let (vol, from) = *self.sleep.fading.get_or_insert((self.vol_db, now));
                if let Some(pb) = &self.pb {
                    pb.set_volume(fade_db(vol, now - from));
                }
                self.sleep_arm();
            }
            Step::Wait(_) | Step::Idle => self.sleep_arm(),
        }
    }

    /// Playback events (ui::ev flags) move a track count on and re-time the fade.
    pub fn sleep_events(&mut self, flags: u32) {
        use crate::ui::ev::*;
        if self.sleep.mode == Mode::Off || flags & (NEW_TRACK | STOP | SEEK | PAUSE) == 0 {
            return;
        }
        if flags & STOP != 0 && flags & NEW_TRACK == 0 && (self.sleep.fading.is_some() || matches!(self.sleep.mode, Mode::Tracks(_))) {
            return self.sleep_cancel(); // the last track ended (or the user stopped): done
        }
        if matches!(self.sleep.mode, Mode::Tracks(_)) {
            self.sleep_unfade(); // another track or position: the last 10 seconds are somewhere else now
        }
        if let (Mode::Tracks(n), true) = (self.sleep.mode, flags & NEW_TRACK != 0) {
            self.sleep.mode = Mode::Tracks(n.saturating_sub(1).max(1));
            self.sleep_sac();
        }
        self.sleep_arm();
    }

    /// The countdown next to the order button; None when the timer is off.
    pub fn sleep_label(&self) -> Option<String> {
        Some(match self.sleep.mode {
            Mode::Off => return None,
            Mode::Until(end) => {
                let min = end.saturating_sub(unsafe { GetTickCount64() }).div_ceil(60_000).max(1);
                format!("☾ {}", tr("{n} min").replace("{n}", &min.to_string()))
            }
            Mode::Tracks(1) => format!("☾ {}", tr("end of track")),
            Mode::Tracks(n) => format!("☾ {}", tr("{n} tracks").replace("{n}", &n.to_string())),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_choices() {
        assert_eq!(mode_of(0, 5), Mode::Off);
        assert_eq!(mode_of(1, 1000), Mode::Until(1000 + 15 * 60_000));
        assert_eq!(mode_of(5, 0), Mode::Until(90 * 60_000));
        assert_eq!(mode_of(6, 0), Mode::Tracks(1)); // end of the current track
        assert_eq!(mode_of(11, 0), Mode::Tracks(6)); // after 5 more
        assert_eq!(mode_of(99, 0), Mode::Off);
        assert_eq!(label(2), "30 min");
        assert_eq!(label(9), "After 3 more tracks");
    }

    #[test]
    fn sleep_steps() {
        let min = 60_000;
        assert_eq!(step(Mode::Off, true, 0, Some(5.0)), Step::Idle);
        // 15 minutes: wake every minute for the countdown
        assert_eq!(step(Mode::Until(15 * min), true, 0, Some(100.0)), Step::Wait(60_000));
        assert_eq!(step(Mode::Until(15 * min), true, 30_000, Some(100.0)), Step::Wait(30_000));
        // last minute: wake when the fade starts, or at the end without a fade
        assert_eq!(step(Mode::Until(min), true, 20_000, Some(100.0)), Step::Wait(30_000));
        assert_eq!(step(Mode::Until(min), false, 20_000, Some(100.0)), Step::Wait(40_000));
        assert_eq!(step(Mode::Until(min), true, 52_000, Some(100.0)), Step::Fade);
        assert_eq!(step(Mode::Until(min), true, 52_000, None), Step::Wait(8_000)); // paused: nothing to fade
        assert_eq!(step(Mode::Until(min), true, min, Some(1.0)), Step::Stop);
        assert_eq!(step(Mode::Until(min), true, min + 5, None), Step::Stop);
        // track counts: only the fade of the last track needs a timer
        assert_eq!(step(Mode::Tracks(3), true, 0, Some(100.0)), Step::Idle);
        assert_eq!(step(Mode::Tracks(1), false, 0, Some(100.0)), Step::Idle);
        assert_eq!(step(Mode::Tracks(1), true, 0, Some(100.0)), Step::Wait(90_000));
        assert_eq!(step(Mode::Tracks(1), true, 0, Some(4.0)), Step::Fade);
        assert_eq!(step(Mode::Tracks(1), true, 0, None), Step::Idle);
    }

    #[test]
    fn sleep_fade_curve() {
        assert_eq!(fade_db(-6.0, 0), -6.0);
        assert_eq!(fade_db(-6.0, FADE_MS / 2), -28.5);
        assert_eq!(fade_db(-6.0, FADE_MS * 3), -51.0);
        assert_eq!(fade_db(-80.0, FADE_MS), -100.0);
    }
}
