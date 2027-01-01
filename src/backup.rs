//! Settings backup, restore and reset (Settings > Services > Backup).
//!
//! A backup is one file in Nova's own archive format (no zip code in the component):
//!
//! ```text
//! NOVA-BACKUP 1\n
//! file <byte length> <name>\n      repeated: the header line, then exactly that many raw bytes, then \n
//! <bytes>\n
//! end\n
//! ```
//!
//! Names are `nova.cfg`, `nova/themes/<file>` (.ini and its picture) and `nova/lang/<file>.lang`; anything
//! else makes the whole file invalid, so a restore can only write into those two folders.
//! Secrets and machine state never travel: the web access key, the ListenBrainz token, the window
//! position and the update / crash bookkeeping are left out on export and kept as they are on restore.

use crate::app::App;
use crate::gfx::utf16;
use crate::lang::tr;
use crate::ui::with_app;
use crate::win::*;

const MAGIC: &str = "NOVA-BACKUP 1";
/// A file larger than this is not put into a backup, and a backup larger than twice this is not read.
const MAX_FILE: u64 = 32 << 20;
/// nova.cfg keys that stay on this machine.
pub const PRIVATE: [&str; 6] = ["web_key", "lb_token", "update_day", "update_new", "crash_ack", "window"];

/// The cfg text without the lines that stay on this machine.
pub fn public_cfg(text: &str) -> String {
    text.lines().filter(|l| l.split_once('=').is_some_and(|(k, _)| !PRIVATE.contains(&k))).map(|l| format!("{l}\n")).collect()
}

/// May a backup hold (and a restore write) this name?
pub fn allowed(name: &str) -> bool {
    if name == "nova.cfg" {
        return true;
    }
    let Some((dir, file)) = name.strip_prefix("nova/").and_then(|r| r.split_once('/')) else { return false };
    let Some((stem, ext)) = file.rsplit_once('.') else { return false };
    let plain = !stem.is_empty() && !stem.ends_with(' ') && !device_name(file) && !file.chars().any(|c| c.is_control() || "/\\:\"<>|?*".contains(c));
    let ext = ext.to_ascii_lowercase();
    plain
        && match dir {
            "themes" => matches!(ext.as_str(), "ini" | "jpg" | "jpeg" | "png" | "bmp"),
            "lang" => ext == "lang",
            _ => false,
        }
}

/// A file name Windows reads as a device (CON, NUL, COM1.txt...), whatever its extension.
pub fn device_name(file: &str) -> bool {
    let d = file.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    ["con", "prn", "aux", "nul"].contains(&d.as_str()) || (d.len() == 4 && (d.starts_with("com") || d.starts_with("lpt")) && d.as_bytes()[3].is_ascii_digit())
}

pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    pack_as(MAGIC, files)
}
/// The archive with another first line (theme packs use the same container).
pub fn pack_as(magic: &str, files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = format!("{magic}\n").into_bytes();
    for (name, data) in files {
        out.extend_from_slice(format!("file {} {name}\n", data.len()).as_bytes());
        out.extend_from_slice(data);
        out.push(b'\n');
    }
    out.extend_from_slice(b"end\n");
    out
}

/// The files of a backup; None when it is damaged, cut short or holds a name that is not allowed.
pub fn unpack(b: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    unpack_as(MAGIC, b, allowed)
}
/// `unpack` for an archive starting with `magic` whose names must pass `ok`.
pub fn unpack_as(magic: &str, b: &[u8], ok: fn(&str) -> bool) -> Option<Vec<(String, Vec<u8>)>> {
    fn line<'a>(b: &'a [u8], i: &mut usize) -> Option<&'a str> {
        let rest = b.get(*i..)?;
        let n = rest.iter().take(600).position(|&c| c == b'\n')?;
        *i += n + 1;
        std::str::from_utf8(&rest[..n]).ok()
    }
    let mut i = 0;
    if line(b, &mut i)? != magic {
        return None;
    }
    let mut out = Vec::new();
    loop {
        let l = line(b, &mut i)?;
        if l == "end" {
            return Some(out);
        }
        let (len, name) = l.strip_prefix("file ")?.split_once(' ')?;
        let end = i.checked_add(len.parse().ok()?)?;
        let data = b.get(i..end)?;
        if b.get(end) != Some(&b'\n') || !ok(name) || out.iter().any(|(n, _)| n == name) {
            return None;
        }
        i = end + 1;
        out.push((name.to_string(), data.to_vec()));
    }
}

/// shortcut: the backup is built in memory (settings, themes and their pictures: a few MB); stream it if that grows.
fn collect(cfg: &str) -> Vec<(String, Vec<u8>)> {
    let mut v = vec![("nova.cfg".to_string(), public_cfg(cfg).into_bytes())];
    for (sub, dir) in [("themes", crate::theme::user_dir()), ("lang", crate::lang::dir())] {
        let mut files: Vec<_> = dir.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().collect();
        files.sort_by_key(|e| e.file_name());
        for e in files {
            let name = format!("nova/{sub}/{}", e.file_name().to_string_lossy());
            // _template.lang is written by Nova itself
            if !allowed(&name) || e.file_name().to_string_lossy().starts_with('_') || !e.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE) {
                continue;
            }
            if let Ok(data) = std::fs::read(e.path()) {
                v.push((name, data));
            }
        }
    }
    v
}

pub(crate) fn message(owner: HWND, text: &str, flags: u32) -> i32 {
    let t = utf16(&format!("{text}\0"));
    unsafe { MessageBoxW(owner, t.as_ptr(), utf16("Nova\0").as_ptr(), flags) }
}
pub(crate) const MB_INFO: u32 = 0x40;
pub(crate) const MB_ERROR: u32 = 0x10;

fn filter() -> String {
    format!("{}\0*.novabackup\0\0", tr("Nova settings backup (*.novabackup)"))
}

pub fn export() {
    let Some((owner, cfg)) = with_app(|a| (a.settings_hwnd(), a.config_text())) else { return };
    let Some(path) = crate::designer::file_dialog(owner, true, &filter(), None, "nova-settings", "novabackup") else { return };
    let files = collect(&cfg);
    if std::fs::write(&path, pack(&files)).is_ok() {
        message(owner, &format!("{}{path}", tr("Settings saved to: ")), MB_INFO);
    } else {
        message(owner, tr("Could not write the backup file."), MB_ERROR);
    }
}

pub fn import() {
    let Some(owner) = with_app(|a| a.settings_hwnd()) else { return };
    let Some(path) = crate::designer::file_dialog(owner, false, &filter(), None, "", "") else { return };
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_FILE * 2);
    let files = if small { std::fs::read(&path).ok().and_then(|b| unpack(&b)) } else { None };
    let Some(files) = files.filter(|f| f.iter().any(|(n, _)| n == "nova.cfg")) else {
        message(owner, tr("This file is not a Nova settings backup."), MB_ERROR);
        return;
    };
    if message(owner, tr("Replace the current settings with this backup? Themes and languages with the same name are overwritten."), MB_YESNO_WARN) != IDYES {
        return;
    }
    let Some(profile) = crate::fb::profile_path() else { return };
    let mut cfg = String::new();
    for (name, data) in &files {
        if name == "nova.cfg" {
            cfg = String::from_utf8_lossy(data).into_owned();
            continue;
        }
        let dest = std::path::Path::new(&profile).join(name); // `allowed` names only: nova\themes or nova\lang
        if let Some(d) = dest.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(dest, data);
    }
    with_app(|a| apply(a, &cfg));
}

pub fn reset() {
    let Some(owner) = with_app(|a| a.settings_hwnd()) else { return };
    if message(owner, tr("Reset all Nova settings to their defaults? Your themes and language files are kept."), MB_YESNO_WARN) == IDYES {
        with_app(|a| apply(a, ""));
    }
}

/// Replaces the running settings by the defaults plus `cfg`, then brings every part of Nova in line.
fn apply(a: &mut App, cfg: &str) {
    let web = (a.web_on, a.web_port, a.web_lan);
    let defaults = a.svc.defaults.clone();
    a.apply_config(&defaults);
    a.apply_config(&public_cfg(cfg));
    let (lang, theme) = (a.lang.clone(), a.theme_name.clone());
    a.set_lang(&lang);
    a.set_theme(&theme);
    a.design_applied();
    a.hub_set(a.hub_on);
    a.hub_restyle();
    if web != (a.web_on, a.web_port, a.web_lan) {
        crate::web::stop();
        if a.web_on {
            crate::web::start(a.hwnd, a.web_port, a.web_lan, &a.web_key, crate::ui::nova_dir("stream"));
        }
    }
    a.np_file_last.clear();
    a.np_file_update();
    a.scrobble_configure();
    a.set_discord(a.stream.discord_on);
    a.update_timer();
    a.save_config();
    a.update_check();
    if let Some(st) = a.settings.as_mut() {
        st.reload_lists();
    }
    a.invalidate_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_roundtrip() {
        let files = vec![
            ("nova.cfg".to_string(), b"theme=Neon\nlang=tr\n".to_vec()),
            ("nova/themes/My theme.ini".to_string(), b"base = Midnight\r\nimage = My theme.png\r\n".to_vec()),
            ("nova/themes/My theme.png".to_string(), vec![0x89, b'P', b'\n', 0, 255, b'\n', b'e', b'n', b'd', b'\n']), // binary, with newlines and "end" inside
            ("nova/lang/de.lang".to_string(), Vec::new()),
        ];
        let packed = pack(&files);
        assert!(packed.starts_with(b"NOVA-BACKUP 1\nfile 19 nova.cfg\ntheme=Neon\n"));
        assert_eq!(unpack(&packed), Some(files));
        assert_eq!(unpack(b"NOVA-BACKUP 1\nend\n"), Some(Vec::new()));
        for cut in 0..packed.len() {
            assert!(unpack(&packed[..cut]).is_none(), "a file cut at {cut} was accepted");
        }
        assert!(unpack(b"").is_none() && unpack(b"PK\x03\x04").is_none());
        assert!(unpack(b"NOVA-BACKUP 1\nfile 99999999999999999999 nova.cfg\nx\nend\n").is_none());
        assert!(unpack(b"NOVA-BACKUP 1\nfile 18446744073709551615 nova.cfg\nx\nend\n").is_none()); // length overflow
        assert!(unpack(b"NOVA-BACKUP 1\nfile 1 nova/../x.ini\nx\nend\n").is_none());
        assert!(unpack(b"NOVA-BACKUP 1\nfile 1 nova.cfg\nx\nfile 1 nova.cfg\ny\nend\n").is_none()); // the same name twice
    }

    #[test]
    fn only_theme_and_language_files() {
        for ok in ["nova.cfg", "nova/themes/Ember.ini", "nova/themes/My pic.JPG", "nova/lang/de.lang"] {
            assert!(allowed(ok), "{ok}");
        }
        for bad in [
            "", "nova.cfg.bak", "foobar2000.cfg", "nova/themes/../x.ini", "nova/themes/..\\..\\x.ini", "nova/themes/a/b.ini", "nova/themes/x.exe", "nova/themes/x.ini:s.ini",
            "nova/lang/x.ini", "nova/stream/x.ini", "nova/themes/CON.ini", "nova/themes/nul.png", "nova/themes/com1.ini", "nova/lang/Lpt9.lang", "nova/themes/.ini", "nova/themes/x", "/nova/themes/x.ini", "C:/x.ini", "nova/themes/x\n.ini", "nova\\themes\\x.ini",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
    }

    #[test]
    fn secrets_stay_out() {
        let cfg = "dark=1\nweb_key=abc\nlb_token=secret\ntheme=Neon\nupdate_day=5\nupdate_new=v9\ncrash_ack=7\nweb_keys=kept\nwindow=1,2,3,4,0\nnoequals\n";
        assert_eq!(public_cfg(cfg), "dark=1\ntheme=Neon\nweb_keys=kept\n");
    }
}
