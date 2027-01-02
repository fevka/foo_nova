//! Queue view: the playback queue as a list in place of the playlist (opened from the playlist selector).
//! Rows are read from the core when the view opens and on every playback_queue_callback, never while idle.
//! shortcut: no requester column, the core's queue item carries none; add it when !sr stores who asked.

use crate::app::{App, Hit, View, ROW_H};
use crate::draw::{NORMAL, SEMIBOLD};
use crate::fb::{self, Bits, BitsKind, PfcStr};
use crate::gfx::{Align, Rect};
use crate::lang::tr;

pub struct QRow {
    pub title: String,
    pub artist: String,
    pub length: String,
}

#[derive(Default)]
pub struct QueueView {
    pub open: bool,
    pub rows: Vec<QRow>,
    /// The focused row: Del, Enter and Alt+Up/Down act on it.
    pub sel: usize,
    pub scroll: f32,
    /// Reorder drag: the dragged row goes before this row.
    pub drop: Option<usize>,
}

/// Order that moves item `from` so that it sits before the item now at `to` (`to == n`: the end);
/// `order[i]` is the old index of the item that ends up at i.
pub fn move_order(n: usize, from: usize, to: usize) -> Vec<usize> {
    let mut o: Vec<usize> = (0..n).filter(|&i| i != from).collect();
    if from < n {
        let at = if to > from { to - 1 } else { to };
        o.insert(at.min(o.len()), from);
    }
    o
}

/// Every index below `order.len()` exactly once.
pub fn is_permutation(order: &[usize]) -> bool {
    let mut seen = vec![false; order.len()];
    order.iter().all(|&o| o < seen.len() && !std::mem::replace(&mut seen[o], true))
}

/// One line of profile\nova\queue.txt: the place of a queued track (playlist, item) and the track itself.
fn place_line(pl: usize, item: usize, track: &(String, u32)) -> String {
    format!("{pl}\t{item}\t{}\t{}\n", track.1, track.0)
}
/// The saved places whose track is still there, in queue order; `at`: the (path, subsong) at a place now.
fn still_there(text: &str, at: impl Fn(usize, usize) -> Option<(String, u32)>) -> Vec<(usize, usize)> {
    let place = |l: &str| {
        let mut f = l.splitn(4, '\t');
        let (pl, item) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
        let sub: u32 = f.next()?.parse().ok()?;
        (at(pl, item)? == (f.next()?.to_string(), sub)).then_some((pl, item))
    };
    text.lines().filter_map(place).collect()
}

impl App {
    /// foobar2000 forgets its queue when it exits: Nova writes it down...
    /// shortcut: only tracks queued from a playlist; one queued on its own (Library, requests) has no place to find it by
    pub fn queue_save(&self) {
        let (Some(p), Some(f)) = (&self.pls, crate::ui::nova_dir("queue.txt")) else { return };
        let text: String = p.queue_contents().iter().filter(|q| q.placed()).filter_map(|q| Some(place_line(q.pl, q.item, &fb::track_location(&q.handle)?))).collect();
        if text.is_empty() {
            let _ = std::fs::remove_file(f);
        } else {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = crate::npfile::write_atomic(&f, text.as_bytes());
        }
    }
    /// ...and queues the tracks that are still in their place at the next start, unless there is a queue already.
    pub fn queue_restore(&mut self) {
        let (Some(p), Some(f)) = (&self.pls, crate::ui::nova_dir("queue.txt")) else { return };
        let Ok(text) = std::fs::read(&f) else { return };
        let _ = std::fs::remove_file(f); // after a crash it would bring back tracks that have played since
        if p.queue_count() > 0 {
            return;
        }
        let at = |pl, item| (pl < p.count()).then(|| p.item(pl, item)).flatten().and_then(|h| fb::track_location(&h));
        for (pl, item) in still_there(&String::from_utf8_lossy(&text), at) {
            p.queue_add(pl, item);
        }
    }

    pub fn queue_show(&mut self, open: bool) {
        if self.queue.open != open {
            self.queue.open = open;
            self.queue.scroll = 0.0;
            self.queue.drop = None;
            if open {
                self.queue_refresh();
            } else {
                self.queue.rows = Vec::new();
            }
            self.invalidate(self.main());
        }
    }

    /// Reads the queue again (it changed, or the view opened).
    pub fn queue_refresh(&mut self) {
        let items = self.pls.as_ref().map(|p| p.queue_contents()).unwrap_or_default();
        let mut s = PfcStr::new();
        let mut rows = Vec::with_capacity(items.len());
        if let Some(tf) = self.script("$if2(%title%,%filename%)\t[%artist%]\t[%length%]") {
            for q in &items {
                tf.format(&q.handle, &mut s);
                let mut f = s.as_str().splitn(3, '\t').map(str::to_string);
                let mut next = || f.next().unwrap_or_default();
                rows.push(QRow { title: next(), artist: next(), length: next() });
            }
        }
        // chat requests: who asked for the track
        for (row, q) in rows.iter_mut().zip(&items).filter(|_| !self.stream.queued.is_empty()) {
            let path = fb::track_path(&q.handle);
            if let Some((_, user)) = self.stream.queued.iter().find(|(p, _)| *p == path) {
                row.artist = if row.artist.is_empty() { format!("@{user}") } else { format!("{} · @{user}", row.artist) };
            }
        }
        self.queue.rows = rows;
        self.queue.sel = self.queue.sel.min(self.queue.rows.len().saturating_sub(1));
        self.queue.drop = None;
        let max = (self.queue_height() - self.list().h()).max(0.0);
        self.queue.scroll = self.queue.scroll.clamp(0.0, max);
        self.invalidate(self.main());
    }

    pub fn queue_height(&self) -> f32 {
        self.queue.rows.len() as f32 * ROW_H + 24.0
    }
    fn queue_row_rect(&self, i: usize) -> Rect {
        let l = self.list();
        Rect::xywh(l.l, l.t + i as f32 * ROW_H - self.queue.scroll, l.w(), ROW_H)
    }
    /// "Clear queue", and "Save as playlist" left of it; empty while they are not on screen.
    pub fn queue_btn(&self, save: bool) -> Rect {
        if self.view != View::Playlist || !self.queue.open || self.queue.rows.is_empty() {
            return Rect::default();
        }
        let m = self.main();
        let r = if save { m.r - 158.0 } else { m.r - 20.0 };
        Rect::new(r - if save { 150.0 } else { 130.0 }, m.t + 10.0, r, m.t + 40.0)
    }
    /// The queue row under window y.
    pub fn queue_row_at(&self, y: f32) -> Option<usize> {
        let i = ((y - self.list().t + self.queue.scroll) / ROW_H).floor();
        (i >= 0.0 && (i as usize) < self.queue.rows.len()).then_some(i as usize)
    }
    /// Row before which a drop at window y lands (rows.len(): after the last one).
    pub fn queue_drop_at(&self, y: f32) -> usize {
        let i = ((y - self.list().t + self.queue.scroll) / ROW_H + 0.5).floor().max(0.0) as usize;
        i.min(self.queue.rows.len())
    }

    pub fn queue_select(&mut self, i: usize) {
        if i < self.queue.rows.len() {
            self.queue.sel = i;
            let (r, l) = (self.queue_row_rect(i), self.list());
            if r.t < l.t {
                self.queue.scroll -= l.t - r.t;
            } else if r.b > l.b {
                self.queue.scroll += r.b - l.b;
            }
            self.acc_notify(crate::a11y::EVENT_FOCUS, crate::a11y::CHILD_ROW);
            self.invalidate(self.main());
        }
    }

    pub fn queue_remove(&mut self, i: usize) {
        if let (Some(p), true) = (&self.pls, i < self.queue.rows.len()) {
            p.queue_remove(&Bits::new(BitsKind::One(i)));
        }
    }
    pub fn queue_clear(&mut self) {
        if let Some(p) = &self.pls {
            p.queue_remove(&Bits::new(BitsKind::All(true)));
        }
    }
    /// Copies the queue into a new playlist, "Queue" or "Queue (2)"...; the queue stays as it is.
    pub fn queue_to_playlist(&mut self) {
        let Some(p) = &self.pls else { return };
        let tracks: Vec<fb::Ptr> = p.queue_contents().into_iter().map(|q| q.handle).collect();
        if tracks.is_empty() {
            return;
        }
        let names: Vec<String> = (0..p.count()).map(|i| p.name(i)).collect();
        let base = tr("Queue");
        let name = (2..).map(|n| format!("{base} ({n})")).find(|n| !names.contains(n)).filter(|_| names.iter().any(|n| n == base)).unwrap_or(base.to_string());
        p.insert(p.create(&name), 0, &tracks);
        self.status = tr("Added {n} tracks to \"{name}\"").replace("{n}", &tracks.len().to_string()).replace("{name}", &name);
        self.pl_changed();
        self.invalidate_all();
    }
    /// Moves row `from` before row `to`; the selection follows it.
    pub fn queue_move(&mut self, from: usize, to: usize) {
        let Some(p) = &self.pls else { return };
        // read again: the rows on screen can be one callback behind, and the positions must be the core's own
        let mut items: Vec<Option<fb::QItem>> = p.queue_contents().into_iter().map(Some).collect();
        let order = move_order(items.len(), from, to);
        if from >= items.len() || order.iter().enumerate().all(|(i, &o)| i == o) {
            return;
        }
        let moved: Vec<fb::QItem> = order.iter().filter_map(|&o| items[o].take()).collect();
        p.queue_set(&moved);
        self.queue.sel = order.iter().position(|&o| o == from).unwrap_or(0);
    }
    /// Plays row `i` now: it goes to the head of the queue and the core takes it from there.
    pub fn queue_play(&mut self, i: usize) {
        if i >= self.queue.rows.len() {
            return;
        }
        self.queue_move(i, 0);
        if let Some(pb) = &self.pb {
            pb.start(fb::CMD_NEXT);
        }
    }

    /// Keys of the queue view; `alt`: Alt is held. True when the key was used.
    pub fn queue_key(&mut self, vk: u32, alt: bool) -> bool {
        let (n, sel) = (self.queue.rows.len(), self.queue.sel);
        match vk {
            0x26 | 0x28 if alt && n > 0 => {
                // Alt+Up / Alt+Down
                if vk == 0x26 && sel > 0 {
                    self.queue_move(sel, sel - 1);
                } else if vk == 0x28 && sel + 1 < n {
                    self.queue_move(sel, sel + 2);
                }
            }
            _ if alt => return false,
            0x1B => self.queue_show(false),
            0x26 => self.queue_select(sel.saturating_sub(1)),
            0x28 => self.queue_select(sel + 1),
            0x24 => self.queue_select(0),
            0x23 => self.queue_select(n.saturating_sub(1)),
            0x2E => self.queue_remove(sel),
            0x0D => self.queue_play(sel),
            _ => return false,
        }
        true
    }

    pub fn queue_paint(&mut self, dirty: Rect) {
        let t = self.theme();
        let a = self.accent;
        self.header_row();
        let l = self.list();
        let n = self.queue.rows.len();
        if n > 0 {
            for (h, label) in [(Hit::QueueClear, "Clear queue"), (Hit::QueueSave, "Save as playlist")] {
                let b = self.btn(h);
                self.g.round(b, 7.0, if self.hover == h { t.panel.mix(t.text, 0.08) } else { t.panel });
                self.g.text(tr(label), b.inset(6.0, 0.0), 12.5, SEMIBOLD, Align::Center, t.dim);
            }
        } else {
            self.g.para(tr("The queue is empty — press Q on a track or middle-click it"), Rect::new(l.l + 20.0, l.cy() - 10.0, l.r - 20.0, l.b), 14.0, NORMAL, Align::Center, t.faint);
            return;
        }
        self.g.clip(Rect::new(l.l - 4.0, l.t, l.r, l.b));
        let first = (self.queue.scroll / ROW_H) as usize;
        for i in first..n {
            let r = self.queue_row_rect(i);
            if r.t > l.b {
                break;
            }
            if !r.intersects(&dirty) {
                continue;
            }
            if i == self.queue.sel {
                self.g.round(r.inset(4.0, 1.0), 7.0, a.alpha(0.20));
            } else if self.hover == Hit::QueueRow(i) {
                self.g.round(r.inset(4.0, 1.0), 7.0, t.panel);
            }
            let row = &self.queue.rows[i];
            let (title, artist, length) = (row.title.clone(), row.artist.clone(), row.length.clone());
            self.g.text(&(i + 1).to_string(), Rect::new(r.l + 8.0, r.t, r.l + 44.0, r.b), 12.0, NORMAL, Align::Right, t.faint);
            let split = r.l + 56.0 + (r.r - 70.0 - r.l - 56.0) * 0.6;
            self.g.text(&title, Rect::new(r.l + 56.0, r.t, split - 12.0, r.b), 13.5, NORMAL, Align::Left, t.text);
            self.g.text(&artist, Rect::new(split, r.t, r.r - 78.0, r.b), 13.0, NORMAL, Align::Left, t.dim);
            self.g.text(&length, Rect::new(r.r - 70.0, r.t, r.r - 14.0, r.b), 12.5, NORMAL, Align::Right, t.dim);
        }
        if let Some(d) = self.queue.drop {
            let y = l.t + d as f32 * ROW_H - self.queue.scroll;
            self.g.line(l.l + 8.0, y, l.r - 8.0, y, a, 2.0);
            self.g.circle(l.l + 8.0, y, 3.0, a);
        }
        self.g.unclip();
        self.scrollbar_view();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_queue_matches_places() {
        let now = [[("file://C:\\a.flac", 0), ("file://C:\\b.cue", 2)], [("http://x/?q=1", 0), ("file://C:\\a.flac", 0)]];
        let at = |pl: usize, i: usize| now.get(pl)?.get(i).map(|t| (t.0.to_string(), t.1));
        let line = |pl, i, path: &str, sub| place_line(pl, i, &(path.to_string(), sub));
        let text = [
            line(1, 1, "file://C:\\a.flac", 0),
            line(0, 1, "file://C:\\b.cue", 2),
            line(0, 1, "file://C:\\b.cue", 3),  // another track of the cue sheet
            line(0, 0, "file://C:\\b.flac", 0), // another file there now
            line(0, 9, "file://C:\\a.flac", 0), // the playlist got shorter
            line(7, 0, "file://C:\\a.flac", 0), // or is gone
            "1\t0\t0".into(),                  // cut short
        ]
        .concat();
        assert_eq!(still_there(&text, at), [(1, 1), (0, 1)]);
        assert!(still_there("", at).is_empty());
    }

    #[test]
    fn queue_move_orders() {
        assert_eq!(move_order(4, 2, 0), vec![2, 0, 1, 3]); // play now: to the head
        assert_eq!(move_order(4, 1, 0), vec![1, 0, 2, 3]); // Alt+Up
        assert_eq!(move_order(4, 1, 3), vec![0, 2, 1, 3]); // Alt+Down: before the row after the next
        assert_eq!(move_order(4, 0, 4), vec![1, 2, 3, 0]); // dragged past the end
        assert_eq!(move_order(4, 2, 2), vec![0, 1, 2, 3]); // dropped on itself
        assert_eq!(move_order(4, 2, 3), vec![0, 1, 2, 3]);
        assert_eq!(move_order(3, 7, 0), vec![0, 1, 2]); // no such row
        assert_eq!(move_order(0, 0, 0), Vec::<usize>::new());
        assert!(is_permutation(&[2, 0, 1]) && is_permutation(&[]));
        assert!(!is_permutation(&[0, 0, 1]) && !is_permutation(&[0, 3, 1]));
    }
}
