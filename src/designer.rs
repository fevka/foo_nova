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
