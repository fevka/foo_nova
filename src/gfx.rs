//! Direct2D + DirectWrite renderer through raw COM vtables.
//! Slot numbers come from the Windows SDK 10.0.26100 headers (d2d1.h, dwrite.h C vtables).

use crate::win::{HWND, RECT};
use std::ffi::c_void;
use std::ptr::null_mut;

pub type HRESULT = i32;

/// Owned COM pointer; Release on drop.
pub struct Com(*mut c_void);
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { self.call::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
    }
}
impl Com {
    pub fn raw(&self) -> *mut c_void {
        self.0
    }
    /// Function pointer from vtable slot `n`.
    pub unsafe fn call<F: Copy>(&self, n: usize) -> F {
        let table = *(self.0 as *const *const usize);
        std::mem::transmute_copy(&*table.add(n))
    }
    pub unsafe fn from(p: *mut c_void) -> Option<Com> {
        (!p.is_null()).then_some(Com(p))
    }
}
unsafe impl Send for Com {}
impl Clone for Com {
    fn clone(&self) -> Com {
        unsafe { self.call::<unsafe extern "system" fn(*mut c_void) -> u32>(1)(self.0) };
        Com(self.0)
    }
}

/// `vcall!(obj, slot, (types...) -> ret, args...)`
macro_rules! vcall {
    ($o:expr, $slot:expr, ($($t:ty),*) -> $r:ty $(, $a:expr)*) => {{
        let o: &Com = &$o;
        let f: unsafe extern "system" fn(*mut c_void $(, $t)*) -> $r = o.call($slot);
        f(o.raw() $(, $a)*)
    }};
}
pub(crate) use vcall;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}
impl Rect {
    pub const fn new(l: f32, t: f32, r: f32, b: f32) -> Rect {
        Rect { l, t, r, b }
    }
    pub fn xywh(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { l: x, t: y, r: x + w, b: y + h }
    }
    pub fn w(&self) -> f32 {
        self.r - self.l
    }
    pub fn h(&self) -> f32 {
        self.b - self.t
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.l < o.r && o.l < self.r && self.t < o.b && o.t < self.b
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        Rect { l: self.l + dx, t: self.t + dy, r: self.r - dx, b: self.b - dy }
    }
    pub fn cx(&self) -> f32 {
        (self.l + self.r) * 0.5
    }
    pub fn cy(&self) -> f32 {
        (self.t + self.b) * 0.5
    }
}

/// Linear RGBA colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}
impl Color {
    pub const fn hex(v: u32) -> Color {
        Color {
            r: ((v >> 16) & 0xff) as f32 / 255.0,
            g: ((v >> 8) & 0xff) as f32 / 255.0,
            b: (v & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }
    pub const fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    /// Multiplies the existing alpha (fading a colour that may already be translucent).
    pub fn fade(self, f: f32) -> Color {
        Color { a: self.a * f, ..self }
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        Color {
            r: self.r + (o.r - self.r) * t,
            g: self.g + (o.g - self.g) * t,
            b: self.b + (o.b - self.b) * t,
            a: self.a + (o.a - self.a) * t,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
struct PixelFormat {
    format: u32,
    alpha: u32,
}
#[repr(C)]
struct RtProps {
    kind: u32,
    pf: PixelFormat,
    dpi_x: f32,
    dpi_y: f32,
    usage: u32,
    min_level: u32,
}
#[repr(C)]
struct HwndProps {
    hwnd: HWND,
    w: u32,
    h: u32,
    present: u32,
}
#[repr(C)]
struct BitmapProps {
    pf: PixelFormat,
    dpi_x: f32,
    dpi_y: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SizeU {
    pub w: u32,
    pub h: u32,
}
#[repr(C)]
struct RoundedRect {
    r: Rect,
    rx: f32,
    ry: f32,
}
#[repr(C)]
struct Ellipse {
    c: Pt,
    rx: f32,
    ry: f32,
}
#[repr(C)]
struct Trimming {
    granularity: u32,
    delimiter: u32,
    count: u32,
}
#[repr(C)]
#[derive(Default)]
struct TextMetrics {
    left: f32,
    top: f32,
    width: f32,
    width_ws: f32,
    height: f32,
    layout_w: f32,
    layout_h: f32,
    bidi: u32,
    lines: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TextRange {
    start: u32,
    len: u32,
}

const IID_D2D1_FACTORY: Guid = Guid(0x06152247, 0x6f50, 0x465a, [0x92, 0x45, 0x11, 0x8b, 0xfd, 0x3b, 0x60, 0x07]);
const IID_DWRITE_FACTORY: Guid = Guid(0xb859ee5a, 0xd838, 0x4b5b, [0xa2, 0xe8, 0x1a, 0xdc, 0x7d, 0x93, 0xdb, 0x48]);
const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
const D2D1_ALPHA_MODE_PREMULTIPLIED: u32 = 1;
const D2DERR_RECREATE_TARGET: HRESULT = 0x8899000C_u32 as i32;

#[link(name = "d2d1")]
extern "system" {
    fn D2D1CreateFactory(kind: u32, iid: *const Guid, opts: *const c_void, out: *mut *mut c_void) -> HRESULT;
}
#[link(name = "dwrite")]
extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const Guid, out: *mut *mut c_void) -> HRESULT;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq)]
struct FontKey {
    size: f32,
    weight: u32,
    align: Align,
    wrap: bool,
}

pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Stop,
    Expand, // four outward corners (full screen / full window)
    Shrink, // four inward corners
}

pub struct Gfx {
    d2d: Com,
    dw: Com,
    rt: Option<Com>,
    brush: Option<Com>,
    fonts: Vec<(FontKey, Com)>,
    fonts_lang: u32, // lang::generation() the fonts were made for
    bevel: Option<Com>, // stroke style with bevel joins for polyline()
    gen: u32,           // counts lost devices: bitmaps kept across frames belong to one generation
    pub dpi: f32,
    pub corners: f32, // theme's corner radius multiplier for round()/round_stroke()
}

pub fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl Gfx {
    pub fn new() -> Option<Gfx> {
        unsafe {
            let mut d2d = null_mut();
            let mut dw = null_mut();
            if D2D1CreateFactory(0, &IID_D2D1_FACTORY, std::ptr::null(), &mut d2d) < 0
                || DWriteCreateFactory(0, &IID_DWRITE_FACTORY, &mut dw) < 0
            {
                return None;
            }
            let d2d = Com(d2d);
            // D2D1_STROKE_STYLE_PROPERTIES: flat caps, lineJoin 1 = bevel (a miter would spike on sharp waveform peaks)
            // as seven 32-bit fields: caps, lineJoin, miterLimit (f32), dashStyle, dashOffset (f32)
            let props: [u32; 7] = [0, 0, 0, 1, 10f32.to_bits(), 0, 0];
            let mut ss = null_mut();
            vcall!(d2d, 11, (*const u32, *const f32, u32, *mut *mut c_void) -> HRESULT, props.as_ptr(), std::ptr::null(), 0, &mut ss);
            Some(Gfx { d2d, dw: Com(dw), rt: None, brush: None, fonts: Vec::new(), fonts_lang: 0, bevel: Com::from(ss), gen: 0, dpi: 96.0, corners: 1.0 })
        }
    }

    /// Changes when the device was lost; compare it before reusing a bitmap kept from an earlier frame.
    pub fn generation(&self) -> u32 {
        self.gen
    }

    /// DIP scale factor (1.0 at 96 DPI).
    pub fn scale(&self) -> f32 {
        self.dpi / 96.0
    }

    fn ensure_target(&mut self, hwnd: HWND) -> bool {
        if self.rt.is_some() {
            return true;
        }
        unsafe {
            let mut rc = RECT::default();
            crate::win::GetClientRect(hwnd, &mut rc);
            let props = RtProps {
                kind: 0,
                pf: PixelFormat { format: DXGI_FORMAT_B8G8R8A8_UNORM, alpha: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpi_x: self.dpi,
                dpi_y: self.dpi,
                usage: 0,
                min_level: 0,
            };
            let hp = HwndProps { hwnd, w: rc.right.max(1) as u32, h: rc.bottom.max(1) as u32, present: 0 };
            let mut rt = null_mut();
            if vcall!(self.d2d, 14, (*const RtProps, *const HwndProps, *mut *mut c_void) -> HRESULT, &props, &hp, &mut rt) < 0 {
                return false;
            }
            self.adopt(Com(rt));
            true
        }
    }
    fn adopt(&mut self, rt: Com) {
        unsafe {
            let white = Color::hex(0xffffff);
            let mut br = null_mut();
            vcall!(rt, 8, (*const Color, *const c_void, *mut *mut c_void) -> HRESULT, &white, std::ptr::null(), &mut br);
            // grayscale AA: cleartype looks broken on translucent/blurred backgrounds
            vcall!(rt, 34, (u32) -> (), 2);
            self.brush = Com::from(br);
            self.rt = Some(rt);
        }
    }
    /// Draws into a picture in memory (img::canvas) instead of a window from now on.
    pub fn draw_to(&mut self, bmp: &Com) -> bool {
        let props = RtProps {
            kind: 0,
            pf: PixelFormat { format: DXGI_FORMAT_B8G8R8A8_UNORM, alpha: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpi_x: 96.0,
            dpi_y: 96.0,
            usage: 0,
            min_level: 0,
        };
        let mut rt = null_mut();
        unsafe { vcall!(self.d2d, 13, (*mut c_void, *const RtProps, *mut *mut c_void) -> HRESULT, bmp.raw(), &props, &mut rt) };
        unsafe { Com::from(rt) }.map(|rt| self.adopt(rt)).is_some()
    }
    /// Draws into the bitmap in a memory DC from now on, in pixels: windows with per-pixel transparency.
    pub fn draw_dc(&mut self, dc: crate::win::HDC, w: i32, h: i32) -> bool {
        unsafe {
            if self.rt.is_none() {
                let props = RtProps {
                    kind: 1, // software: a small picture now and then is not worth a GPU device
                    pf: PixelFormat { format: DXGI_FORMAT_B8G8R8A8_UNORM, alpha: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpi_x: 96.0,
                    dpi_y: 96.0,
                    usage: 0,
                    min_level: 0,
                };
                let mut rt = null_mut();
                vcall!(self.d2d, 16, (*const RtProps, *mut *mut c_void) -> HRESULT, &props, &mut rt);
                let Some(rt) = Com::from(rt) else { return false };
                self.adopt(rt);
            }
            let rc = RECT { left: 0, top: 0, right: w, bottom: h };
            vcall!(self.rt(), 57, (crate::win::HDC, *const RECT) -> HRESULT, dc, &rc) >= 0
        }
    }

    /// Drops device resources; bitmaps created from this target must be dropped by the caller too.
    pub fn discard(&mut self) {
        self.brush = None;
        self.rt = None;
        self.gen = self.gen.wrapping_add(1);
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if let Some(rt) = &self.rt {
            let s = SizeU { w: w.max(1), h: h.max(1) };
            unsafe { vcall!(rt, 58, (*const SizeU) -> HRESULT, &s) };
        }
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        self.dpi = dpi;
        if let Some(rt) = &self.rt {
            unsafe { vcall!(rt, 51, (f32, f32) -> (), dpi, dpi) };
        }
    }

    pub fn begin(&mut self, hwnd: HWND) -> bool {
        if !self.ensure_target(hwnd) {
            return false;
        }
        unsafe { vcall!(self.rt(), 48, () -> ()) };
        true
    }

    /// Returns false when the device was lost (caller drops bitmaps and repaints).
    pub fn end(&mut self) -> bool {
        let hr = unsafe { vcall!(self.rt(), 49, (*mut u64, *mut u64) -> HRESULT, null_mut(), null_mut()) };
        if hr == D2DERR_RECREATE_TARGET {
            self.discard();
            return false;
        }
        true
    }

    fn rt(&self) -> &Com {
        self.rt.as_ref().expect("render target")
    }
    fn brush(&self, c: Color) -> *mut c_void {
        let b = self.brush.as_ref().expect("brush");
        unsafe { vcall!(b, 8, (*const Color) -> (), &c) };
        b.raw()
    }

    pub fn clip(&self, r: Rect) {
        unsafe { vcall!(self.rt(), 45, (*const Rect, u32) -> (), &r, 1) };
    }
    pub fn unclip(&self) {
        unsafe { vcall!(self.rt(), 46, () -> ()) };
    }
    pub fn clear(&self, c: Color) {
        unsafe { vcall!(self.rt(), 47, (*const Color) -> (), &c) };
    }
    pub fn fill(&self, r: Rect, c: Color) {
        let b = self.brush(c);
        unsafe { vcall!(self.rt(), 17, (*const Rect, *mut c_void) -> (), &r, b) };
    }
    pub fn round(&self, r: Rect, rad: f32, c: Color) {
        let b = self.brush(c);
        let rad = (rad * self.corners).min(r.w() / 2.0).min(r.h() / 2.0);
        let rr = RoundedRect { r, rx: rad, ry: rad };
        unsafe { vcall!(self.rt(), 19, (*const RoundedRect, *mut c_void) -> (), &rr, b) };
    }
    pub fn round_stroke(&self, r: Rect, rad: f32, c: Color, w: f32) {
        let b = self.brush(c);
        let rad = (rad * self.corners).min(r.w() / 2.0).min(r.h() / 2.0);
        let rr = RoundedRect { r, rx: rad, ry: rad };
        unsafe { vcall!(self.rt(), 18, (*const RoundedRect, *mut c_void, f32, *mut c_void) -> (), &rr, b, w, null_mut()) };
    }
    pub fn circle(&self, cx: f32, cy: f32, rad: f32, c: Color) {
        let b = self.brush(c);
        let e = Ellipse { c: Pt { x: cx, y: cy }, rx: rad, ry: rad };
        unsafe { vcall!(self.rt(), 21, (*const Ellipse, *mut c_void) -> (), &e, b) };
    }
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        let b = self.brush(c);
        unsafe {
            vcall!(self.rt(), 15, (Pt, Pt, *mut c_void, f32, *mut c_void) -> (), Pt { x: x0, y: y0 }, Pt { x: x1, y: y1 }, b, w, null_mut())
        };
    }

    /// Path geometry through `pts`, closed or left open.
    fn path(&self, pts: &[(f32, f32)], closed: bool) -> Option<Com> {
        if pts.len() < 2 {
            return None;
        }
        unsafe {
            let mut g = null_mut();
            if vcall!(self.d2d, 10, (*mut *mut c_void) -> HRESULT, &mut g) < 0 {
                return None;
            }
            let g = Com(g);
            let mut s = null_mut();
            if vcall!(g, 17, (*mut *mut c_void) -> HRESULT, &mut s) < 0 {
                return None;
            }
            let s = Com(s);
            vcall!(s, 5, (Pt, u32) -> (), Pt { x: pts[0].0, y: pts[0].1 }, 0);
            // AddLines takes D2D1_POINT_2F[]: tuples have no fixed layout, so copy through a stack buffer
            for part in pts[1..].chunks(64) {
                let mut buf = [Pt { x: 0.0, y: 0.0 }; 64];
                for (o, &(x, y)) in buf.iter_mut().zip(part) {
                    *o = Pt { x, y };
                }
                vcall!(s, 6, (*const Pt, u32) -> (), buf.as_ptr(), part.len() as u32);
            }
            vcall!(s, 8, (u32) -> (), closed as u32);
            vcall!(s, 9, () -> HRESULT);
            Some(g)
        }
    }
    /// Closed shape through `pts` for fill_geometry(). It belongs to no device: keep it across frames.
    pub fn geometry(&self, pts: &[(f32, f32)]) -> Option<Com> {
        self.path(pts, true)
    }
    pub fn fill_geometry(&self, g: &Com, c: Color) {
        let b = self.brush(c);
        unsafe { vcall!(self.rt(), 23, (*mut c_void, *mut c_void, *mut c_void) -> (), g.raw(), b, null_mut()) };
    }
    /// Open line through `pts` in one draw call (oscilloscope).
    pub fn polyline(&self, pts: &[(f32, f32)], c: Color, w: f32) {
        if let Some(g) = self.path(pts, false) {
            let b = self.brush(c);
            let ss = self.bevel.as_ref().map_or(null_mut(), |s| s.raw());
            unsafe { vcall!(self.rt(), 22, (*mut c_void, *mut c_void, f32, *mut c_void) -> (), g.raw(), b, w, ss) };
        }
    }
    /// Filled polygon (icons, visualizer shapes).
    pub fn poly(&self, pts: &[(f32, f32)], c: Color) {
        if let Some(g) = self.path(pts, true) {
            let b = self.brush(c);
            unsafe { vcall!(self.rt(), 23, (*mut c_void, *mut c_void, *mut c_void) -> (), g.raw(), b, null_mut()) }; // FillGeometry
        }
    }
    /// Closed outline in one draw call: much cheaper than one line() per segment.
    pub fn poly_stroke(&self, pts: &[(f32, f32)], c: Color, w: f32) {
        if let Some(g) = self.path(pts, true) {
            let b = self.brush(c);
            unsafe { vcall!(self.rt(), 22, (*mut c_void, *mut c_void, f32, *mut c_void) -> (), g.raw(), b, w, null_mut()) }; // DrawGeometry
        }
    }

    pub fn icon(&self, icon: Icon, r: Rect, c: Color) {
        let (x, y, s) = (r.cx(), r.cy(), r.w().min(r.h()) * 0.5);
        match icon {
            Icon::Play => self.poly(&[(x - s * 0.55, y - s * 0.75), (x + s * 0.8, y), (x - s * 0.55, y + s * 0.75)], c),
            Icon::Pause => {
                self.round(Rect::new(x - s * 0.6, y - s * 0.7, x - s * 0.15, y + s * 0.7), s * 0.08, c);
                self.round(Rect::new(x + s * 0.15, y - s * 0.7, x + s * 0.6, y + s * 0.7), s * 0.08, c);
            }
            Icon::Stop => self.round(Rect::new(x - s * 0.6, y - s * 0.6, x + s * 0.6, y + s * 0.6), s * 0.1, c),
            Icon::Next => {
                self.poly(&[(x - s * 0.7, y - s * 0.6), (x + s * 0.3, y), (x - s * 0.7, y + s * 0.6)], c);
                self.fill(Rect::new(x + s * 0.35, y - s * 0.6, x + s * 0.6, y + s * 0.6), c);
            }
            Icon::Prev => {
                self.poly(&[(x + s * 0.7, y - s * 0.6), (x - s * 0.3, y), (x + s * 0.7, y + s * 0.6)], c);
                self.fill(Rect::new(x - s * 0.6, y - s * 0.6, x - s * 0.35, y + s * 0.6), c);
            }
            Icon::Expand | Icon::Shrink => {
                let k = s * 0.7;
                let w = (s * 0.18).max(1.4);
                for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    // corner point; the two arms run toward the centre (Expand) or away from it (Shrink)
                    let (cx, cy, d) = if matches!(icon, Icon::Expand) { (x + sx * s, y + sy * s, -1.0) } else { (x + sx * (s - k), y + sy * (s - k), 1.0) };
                    self.line(cx, cy, cx + d * sx * k, cy, c, w);
                    self.line(cx, cy, cx, cy + d * sy * k, c, w);
                }
            }
        }
    }

    /// Cached text format, null when DirectWrite refuses the size (zero, negative, NaN): callers skip the text.
    /// The pointer is only good until the next font() call, which may empty the cache.
    fn font(&mut self, size: f32, weight: u32, align: Align, wrap: bool) -> *mut c_void {
        let size = (size * 2.0).round() / 2.0; // 0.5 DIP steps: animated sizes share formats
        let key = FontKey { size, weight, align, wrap };
        if self.fonts_lang != crate::lang::generation() {
            self.fonts_lang = crate::lang::generation();
            self.fonts.clear();
        }
        if let Some((_, f)) = self.fonts.iter().find(|(k, _)| *k == key) {
            return f.raw();
        }
        if self.fonts.len() >= 64 {
            self.fonts.clear(); // shortcut: full flush instead of LRU, the UI uses ~25 formats; upgrade if a view needs more than 64
        }
        unsafe {
            let face = utf16("Segoe UI Variable Text\0");
            // the language picks the Han glyph shapes (Chinese, Japanese and Korean draw some differently)
            let loc = utf16(&format!("{}\0", crate::lang::tr("en")));
            let mut f = null_mut();
            let hr = vcall!(self.dw, 15, (*const u16, *mut c_void, u32, u32, u32, f32, *const u16, *mut *mut c_void) -> HRESULT,
                face.as_ptr(), null_mut(), weight, 0, 5, size, loc.as_ptr(), &mut f);
            if hr < 0 || f.is_null() {
                return null_mut();
            }
            let f = Com(f);
            vcall!(f, 3, (u32) -> HRESULT, match align { Align::Left => 0, Align::Right => 1, Align::Center => 2 });
            vcall!(f, 4, (u32) -> HRESULT, if wrap { 0 } else { 2 }); // near for wrapped text, else centred
            vcall!(f, 5, (u32) -> HRESULT, if wrap { 0 } else { 1 });
            if !wrap {
                let mut sign = null_mut();
                vcall!(self.dw, 20, (*mut c_void, *mut *mut c_void) -> HRESULT, f.raw(), &mut sign);
                let t = Trimming { granularity: 1, delimiter: 0, count: 0 };
                vcall!(f, 9, (*const Trimming, *mut c_void) -> HRESULT, &t, sign);
                if let Some(s) = Com::from(sign) {
                    drop(s); // the format keeps its own reference
                }
            }
            let raw = f.raw();
            self.fonts.push((key, f));
            raw
        }
    }

    /// Single line text, vertically centred in `r`, trimmed with an ellipsis.
    pub fn text(&mut self, s: &str, r: Rect, size: f32, weight: u32, align: Align, c: Color) {
        if s.is_empty() {
            return;
        }
        let f = self.font(size, weight, align, false);
        self.draw_text(s, r, f, c);
    }
    /// Wrapped paragraph from the top of `r`.
    pub fn para(&mut self, s: &str, r: Rect, size: f32, weight: u32, align: Align, c: Color) {
        if s.is_empty() {
            return;
        }
        let f = self.font(size, weight, align, true);
        self.draw_text(s, r, f, c);
    }
    fn draw_text(&self, s: &str, r: Rect, f: *mut c_void, c: Color) {
        if f.is_null() {
            return;
        }
        let w = utf16(s);
        let b = self.brush(c);
        // D2D1_DRAW_TEXT_OPTIONS_CLIP = 2
        unsafe {
            vcall!(self.rt(), 27, (*const u16, u32, *mut c_void, *const Rect, *mut c_void, u32, u32) -> (),
                w.as_ptr(), w.len() as u32, f, &r, b, 2, 0)
        };
    }

    /// Like `text`, with the first `n` bytes of `s` in the colour `first`.
    pub fn text_split(&mut self, s: &str, n: usize, r: Rect, size: f32, weight: u32, align: Align, first: Color, c: Color) {
        let f = self.font(size, weight, align, false);
        if s.is_empty() || f.is_null() {
            return;
        }
        let w = utf16(s);
        let b = self.brush(c);
        unsafe {
            let (mut l, mut b1) = (null_mut(), null_mut());
            vcall!(self.dw, 18, (*const u16, u32, *mut c_void, f32, f32, *mut *mut c_void) -> HRESULT, w.as_ptr(), w.len() as u32, f, r.w(), r.h(), &mut l);
            let Some(l) = Com::from(l) else { return };
            vcall!(self.rt(), 8, (*const Color, *const c_void, *mut *mut c_void) -> HRESULT, &first, std::ptr::null(), &mut b1);
            if let Some(b1) = Com::from(b1) {
                // SetDrawingEffect: the layout keeps its own reference; right for every script and direction
                let range = TextRange { start: 0, len: utf16(s.get(..n).unwrap_or(s)).len() as u32 };
                vcall!(l, 38, (*mut c_void, TextRange) -> HRESULT, b1.raw(), range);
            }
            vcall!(self.rt(), 28, (Pt, *mut c_void, *mut c_void, u32) -> (), Pt { x: r.l, y: r.t }, l.raw(), b, 2);
        }
    }

    /// Width and height of a text in DIPs.
    pub fn measure(&mut self, s: &str, size: f32, weight: u32, max_w: f32, wrap: bool) -> (f32, f32) {
        let f = self.font(size, weight, Align::Left, wrap);
        if f.is_null() {
            return (0.0, 0.0);
        }
        let w = utf16(s);
        unsafe {
            let mut l = null_mut();
            if vcall!(self.dw, 18, (*const u16, u32, *mut c_void, f32, f32, *mut *mut c_void) -> HRESULT,
                w.as_ptr(), w.len() as u32, f, max_w, 10000.0, &mut l) < 0 || l.is_null() {
                return (0.0, 0.0);
            }
            let l = Com(l);
            let mut m = TextMetrics::default();
            vcall!(l, 60, (*mut TextMetrics) -> HRESULT, &mut m);
            (m.width_ws, m.height)
        }
    }

    /// Premultiplied BGRA pixels -> device bitmap.
    pub fn bitmap(&self, w: u32, h: u32, px: &[u8]) -> Option<Com> {
        let rt = self.rt.as_ref()?;
        let props = BitmapProps {
            pf: PixelFormat { format: DXGI_FORMAT_B8G8R8A8_UNORM, alpha: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpi_x: 96.0,
            dpi_y: 96.0,
        };
        let mut out = null_mut();
        unsafe {
            vcall!(rt, 4, (SizeU, *const u8, u32, *const BitmapProps, *mut *mut c_void) -> HRESULT,
                SizeU { w, h }, px.as_ptr(), w * 4, &props, &mut out);
            Com::from(out)
        }
    }
    /// Overwrites all pixels of a `w` px wide bitmap made by bitmap() (ID2D1Bitmap::CopyFromMemory, slot 10);
    /// false when the device refused, then the caller makes a new bitmap.
    pub fn bitmap_update(&self, bmp: &Com, w: u32, px: &[u8]) -> bool {
        unsafe { vcall!(bmp, 10, (*const c_void, *const u8, u32) -> HRESULT, std::ptr::null(), px.as_ptr(), w * 4) >= 0 }
    }
    /// Pixel size of a bitmap (ID2D1Bitmap::GetPixelSize; MSVC returns the struct through a hidden pointer).
    pub fn bitmap_size(&self, bmp: &Com) -> (u32, u32) {
        let mut s = SizeU { w: 0, h: 0 };
        unsafe { vcall!(bmp, 5, (*mut SizeU) -> *mut SizeU, &mut s) };
        (s.w, s.h)
    }
    /// Moves everything drawn from now on; (0, 0) ends it.
    pub fn shift(&self, x: f32, y: f32) {
        let m = [1.0f32, 0.0, 0.0, 1.0, x, y];
        unsafe { vcall!(self.rt(), 30, (*const f32) -> (), m.as_ptr()) };
    }
    /// `bmp` as a round picture of radius `rad` around (cx, cy), turned by `angle` radians.
    pub fn disc(&self, bmp: &Com, cx: f32, cy: f32, rad: f32, angle: f32) {
        let (w, h) = self.bitmap_size(bmp);
        let k = 2.0 * rad / w.min(h).max(1) as f32; // the shorter side fills the circle
        let (sin, cos) = angle.sin_cos();
        // D2D1_BITMAP_BRUSH_PROPERTIES: clamp, clamp, linear; D2D1_BRUSH_PROPERTIES: opacity, 3x2 matrix
        let bp = [0u32, 0, 1];
        let props = [1.0f32, k, 0.0, 0.0, k, cx - w as f32 * k / 2.0, cy - h as f32 * k / 2.0];
        let turn = [cos, sin, -sin, cos, cx - cx * cos + cy * sin, cy - cx * sin - cy * cos];
        let none = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
        let e = Ellipse { c: Pt { x: cx, y: cy }, rx: rad, ry: rad };
        let mut out = null_mut();
        unsafe {
            vcall!(self.rt(), 7, (*mut c_void, *const u32, *const f32, *mut *mut c_void) -> HRESULT, bmp.raw(), bp.as_ptr(), props.as_ptr(), &mut out);
            let Some(b) = Com::from(out) else { return };
            vcall!(self.rt(), 30, (*const f32) -> (), turn.as_ptr());
            vcall!(self.rt(), 21, (*const Ellipse, *mut c_void) -> (), &e, b.raw());
            vcall!(self.rt(), 30, (*const f32) -> (), none.as_ptr());
        }
    }
    /// Draws `bmp` into `dst`; `src` crops in bitmap pixels.
    pub fn image(&self, bmp: &Com, dst: Rect, opacity: f32, src: Option<Rect>) {
        let s = src.as_ref().map_or(std::ptr::null(), |s| s as *const Rect);
        // interpolation 1 = linear: a tiny bitmap stretched this way doubles as a cheap blur
        unsafe {
            vcall!(self.rt(), 26, (*mut c_void, *const Rect, f32, u32, *const Rect) -> (), bmp.raw(), &dst, opacity, 1, s)
        };
    }
}
