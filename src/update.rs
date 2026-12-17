//! Update check. Off by default. At most once a day, at start-up, one background request asks GitHub for
//! the newest release tag; a newer one only adds a line to the ☰ menu and the settings that opens the
//! release page. Nothing is ever downloaded or installed.

use crate::app::App;
use std::sync::Mutex;

pub const RELEASE_PAGE: &str = "https://github.com/fevka/foo_nova/releases/latest";

/// Tag of a release newer than this build, once known (from the last check or from nova.cfg).
static NEW: Mutex<String> = Mutex::new(String::new());

pub fn available() -> Option<String> {
    NEW.lock().ok().map(|s| s.clone()).filter(|s| !s.is_empty())
}

/// Keeps `tag` when it is newer than this build.
pub fn remember(tag: &str) {
    if newer(tag, crate::VERSION) {
        if let Ok(mut s) = NEW.lock() {
            *s = tag.to_string();
        }
    }
}

/// "v1.2.3", "1.2" or "1.2.3-beta" as numbers plus "is a full release" (a pre-release sorts below it).
pub fn parse(v: &str) -> Option<([u32; 3], bool)> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let v = v.split('+').next()?; // build metadata does not count
    let (core, pre) = match v.split_once('-') {
        Some((c, _)) => (c, true),
        None => (v, false),
    };
    let mut n = [0u32; 3];
    let mut parts = core.split('.');
    for slot in &mut n {
        match parts.next() {
            Some(p) => *slot = p.parse().ok()?,
            None => break,
        }
    }
    (parts.next().is_none() && !core.is_empty()).then_some((n, !pre))
}

/// Is version `a` newer than `b`? False when either is not a version.
pub fn newer(a: &str, b: &str) -> bool {
    matches!((parse(a), parse(b)), (Some(x), Some(y)) if x > y)
}

/// The tag of a GitHub "latest release" answer, if it looks like a version (it ends up in a menu and in nova.cfg).
pub fn tag_of(json: &str) -> Option<String> {
    let j = crate::lyrics::parse(json)?;
    let tag = j.get("tag_name")?.str()?;
    (tag.len() <= 32 && parse(tag).is_some() && tag.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))).then(|| tag.to_string())
}

impl App {
    /// Asks GitHub when the switch is on and today's check has not been made.
    /// shortcut: a failed check (offline) is not repeated until tomorrow; add a retry if that proves too slow.
    pub fn update_check(&mut self) {
        let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400);
        if !self.svc.update_on || self.svc.update_day == today {
            return;
        }
        self.svc.update_day = today;
        self.save_config();
        let _ = std::thread::Builder::new().name("nova-update".into()).stack_size(256 * 1024).spawn(|| {
            let got = crate::net::request("GET", "api.github.com", "/repos/fevka/foo_nova/releases/latest", "Accept: application/vnd.github+json\r\n", &[]);
            if let Some(tag) = got.filter(|r| r.0 == 200).and_then(|r| tag_of(&r.1)) {
                remember(&tag);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse("v0.1.6"), Some(([0, 1, 6], true)));
        assert_eq!(parse("1.2"), Some(([1, 2, 0], true)));
        assert_eq!(parse("2.0.0-beta.1+build5"), Some(([2, 0, 0], false)));
        assert!(parse("").is_none() && parse("latest").is_none() && parse("1.2.3.4").is_none() && parse("1..2").is_none() && parse("-1").is_none());
        assert!(newer("v0.1.7", "0.1.6") && newer("0.2.0", "0.1.99") && newer("1.0.0", "0.9.9") && newer("0.1.10", "0.1.9"));
        assert!(!newer("0.1.6", "0.1.6") && !newer("v0.1.5", "0.1.6") && !newer("nightly", "0.1.6"));
        assert!(newer("1.0.0", "1.0.0-rc1") && !newer("1.0.0-rc1", "1.0.0") && newer("1.0.1-rc1", "1.0.0"));
    }

    #[test]
    fn release_answer() {
        assert_eq!(tag_of(r#"{"url":"x","tag_name":"v0.2.0","assets":[{"name":"a"}]}"#).as_deref(), Some("v0.2.0"));
        assert_eq!(tag_of(r#"{"tag_name":"v1\nweb_key=x"}"#), None);
        assert_eq!(tag_of(r#"{"message":"Not Found"}"#), None);
        assert_eq!(tag_of("<html>"), None);
    }
}
