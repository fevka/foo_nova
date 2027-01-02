//! Custom playlist columns: a name and a title-formatting pattern each. Their patterns are appended to
//! the row script, so a row is still formatted once (in rebuild_playlist) and cached with the row.
//! Edited in Settings > Columns; a click on a column name sorts the playlist by its pattern.

use crate::app::{App, Hit, View};
use crate::draw::{NORMAL, SEMIBOLD};
use crate::fb::Script;
use crate::gfx::{Align, Rect};

pub const MAX: usize = 4;
/// Column width by size: S, M, L.
pub const WIDTHS: [f32; 3] = [56.0, 96.0, 150.0];
/// The column-name line above the rows.
pub const HEAD_H: f32 = 22.0;
/// A column is shown only while the title keeps this much room; the last ones go first.
const MIN_TITLE: f32 = 200.0;
/// A new column takes the first of these whose name is not used yet.
pub const PRESETS: [(&str, &str); 4] = [("BPM", "%bpm%"), ("Mood", "%mood%"), ("Codec", "%codec%"), ("Plays", "%play_count%")];

/// The fixed row fields (see rebuild_playlist); each column adds a tab and its pattern.
pub const ROW_BASE: &str = "$if2(%album artist%,[%artist%])\t$if2(%album%,$directory(%path%))\t[%date%]\t$if($greater(%totaldiscs%,1),%discnumber%.)[$num(%tracknumber%,2)]\t$if2(%title%,%filename%)\t[%artist%]\t%length%\t%length_seconds_fp%\t%path%\t[%rating%]\t[%discnumber%]";
/// Fields in ROW_BASE.
pub const BASE_FIELDS: usize = 11;

#[derive(Clone, PartialEq, Debug)]
pub struct Col {
    pub name: String,
    pub pattern: String,
    /// 0..=2, index into WIDTHS.
    pub size: u8,
}

/// A name or pattern as one cfg value and one row field: tabs and line breaks would split it.
pub fn clean(s: &str) -> String {
    s.replace(['\t', '\r', '\n', '\0'], " ").trim().to_string()
}

/// `columns=` in nova.cfg: name, pattern and size of each column, all separated by tabs.
pub fn save(cols: &[Col]) -> String {
    cols.iter().map(|c| format!("{}\t{}\t{}", clean(&c.name), clean(&c.pattern), c.size)).collect::<Vec<_>>().join("\t")
}
pub fn load(v: &str) -> Vec<Col> {
    let f: Vec<&str> = v.split('\t').collect();
    f.chunks(3)
        .filter(|c| c.len() == 3 && !c[1].trim().is_empty())
        .take(MAX)
        .map(|c| Col { name: clean(c[0]), pattern: clean(c[1]), size: c[2].trim().parse().unwrap_or(1).min(2) })
        .collect()
}
/// The row script with the column patterns after the fixed fields.
pub fn script(cols: &[Col]) -> String {
    cols.iter().fold(ROW_BASE.to_string(), |s, c| s + "\t" + &clean(&c.pattern))
}

/// x ranges of the columns that fit between `left` (where the title starts) and `right`; the rightmost
/// columns are dropped first when the row is narrow. Laid out left to right, ending at `right`.
pub fn cells(sizes: impl Iterator<Item = u8> + Clone, left: f32, right: f32) -> [Option<(f32, f32)>; MAX] {
    let room = right - left - MIN_TITLE;
    let (mut n, mut used) = (0, 0.0);
    for s in sizes.clone().take(MAX) {
        let w = WIDTHS[s.min(2) as usize];
        if used + w > room {
            break;
        }
        used += w;
        n += 1;
    }
    let mut out = [None; MAX];
    let mut x = right - used;
    for (i, s) in sizes.take(n).enumerate() {
        let w = WIDTHS[s.min(2) as usize];
        out[i] = Some((x, x + w));
        x += w;
    }
    out
}

impl App {
    pub fn cols_set(&mut self, cols: Vec<Col>) {
        self.cols = cols;
        // a pattern that does not compile must not empty the playlist: the rows keep their fixed fields
        self.row_tf = Script::compile(&script(&self.cols)).or_else(|| Script::compile(ROW_BASE));
        self.pl.dirty = true;
    }
    /// The column-name line is shown (playlist view with custom columns).
    pub fn col_head(&self) -> bool {
        self.view == View::Playlist && !self.queue.open && !self.cols.is_empty()
    }
    /// Column cells of a playlist row rect `r`: to the left of the stars (or the length).
    pub fn col_cells(&self, r: Rect) -> [Option<(f32, f32)>; MAX] {
        let right = self.row_stars(r, 0).map_or(r.r - 70.0, |s| s.l - 8.0);
        cells(self.cols.iter().map(|c| c.size), r.l + 56.0, right)
    }
    fn col_head_rect(&self) -> Rect {
        let l = self.list();
        Rect::new(l.l, l.t - HEAD_H, l.r, l.t)
    }
    pub fn col_hit(&self, x: f32, y: f32) -> Option<Hit> {
        if !self.col_head() {
            return None;
        }
        let h = self.col_head_rect();
        if !h.contains(x, y) {
            return None;
        }
        self.col_cells(h).iter().position(|c| c.is_some_and(|(l, r)| x >= l && x < r)).map(Hit::ColHead)
    }
    /// The header line: title, the column names (a click sorts by the column) and the length, each over its values.
    pub fn col_head_paint(&mut self) {
        let t = self.theme();
        let h = self.col_head_rect();
        self.g.text(crate::lang::tr("Title"), Rect::new(h.l + 56.0, h.t, h.l + 200.0, h.b), 11.0, NORMAL, Align::Left, t.dim);
        self.g.text(crate::lang::tr("Time"), Rect::new(h.r - 70.0, h.t, h.r - 14.0, h.b), 11.0, NORMAL, Align::Right, t.dim);
        for (i, c) in self.col_cells(h).into_iter().enumerate() {
            let Some((l, r)) = c else { continue };
            let cell = Rect::new(l, h.t, r, h.b);
            let hover = self.hover == Hit::ColHead(i);
            if hover {
                self.g.round(cell.inset(0.0, 2.0), 5.0, t.panel);
            }
            let col = &self.cols[i];
            let name = if col.name.is_empty() { col.pattern.clone() } else { col.name.clone() };
            self.g.text(&name, Rect::new(l + 4.0, h.t, r - 4.0, h.b), 11.0, if hover { SEMIBOLD } else { NORMAL }, Align::Left, if hover { t.text } else { t.dim });
        }
        self.g.line(h.l + 8.0, h.b - 0.5, h.r - 8.0, h.b - 0.5, t.line, 1.0);
    }
    /// Sorts the playlist by column `i` (playlist_manager slot 30, with an undo step).
    pub fn col_sort(&mut self, i: usize) {
        let Some(p) = self.cols.get(i).map(|c| c.pattern.clone()) else { return };
        let pl = self.pl.playlist;
        self.pl_sort(pl, &p);
    }
    /// Settings > Columns: add a column with the next unused preset.
    pub fn col_add(&mut self) {
        if self.cols.len() >= MAX {
            return;
        }
        let (n, p) = PRESETS.iter().find(|(n, _)| !self.cols.iter().any(|c| c.name == *n)).copied().unwrap_or(PRESETS[0]);
        let mut cols = self.cols.clone();
        cols.push(Col { name: n.into(), pattern: p.into(), size: 0 });
        self.cols_set(cols);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_roundtrip_and_cleaning() {
        let cols = vec![Col { name: "BPM".into(), pattern: "%bpm%".into(), size: 0 }, Col { name: "A\tB".into(), pattern: "[%mood%]\n".into(), size: 2 }];
        let back = load(&save(&cols));
        assert_eq!(back.len(), 2);
        assert_eq!(back[0], cols[0]);
        assert_eq!(back[1], Col { name: "A B".into(), pattern: "[%mood%]".into(), size: 2 });
        assert!(load("").is_empty());
        assert_eq!(load("x\t\t1").len(), 0, "a column without a pattern is dropped");
        assert_eq!(load("a\t%a%\t9")[0].size, 2);
        assert_eq!(load(&["a\t%a%\t0"; 6].join("\t")).len(), MAX);
        assert_eq!(script(&cols).split('\t').count(), BASE_FIELDS + 2);
    }

    #[test]
    fn narrow_rows_drop_columns_from_the_right() {
        let sizes = [0u8, 1, 2];
        // all fit: 56 + 96 + 150 = 302, ending at the right edge
        let c = cells(sizes.iter().copied(), 0.0, 1000.0);
        assert_eq!(c[0], Some((698.0, 754.0)));
        assert_eq!(c[2], Some((850.0, 1000.0)));
        assert_eq!(c[3], None);
        // room for the first two only
        let c = cells(sizes.iter().copied(), 0.0, MIN_TITLE + 160.0);
        assert!(c[0].is_some() && c[1].is_some() && c[2].is_none());
        assert!(cells(sizes.iter().copied(), 0.0, MIN_TITLE + 10.0).iter().all(Option::is_none));
    }
}
