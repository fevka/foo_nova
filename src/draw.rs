//! Painting. Every section checks the dirty rect first, so partial invalidations stay cheap.

use crate::app::*;
use crate::folders::Act;
use crate::gfx::{Align, Color, Icon, Rect};
use crate::lang::tr;

pub const SEMIBOLD: u32 = 600;
pub const BOLD: u32 = 700;
pub const NORMAL: u32 = 400;

impl App {
    pub fn paint(&mut self, dirty: Rect) {
        if self.pl.dirty {
            self.rebuild_playlist();
        }
        self.g.corners = self.theme.corners;
        if !self.g.begin(self.hwnd) {
            return;
        }
        let dirty = if std::mem::take(&mut self.full_redraw) { Rect::new(0.0, 0.0, self.w, self.h) } else { dirty };
        self.g.clip(dirty);
        match self.mode {
            Mode::Mini => self.mini(),
            Mode::Tv => self.tv(),
            Mode::Full => self.full(dirty),
        }
        if self.big_cover && self.mode == Mode::Full {
            self.big_cover_view();
        }
        if self.palette.is_some() {
            self.pal_view();
        }
        self.g.unclip();
        if !self.g.end() {
            self.device_lost();
        }
    }

    fn full(&mut self, dirty: Rect) {
        self.background(dirty);
        if dirty.intersects(&Rect::new(0.0, 0.0, self.w, TOP)) {
            self.top_bar();
        }
        if dirty.intersects(&self.side()) {
            self.side_panel(dirty);
        }
        if dirty.intersects(&self.main()) {
            match self.view {
                View::Playlist => self.playlist(dirty),
                View::Library => self.library(dirty),
                View::Radio => self.radio_view(dirty),
                View::Visual => self.visual(dirty),
            }
        }
        if dirty.intersects(&self.bottom()) {
            self.bottom_bar();
        }
        if self.pop.as_ref().is_some_and(|p| dirty.intersects(&p.rect.inset(-2.0, -2.0))) {
            self.popover();
        }
        if let Some(h) = self.tip {
            self.tip_view(h);
        }
        self.focus_ring(dirty);
    }

    fn big_cover_view(&mut self) {
        let t = self.theme();
        let full = Rect::new(0.0, 0.0, self.w, self.h);
        self.g.fill(full, t.bg.alpha(0.93));
        let s = (self.w.min(self.h) - 48.0).max(64.0);
        let r = Rect::xywh((self.w - s) / 2.0, (self.h - s) / 2.0, s, s);
        let (path, px) = (self.np.path.clone(), self.cover_px(s));
        match self.cover(&path, &path, px) {
            Some(b) => self.g.image(&b, r, 1.0, None),
            None => self.placeholder(r, &self.np.album.clone()),
        }
    }

    /// The hint of the button the mouse rests on: a small label next to it.
    fn tip_view(&mut self, h: Hit) {
        let Some(text) = self.tip_text(h).map(tr) else { return };
        let t = self.theme();
        let area = self.tip_rect(h);
        let w = (self.g.measure(text, 12.0, NORMAL, 400.0, false).0 + 22.0).min(area.w());
        let r = Rect::xywh(area.cx() - w / 2.0, area.t, w, area.h());
        self.g.round(r.inset(-1.0, -1.0), 7.0, t.text.alpha(0.14));
        self.g.round(r, 6.0, t.bg.mix(t.text, if t.dark { 0.12 } else { 0.04 }));
        self.g.text(text, r, 12.0, NORMAL, Align::Center, t.text);
    }

    /// The list popover: a raised panel, the current item in the accent colour with a check.
    fn popover(&mut self) {
        let t = self.theme();
        let a = self.accent;
        let Some(p) = self.pop.as_ref() else { return };
        let panel = t.bg.mix(t.text, if t.dark { 0.07 } else { 0.02 });
        self.g.round(p.rect.inset(-1.0, -1.0), 9.0, t.text.alpha(0.10));
        self.g.round(p.rect, 8.0, panel);
        if p.head > 0.0 {
            // the selector's find line: what was typed, or what typing does
            let r = Rect::new(p.rect.l + 6.0, p.rect.t + 6.0, p.rect.r - 6.0, p.rect.t + p.head);
            let find = &self.sel.find;
            self.g.round(r, 5.0, t.text.alpha(0.06));
            self.g.circle(r.l + 13.0, r.cy() - 1.0, 5.0, t.dim);
            self.g.circle(r.l + 13.0, r.cy() - 1.0, 3.5, panel.mix(t.text, 0.06));
            self.g.line(r.l + 16.5, r.cy() + 2.5, r.l + 20.0, r.cy() + 6.0, t.dim, 1.5);
            let (text, col) = if find.is_empty() { (tr("Type to find a playlist"), t.faint) } else { (find.as_str(), t.text) };
            self.g.text(text, Rect::new(r.l + 30.0, r.t, r.r - 10.0, r.b), 12.5, NORMAL, Align::Left, col);
            if !find.is_empty() {
                let x = (r.l + 31.0 + self.g.measure(find, 12.5, NORMAL, 2000.0, false).0).min(r.r - 8.0);
                self.g.line(x, r.cy() - 8.0, x, r.cy() + 8.0, a, 1.5);
            }
        }
        self.g.clip(Rect::new(p.rect.l, p.rect.t + p.head, p.rect.r, p.rect.b));
        for i in 0..p.items.len() {
            let r = p.row(i);
            if r.b < p.rect.t + p.head || r.t > p.rect.b {
                continue; // scrolled out
            }
            let (label, on) = (&p.items[i].0, p.items[i].1);
            if label.is_empty() {
                self.g.line(r.l + 8.0, r.cy(), r.r - 8.0, r.cy(), t.line.mix(t.text, 0.08), 1.0);
                continue;
            }
            if self.hover == Hit::PopItem(i) {
                self.g.round(r, 5.0, t.text.alpha(0.10));
            }
            let act = p.acts.get(i).copied().unwrap_or(Act::None);
            // playlists in a folder are indented under it
            let x0 = r.l + if matches!(act, Act::List(_, true)) { 16.0 } else { 0.0 };
            if let Act::Folder(k) = act {
                let open = self.sel.folders.get(k).is_some_and(|f| f.open);
                let (x, y, c) = (r.l + 14.0, r.cy(), if on { a } else { t.dim });
                let (p0, p1, p2) = if open { ((x - 4.0, y - 2.0), (x, y + 2.0), (x + 4.0, y - 2.0)) } else { ((x - 2.0, y - 4.0), (x + 2.0, y), (x - 2.0, y + 4.0)) };
                self.g.line(p0.0, p0.1, p1.0, p1.1, c, 1.5);
                self.g.line(p1.0, p1.1, p2.0, p2.1, c, 1.5);
            } else if on {
                let (x, y) = (x0 + 14.0, r.cy());
                self.g.line(x - 4.0, y, x - 1.0, y + 3.5, a, 1.8);
                self.g.line(x - 1.0, y + 3.5, x + 5.0, y - 3.5, a, 1.8);
            }
            let (main, side) = label.split_once('\t').unwrap_or((label.as_str(), ""));
            if p.kind == crate::app::PopKind::Signal {
                // "label\tvalue": a faint label column, the value after it
                self.g.text(main, Rect::new(r.l + 10.0, r.t, r.l + 104.0, r.b), 11.5, NORMAL, Align::Left, t.faint);
                self.g.text(side, Rect::new(r.l + 108.0, r.t, r.r - 10.0, r.b), 12.5, NORMAL, Align::Left, t.text);
                continue;
            }
            // "name\tcount": the count goes right, faint
            let sw = if p.kind == crate::app::PopKind::Lyrics { 170.0 } else { 60.0 };
            let bold = on || matches!(act, Act::Folder(_));
            self.g.text(main, Rect::new(x0 + 30.0, r.t, r.r - sw - 6.0, r.b), 12.5, if bold { SEMIBOLD } else { NORMAL }, Align::Left, if on { t.text } else { t.dim });
            if p.playing == Some(i) {
                self.g.icon(Icon::Play, Rect::xywh(r.r - 60.0, r.cy() - 4.5, 9.0, 9.0), a); // playing from here
            }
            self.g.text(side, Rect::new(r.r - sw, r.t, r.r - 10.0, r.b), 11.5, NORMAL, Align::Right, t.faint);
        }
        if let Some(r) = p.thumb() {
            let hot = self.hover == Hit::PopBar;
            self.g.round(r, 2.5, if hot { t.dim.alpha(0.9) } else { t.faint.alpha(0.6) });
        }
        self.g.unclip();
    }

    /// Small always-on-top player: cover, title, three buttons, a thin seekbar.
    fn mini(&mut self) {
        let t = self.theme();
        let a = self.accent;
        let full = Rect::new(0.0, 0.0, self.w, self.h);
        self.g.clear(t.bg);
        let path = self.np.path.clone();
        if let Some(b) = self.cover(&path, &path, 8) {
            self.g.image(&b, full.inset(-40.0, -40.0), 1.0, Some(Rect::new(1.0, 1.0, 7.0, 7.0)));
            self.g.fill(full, t.bg.alpha(0.78));
        }
        let c = Rect::new(0.0, 0.0, self.h, self.h);
        let px = self.cover_px(c.w());
        match self.cover(&path, &path, px) {
            Some(b) => self.g.image(&b, c, 1.0, None),
            None => self.placeholder(c, &self.np.album.clone()),
        }
        let (x0, x1) = (self.h + 18.0, self.w - 16.0);
        let np = self.np.clone();
        let title = if np.valid { np.title.as_str() } else { "Nova" };
        self.g.text(title, Rect::new(x0, 12.0, x1 - 30.0, 36.0), 15.5, BOLD, Align::Left, t.text);
        self.g.text(&np.artist, Rect::new(x0, 36.0, x1, 56.0), 12.5, SEMIBOLD, Align::Left, a);
        self.transport_small(t, a);
        let s = self.seek_rect();
        self.seek_line(s, t, a);
        let r = self.btn(Hit::ModeFull);
        if self.hover == Hit::ModeFull {
            self.g.round(r, 6.0, t.panel);
        }
        self.g.icon(Icon::Expand, r.inset(7.0, 7.0), if self.hover == Hit::ModeFull { t.text } else { t.dim });
    }

    fn transport_small(&mut self, t: Theme, a: Color) {
        for h in [Hit::Prev, Hit::Next] {
            let r = self.btn(h);
            if self.hover == h {
                self.g.circle(r.cx(), r.cy(), r.w() / 2.0, t.panel);
            }
            let icon = if h == Hit::Prev { Icon::Prev } else { Icon::Next };
            self.g.icon(icon, Rect::xywh(r.cx() - 7.0, r.cy() - 7.0, 14.0, 14.0), t.text);
        }
        let pr = self.btn(Hit::Play);
        self.g.circle(pr.cx(), pr.cy(), pr.w() / 2.0 + if self.hover == Hit::Play { 1.5 } else { 0.0 }, a);
        let ic = Color::hex(0x0B0C10);
        if self.playing && !self.paused {
            self.g.icon(Icon::Pause, Rect::xywh(pr.cx() - 8.0, pr.cy() - 8.0, 16.0, 16.0), ic);
        } else {
            self.g.icon(Icon::Play, Rect::xywh(pr.cx() - 7.0, pr.cy() - 8.0, 18.0, 16.0), ic);
        }
    }

    pub fn seek_line(&mut self, s: Rect, t: Theme, a: Color) {
        let len = self.np.length;
        let pos = self.seek_preview.unwrap_or(self.pos);
        let f = if len > 0.0 && self.playing { (pos / len).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let h = s.h().min(4.0);
        let bar = Rect::new(s.l, s.cy() - h / 2.0, s.r, s.cy() + h / 2.0);
        self.g.round(bar, h / 2.0, t.line.mix(t.text, 0.1));
        self.g.round(Rect::new(s.l, bar.t, s.l + s.w() * f, bar.b), h / 2.0, a);
        self.ab_marks(s);
    }

    /// Window background: the playing cover scaled up from 8 px (a free blur), tinted by the theme.
    fn background(&mut self, dirty: Rect) {
        let t = self.theme();
        let full = Rect::new(0.0, 0.0, self.w, self.h);
        self.g.clear(t.bg);
        if let Some(img) = self.theme_image.clone() {
            if let Some(b) = self.cover(&img, &img, 1600) {
                let (bw, bh) = self.g.bitmap_size(&b);
                // fill the window, crop the overflow (no stretching)
                let k = (self.w / bw.max(1) as f32).max(self.h / bh.max(1) as f32);
                let (sw, sh) = (self.w / k, self.h / k);
                let src = Rect::xywh((bw as f32 - sw) / 2.0, (bh as f32 - sh) / 2.0, sw, sh);
                self.g.image(&b, full, 1.0, Some(src));
                self.g.fill(full, t.bg.alpha(t.image_dim));
            }
        }
        if t.style == crate::theme::Style::Cyber {
            self.cyber_grid(full, dirty);
        }
        if !t.cover_bg || self.theme_image.is_some() {
            return;
        }
        let path = self.np.path.clone();
        // crop the outer pixel ring: edge clamping would show hard borders
        let (dst, src) = (full.inset(-self.w * 0.15, -self.h * 0.15), Some(Rect::new(1.0, 1.0, 7.0, 7.0)));
        let b = self.cover(&path, &path, 8);
        // after a track change the new cover fades in over the last one
        let k = self.fade_k().filter(|_| b.is_some());
        let prev = if k.is_some() || b.is_none() { self.fade_prev.clone() } else { String::new() };
        let old = if prev.is_empty() { None } else { self.cover(&prev, &prev, 8) };
        if let Some(o) = &old {
            self.g.image(o, dst, 1.0, src);
        }
        if let Some(b) = b.as_ref() {
            self.g.image(b, dst, if old.is_some() { k.unwrap_or(1.0) } else { 1.0 }, src);
        }
        if b.is_some() || old.is_some() {
            self.g.fill(full, t.bg.alpha(t.overlay));
        }
    }

    /// Siber style: a faint drawn grid with brighter major lines; no picture needed, sharp at any DPI.
    /// Only the lines that cross `dirty` are drawn: a hovered row costs a few lines, not the whole grid.
    fn cyber_grid(&mut self, r: Rect, dirty: Rect) {
        let a = self.accent;
        const STEP: f32 = 28.0;
        let mut i = ((dirty.l - r.l) / STEP).floor().max(0.0) as i32;
        while r.l + i as f32 * STEP < r.r.min(dirty.r) {
            let x = r.l + i as f32 * STEP;
            self.g.line(x + 0.5, dirty.t, x + 0.5, dirty.b, a.alpha(if i % 4 == 0 { 0.07 } else { 0.03 }), 1.0);
            i += 1;
        }
        let mut j = ((dirty.t - r.t) / STEP).floor().max(0.0) as i32;
        while r.t + j as f32 * STEP < r.b.min(dirty.b) {
            let y = r.t + j as f32 * STEP;
            self.g.line(dirty.l, y + 0.5, dirty.r, y + 0.5, a.alpha(if j % 4 == 0 { 0.07 } else { 0.03 }), 1.0);
            j += 1;
        }
    }

    /// One spectrum bar in the theme's look; `up`: it grows from the bottom edge of `r`.
    pub fn spec_bar(&self, r: Rect, up: bool, c: Color) {
        match self.theme.bars {
            1 => {
                let x = r.cx();
                self.g.line(x, r.t, x, r.b, c, 2.0);
            }
            2 => {
                // LED segments, counted from the base so they stay put while the bar moves
                const SEG: f32 = 4.0;
                let n = ((r.h() + 1.5) / (SEG + 1.5)).floor() as i32;
                for i in 0..n.max(1) {
                    let o = i as f32 * (SEG + 1.5);
                    let s = if up { Rect::new(r.l, r.b - o - SEG, r.r, r.b - o) } else { Rect::new(r.l, r.t + o, r.r, r.t + o + SEG) };
                    self.g.fill(s, c);
                }
            }
            3 => {
                let cap = if up { Rect::new(r.l, r.t, r.r, r.t + 3.0) } else { Rect::new(r.l, r.b - 3.0, r.r, r.b) };
                self.g.fill(r, c.alpha(c.a * 0.18));
                self.g.round(cap, 1.5, c);
            }
            _ => self.g.round(r, 2.0, c),
        }
    }

    /// Corner brackets around a rect (siber style frames for the cover).
    fn brackets(&mut self, r: Rect, c: Color) {
        let (l, w) = (14.0, 2.0);
        for (x, y, dx, dy) in [(r.l, r.t, 1.0, 1.0), (r.r, r.t, -1.0, 1.0), (r.l, r.b, 1.0, -1.0), (r.r, r.b, -1.0, -1.0)] {
            self.g.line(x, y, x + dx * l, y, c, w);
            self.g.line(x, y, x, y + dy * l, c, w);
        }
    }

    /// Soft halo: a few widening translucent shapes behind a bright one (cheap, no effects pipeline).
    pub fn glow_circle(&mut self, cx: f32, cy: f32, r: f32, c: Color, amount: f32) {
        if amount <= 0.0 {
            return;
        }
        for i in (1..=4).rev() {
            let k = i as f32;
            self.g.circle(cx, cy, r + k * 3.5, c.alpha(0.07 * amount * (5.0 - k) / 4.0));
        }
    }
    fn glow_bar(&mut self, b: Rect, c: Color, amount: f32) {
        if amount <= 0.0 || b.w() < 1.0 {
            return;
        }
        for i in (1..=3).rev() {
            let k = i as f32 * 2.5;
            self.g.round(b.inset(-k, -k), 2.0 + k, c.alpha(0.08 * amount * (4.0 - i as f32) / 3.0));
        }
    }

    fn top_bar(&mut self) {
        let t = self.theme();
        let a = self.accent;
        self.g.line(0.0, TOP - 0.5, self.w, TOP - 0.5, t.line, 1.0);
        // menu (hamburger)
        let r = self.btn(Hit::Menu);
        if self.hover == Hit::Menu {
            self.g.round(r, 8.0, t.panel);
        }
        for i in 0..3 {
            let y = r.cy() - 6.0 + i as f32 * 6.0;
            self.g.round(Rect::new(r.l + 9.0, y - 1.0, r.r - 9.0, y + 1.0), 1.0, t.text);
        }
        // view switch
        let seg = Rect::new(self.btn(Hit::ViewTab(View::Playlist)).l - 3.0, 10.0, self.btn(Hit::ViewTab(View::Visual)).r + 3.0, 48.0);
        self.g.round(seg, 11.0, t.panel);
        for (v, label) in [(View::Playlist, tr("Playlist")), (View::Library, tr("Library")), (View::Radio, tr("Radio")), (View::Visual, tr("Visuals"))] {
            let r = self.btn(Hit::ViewTab(v));
            let on = self.view == v;
            if on {
                self.g.round(r, 9.0, a.alpha(0.22));
            } else if self.hover == Hit::ViewTab(v) {
                self.g.round(r, 9.0, t.panel);
            }
            self.g.text(label, r, 13.5, if on { SEMIBOLD } else { NORMAL }, Align::Center, if on { t.text } else { t.dim });
        }
        // brand
        let brand_x = self.btn(Hit::ViewTab(View::Visual)).r + 22.0;
        let sr = self.search_rect();
        let gap = sr.l - brand_x;
        if gap > 90.0 {
            let px = self.cover_px(24.0);
            match self.cover("nova:logo", "nova:logo", px) {
                Some(b) => self.g.image(&b, Rect::xywh(brand_x - 6.0, TOP / 2.0 - 12.0, 24.0, 24.0), 1.0, None),
                None => self.g.circle(brand_x + 6.0, TOP / 2.0, 5.0, a),
            }
            // a message takes the name's place where there is no room for both
            let name = self.status.is_empty() || gap > 260.0;
            if name {
                self.g.text("Nova", Rect::new(brand_x + 18.0, 0.0, brand_x + 90.0, TOP), 15.0, BOLD, Align::Left, t.text);
            }
            if !self.status.is_empty() {
                self.g.text(&self.status.clone(), Rect::new(brand_x + if name { 80.0 } else { 24.0 }, 0.0, sr.l - 16.0, TOP), 12.0, NORMAL, Align::Left, t.dim);
            }
        }
        // search box frame (the EDIT control sits inside)
        self.g.round(sr, 10.0, t.bg.mix(t.text, if self.dark { 0.07 } else { 0.03 }));
        if !self.search.is_empty() {
            self.g.round_stroke(sr, 10.0, a.alpha(0.6), 1.2);
        }
        // magnifier
        let (mx, my) = (sr.l + 19.0, sr.cy() - 1.0);
        self.g.circle(mx, my, 6.0, t.dim);
        self.g.circle(mx, my, 4.4, t.bg.mix(t.text, if self.dark { 0.07 } else { 0.03 }));
        self.g.line(mx + 4.0, my + 4.0, mx + 8.0, my + 8.0, t.dim, 2.0);
        // theme toggle: half-filled circle
        let r = self.btn(Hit::Theme);
        if self.hover == Hit::Theme {
            self.g.round(r, 8.0, t.panel);
        }
        self.g.circle(r.cx(), r.cy(), 8.0, t.text);
        self.g.circle(r.cx() + 3.5, r.cy() - 2.5, 6.5, if self.hover == Hit::Theme { t.bg.mix(t.text, 0.05) } else { t.bg });
        // window buttons
        let zoomed = unsafe { crate::win::IsZoomed(self.hwnd) } != 0;
        for h in [Hit::WinMin, Hit::WinMax, Hit::WinClose] {
            let r = self.btn(h);
            let hot = self.hover == h;
            if hot {
                self.g.round(r, 8.0, if h == Hit::WinClose { Color::hex(0xE81123) } else { t.panel });
            }
            let c = if hot && h == Hit::WinClose { Color::hex(0xFFFFFF) } else { t.dim };
            let (x, y) = (r.cx(), r.cy());
            match h {
                Hit::WinMin => self.g.line(x - 5.5, y, x + 5.5, y, c, 1.2),
                Hit::WinMax if zoomed => {
                    self.g.round_stroke(Rect::new(x - 5.0, y - 3.0, x + 3.0, y + 5.0), 1.5, c, 1.2);
                    self.g.line(x - 3.0, y - 5.0, x + 5.0, y - 5.0, c, 1.2);
                    self.g.line(x + 5.0, y - 5.0, x + 5.0, y + 3.0, c, 1.2);
                }
                Hit::WinMax => self.g.round_stroke(Rect::new(x - 5.0, y - 5.0, x + 5.0, y + 5.0), 1.5, c, 1.2),
                _ => {
                    self.g.line(x - 5.0, y - 5.0, x + 5.0, y + 5.0, c, 1.2);
                    self.g.line(x + 5.0, y - 5.0, x - 5.0, y + 5.0, c, 1.2);
                }
            }
        }
    }

    fn side_panel(&mut self, dirty: Rect) {
        let t = self.theme();
        let s = self.side();
        self.g.line(s.r - 0.5, s.t, s.r - 0.5, s.b, t.line, 1.0);
        let c = self.cover_rect();
        if dirty.intersects(&c) || dirty.intersects(&self.info_rect()) {
            // shadow + cover
            self.g.round(c.inset(-2.0, -2.0), 10.0, Color::hex(0).alpha(if self.dark { 0.35 } else { 0.12 }));
            let px = self.cover_px(c.w());
            let path = self.np.path.clone();
            match self.cover(&path, &path, px) {
                Some(b) => self.g.image(&b, c, 1.0, None),
                None => self.placeholder(c, &self.np.album.clone()),
            }
            match t.style {
                crate::theme::Style::Cyber => self.brackets(c.inset(-8.0, -8.0), self.accent),
                crate::theme::Style::Glass => self.g.round_stroke(c.inset(-0.5, -0.5), 2.0, t.text.alpha(0.16), 1.0),
                _ => {}
            }
            let i = self.info_rect();
            if self.np.valid {
                let np = self.np.clone();
                self.g.text(&np.title, Rect::new(i.l, i.t, i.r, i.t + 30.0), 21.0, BOLD, Align::Center, t.text);
                match self.bio_chip() {
                    Some(c) => {
                        // the artist line leaves room for the button on both sides, so it stays centred
                        self.g.text(&np.artist, Rect::new(i.l + 30.0, i.t + 30.0, i.r - 30.0, i.t + 54.0), 15.0, SEMIBOLD, Align::Center, self.accent);
                        let (on, hot) = (self.bio.is_some(), self.hover == Hit::NpArtist);
                        // the same shape in every state, only the colours change
                        self.g.round(c, 6.0, if on { self.accent.alpha(if hot { 0.34 } else { 0.24 }) } else if hot { t.panel.mix(t.text, 0.10) } else { t.panel });
                        let ink = if on { self.accent } else if hot { t.text } else { t.dim };
                        // a person: head and shoulders
                        self.g.circle(c.cx(), c.cy() - 3.2, 2.9, ink);
                        let arc = |k: i32| std::f32::consts::PI * k as f32 / 12.0;
                        let body: Vec<(f32, f32)> = (0..=12).map(|k| (c.cx() + 5.6 * arc(k).cos(), c.cy() + 6.4 - 5.0 * arc(k).sin())).collect();
                        self.g.poly(&body, ink);
                    }
                    None => self.g.text(&np.artist, Rect::new(i.l, i.t + 30.0, i.r, i.t + 54.0), 15.0, SEMIBOLD, Align::Center, self.accent),
                }
                let mut alb = np.album.clone();
                if !np.year.is_empty() {
                    alb = format!("{alb}  ·  {}", np.year);
                }
                self.g.text(&alb, Rect::new(i.l, i.t + 54.0, i.r, i.t + 76.0), 13.0, NORMAL, Align::Center, t.dim);
                if np.tech.is_empty() {
                    self.sig_btn = Rect::default();
                } else {
                    // format line and the signal path icon after it, centred together
                    self.g.text(&np.tech, Rect::new(i.l, i.t + 76.0, i.r - 24.0, i.t + 96.0), 11.5, NORMAL, Align::Center, t.faint);
                    let tw = self.g.measure(&np.tech, 11.5, NORMAL, i.w(), false).0;
                    let b = Rect::xywh((i.cx() - 12.0 + tw / 2.0 + 6.0).min(i.r - 18.0), i.t + 79.0, 18.0, 14.0);
                    self.sig_btn = b;
                    let open = self.pop.as_ref().is_some_and(|p| p.kind == crate::app::PopKind::Signal);
                    let c = if open || self.hover == Hit::Signal { t.text } else { t.faint };
                    // three stages joined by a line: source, processing, output
                    self.g.line(b.l + 2.0, b.cy(), b.r - 2.0, b.cy(), c, 1.2);
                    for k in 0..3 {
                        self.g.circle(b.l + 2.0 + k as f32 * 7.0, b.cy(), 2.0, c);
                    }
                }
                if let Some(sr) = self.np_stars() {
                    let preview = if let Hit::NpRate(n) = self.hover { Some(n) } else { None };
                    self.draw_stars(sr, np.rating, preview, t.dim);
                }
            } else {
                self.g.text(tr("Nothing playing yet"), Rect::new(i.l, i.t, i.r, i.t + 30.0), 17.0, SEMIBOLD, Align::Center, t.dim);
                self.g.text(tr("Double-click a track or press ▶"), Rect::new(i.l, i.t + 30.0, i.r, i.t + 52.0), 13.0, NORMAL, Align::Center, t.faint);
            }
        }
        let lr = self.lyrics_rect();
        if dirty.intersects(&lr) && !self.bio_view(lr) {
            self.lyrics_view(lr, dirty);
        }
    }

    /// Cover placeholder: theme panel with the album initial.
    pub fn placeholder(&mut self, r: Rect, name: &str) {
        let t = self.theme();
        self.g.fill(r, t.bg.mix(self.accent, 0.18));
        let px = self.cover_px(r.w());
        if let Some(b) = self.cover("nova:nocover", "nova:nocover", px) {
            self.g.image(&b, r, 1.0, None);
            return;
        }
        let ch: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "♪".into());
        self.g.text(&ch, r, r.h() * 0.42, BOLD, Align::Center, self.accent.alpha(0.55));
    }

    fn lyrics_view(&mut self, r: Rect, dirty: Rect) {
        let t = self.theme();
        if r.h() < 40.0 {
            return;
        }
        self.g.round(r, 12.0, t.panel);
        let inner = r.inset(14.0, 10.0);
        if self.lyrics.lines.is_empty() {
            let msg = if self.np.valid { tr("No lyrics found") } else { tr("Lyrics will appear here") };
            self.g.text(msg, inner, 13.0, NORMAL, Align::Center, t.faint);
            return;
        }
        self.g.clip(inner);
        if let Some(rows) = self.lyric_rows() {
            let cur = self.lyrics.current;
            for i in rows.first()..self.lyrics.lines.len() {
                let row = rows.row(i);
                if row.t > inner.b {
                    break;
                }
                if !dirty.intersects(&row) {
                    continue; // a word change repaints one row
                }
                let hot = self.hover == Hit::Lyric(i);
                if hot {
                    self.g.round(row, 6.0, t.text.alpha(0.07));
                }
                let is_cur = Some(i) == cur;
                let dist = ((row.cy() - inner.cy()).abs() / LYRIC_H / 6.0).min(1.0);
                let col = if is_cur || hot { t.text } else { t.dim.alpha(1.0 - dist * 0.75) };
                let line = self.lyrics.lines[i].1.clone();
                let (row, below) = rows.parts(i);
                if let (Some(r), Some(text)) = (below, self.lyric_trans(i).map(String::from)) {
                    self.g.text(&text, r, 12.0, NORMAL, Align::Center, if is_cur { t.dim } else { col.fade(0.7) });
                }
                if is_cur && self.lyrics.words.get(i).is_some_and(|w| !w.is_empty()) {
                    self.g.text_split(&line, self.lyrics.sung, row, 16.0, BOLD, Align::Center, t.text.mix(self.accent, 0.6), t.text.alpha(0.4));
                    continue;
                }
                let text = if line.is_empty() { "♪".to_string() } else { line };
                self.g.text(&text, row, if is_cur { 16.0 } else { 14.0 }, if is_cur { BOLD } else { NORMAL }, Align::Center, if is_cur { col.mix(self.accent, 0.25) } else { col });
            }
        } else {
            // measured once per track and box width, not on every repaint
            let th = match self.lyrics.height {
                Some((w, th)) if w == inner.w() => th,
                _ => {
                    let th = self.g.measure(&self.lyrics.text, 13.5, NORMAL, inner.w(), true).1;
                    self.lyrics.height = Some((inner.w(), th));
                    th
                }
            };
            // longer than the box: scrolls through it over the song, or where the wheel put it
            let off = self.lyrics_offset(th, inner.h());
            let r = Rect::new(inner.l, inner.t - off, inner.r, inner.t - off + th.max(inner.h()));
            self.g.para(&self.lyrics.text, r, 13.5, NORMAL, Align::Center, t.dim);
        }
        self.g.unclip();
    }

    pub(crate) fn header_row(&mut self) {
        let t = self.theme();
        let m = self.main();
        let a = self.accent;
        // one selector with the current playlist's full name; the others are in its drop-down list
        self.pl.tabs.iter_mut().for_each(|t| t.1 = Rect::default());
        let cur = self.pl.playlist;
        let Some(name) = self.pl.tabs.get(cur).map(|t| t.0.clone()) else { return };
        let name = if self.queue.open { tr("Queue").to_string() } else { name };
        let max_w = (m.r - 280.0 - m.l - 16.0).max(160.0);
        let w = (self.g.measure(&name, 14.0, SEMIBOLD, 2000.0, false).0 + 62.0).clamp(160.0, max_w);
        let r = Rect::xywh(m.l + 16.0, m.t + 9.0, w, 32.0);
        self.pl.tabs[cur].1 = r;
        let open = self.pop.as_ref().is_some_and(|p| p.kind == crate::app::PopKind::Playlists);
        self.g.round(r, 7.0, if open { a.alpha(0.2) } else if self.hover == Hit::PlTab(cur) { t.panel.mix(t.text, 0.06) } else { t.panel });
        for k in 0..3 {
            let y = r.cy() - 5.0 + k as f32 * 5.0;
            self.g.line(r.l + 12.0, y, r.l + 24.0, y, if open { a } else { t.dim }, 1.5);
        }
        self.g.text(&name, Rect::new(r.l + 34.0, r.t, r.r - 26.0, r.b), 14.0, SEMIBOLD, Align::Left, t.text);
        if self.pl.auto.get(cur) == Some(&true) {
            // autoplaylist: a spark in the corner of the list icon
            self.g.text("✦", Rect::xywh(r.l + 19.0, r.t + 1.0, 14.0, 14.0), 10.0, NORMAL, Align::Center, a);
        }
        let (vx, vy) = (r.r - 16.0, r.cy() + if open { 2.0 } else { -2.0 });
        let d = if open { -4.0 } else { 4.0 };
        self.g.line(vx - 5.0, vy, vx, vy + d, t.dim, 1.5);
        self.g.line(vx, vy + d, vx + 5.0, vy, t.dim, 1.5);
        let nr = self.new_tab_rect();
        if self.hover == Hit::NewPl {
            self.g.round(nr, 9.0, t.panel);
        }
        self.g.text("+", nr, 18.0, NORMAL, Align::Center, t.dim);
        if self.queue.open {
            return; // the queue view puts its own button on the right
        }
        // track count on the right
        let n = self.pl.rows.len();
        let total: f64 = self.pl.rows.iter().map(|r| r.secs).sum();
        let info = if n > 0 { format!("{} · {}", tr("{n} tracks").replace("{n}", &n.to_string()), fmt_time(total)) } else { String::new() };
        self.g.text(&info, Rect::new(m.r - 220.0, m.t + 10.0, m.r - 20.0, m.t + 40.0), 12.0, NORMAL, Align::Right, t.faint);
    }

    fn playlist(&mut self, dirty: Rect) {
        let t = self.theme();
        let a = self.accent;
        if self.queue.open {
            return self.queue_paint(dirty);
        }
        self.header_row();
        if self.col_head() {
            self.col_head_paint();
        }
        let l = self.list();
        if self.pl.rows.is_empty() {
            let msg = if self.search.is_empty() { tr("This playlist is empty — drag files or folders here or add them from the ☰ menu") } else { tr("No tracks match the search") };
            self.g.text(msg, l, 14.0, NORMAL, Align::Center, t.faint);
            self.scrollbar_view();
            return;
        }
        self.g.clip(Rect::new(l.l - 4.0, l.t, l.r, l.b));
        let top = self.pl.scroll;
        let first = self.pl.lines.partition_point(|ln| ln.y + ln.h <= top);
        let hover_line = if let Hit::Line(i) | Hit::Rate(i, _) = self.hover { Some(i) } else { None };
        for li in first..self.pl.lines.len() {
            let ln = &self.pl.lines[li];
            let y = l.t + ln.y - top;
            if y > l.b {
                break;
            }
            let r = Rect::new(l.l, y, l.r, y + ln.h);
            if !r.intersects(&dirty) {
                continue;
            }
            match ln.kind {
                LineKind::Header(gi) => self.group_header(gi, r, hover_line == Some(li)),
                LineKind::Disc(ri) => {
                    let text = tr("Disc {n}").replace("{n}", &self.pl.rows[ri].disc.to_string());
                    if hover_line == Some(li) {
                        self.g.round(r.inset(4.0, 1.0), 7.0, t.panel);
                    }
                    let w = self.g.measure(&text, 12.0, SEMIBOLD, 300.0, false).0;
                    self.g.text(&text, Rect::new(r.l + 56.0, r.t, r.r - 14.0, r.b), 12.0, SEMIBOLD, Align::Left, t.dim);
                    self.g.line(r.l + 68.0 + w, r.cy(), r.r - 14.0, r.cy(), t.line, 1.0);
                }
                LineKind::Row(ri) => {
                    let row = &self.pl.rows[ri];
                    let playing = self.pl.playing_row == Some(ri);
                    let bg = if row.selected {
                        Some(a.alpha(0.20))
                    } else if hover_line == Some(li) {
                        Some(t.panel)
                    } else {
                        None
                    };
                    if let Some(bg) = bg {
                        self.g.round(r.inset(4.0, 1.0), 7.0, bg);
                    }
                    let col = if playing { a } else { t.text };
                    // position in the playback queue; the core is only asked while there is a queue
                    let queued = if self.pl.queue_n > 0 { self.pls.as_ref().and_then(|p| p.queue_find(&row.handle, self.pl.playlist, row.index)) } else { None };
                    let (track, title, artist, length, aa) = (row.track.clone(), row.title.clone(), row.artist.clone(), row.length.clone(), row.album_artist.clone());
                    // with columns the star cell is only kept where ratings can be set: columns use its place otherwise
                    let stars = self.row_stars(r, if self.cols.is_empty() { row.rating } else { 0 }).map(|s| (s, row.rating));
                    let extra = if self.cols.is_empty() { Vec::new() } else { row.extra.clone() };
                    if playing {
                        let icon = if self.paused { Icon::Pause } else { Icon::Play };
                        self.g.icon(icon, Rect::xywh(r.l + 18.0, r.cy() - 6.0, 12.0, 12.0), a);
                    } else {
                        self.g.text(&track, Rect::new(r.l + 8.0, r.t, r.l + 44.0, r.b), 12.0, NORMAL, Align::Right, t.faint);
                    }
                    let show_artist = !artist.is_empty() && artist != aa;
                    let mut right = r.r - 70.0;
                    if let Some((s, rating)) = stars {
                        let preview = match self.hover {
                            Hit::Rate(i, n) if i == li => Some(n),
                            _ => None,
                        };
                        // an unrated row only shows where to click while the mouse is on it
                        if rating > 0 || hover_line == Some(li) {
                            self.draw_stars(s, rating, preview, t.dim);
                        }
                        right = s.l - 8.0;
                    }
                    if !extra.is_empty() {
                        let cells = self.col_cells(r);
                        for (v, (cl, cr)) in extra.iter().zip(cells).filter_map(|(v, c)| c.map(|c| (v, c))) {
                            // a dash where the track has no such tag: the column stays readable as a column
                            let (v, c) = if v.is_empty() { ("–", t.faint) } else { (v.as_str(), t.dim) };
                            self.g.text(v, Rect::new(cl + 4.0, r.t, cr - 4.0, r.b), 12.5, NORMAL, Align::Left, c);
                        }
                        right = cells.iter().flatten().next().map_or(right, |c| c.0 - 4.0);
                    }
                    if let Some(q) = queued {
                        let b = Rect::xywh(right - 30.0, r.cy() - 9.0, 26.0, 18.0);
                        self.g.round(b, 9.0, a.alpha(0.28));
                        self.g.text(&(q + 1).to_string(), b, 11.0, SEMIBOLD, Align::Center, t.text);
                        right -= 36.0;
                    }
                    let title_r = if show_artist { r.l + 56.0 + (right - r.l - 56.0) * 0.6 } else { right };
                    self.g.text(&title, Rect::new(r.l + 56.0, r.t, title_r - 12.0, r.b), 13.5, if playing { SEMIBOLD } else { NORMAL }, Align::Left, col);
                    if show_artist {
                        self.g.text(&artist, Rect::new(title_r, r.t, right - 8.0, r.b), 13.0, NORMAL, Align::Left, t.dim);
                    }
                    self.g.text(&length, Rect::new(r.r - 70.0, r.t, r.r - 14.0, r.b), 12.5, NORMAL, Align::Right, t.dim);
                }
            }
        }
        if let Some(dr) = self.pl.drop_row {
            // reorder drag: the selection lands on this line
            let y = match self.line_of_row(dr).and_then(|i| self.pl.lines.get(i)) {
                Some(ln) => ln.y,
                None => self.pl.lines.last().map_or(0.0, |ln| ln.y + ln.h),
            };
            let y = l.t + y - top;
            self.g.line(l.l + 8.0, y, l.r - 8.0, y, a, 2.0);
            self.g.circle(l.l + 8.0, y, 3.0, a);
        }
        self.g.unclip();
        self.scrollbar_view();
    }

    fn group_header(&mut self, gi: usize, r: Rect, hover: bool) {
        let t = self.theme();
        let g = &self.pl.groups[gi];
        let row = &self.pl.rows[g.first];
        let (album, aa, year, path, count, secs) = (row.album.clone(), row.album_artist.clone(), row.year.clone(), row.path.clone(), g.count, g.secs);
        let playing_here = self.pl.playing_row.is_some_and(|p| p >= g.first && p < g.first + g.count);
        if hover {
            self.g.round(r.inset(4.0, 2.0), 10.0, t.panel);
        }
        let c = Rect::xywh(r.l + 10.0, r.t + 10.0, HEADER_H - 20.0, HEADER_H - 20.0);
        let key = std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let px = self.cover_px(c.w());
        match self.cover(&key, &path, px) {
            Some(b) => self.g.image(&b, c, 1.0, None),
            None => self.placeholder(c, &album),
        }
        let x = c.r + 14.0;
        let title = if album.is_empty() { tr("(no album)").to_string() } else { album };
        self.g.text(&title, Rect::new(x, r.t + 12.0, r.r - 16.0, r.t + 36.0), 16.0, BOLD, Align::Left, if playing_here { self.accent } else { t.text });
        let mut meta = aa;
        if !year.is_empty() {
            meta = format!("{meta}  ·  {year}");
        }
        meta = format!("{meta}  ·  {}  ·  {}", tr("{n} tracks").replace("{n}", &count.to_string()), fmt_time(secs));
        self.g.text(&meta, Rect::new(x, r.t + 36.0, r.r - 16.0, r.t + 58.0), 12.5, NORMAL, Align::Left, t.dim);
        self.g.line(x, r.b - 4.0, r.r - 14.0, r.b - 4.0, t.line, 1.0);
    }

    pub(crate) fn scrollbar_view(&mut self) {
        let t = self.theme();
        let ch = self.content_h();
        let lh = self.list().h();
        if ch <= lh {
            return;
        }
        let sb = self.scrollbar();
        let (thumb_h, track) = self.thumb_metrics();
        let y = sb.t + (track - thumb_h) * (self.scroll() / (ch - lh));
        let hot = self.hover == Hit::Scrollbar;
        self.g.round(Rect::new(sb.l, y, sb.r, y + thumb_h), 3.0, if hot { t.dim.alpha(0.8) } else { t.faint.alpha(0.5) });
    }

    fn library(&mut self, dirty: Rect) {
        if let Some(ai) = self.lib.open {
            self.album_page(ai);
            return;
        }
        let t = self.theme();
        let l = self.list();
        let n = self.lib.visible.len();
        self.lib_header();
        if self.lib.albums.is_empty() {
            self.g.text(tr("Your library looks empty"), Rect::new(l.l, l.cy() - 40.0, l.r, l.cy()), 17.0, SEMIBOLD, Align::Center, t.dim);
            self.g.text(tr("Add your music folders and albums show up here as a grid"), Rect::new(l.l, l.cy() - 6.0, l.r, l.cy() + 16.0), 13.0, NORMAL, Align::Center, t.faint);
            let b = self.lib_setup_rect();
            self.g.round(b, 10.0, self.accent.alpha(if self.hover == Hit::LibSetup { 0.35 } else { 0.22 }));
            self.g.text(tr("Add folder…"), b, 14.0, SEMIBOLD, Align::Center, t.text);
            return;
        }
        if self.lib_group_list() {
            self.lib_groups_view(dirty);
            self.scrollbar_view();
            return;
        }
        if n == 0 {
            self.g.text(tr("No albums match the search"), l, 14.0, NORMAL, Align::Center, t.faint);
            return;
        }
        self.g.clip(l);
        let cols = self.lib_cols();
        let (tile, _, _) = self.lib_geom();
        let list_mode = self.lib_mode == 2;
        let row_h = self.lib_row_h();
        let first = ((self.lib.scroll / row_h) as usize) * cols;
        let last = (first + cols * ((l.h() / row_h) as usize + 2)).min(n);
        let px = self.cover_px(tile);
        for vi in first..last {
            let r = self.tile_rect(vi);
            if !r.intersects(&dirty) {
                continue;
            }
            let ai = self.lib.visible[vi];
            let (title, artist, year, path, count) = {
                let a = &self.lib.albums[ai];
                (a.title.clone(), a.artist.clone(), a.year.clone(), a.path.clone(), a.tracks.len())
            };
            let c = Rect::xywh(r.l, r.t, tile, tile);
            let key = std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let hover = self.hover == Hit::Album(vi);
            if self.lib.sel == Some(vi) {
                self.g.round(r.inset(-8.0, if list_mode { -4.0 } else { -8.0 }), 8.0, self.accent.alpha(0.20));
            } else if list_mode && hover {
                self.g.round(r.inset(-8.0, -4.0), 8.0, t.panel);
            }
            self.g.round(c.inset(-2.0, -2.0), if list_mode { 5.0 } else { 8.0 }, Color::hex(0).alpha(if self.dark { 0.3 } else { 0.1 }));
            match self.cover(&key, &path, px) {
                Some(b) => self.g.image(&b, c, 1.0, None),
                None => self.placeholder(c, &title),
            }
            if hover {
                self.g.fill(c, Color::hex(0).alpha(0.35));
                let rad = (tile * 0.14).clamp(10.0, 24.0);
                self.g.circle(c.cx(), c.cy(), rad, self.accent);
                let s = rad / 24.0;
                self.g.icon(Icon::Play, Rect::xywh(c.cx() - 10.0 * s, c.cy() - 10.0 * s, 22.0 * s, 20.0 * s), Color::hex(0xFFFFFF));
            }
            let sub = if year.is_empty() { artist } else { format!("{artist} · {year}") };
            if list_mode {
                let n = tr("{n} tracks").replace("{n}", &count.to_string());
                self.g.text(&n, Rect::new(r.r - 120.0, c.t, r.r, c.b), 12.0, NORMAL, Align::Right, t.faint);
                self.g.text(&title, Rect::new(c.r + 14.0, c.t + 3.0, r.r - 130.0, c.t + 23.0), 13.5, SEMIBOLD, Align::Left, t.text);
                self.g.text(&sub, Rect::new(c.r + 14.0, c.t + 23.0, r.r - 130.0, c.t + 42.0), 12.0, NORMAL, Align::Left, t.dim);
            } else {
                let big = tile > 150.0;
                self.g.text(&title, Rect::new(r.l, c.b + 6.0, r.r, c.b + 26.0), if big { 13.5 } else { 12.5 }, SEMIBOLD, Align::Left, t.text);
                self.g.text(&sub, Rect::new(r.l, c.b + 24.0, r.r, c.b + 42.0), if big { 12.0 } else { 11.0 }, NORMAL, Align::Left, t.dim);
            }
        }
        self.g.unclip();
        self.scrollbar_view();
    }

    /// The album page: back button, cover, details, Play, then the tracks (double-click plays from that track).
    fn album_page(&mut self, ai: usize) {
        let t = self.theme();
        let a = self.accent;
        let l = self.list();
        let Some(al) = self.lib.albums.get(ai) else { return };
        let (title, artist, year, path, n) = (al.title.clone(), al.artist.clone(), al.year.clone(), al.path.clone(), al.tracks.len());
        self.lib_header();
        self.g.clip(l);
        let cr = self.album_cover_rect();
        let key = std::path::Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let px = self.cover_px(cr.w());
        match self.cover(&key, &path, px) {
            Some(bm) => self.g.image(&bm, cr, 1.0, None),
            None => self.placeholder(cr, &title),
        }
        let x = cr.r + 22.0;
        self.g.text(&title, Rect::new(x, cr.t + 10.0, l.r - 24.0, cr.t + 44.0), 22.0, BOLD, Align::Left, t.text);
        let count = tr("{n} tracks").replace("{n}", &n.to_string());
        let meta = [artist.as_str(), year.as_str(), count.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ");
        self.g.text(&meta, Rect::new(x, cr.t + 46.0, l.r - 24.0, cr.t + 70.0), 13.5, NORMAL, Align::Left, t.dim);
        let pr = self.album_play_rect();
        self.g.round(pr, 8.0, if self.hover == Hit::AlbumPlay { a.mix(t.text, 0.15) } else { a });
        let ink = Color::hex(0x0B0C10);
        self.g.icon(Icon::Play, Rect::xywh(pr.l + 18.0, pr.cy() - 7.0, 15.0, 14.0), ink);
        self.g.text(tr("Play"), Rect::new(pr.l + 40.0, pr.t, pr.r - 10.0, pr.b), 13.5, SEMIBOLD, Align::Left, ink);
        for i in 0..self.lib.rows.len() {
            let r = self.album_row_rect(i);
            if r.b < l.t || r.t > l.b {
                continue;
            }
            let (num, name, len, p) = self.lib.rows[i].clone();
            let now = self.playing && p == self.np.path;
            if self.lib.sel == Some(i) {
                self.g.round(r, 6.0, a.alpha(0.20));
            } else if self.hover == Hit::AlbumTrack(i) {
                self.g.round(r, 6.0, t.panel);
            }
            let ink = if now { a } else { t.text };
            if now {
                self.g.icon(Icon::Play, Rect::xywh(r.l + 22.0, r.cy() - 5.0, 10.0, 10.0), a);
            } else {
                self.g.text(&num, Rect::new(r.l + 4.0, r.t, r.l + 34.0, r.b), 12.0, NORMAL, Align::Right, t.faint);
            }
            let mut end = r.r - 80.0;
            let (name, more) = name.split_once('\u{1}').unwrap_or((&name, "")); // a duplicate: its format and folder in a second column
            if !more.is_empty() {
                let x = r.l + 48.0 + (end - r.l - 48.0) * 0.4;
                self.g.text(more, Rect::new(x, r.t, end, r.b), 12.0, NORMAL, Align::Left, t.dim);
                end = x - 12.0;
            }
            self.g.text(name, Rect::new(r.l + 48.0, r.t, end, r.b), 13.5, if now { SEMIBOLD } else { NORMAL }, Align::Left, ink);
            self.g.text(&len, Rect::new(r.r - 80.0, r.t, r.r - 8.0, r.b), 12.5, NORMAL, Align::Right, t.dim);
        }
        self.g.unclip();
        self.scrollbar_view();
    }

    fn bottom_bar(&mut self) {
        let t = self.theme();
        let a = self.accent;
        let b = self.bottom();
        self.g.fill(b, t.bg.alpha(0.35));
        if t.style == crate::theme::Style::Glass {
            self.g.fill(b, t.text.alpha(0.035));
            self.g.line(0.0, b.t + 0.5, self.w, b.t + 0.5, t.text.alpha(0.14), 1.0);
        } else {
            self.g.line(0.0, b.t + 0.5, self.w, b.t + 0.5, if t.style == crate::theme::Style::Cyber { a.alpha(0.35) } else { t.line }, 1.0);
        }
        // spectrum
        let sr = self.spectrum_rect();
        let n = self.bars.len();
        let bw = sr.w() / n as f32;
        if self.show_spectrum && self.playing {
            for (i, v) in self.bars.iter().enumerate() {
                let h = (v * sr.h()).max(2.0);
                let x = sr.l + i as f32 * bw;
                let col = a.mix(t.text, 0.15 * (1.0 - v)).alpha(0.35 + 0.65 * v);
                self.spec_bar(Rect::new(x + 1.0, sr.b - h, x + bw - 1.5, sr.b), true, col);
            }
        } else if self.hover == Hit::Spectrum {
            self.g.text(tr("Show spectrum"), sr, 12.0, NORMAL, Align::Center, t.faint);
        }
        // transport
        for h in [Hit::Prev, Hit::Next, Hit::Stop] {
            let r = self.btn(h);
            if self.hover == h {
                self.g.circle(r.cx(), r.cy(), r.w() / 2.0 + 2.0, t.panel);
            }
            let icon = match h {
                Hit::Prev => Icon::Prev,
                Hit::Next => Icon::Next,
                _ => Icon::Stop,
            };
            let s = if h == Hit::Stop { 12.0 } else { 16.0 };
            self.g.icon(icon, Rect::xywh(r.cx() - s / 2.0, r.cy() - s / 2.0, s, s), t.text);
        }
        let pr = self.btn(Hit::Play);
        let hot = self.hover == Hit::Play;
        self.glow_circle(pr.cx(), pr.cy(), pr.w() / 2.0, a, t.glow);
        self.g.circle(pr.cx(), pr.cy(), pr.w() / 2.0 + if hot { 2.0 } else { 0.0 }, a);
        let showing_pause = self.playing && !self.paused;
        let ic = Color::hex(0x0B0C10);
        if showing_pause {
            self.g.icon(Icon::Pause, Rect::xywh(pr.cx() - 9.0, pr.cy() - 9.0, 18.0, 18.0), ic);
        } else {
            self.g.icon(Icon::Play, Rect::xywh(pr.cx() - 8.0, pr.cy() - 9.0, 20.0, 18.0), ic);
        }
        // playback order chip
        let or = self.btn(Hit::Order);
        self.g.round(or, 9.0, if self.hover == Hit::Order { t.panel.mix(t.text, 0.08) } else { t.panel });
        let name = self.order_name.clone();
        self.g.text(&order_label(&name), or.inset(3.0, 0.0), 12.0, SEMIBOLD, Align::Center, if name == "Default" { t.dim } else { a });
        if let Some(left) = self.sleep_label() {
            self.g.text(&left, Rect::new(or.l - 20.0, or.t - 18.0, or.r + 20.0, or.t - 3.0), 10.5, NORMAL, Align::Center, t.dim.mix(a, 0.4));
        }
        // equalizer (three sliders) and output device (speaker)
        for h in [Hit::Eq, Hit::Device] {
            let r = self.btn(h);
            let open = self.pop.as_ref().is_some_and(|p| h == Hit::Device && p.kind == crate::app::PopKind::Device);
            let c = if open { a } else if self.hover == h { t.text } else { t.dim };
            let (cx, cy) = (r.cx(), r.cy());
            if h == Hit::Eq {
                for (k, knob) in [(-6.0f32, 3.0f32), (0.0, -4.0), (6.0, 1.0)] {
                    self.g.line(cx + k, cy - 7.0, cx + k, cy + 7.0, c.alpha(0.55), 1.4);
                    self.g.round(Rect::new(cx + k - 2.5, cy + knob - 1.6, cx + k + 2.5, cy + knob + 1.6), 1.0, c);
                }
            } else {
                self.g.round_stroke(Rect::new(cx - 6.0, cy - 8.0, cx + 6.0, cy + 8.0), 2.0, c, 1.4);
                self.g.circle(cx, cy + 2.5, 2.8, c);
                self.g.circle(cx, cy - 4.5, 1.2, c);
            }
        }
        // volume
        let mr = self.btn(Hit::Mute);
        let muted = self.vol_db <= -99.0;
        let vc = if self.hover == Hit::Mute { t.text } else { t.dim };
        self.g.poly(&[(mr.l + 5.0, mr.cy() - 4.0), (mr.l + 10.0, mr.cy() - 4.0), (mr.l + 16.0, mr.cy() - 9.0), (mr.l + 16.0, mr.cy() + 9.0), (mr.l + 10.0, mr.cy() + 4.0), (mr.l + 5.0, mr.cy() + 4.0)], vc);
        if muted {
            self.g.line(mr.l + 19.0, mr.cy() - 4.0, mr.l + 26.0, mr.cy() + 4.0, vc, 1.6);
            self.g.line(mr.l + 26.0, mr.cy() - 4.0, mr.l + 19.0, mr.cy() + 4.0, vc, 1.6);
        } else {
            self.g.line(mr.l + 20.0, mr.cy() - 4.0, mr.l + 20.0, mr.cy() + 4.0, vc, 1.6);
            self.g.line(mr.l + 24.0, mr.cy() - 7.0, mr.l + 24.0, mr.cy() + 7.0, vc, 1.6);
        }
        let vr = self.btn(Hit::Volume);
        let vt = if muted { 0.0 } else { 10f32.powf(self.vol_db / 40.0) };
        let track = Rect::new(vr.l, vr.cy() - 2.0, vr.r, vr.cy() + 2.0);
        self.g.round(track, 2.0, t.line.mix(t.text, 0.1));
        self.g.round(Rect::new(vr.l, track.t, vr.l + vr.w() * vt, track.b), 2.0, a);
        if self.hover == Hit::Volume {
            self.g.circle(vr.l + vr.w() * vt, vr.cy(), 6.0, t.text);
            let db = if muted { tr("Muted").to_string() } else { format!("{:.1} dB", self.vol_db) };
            self.g.text(&db, Rect::new(vr.l, vr.t - 22.0, vr.r, vr.t - 4.0), 11.0, NORMAL, Align::Center, t.dim);
        }
        // seekbar
        let s = self.seek_rect();
        let len = self.np.length;
        let pos = self.seek_preview.unwrap_or(self.pos);
        let f = if len > 0.0 && self.playing { (pos / len).clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.ab_marks(s);
        if !self.wave_draw(s, f) {
            let bar = Rect::new(s.l, s.cy() - 2.0, s.r, s.cy() + 2.0);
            self.g.round(bar, 2.0, t.line.mix(t.text, 0.1));
            self.glow_bar(Rect::new(s.l, bar.t, s.l + s.w() * f, bar.b), a, t.glow);
            self.g.round(Rect::new(s.l, bar.t, s.l + s.w() * f, bar.b), 2.0, a);
        }
        if self.hover == Hit::Seek || self.seek_preview.is_some() {
            self.g.circle(s.l + s.w() * f, s.cy(), 6.5, t.text);
        }
        let (lt, rt) = if self.playing { (fmt_time(pos), fmt_time(len)) } else { ("0:00".into(), "0:00".into()) };
        self.g.text(&lt, Rect::new(s.l - 56.0, s.t - 6.0, s.l - 10.0, s.b + 6.0), 11.5, NORMAL, Align::Right, t.dim);
        // a click switches between remaining time and track length
        let rem = if self.playing && len > 0.0 && self.time_left { format!("-{}", fmt_time(len - pos)) } else { rt };
        self.g.text(&rem, self.time_rect(), 11.5, NORMAL, Align::Left, if self.hover == Hit::Time { t.text } else { t.dim });
    }
}

/// Short names for foobar2000's built-in playback orders, in the UI language.
fn order_label(name: &str) -> String {
    let en = match name {
        "Default" => "In order",
        "Repeat (playlist)" => "Repeat playlist",
        "Repeat (track)" => "Repeat track",
        "Shuffle (tracks)" => "Shuffle tracks",
        "Shuffle (albums)" => "Shuffle albums",
        "Shuffle (folders)" => "Shuffle folders",
        other => other,
    };
    tr(en).to_string()
}
pub fn order_label_pub(name: &str) -> String {
    order_label(name)
}
