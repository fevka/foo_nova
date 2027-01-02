//! Forgiving search: words in any order, without accents, and with a typo or two when nothing matches exactly.

use crate::palette::fold;

pub struct Words(Vec<String>);

impl Words {
    pub fn new(q: &str) -> Words {
        Words(fold(q).split_whitespace().map(String::from).collect())
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Every word occurs in `hay` (folded). No words: everything matches.
    pub fn hit(&self, hay: &str) -> bool {
        self.0.iter().all(|w| hay.contains(w.as_str()))
    }
    /// One of the words occurs in `hay` (folded).
    pub fn any(&self, hay: &str) -> bool {
        self.0.iter().any(|w| hay.contains(w.as_str()))
    }
    /// Every word occurs, give or take a typo. For when nothing is a `hit`.
    pub fn near(&self, hay: &str) -> bool {
        self.0.iter().all(|w| hay.contains(w.as_str()) || hay.split(|c: char| !c.is_alphanumeric()).any(|t| close(w, t)))
    }
    /// Indexes of the texts that hit; if there are none, of those that are near.
    pub fn pick(&self, hays: impl Iterator<Item = String>) -> Vec<usize> {
        let (mut v, mut near) = (Vec::new(), Vec::new());
        for (i, h) in hays.enumerate() {
            let h = fold(&h);
            if self.hit(&h) {
                v.push(i);
            } else if v.is_empty() && self.near(&h) {
                near.push(i);
            }
        }
        if v.is_empty() { near } else { v }
    }
}

const MAX: usize = 24;
/// `w` is the start of `t` with at most one typo (two from eight letters on): a wrong, missing, extra or
/// swapped letter. The first letter must be right, which keeps both the cost and the false finds low.
fn close(w: &str, t: &str) -> bool {
    if w.chars().next() != t.chars().next() {
        return false;
    }
    let (mut a, mut b) = (['\0'; MAX], ['\0'; MAX]);
    let (mut n, mut m) = (0, 0);
    for c in w.chars().take(MAX) {
        a[n] = c;
        n += 1;
    }
    for c in t.chars().take(MAX) {
        b[m] = c;
        m += 1;
    }
    let max = match n {
        0..=3 => return false,
        4..=7 => 1,
        _ => 2u8,
    };
    if m + (max as usize) < n {
        return false;
    }
    // edit distance with swaps; the end of `t` is free, because the word may still be being typed
    let mut rows = [[0u8; MAX + 1]; 3];
    for (j, x) in rows[0].iter_mut().enumerate() {
        *x = j as u8;
    }
    for i in 1..=n {
        let (cur, p1, p2) = (i % 3, (i + 2) % 3, (i + 1) % 3);
        rows[cur][0] = i as u8;
        let mut best = i as u8;
        for j in 1..=m {
            let mut d = (rows[p1][j] + 1).min(rows[cur][j - 1] + 1).min(rows[p1][j - 1] + (a[i - 1] != b[j - 1]) as u8);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(rows[p2][j - 2] + 1);
            }
            rows[cur][j] = d;
            best = best.min(d);
        }
        if best > max {
            return false;
        }
    }
    rows[n % 3][..=m].iter().any(|d| *d <= max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgives_accents_and_typos() {
        let near = |q: &str, h: &str| Words::new(q).near(&fold(h));
        assert!(Words::new("ros sigur").hit(&fold("Sigur Rós")) && Words::new("").hit("x"));
        assert!(near("metalica", "Metallica") && near("beatels", "The Beatles") && near("jakson", "Michael Jackson"));
        assert!(near("imagne drag", "Imagine Dragons") && near("metalicca", "Metallica"));
        assert!(!near("sting", "Queen") && !near("abd", "abc") && !near("metalica xyz", "Metallica"));
        // an exact find keeps the near ones out
        let list = ["Stone", "Store", "Stoned"].map(String::from);
        assert_eq!(Words::new("stone").pick(list.clone().into_iter()), [0, 2]);
        assert_eq!(Words::new("stoen").pick(list.into_iter()), [0, 2]);
    }
}
