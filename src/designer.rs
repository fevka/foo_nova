//! Theme designer commands that need a Windows dialog (colour picker, picture and save file pickers).
//! Dialogs run their own message loop, so they are opened with the app NOT borrowed.

use crate::gfx::{utf16, Color};
use crate::lang::tr;
use crate::ui::{id, with_app};
use crate::win::*;
use std::ptr::null_mut;

/// Handles a designer command; false when `cmd` is not one.
pub fn run(cmd: u32) -> bool {
    match cmd {
        c if (id::DESIGN_COLOR0..id::DESIGN_COLOR0 + 7).contains(&c) => pick_color((c - id::DESIGN_COLOR0) as usize),
        id::DESIGN_IMAGE => pick_image(),
        id::DESIGN_SAVE => save(),
        id::THEME_PACK_EXPORT => pack_export(),
        id::THEME_PACK_IMPORT => pack_import(),
        _ => return false,
    }
    true
}

fn colorref(c: Color) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    b(c.r) | b(c.g) << 8 | b(c.b) << 16
}

fn pick_color(slot: usize) {
    let Some((owner, cur)) = with_app(|a| {
        let t = &a.theme;
        (a.settings_hwnd(), [t.bg, t.panel, t.line, t.text, t.dim, t.faint, a.accent][slot])
    }) else { return };
    let mut custom = [0xFFFFFFu32; 16];
    let mut cc = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        hInstance: null_mut(),
        rgbResult: colorref(cur),
        lpCustColors: custom.as_mut_ptr(),
        Flags: 0x1 | 0x2, // CC_RGBINIT | CC_FULLOPEN
        lCustData: 0,
        lpfnHook: null_mut(),
        lpTemplateName: std::ptr::null(),
    };
    if unsafe { ChooseColorW(&mut cc) } == 0 {
        return;
    }
    let v = cc.rgbResult;
    let picked = Color::hex(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF)).alpha(cur.a); // panels and lines keep their transparency
    with_app(|a| {
        let t = &mut a.theme;
        match slot {
            0 => t.bg = picked,
            1 => t.panel = picked,
            2 => t.line = picked,
            3 => t.text = picked,
            4 => t.dim = picked,
            5 => t.faint = picked,
            _ => t.accent = Some(picked.alpha(1.0)),
        }
        t.dark = t.bg.r * 0.299 + t.bg.g * 0.587 + t.bg.b * 0.114 < 0.5;
        a.design_applied();
    });
}

/// Runs an open or save file dialog; returns the chosen path.
pub(crate) fn file_dialog(owner: HWND, save: bool, filter: &str, dir: Option<&std::path::Path>, name: &str, ext: &str) -> Option<String> {
    let filter = utf16(filter);
    let mut buf = [0u16; 520];
    for (i, c) in name.encode_utf16().take(260).enumerate() {
        buf[i] = c;
    }
    let dir = dir.map(|d| utf16(&format!("{}\0", d.display())));
    let ext = utf16(&format!("{ext}\0"));
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrInitialDir: dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
        lpstrDefExt: if save { ext.as_ptr() } else { std::ptr::null() },
        // OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST (+ OFN_FILEMUSTEXIST when opening)
        Flags: 0x2 | 0x8 | 0x800 | if save { 0 } else { 0x1000 },
        ..Default::default()
    };
    let ok = unsafe { if save { GetSaveFileNameW(&mut ofn) } else { GetOpenFileNameW(&mut ofn) } };
    if ok == 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn pick_image() {
    let Some(owner) = with_app(|a| a.settings_hwnd()) else { return };
    let filter = format!("{} (*.jpg, *.png)\0*.jpg;*.jpeg;*.png;*.bmp\0\0", tr("Pictures"));
    let Some(path) = file_dialog(owner, false, &filter, crate::theme::user_dir().as_deref(), "", "") else { return };
    with_app(|a| {
        a.theme_image = Some(format!("file:{path}"));
        a.design_applied();
    });
}

fn save() {
    let Some(owner) = with_app(|a| a.settings_hwnd()) else { return };
    let Some(dir) = crate::theme::user_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let filter = format!("{}\0*.ini\0\0", tr("Nova theme (*.ini)"));
    let Some(path) = file_dialog(owner, true, &filter, Some(&dir), tr("My theme"), "ini") else { return };
    let path = std::path::PathBuf::from(path);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let Some((theme, image)) = with_app(|a| (a.theme, a.theme_image.clone())) else { return };
    // the picture travels with the theme: copied next to the .ini unless it already lives there
    let image_name = image.and_then(|i| {
        let src = std::path::PathBuf::from(i.strip_prefix("file:")?);
        let folder = path.parent()?;
        if src.parent() == Some(folder) {
            return Some(src.file_name()?.to_string_lossy().into_owned());
        }
        let name = format!("{stem}.{}", src.extension()?.to_string_lossy());
        std::fs::copy(&src, folder.join(&name)).ok()?;
        Some(name)
    });
    let ok = std::fs::write(&path, crate::theme::to_ini(&theme, image_name.as_deref())).is_ok();
    with_app(|a| {
        // saved outside the themes folder: written, but not a theme Nova can list
        if ok && crate::theme::all().iter().any(|(n, _)| *n == stem) {
            a.set_theme(&stem);
            a.design_applied();
            a.save_config();
        }
        a.status = if ok { format!("{}{stem}", tr("Saved theme: ")) } else { tr("Could not save the theme").to_string() };
        a.invalidate_all();
        if let Some(st) = a.settings.as_mut() {
            st.reload_lists();
        }
    });
}

// ---------- theme packs ----------
//
// A .novatheme file is the settings-backup container (backup.rs) with its own first line:
//
//     NOVA-THEME 1\n
//     file <byte length> <name>.ini\n<bytes>\n
//     file <byte length> <picture name>.<jpg|jpeg|png|bmp>\n<bytes>\n      (only when the theme has one)
//     end\n
//
// Names are bare file names that backup::allowed accepts inside nova/themes. An import never overwrites:
// a taken name becomes "<name> (2)" and so on, and the picture is renamed to match its theme.

const PACK_MAGIC: &str = "NOVA-THEME 1";
/// Larger files are not read as packs; an .ini larger than INI_MAX is refused.
const PACK_MAX: u64 = 24 << 20;
const INI_MAX: usize = 64 << 10;

fn pack_name_ok(name: &str) -> bool {
    crate::backup::allowed(&format!("nova/themes/{name}"))
}

/// The pack of theme `stem`: its .ini text and, when it has one, its picture (file name, bytes).
pub fn theme_pack(stem: &str, ini: &[u8], picture: Option<(String, Vec<u8>)>) -> Vec<u8> {
    let mut files = vec![(format!("{stem}.ini"), ini.to_vec())];
    files.extend(picture);
    crate::backup::pack_as(PACK_MAGIC, &files)
}

/// (theme name, .ini text, picture (extension, bytes)); None for a damaged or unsafe pack.
pub fn unpack_theme(b: &[u8]) -> Option<(String, String, Option<(String, Vec<u8>)>)> {
    let files = crate::backup::unpack_as(PACK_MAGIC, b, pack_name_ok)?;
    let ext = |n: &str| n.rsplit_once('.').map(|(s, e)| (s.to_string(), e.to_ascii_lowercase()));
    let (mut ini, mut pic) = (None, None);
    for (name, data) in files {
        let (stem, e) = ext(&name)?;
        match e.as_str() {
            "ini" if ini.is_none() && data.len() <= INI_MAX => ini = Some((stem, crate::app::decode_text(&data))),
            "jpg" | "jpeg" | "png" | "bmp" if pic.is_none() => pic = Some((e, data)),
            _ => return None, // a second theme or picture, or an .ini too large to be one
        }
    }
    let (stem, text) = ini?;
    Some((stem, text, pic))
}

/// The first of "name", "name (2)", "name (3)"… that `taken` does not claim.
pub fn free_name(stem: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    (1..100).map(|i| if i == 1 { stem.to_string() } else { format!("{stem} ({i})") }).find(|s| !taken(s))
}

/// The .ini text with its picture line pointing at `image` (or removed).
pub fn with_image(ini: &str, image: Option<&str>) -> String {
    let mut out: String = ini
        .lines()
        .filter(|l| !l.split(';').next().unwrap_or("").split_once('=').is_some_and(|(k, _)| k.trim() == "image"))
        .map(|l| format!("{l}\r\n"))
        .collect();
    if let Some(i) = image {
        out += &format!("image = {i}\r\n");
    }
    out
}

fn pack_filter() -> String {
    format!("{}\0*.novatheme\0\0", tr("Nova theme pack (*.novatheme)"))
}

fn pack_export() {
    use crate::backup::{message, MB_ERROR, MB_INFO};
    let Some((owner, name)) = with_app(|a| (a.settings_hwnd(), a.theme_name.clone())) else { return };
    let ini = crate::theme::user_dir().map(|d| d.join(format!("{name}.ini"))).and_then(|p| std::fs::read(p).ok());
    let Some(ini) = ini.filter(|_| pack_name_ok(&format!("{name}.ini"))) else {
        message(owner, tr("Only your own themes can be exported. Save this one with \"Save as theme…\" in the Designer first."), MB_INFO);
        return;
    };
    let wanted = crate::theme::image_of(&name);
    let picture = wanted.as_ref().and_then(|p| {
        let file = p.file_name()?.to_string_lossy().into_owned();
        let small = std::fs::metadata(p).ok()?.len() <= PACK_MAX / 2;
        (small && pack_name_ok(&file)).then(|| std::fs::read(p).ok().map(|b| (file, b)))?
    });
    let Some(path) = file_dialog(owner, true, &pack_filter(), None, &name, "novatheme") else { return };
    let dropped = wanted.is_some() && picture.is_none();
    if std::fs::write(&path, theme_pack(&name, &ini, picture)).is_ok() {
        let note = if dropped { format!("\n\n{}", tr("The theme's picture could not be added (missing, over 12 MB or an unsuitable file name); the pack has the colours and settings only.")) } else { String::new() };
        message(owner, &format!("{}{path}{note}", tr("Theme pack saved to: ")), MB_INFO);
    } else {
        message(owner, tr("Could not write the theme pack."), MB_ERROR);
    }
}

fn pack_import() {
    use crate::backup::{message, MB_ERROR, MB_INFO};
    let Some(owner) = with_app(|a| a.settings_hwnd()) else { return };
    let Some(path) = file_dialog(owner, false, &pack_filter(), None, "", "") else { return };
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= PACK_MAX);
    let Some((stem, ini, pic)) = small.then(|| std::fs::read(&path).ok()).flatten().and_then(|b| unpack_theme(&b)) else {
        message(owner, tr("This file is not a Nova theme pack."), MB_ERROR);
        return;
    };
    let Some(dir) = crate::theme::user_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let pic_ext = pic.as_ref().map(|(e, _)| e.clone());
    let taken = |s: &str| {
        let builtin = crate::theme::builtins().iter().any(|(n, _)| n.eq_ignore_ascii_case(s) || crate::lang::tr(n).eq_ignore_ascii_case(s));
        builtin || dir.join(format!("{s}.ini")).exists() || pic_ext.as_ref().is_some_and(|e| dir.join(format!("{s}.{e}")).exists())
    };
    let Some(name) = free_name(&stem, taken) else {
        message(owner, tr("Could not install the theme pack."), MB_ERROR);
        return;
    };
    // the picture first: the theme list only sees the theme once its .ini is there
    let image = match pic {
        Some((e, data)) => {
            let file = format!("{name}.{e}");
            if std::fs::write(dir.join(&file), data).is_err() {
                message(owner, tr("Could not install the theme pack."), MB_ERROR);
                return;
            }
            Some(file)
        }
        None => None,
    };
    if std::fs::write(dir.join(format!("{name}.ini")), with_image(&ini, image.as_deref())).is_err() {
        if let Some(f) = image {
            let _ = std::fs::remove_file(dir.join(f));
        }
        message(owner, tr("Could not install the theme pack."), MB_ERROR);
        return;
    }
    with_app(|a| {
        a.set_theme(&name);
        a.design_applied();
        a.save_config();
        if let Some(st) = a.settings.as_mut() {
            st.reload_lists();
        }
        a.invalidate_all();
    });
    message(owner, &format!("{}{name}", tr("Theme installed: ")), MB_INFO);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_pack_roundtrip_and_checks() {
        let ini = b"; Nova theme\r\nbg = #101820\r\nimage = Old name.png\r\n";
        let p = theme_pack("Dusk", ini, Some(("Old name.png".into(), vec![0x89, b'P', b'\n', 0])));
        let (stem, text, pic) = unpack_theme(&p).unwrap();
        assert_eq!(stem, "Dusk");
        assert!(text.contains("bg = #101820"));
        assert_eq!(pic, Some(("png".to_string(), vec![0x89, b'P', b'\n', 0])));
        assert!(unpack_theme(&theme_pack("Dusk", ini, None)).unwrap().2.is_none());
        // a backup is not a theme pack, and traversal or stray names void the whole file
        assert!(unpack_theme(&crate::backup::pack(&[("nova.cfg".into(), b"x".to_vec())])).is_none());
        for bad in ["../x.ini", "..\\x.ini", "a/b.ini", "x.exe", "C:x.ini", "nova.cfg"] {
            let f = crate::backup::pack_as(PACK_MAGIC, &[(bad.to_string(), b"bg = #000000".to_vec())]);
            assert!(unpack_theme(&f).is_none(), "{bad}");
        }
        let two = crate::backup::pack_as(PACK_MAGIC, &[("a.ini".into(), Vec::new()), ("b.ini".into(), Vec::new())]);
        assert!(unpack_theme(&two).is_none());
        let big = crate::backup::pack_as(PACK_MAGIC, &[("a.ini".into(), vec![b' '; INI_MAX + 1])]);
        assert!(unpack_theme(&big).is_none());
        assert!(unpack_theme(&crate::backup::pack_as(PACK_MAGIC, &[("a.png".into(), Vec::new())])).is_none()); // no theme
    }

    #[test]
    fn import_names() {
        let taken = |s: &str| s == "Dusk" || s == "Dusk (2)";
        assert_eq!(free_name("Dusk", taken).as_deref(), Some("Dusk (3)"));
        assert_eq!(free_name("Dawn", taken).as_deref(), Some("Dawn"));
        assert_eq!(free_name("X", |_| true), None);
        assert_eq!(with_image("bg = #000000\nimage = a.png ; old\nimage_dim = 0.5", Some("Dusk (3).png")), "bg = #000000\r\nimage_dim = 0.5\r\nimage = Dusk (3).png\r\n");
        assert_eq!(with_image("image=a.png", None), "");
    }
}
