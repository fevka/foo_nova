//! Taskbar thumbnail toolbar (Previous / Play-Pause / Next under the window preview) and
//! taskbar progress, through ITaskbarList3. Slots from shobjidl_core.h: IUnknown 0-2,
//! ITaskbarList 3 HrInit .. 7, ITaskbarList2 8, ITaskbarList3 9 SetProgressValue,
//! 10 SetProgressState, 15 ThumbBarAddButtons, 16 ThumbBarUpdateButtons.

use crate::gfx::{vcall, Com, Guid};
use crate::win::HWND;
use std::ffi::c_void;

pub const ID_PREV: u32 = 0x7E01;
pub const ID_PLAY: u32 = 0x7E02;
pub const ID_NEXT: u32 = 0x7E03;
/// WM_COMMAND high word of a thumbnail button click.
pub const THBN_CLICKED: u32 = 0x1800;

const CLSID_TASKBAR_LIST: Guid = Guid(0x56FDF344, 0xFD6D, 0x11d0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
const IID_ITASKBAR_LIST3: Guid = Guid(0xea1afb91, 0x9e28, 0x4b86, [0x90, 0xe9, 0x9e, 0x9f, 0x8a, 0x5e, 0xef, 0xaf]);

#[repr(C)]
struct ThumbButton {
    mask: u32, // THB_ICON 2 | THB_TOOLTIP 4 | THB_FLAGS 8
    id: u32,
    bitmap: u32,
    icon: *mut c_void,
    tip: [u16; 260],
    flags: u32,
}

#[link(name = "ole32")]
extern "system" {
    fn CoCreateInstance(cls: *const Guid, outer: *mut c_void, ctx: u32, iid: *const Guid, out: *mut *mut c_void) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn CreateIcon(inst: *mut c_void, w: i32, h: i32, planes: u8, bpp: u8, and: *const u8, xor: *const u8) -> *mut c_void;
    fn DestroyIcon(i: *mut c_void) -> i32;
    fn GetSystemMetrics(i: i32) -> i32;
    fn RegisterWindowMessageW(s: *const u16) -> u32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(key: isize, sub: *const u16, name: *const u16, flags: u32, ty: *mut u32, data: *mut c_void, len: *mut u32) -> i32;
}

/// The taskbar and its previews are light ("Choose your Windows mode"): the glyphs must be dark.
fn light_taskbar() -> bool {
    let sub = crate::gfx::utf16("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0");
    let name = crate::gfx::utf16("SystemUsesLightTheme\0");
    let (mut v, mut len) = (0u32, 4u32);
    const HKCU: isize = 0x8000_0001_u32 as i32 as isize;
    // RRF_RT_REG_DWORD 0x10; an absent value (older Windows) means dark
    unsafe { RegGetValueW(HKCU, sub.as_ptr(), name.as_ptr(), 0x10, std::ptr::null_mut(), &mut v as *mut u32 as *mut c_void, &mut len) == 0 && v != 0 }
}

/// The "TaskbarButtonCreated" message: Explorer sends it when the window's button exists
/// (at start and after Explorer restarts); buttons can only be added after it.
pub fn created_msg() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(crate::gfx::utf16("TaskbarButtonCreated\0").as_ptr()) })
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Prev,
    Play,
    Pause,
    Next,
}

pub struct Taskbar {
    list: Com,
    hwnd: HWND,
    icons: [*mut c_void; 4],
    /// What the middle button shows now (true = pause).
    pause_shown: bool,
    /// Last progress state and permille sent; nothing is sent again while they stay.
    sent: (u32, u64),
}

impl Taskbar {
    /// ITaskbarList2::MarkFullscreenWindow: the taskbar of that screen stays below `h`.
    pub fn full_screen(&self, h: HWND) {
        unsafe { vcall!(self.list, 8, (HWND, i32) -> i32, h, 1) };
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        for i in self.icons {
            if !i.is_null() {
                unsafe { DestroyIcon(i) };
            }
        }
    }
}

impl Taskbar {
    /// Creates the toolbar; called on "TaskbarButtonCreated". None when the shell has no taskbar list.
    pub fn new(hwnd: HWND, playing: bool) -> Option<Taskbar> {
        unsafe {
            let mut p = std::ptr::null_mut();
            if CoCreateInstance(&CLSID_TASKBAR_LIST, std::ptr::null_mut(), 1, &IID_ITASKBAR_LIST3, &mut p) < 0 {
                return None;
            }
            let list = Com::from(p)?;
            if vcall!(list, 3, () -> i32) < 0 {
                return None; // HrInit
            }
            let px = GetSystemMetrics(49).clamp(16, 64); // SM_CXSMICON: thumbnail buttons use small icons
            // shortcut: read once, a Windows theme switch shows after a restart; rebuild on WM_SETTINGCHANGE if that bothers anyone
            let ink = if light_taskbar() { 0x20 } else { 0xFF };
            let icons = [Shape::Prev, Shape::Play, Shape::Pause, Shape::Next].map(|s| make_icon(s, px as usize, ink));
            let tb = Taskbar { list, hwnd, icons, pause_shown: playing, sent: (u32::MAX, u64::MAX) };
            let mut b = [tb.button(ID_PREV), tb.button(ID_PLAY), tb.button(ID_NEXT)];
            vcall!(tb.list, 15, (HWND, u32, *mut ThumbButton) -> i32, hwnd, 3, b.as_mut_ptr());
            Some(tb)
        }
    }

    fn button(&self, id: u32) -> ThumbButton {
        let (icon, tip) = match id {
            ID_PREV => (self.icons[0], "Previous"),
            ID_NEXT => (self.icons[3], "Next"),
            _ if self.pause_shown => (self.icons[2], "Pause"),
            _ => (self.icons[1], "Play"),
        };
        let mut b = ThumbButton { mask: 2 | 4 | 8, id, bitmap: 0, icon, tip: [0; 260], flags: 0 };
        for (d, s) in b.tip.iter_mut().zip(crate::lang::tr(tip).encode_utf16().take(259)) {
            *d = s;
        }
        b
    }

    /// Play state changed: swaps the middle icon when needed and sets the progress state.
    pub fn update(&mut self, playing: bool, paused: bool, pos: f64, length: f64) {
        let pause = playing && !paused;
        if pause != self.pause_shown {
            self.pause_shown = pause;
            let mut b = self.button(ID_PLAY);
            unsafe { vcall!(self.list, 16, (HWND, u32, *mut ThumbButton) -> i32, self.hwnd, 1, &mut b) };
        }
        // TBPF_NOPROGRESS 0, TBPF_NORMAL 2, TBPF_PAUSED 8; streams without a length show none
        let state = if !playing || length <= 0.0 { 0 } else if paused { 8 } else { 2 };
        let value = if state == 0 { 0 } else { (pos / length * 1000.0).clamp(0.0, 1000.0) as u64 };
        if state != self.sent.0 {
            unsafe { vcall!(self.list, 10, (HWND, u32) -> i32, self.hwnd, state) };
        }
        if state != 0 && (state, value) != self.sent {
            unsafe { vcall!(self.list, 9, (HWND, u64, u64) -> i32, self.hwnd, value, 1000) };
        }
        self.sent = (state, value);
    }
}

/// Glyph in the grey `ink` on transparent, 4×4 supersampled.
fn make_icon(s: Shape, n: usize, ink: u8) -> *mut c_void {
    icon(n, &icon_pixels(s, n, ink))
}
/// An icon of n x n BGRA pixels (alpha not multiplied in).
fn icon(n: usize, bgra: &[u8]) -> *mut c_void {
    let and = vec![0u8; n.div_ceil(16) * 2 * n]; // 1 bpp, WORD-aligned rows; all 0: the alpha channel decides
    unsafe { CreateIcon(std::ptr::null_mut(), n as i32, n as i32, 1, 32, and.as_ptr(), bgra.as_ptr()) }
}

/// Nova's logo as n x n icon pixels, without the empty border the picture has.
fn logo_pixels(n: usize) -> Option<Vec<u8>> {
    let img = crate::img::load_now("nova:logo", (n * 4).div_ceil(3) as u32)?;
    let (w, skip) = (img.w as usize, (img.w as usize).checked_sub(n)? / 2);
    let mut out = Vec::with_capacity(n * n * 4);
    for y in skip..skip + n {
        for p in img.px[(y * w + skip) * 4..][..n * 4].chunks_exact(4) {
            let a = p[3] as u32;
            out.extend(p[..3].iter().map(|&c| (c as u32 * 255).checked_div(a).unwrap_or(0).min(255) as u8));
            out.push(p[3]);
        }
    }
    Some(out)
}
/// The logo as (large, small) icon for Nova's windows and the notification area; made once, kept for good.
pub fn logo_icons() -> (*mut c_void, *mut c_void) {
    static ICONS: std::sync::OnceLock<(usize, usize)> = std::sync::OnceLock::new();
    let make = |metric: i32| {
        let n = unsafe { GetSystemMetrics(metric) }.clamp(16, 96) as usize;
        logo_pixels(n).map_or(0, |p| icon(n, &p) as usize)
    };
    let (big, small) = *ICONS.get_or_init(|| (make(11), make(49))); // SM_CXICON, SM_CXSMICON
    (big as _, small as _)
}

/// BGRA pixels, top row first.
fn icon_pixels(s: Shape, n: usize, ink: u8) -> Vec<u8> {
    let f = n as f32;
    // coordinates in 0..1 of the icon
    let tri = |x: f32, y: f32, l: f32, r: f32, right: bool| {
        // isosceles triangle between x=l and x=r, pointing right (or left), height 0.2..0.8
        if x < l || x > r {
            return false;
        }
        let t = if right { (x - l) / (r - l) } else { (r - x) / (r - l) };
        (y - 0.5).abs() <= 0.3 * (1.0 - t)
    };
    let bar = |x: f32, y: f32, l: f32, r: f32| x >= l && x <= r && (0.2..=0.8).contains(&y);
    let inside = |x: f32, y: f32| match s {
        Shape::Play => tri(x, y, 0.28, 0.8, true),
        Shape::Pause => bar(x, y, 0.25, 0.42) || bar(x, y, 0.58, 0.75),
        Shape::Prev => bar(x, y, 0.2, 0.3) || tri(x, y, 0.3, 0.8, false),
        Shape::Next => tri(x, y, 0.2, 0.7, true) || bar(x, y, 0.7, 0.8),
    };
    let mut out = vec![0u8; n * n * 4];
    for py in 0..n {
        for px in 0..n {
            let mut hits = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let (x, y) = ((px as f32 + (sx as f32 + 0.5) / 4.0) / f, (py as f32 + (sy as f32 + 0.5) / 4.0) / f);
                    hits += inside(x, y) as u32;
                }
            }
            let o = (py * n + px) * 4;
            out[o..o + 4].copy_from_slice(&[ink, ink, ink, (hits * 255 / 16) as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn logo_icon() {
        for n in [16usize, 28, 96] {
            let p = super::logo_pixels(n).unwrap();
            assert_eq!(p.len(), n * n * 4);
            assert!(p[3] == 0 && p.chunks_exact(4).any(|q| q[3] > 200)); // an empty corner, a solid middle
            assert!(!super::icon(n, &p).is_null());
        }
    }
    #[test]
    fn thumb_button_layout() {
        // THUMBBUTTON on x64: hIcon at 16, szTip at 24, dwFlags at 544, size 552
        assert_eq!(std::mem::offset_of!(super::ThumbButton, icon), 16);
        assert_eq!(std::mem::offset_of!(super::ThumbButton, flags), 544);
        assert_eq!(std::mem::size_of::<super::ThumbButton>(), 552);
    }
    #[test]
    fn glyphs_have_ink_and_clear_corners() {
        use super::*;
        for s in [Shape::Prev, Shape::Play, Shape::Pause, Shape::Next] {
            let p = icon_pixels(s, 16, 0xFF);
            assert_eq!(p[3], 0, "top-left corner is transparent");
            assert!(p.chunks(4).filter(|c| c[3] == 255).count() > 20);
        }
    }
}
