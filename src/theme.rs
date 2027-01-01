//! Themes: a handful of colours, not image packs, so every theme stays sharp at any DPI and costs no memory.
//! Built-in themes plus user files in `profile\nova\themes\*.ini`, read again each time the theme menu opens.

use crate::gfx::Color;
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: Color,
    pub panel: Color,
    pub line: Color,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub overlay: f32,          // how much the theme colour covers the blurred cover background
    pub accent: Option<Color>, // None: take the accent from the playing cover
    pub cover_bg: bool,        // blurred cover behind the window
    pub dark: bool,
    pub style: Style,
    pub glow: f32,      // 0..1: light halo around the play button and progress
    pub image_dim: f32, // 0..1: how much the theme colour covers a background picture
    pub corners: f32,   // corner radius multiplier: 0 sharp, 0.35 soft (default), 1 round
    pub bars: u8,       // spectrum look: 0 bars, 1 thin, 2 LED, 3 peaks
}

/// How panels and the background are drawn; colours stay in the fields above.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    Flat,
    Glass, // translucent panels with a light top edge over the blurred cover
    Cyber, // drawn grid, corner brackets, glow
}

const fn dark(bg: u32, tint: u32, panel_a: f32, line_a: f32, text: u32, dim: u32, faint: u32) -> Theme {
    Theme {
        bg: Color::hex(bg),
        panel: Color::hex(tint).alpha(panel_a),
        line: Color::hex(tint).alpha(line_a),
        text: Color::hex(text),
        dim: Color::hex(dim),
        faint: Color::hex(faint),
        overlay: 0.80,
        accent: None,
        cover_bg: true,
        dark: true,
        style: Style::Flat,
        glow: 0.0,
        image_dim: 0.55,
        corners: 0.35,
        bars: 0,
    }
}

pub const DEFAULT: &str = "Midnight";
/// Spectrum looks, as written in theme files.
pub const BARS: [&str; 4] = ["bars", "thin", "led", "peaks"];

pub fn builtins() -> Vec<(&'static str, Theme)> {
    let midnight = dark(0x0E1014, 0xFFFFFF, 0.045, 0.08, 0xEEF0F4, 0x9499A6, 0x5D6270);
    let light = Theme {
        bg: Color::hex(0xF3F4F7),
        panel: Color::hex(0x000000).alpha(0.04),
        line: Color::hex(0x000000).alpha(0.08),
        text: Color::hex(0x14161B),
        dim: Color::hex(0x5E6370),
        faint: Color::hex(0x9EA2AC),
        overlay: 0.86,
        dark: false,
        ..midnight
    };
    let amoled = Theme { overlay: 1.0, cover_bg: false, ..dark(0x000000, 0xFFFFFF, 0.05, 0.09, 0xF5F5F5, 0x9A9A9A, 0x5A5A5A) };
    let vinyl = Theme { overlay: 0.88, accent: Some(Color::hex(0xE0A458)), ..dark(0x17110C, 0xFFE9D0, 0.05, 0.09, 0xF3E7DA, 0xB5A190, 0x7A6858) };
    let neon = Theme { overlay: 0.90, accent: Some(Color::hex(0x00E5FF)), ..dark(0x07070F, 0x7F5CFF, 0.08, 0.18, 0xEDEBFF, 0x9C97C9, 0x5E5A85) };
    let contrast = Theme { overlay: 1.0, cover_bg: false, accent: Some(Color::hex(0xFFD400)), ..dark(0x000000, 0xFFFFFF, 0.10, 0.45, 0xFFFFFF, 0xE6E6E6, 0xBDBDBD) };
    let cyber = Theme { overlay: 1.0, cover_bg: false, style: Style::Cyber, glow: 0.9, accent: Some(Color::hex(0x2DF2FF)), ..dark(0x04060C, 0x2DF2FF, 0.06, 0.16, 0xE6FBFF, 0x7FA6B5, 0x3E5A66) };
    let holo = Theme { overlay: 0.70, style: Style::Glass, glow: 0.55, accent: Some(Color::hex(0x8CFFDA)), ..dark(0x081018, 0xB8FFF0, 0.07, 0.14, 0xEFFFFB, 0x8FB8B0, 0x557770) };
    let aurora = Theme { overlay: 0.62, style: Style::Glass, glow: 0.4, ..dark(0x0B0D16, 0xFFFFFF, 0.07, 0.12, 0xF2F3FA, 0x9EA3BC, 0x5E6380) };
    vec![
        ("Midnight", midnight),
        ("Light", light),
        ("AMOLED", amoled),
        ("Vinyl", vinyl),
        ("Neon", neon),
        ("High contrast", contrast),
        ("Cyber", cyber),
        ("Hologram", holo),
        ("Aurora", aurora),
    ]
}

/// Built-in themes were renamed to English; old config values still find them.
pub fn canonical(name: &str) -> &str {
    match name {
        "Vinil" => "Vinyl",
        "Yüksek kontrast" => "High contrast",
        "Siber" => "Cyber",
        n => n,
    }
}

fn hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    if b(c.a) == 255 {
        format!("#{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b))
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b), b(c.a))
    }
}

/// A complete theme file (no `base`), as the designer saves it.
pub fn to_ini(t: &Theme, image: Option<&str>) -> String {
    let style = match t.style {
        Style::Flat => "flat",
        Style::Glass => "glass",
        Style::Cyber => "cyber",
    };
    let mut s = format!(
        "; Nova theme, made in Settings > Designer\r\nbg = {}\r\npanel = {}\r\nline = {}\r\ntext = {}\r\ndim = {}\r\nfaint = {}\r\naccent = {}\r\ncover_bg = {}\r\noverlay = {:.2}\r\nstyle = {style}\r\nglow = {:.2}\r\nimage_dim = {:.2}\r\ncorners = {:.2}\r\nbars = {}\r\n",
        hex(t.bg), hex(t.panel), hex(t.line), hex(t.text), hex(t.dim), hex(t.faint),
        t.accent.map_or("cover".to_string(), hex), t.cover_bg as u8, t.overlay, t.glow, t.image_dim, t.corners, BARS[t.bars.min(3) as usize],
    );
    if let Some(i) = image {
        s += &format!("image = {i}\r\n");
    }
    s
}

pub fn user_dir() -> Option<PathBuf> {
    crate::fb::profile_path().map(|p| PathBuf::from(p).join("nova").join("themes"))
}

const SAMPLE: &str = "; Nova theme file. Save it in this folder as .ini; it shows in the theme menu under its file name.\r\n\
; Colours are #RRGGBB or #RRGGBBAA (the last two digits are opacity). Values left out come from the 'base' theme.\r\n\
base = Midnight\r\n\
bg = #101820\r\n\
panel = #FFFFFF0C\r\n\
line = #FFFFFF16\r\n\
text = #F2F5F8\r\n\
dim = #93A1B0\r\n\
faint = #5C6875\r\n\
; accent = cover  (taken from the album cover) or a colour: #FF6A3D\r\n\
accent = #FF6A3D\r\n\
; cover_bg = 1 blurred cover background, 0 plain colour\r\n\
cover_bg = 1\r\n\
; overlay: how much the theme colour covers the cover, 0..1\r\n\
overlay = 0.82\r\n\
; style = flat | glass | cyber (drawn grid and glow)\r\n\
style = flat\r\n\
; glow: halo around the play button and bars, 0..1\r\n\
glow = 0\r\n\
; image: a picture in this folder becomes the background (jpg/png); image_dim is how much it is darkened\r\n\
; image = background.jpg\r\n\
image_dim = 0.55\r\n";

/// Built-ins followed by user themes (file name = theme name). Writes a sample file the first time.
pub fn all() -> Vec<(String, Theme)> {
    let mut v: Vec<(String, Theme)> = builtins().into_iter().map(|(n, t)| (n.to_string(), t)).collect();
    let Some(dir) = user_dir() else { return v };
    if !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join("Ember.ini"), SAMPLE);
    }
    let mut files: Vec<_> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    for p in files {
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini")) {
            if let (Some(name), Ok(text)) = (p.file_stem().map(|s| s.to_string_lossy().into_owned()), std::fs::read(&p)) {
                let t = parse(&crate::app::decode_text(&text), &v);
                v.push((name, t));
            }
        }
    }
    v
}

/// The `image = file` line of a theme. Plain file names only: themes come from other people, and opening a
/// network path (`\\host\x.jpg`) would send the Windows login of the user to that host.
fn image_name(ini: &str) -> Option<&str> {
    let v = ini.lines().map(|l| l.split(';').next().unwrap_or("").trim()).filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == "image")?.1.trim();
    (!v.is_empty() && !v.contains(['\\', '/', ':'])).then_some(v)
}

/// Background picture of a user theme: a file in the themes folder.
pub fn image_of(name: &str) -> Option<PathBuf> {
    let dir = user_dir()?;
    let text = crate::app::decode_text(&std::fs::read(dir.join(format!("{name}.ini"))).ok()?);
    let p = dir.join(image_name(&text)?);
    p.is_file().then_some(p)
}

pub fn find(name: &str) -> Theme {
    let all = all();
    all.iter().find(|(n, _)| n == name).or_else(|| all.first()).map(|(_, t)| *t).unwrap()
}

fn color(v: &str) -> Option<Color> {
    let h = v.trim().trim_start_matches('#');
    let n = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some(Color::hex(n)),
        8 => Some(Color::hex(n >> 8).alpha((n & 0xFF) as f32 / 255.0)),
        _ => None,
    }
}

/// A number 0..`max` from a theme file; anything else ("nan", "inf", text) keeps `old`.
fn amount(v: &str, old: f32, max: f32) -> f32 {
    v.parse::<f32>().ok().filter(|o| o.is_finite()).map_or(old, |o| o.clamp(0.0, max))
}

pub fn parse(text: &str, known: &[(String, Theme)]) -> Theme {
    let kv: Vec<(&str, &str)> = text
        .lines()
        .map(|l| l.split(';').next().unwrap_or("").trim())
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect();
    let base = kv.iter().find(|(k, _)| *k == "base").map(|(_, v)| *v).unwrap_or(DEFAULT);
    let mut t = known.iter().find(|(n, _)| n.eq_ignore_ascii_case(base)).map_or(builtins()[0].1, |(_, t)| *t);
    for (k, v) in kv {
        match k {
            "bg" => t.bg = color(v).unwrap_or(t.bg),
            "panel" => t.panel = color(v).unwrap_or(t.panel),
            "line" => t.line = color(v).unwrap_or(t.line),
            "text" => t.text = color(v).unwrap_or(t.text),
            "dim" => t.dim = color(v).unwrap_or(t.dim),
            "faint" => t.faint = color(v).unwrap_or(t.faint),
            "accent" => t.accent = if v.eq_ignore_ascii_case("cover") { None } else { color(v).or(t.accent) },
            "cover_bg" => t.cover_bg = v == "1",
            "overlay" => t.overlay = amount(v, t.overlay, 1.0),
            "style" => {
                t.style = match v.to_ascii_lowercase().as_str() {
                    "glass" | "cam" => Style::Glass,
                    "cyber" | "siber" => Style::Cyber,
                    _ => Style::Flat,
                }
            }
            "glow" => t.glow = amount(v, t.glow, 1.0),
            "image_dim" => t.image_dim = amount(v, t.image_dim, 1.0),
            "corners" => t.corners = amount(v, t.corners, 2.5),
            "bars" => t.bars = BARS.iter().position(|b| b.eq_ignore_ascii_case(v)).map_or(t.bars, |i| i as u8),
            _ => {}
        }
    }
    t.dark = t.bg.r * 0.299 + t.bg.g * 0.587 + t.bg.b * 0.114 < 0.5;
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c0() -> Theme {
        builtins().into_iter().find(|(n, _)| *n == "Hologram").unwrap().1
    }
    #[test]
    fn theme_picture_is_a_plain_file_name() {
        assert_eq!(image_name("base = Cyber\nimage = Neon City.jpg ; picture"), Some("Neon City.jpg"));
        for bad in ["\\\\host\\x.jpg", "//host/x.jpg", "C:\\x.jpg", "..\\x.jpg", "sub/x.jpg", ""] {
            assert_eq!(image_name(&format!("image = {bad}")), None, "{bad}");
        }
    }
    #[test]
    fn theme_file_parse() {
        let known: Vec<(String, Theme)> = builtins().into_iter().map(|(n, t)| (n.to_string(), t)).collect();
        let t = parse(SAMPLE, &known);
        assert!(t.dark && t.cover_bg);
        assert!((t.overlay - 0.82).abs() < 1e-6);
        assert!(t.accent.is_some_and(|a| (a.r - 1.0).abs() < 1e-3));
        assert!((t.panel.a - 12.0 / 255.0).abs() < 1e-3);
        let l = parse("base = light\naccent = cover", &known);
        assert!(!l.dark && l.accent.is_none());
        let back = parse(&to_ini(&c0(), Some("x.jpg")), &known);
        assert!(back.style == Style::Glass && (back.glow - 0.55).abs() < 0.01 && back.accent.is_some());
        assert!((back.panel.a - c0().panel.a).abs() < 0.01);
        let c = parse("base = Cyber\nstyle = cam\nglow = 2", &known);
        assert!(c.style == Style::Glass && c.glow == 1.0 && c.dark);
        let n = parse("glow = nan\noverlay = inf\ncorners = -inf\nimage_dim = NaN", &known);
        assert!(n.glow == 0.0 && n.overlay == 0.80 && n.corners == 0.35 && n.image_dim == 0.55);
    }
}
