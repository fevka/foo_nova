//! Glue for the optional services: their settings in nova.cfg, their commands (Settings > Services and
//! the ☰ menu) and the crash notice. The work itself is in scrobble.rs, update.rs and backup.rs.

use crate::app::App;
use crate::gfx::utf16;
use crate::lang::tr;
use crate::ui::with_app;
use crate::win::*;
use std::ffi::c_void;

/// Nova menu command ids of this module (see ui::id for the others).
pub mod id {
    pub const EXPORT: u32 = 900;
    pub const IMPORT: u32 = 901;
    pub const RESET: u32 = 902;
    pub const UPDATE_PAGE: u32 = 905;
    pub const CRASH_OPEN: u32 = 906;
    pub const CRASH_COPY: u32 = 907;
    pub const CRASH_DISMISS: u32 = 908;
    pub const LB_PASTE: u32 = 910;
    pub const LB_CLEAR: u32 = 911;
    // the Last.fm account row (lastfm.rs)
    pub const LFM_KEY: u32 = 920;
    pub const LFM_SECRET: u32 = 921;
    pub const LFM_CONNECT: u32 = 922;
    pub const LFM_FINISH: u32 = 923;
    pub const LFM_DISCONNECT: u32 = 924;
    pub const LFM_REMOVE: u32 = 925;
}

#[derive(Default)]
pub struct Svc {
    pub lb_on: bool,
    pub lb_token: String,
    pub lastfm: crate::lastfm::LastFm,
    /// The Library's Radio tab may ask radio-browser.info (radio.rs).
    pub radio_on: bool,
    pub update_on: bool,
    /// "Find cover online" in the album and cover menus (cover.rs).
    pub cover_on: bool,
    /// The listening diary (diary.rs) is switched off; on by default.
    pub diary_off: bool,
    /// Day (days since 1970, UTC) of the last update check.
    pub update_day: u64,
    /// Time stamp of the newest nova-panic.log the user has dismissed.
    pub crash_ack: u64,
    /// A crash log newer than that is waiting to be looked at.
    pub crash_pending: bool,
    /// The config text of a fresh install, for "Reset to defaults" and before a restore.
    pub defaults: String,
    pub listening: Option<crate::scrobble::Listening>,
}

impl Svc {
    /// One nova.cfg line; keys of other modules are ignored.
    pub fn load(&mut self, k: &str, v: &str) {
        match k {
            "scrobble_lb" => self.lb_on = v == "1",
            "lb_token" => self.lb_token = crate::scrobble::clean_token(v),
            "scrobble_lastfm" => self.lastfm.on = v == "1",
            "lastfm_key" => self.lastfm.key = crate::lastfm::clean_key(v),
            "lastfm_secret" => self.lastfm.secret = crate::lastfm::clean_key(v),
            "lastfm_session" => self.lastfm.session = crate::lastfm::clean_word(v),
            "lastfm_user" => self.lastfm.user = crate::lastfm::clean_word(v),
            "radio" => self.radio_on = v == "1",
            "update_check" => self.update_on = v == "1",
            "cover_online" => self.cover_on = v == "1",
            "diary" => self.diary_off = v == "0",
            "update_day" => self.update_day = v.parse().unwrap_or(0),
            "update_new" => crate::update::remember(v),
            "crash_ack" => self.crash_ack = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    pub fn save(&self) -> String {
        format!(
            "scrobble_lb={}\nlb_token={}\nupdate_check={}\ncover_online={}\ndiary={}\nupdate_day={}\nupdate_new={}\ncrash_ack={}\nscrobble_lastfm={}\nlastfm_key={}\nlastfm_secret={}\nlastfm_session={}\nlastfm_user={}\nradio={}\n",
            self.lb_on as u8,
            self.lb_token,
            self.update_on as u8,
            self.cover_on as u8,
            !self.diary_off as u8,
            self.update_day,
            crate::update::available().unwrap_or_default(),
            self.crash_ack,
            self.lastfm.on as u8,
            self.lastfm.key,
            self.lastfm.secret,
            self.lastfm.session,
            self.lastfm.user,
            self.radio_on as u8
        )
    }
}

fn crash_log() -> Option<std::path::PathBuf> {
    crate::fb::profile_path().map(|p| std::path::Path::new(&p).join("nova-panic.log"))
}
/// When the crash log was written (unix seconds); 0 without one.
fn crash_time() -> u64 {
    let t = crash_log().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}
/// What "Copy report" puts on the clipboard: version line plus the log (at most 8000 characters).
pub fn crash_report(log: &str) -> String {
    let log: String = log.chars().take(8000).collect();
    format!("Nova {} crash report (foobar2000 user interface component)\r\n\r\n{}\r\n", crate::VERSION, log.trim())
}

impl App {
    /// Once, when the window exists: crash notice, queued scrobbles, the daily update check.
    pub fn services_start(&mut self) {
        self.svc.crash_pending = crash_time() > self.svc.crash_ack;
        if self.svc.crash_pending {
            self.status = tr("Nova recovered from a crash: see the ☰ menu").to_string();
        }
        self.scrobble_configure();
        self.update_check();
    }
}

#[link(name = "user32")]
extern "system" {
    fn GetClipboardData(fmt: u32) -> *mut c_void;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalSize(m: *mut c_void) -> usize;
}

/// Text on the clipboard, at most 512 characters.
pub fn clipboard_text(h: HWND) -> String {
    unsafe {
        if OpenClipboard(h) == 0 {
            return String::new();
        }
        let m = GetClipboardData(CF_UNICODETEXT);
        let mut s = String::new();
        if !m.is_null() {
            let p = GlobalLock(m) as *const u16;
            if !p.is_null() {
                let cap = (GlobalSize(m) / 2).min(512);
                let n = (0..cap).take_while(|&i| *p.add(i) != 0).count();
                s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                GlobalUnlock(m);
            }
        }
        CloseClipboard();
        s
    }
}

/// Lines for the Nova menu while there is something to tell: a newer release, a crash log.
pub unsafe fn menu(m: *mut c_void) {
    let add = |m: *mut c_void, id: u32, text: &str| {
        AppendMenuW(m, MF_STRING, id as usize, utf16(&format!("{text}\0")).as_ptr());
    };
    let crash = with_app(|a| a.svc.crash_pending).unwrap_or(false);
    let new = crate::update::available();
    if crash || new.is_some() {
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
    }
    if let Some(v) = new {
        add(m, id::UPDATE_PAGE, &tr("Update available: {v}").replace("{v}", &v));
    }
    if crash {
        let s = CreatePopupMenu();
        add(s, id::CRASH_OPEN, tr("Open log"));
        add(s, id::CRASH_COPY, tr("Copy report"));
        add(s, id::CRASH_DISMISS, tr("Dismiss"));
        AppendMenuW(m, MF_POPUP, s as usize, utf16(&format!("{}\0", tr("Nova recovered from a crash"))).as_ptr());
    }
}

/// Handles a command of this module; false when `cmd` is not one. Dialogs run their own message
/// loop, so this is called with the app NOT borrowed.
pub fn run(cmd: u32) -> bool {
    match cmd {
        id::EXPORT => crate::backup::export(),
        id::IMPORT => crate::backup::import(),
        id::RESET => crate::backup::reset(),
        id::UPDATE_PAGE | id::CRASH_OPEN => {
            let target = if cmd == id::UPDATE_PAGE { Some(crate::update::RELEASE_PAGE.to_string()) } else { crash_log().map(|p| p.display().to_string()) };
            if let (Some(t), Some(h)) = (target, with_app(|a| a.settings_hwnd())) {
                let t = utf16(&format!("{t}\0"));
                unsafe { ShellExecuteW(h, std::ptr::null(), t.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
            }
        }
        id::CRASH_COPY => {
            let log = crash_log().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
            with_app(|a| set_clipboard(a.settings_hwnd(), &crash_report(&String::from_utf8_lossy(&log))));
        }
        id::CRASH_DISMISS => {
            let t = crash_time();
            with_app(|a| {
                a.svc.crash_ack = t;
                a.svc.crash_pending = false;
                a.status.clear();
                a.save_config();
                a.invalidate_all();
            });
        }
        id::LB_PASTE | id::LB_CLEAR => {
            let Some(h) = with_app(|a| a.settings_hwnd()) else { return true };
            let token = if cmd == id::LB_PASTE { crate::scrobble::clean_token(&clipboard_text(h)) } else { String::new() };
            if cmd == id::LB_PASTE && token.is_empty() {
                crate::dialog::tell(h, tr("The clipboard does not hold a ListenBrainz token. Copy it from listenbrainz.org/settings first."));
                return true;
            }
            with_app(|a| {
                a.svc.lb_token = token;
                a.scrobble_configure();
                a.save_config();
            });
        }
        id::LFM_KEY..=id::LFM_REMOVE => crate::lastfm::run(cmd),
        _ => return false,
    }
    with_app(|a| a.settings_refresh());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_roundtrip() {
        let mut s = Svc::default();
        assert_eq!(s.save(), "scrobble_lb=0\nlb_token=\nupdate_check=0\ncover_online=0\ndiary=1\nupdate_day=0\nupdate_new=\ncrash_ack=0\nscrobble_lastfm=0\nlastfm_key=\nlastfm_secret=\nlastfm_session=\nlastfm_user=\nradio=0\n"); // every service off by default
        for (k, v) in [("scrobble_lb", "1"), ("lb_token", "0123abcd-45ef"), ("update_check", "1"), ("cover_online", "1"), ("update_day", "20000"), ("crash_ack", "17"), ("theme", "Neon")] {
            s.load(k, v);
        }
        assert!(s.lb_on && s.update_on && s.cover_on && s.lb_token == "0123abcd-45ef" && s.update_day == 20000 && s.crash_ack == 17);
        assert!(s.save().starts_with("scrobble_lb=1\nlb_token=0123abcd-45ef\nupdate_check=1\ncover_online=1\ndiary=1\nupdate_day=20000\n"));
        s.load("lb_token", "bad token\r\nX: y");
        assert_eq!(s.lb_token, "");
    }

    #[test]
    fn report_text() {
        let r = crash_report("panicked at src\\app.rs:1:1:\nboom\n");
        assert!(r.starts_with(&format!("Nova {} crash report", crate::VERSION)) && r.contains("boom"));
        assert!(crash_report(&"x".repeat(20000)).len() < 8200);
    }
}
