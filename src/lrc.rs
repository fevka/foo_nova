//! LRC text: line times "[mm:ss.xx]" (several per line allowed), "[offset:+/-ms]", and the word times
//! "<mm:ss.xx>" of Enhanced LRC.

/// (time, byte offset in the line's text from which the word starting then is written).
pub type Words = Vec<(f64, usize)>;

#[derive(Default, Debug)]
pub struct Lrc {
    pub synced: bool,
    /// Unsynced text has one entry per line with time 0.
    pub lines: Vec<(f64, String)>,
    /// One entry per line (empty: that line has no word times); empty when the whole file has none.
    pub words: Vec<Words>,
    /// One entry per line, the translation written below it (one or two rows, empty: none); empty when the
    /// whole file has none.
    pub trans: Vec<String>,
    /// [offset:] in ms; positive shows the lyrics earlier. Already applied to the times above.
    pub offset: i64,
}

fn time(tag: &str) -> Option<f64> {
    let (m, s) = tag.split_once(':')?;
    let t = m.trim().parse::<f64>().ok()? * 60.0 + s.trim().replace(':', ".").parse::<f64>().ok()?;
    t.is_finite().then_some(t)
}

/// A line's text without its word times, and those times. White space is joined to single spaces.
fn line(s: &str) -> (String, Words) {
    let mut out = String::with_capacity(s.len());
    let mut words = Words::new();
    let mut space = false;
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            let tag = rest[1..].split_once('>').map(|t| t.0).filter(|t| t.bytes().all(|b| b.is_ascii_digit() || b == b':' || b == b'.'));
            if let Some((tag, t)) = tag.and_then(|t| Some((t, time(t)?))) {
                let t = words.last().map_or(t, |w| w.0.max(t)); // never backwards: the times are searched
                words.push((t, out.len()));
                rest = &rest[tag.len() + 2..];
                continue;
            }
        }
        if c.is_whitespace() {
            space = !out.is_empty();
        } else {
            if std::mem::take(&mut space) {
                out.push(' ');
            }
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    words.retain(|w| w.1 < out.len()); // the closing time of the last word changes nothing on screen
    (out, words)
}

/// Joins neighbours with the same time: the first text is the line, the next ones its translation.
fn join(sorted: Vec<(f64, String, Words)>) -> Vec<(f64, String, Words, String)> {
    let mut out: Vec<(f64, String, Words, String)> = Vec::with_capacity(sorted.len());
    for (t, text, w) in sorted {
        let Some(l) = out.last_mut().filter(|l| l.0 == t) else {
            out.push((t, text, w, String::new()));
            continue;
        };
        if l.1.is_empty() || l.1 == text {
            l.1 = text;
            if l.2.is_empty() {
                l.2 = w; // the copy may be the one with word times
            }
        } else if !text.is_empty() && !l.3.split(['\n', '/']).any(|p| p.trim() == text) {
            // two rows at most (say romanized and translated); a fourth text and on share the second one
            l.3 += if l.3.is_empty() { "" } else if l.3.contains('\n') { " / " } else { "\n" };
            l.3 += &text;
        }
    }
    out
}

pub fn parse(text: &str) -> Lrc {
    let mut out: Vec<(f64, String, Words)> = Vec::new();
    let mut offset = 0i64;
    let mut plain = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = stripped[end + 1..].trim_start();
            if let Some(v) = tag.strip_prefix("offset:") {
                offset = (v.trim().parse::<f64>().unwrap_or(0.0) as i64).clamp(-600_000, 600_000);
            } else {
                times.extend(time(tag));
            }
        }
        if times.is_empty() {
            if !raw.trim_start().starts_with('[') {
                plain.push((0.0, raw.trim().to_string()));
            }
            continue;
        }
        let (text, mut words) = line(rest);
        if words.first().is_some_and(|w| w.1 > 0) {
            words.insert(0, (times[0].min(words[0].0), 0)); // words before the first tag start with the line
        }
        for &t in &times {
            // a repeated line: its word times belong to the first one
            out.push((t, text.clone(), words.iter().map(|w| (w.0 + t - times[0], w.1)).collect()));
        }
    }
    if out.is_empty() {
        while plain.last().is_some_and(|l| l.1.is_empty()) {
            plain.pop();
        }
        return Lrc { lines: plain, offset, ..Default::default() };
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = join(out); // before the offset: it can push different lines to 0
    let shift = offset as f64 / 1000.0;
    for l in &mut out {
        l.0 = (l.0 - shift).max(0.0);
        l.2.iter_mut().for_each(|w| w.0 = (w.0 - shift).max(0.0));
    }
    let (any, two) = (out.iter().any(|l| !l.2.is_empty()), out.iter().any(|l| !l.3.is_empty()));
    let (mut lines, mut words, mut trans) = (Vec::with_capacity(out.len()), Vec::new(), Vec::new());
    for (t, text, w, tr) in out {
        lines.push((t, text));
        if any {
            words.push(w);
        }
        if two {
            trans.push(tr);
        }
    }
    Lrc { synced: true, lines, words, trans, offset }
}

/// Bytes of a line of `len` bytes that are sung at `t`, the word being sung included.
pub fn sung(words: &[(f64, usize)], len: usize, t: f64) -> usize {
    match words.partition_point(|w| w.0 <= t) {
        0 if !words.is_empty() => 0,
        k => words.get(k).map_or(len, |w| w.1),
    }
}

/// When the picture changes next after `t`: the next word of line `cur`, or the next line.
pub fn next_change(lines: &[(f64, String)], words: &[Words], cur: Option<usize>, t: f64) -> Option<f64> {
    let word = cur.and_then(|i| words.get(i)).and_then(|w| w.get(w.partition_point(|w| w.0 <= t))).map(|w| w.0);
    let line = lines.get(lines.partition_point(|l| l.0 <= t)).map(|l| l.0);
    match (word, line) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// `text` with its [offset:] tag set to `ms`; everything else stays as it is.
pub fn with_offset(text: &str, ms: i64) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = if ms == 0 { String::new() } else { format!("[offset:{ms:+}]{nl}") };
    for l in text.split_inclusive('\n') {
        // only among the tags a line starts with: the same place parse() reads it from
        let (mut kept, mut rest, mut cut) = (String::new(), l, false);
        while let Some(end) = rest.trim_start().strip_prefix('[').and_then(|r| r.find(']')) {
            let (tag, r) = rest.split_at(rest.len() - rest.trim_start().len() + end + 2);
            if tag.trim_start().starts_with("[offset:") {
                cut = true;
            } else {
                kept.push_str(tag);
            }
            rest = r;
        }
        kept.push_str(rest);
        if !cut || !kept.trim().is_empty() {
            out.push_str(&kept);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_tags() {
        let l = parse("[ti:x]\n[offset:500]\n[00:01.50][00:10.00]Hello\n[00:05.25] World\n");
        assert!(l.synced && l.words.is_empty() && l.offset == 500);
        assert_eq!(l.lines.len(), 3);
        assert_eq!(l.lines[0], (1.0, "Hello".to_string()));
        assert_eq!(l.lines[1].1, "World");
        assert!((l.lines[2].0 - 9.5).abs() < 1e-9);
        let p = parse("line one\nline two\n\n");
        assert!(!p.synced);
        assert_eq!(p.lines.len(), 2);
    }

    #[test]
    fn word_times() {
        let l = parse("[00:12.00]<00:12.00>Hello  <00:12.50>big <00:13.25>world<00:14.00>\n[00:15.00]a <b> c\n[00:20.00][00:30.00]one <00:21.00>two\n");
        assert_eq!(l.lines[0], (12.0, "Hello big world".to_string()));
        assert_eq!(l.words[0], vec![(12.0, 0), (12.5, 5), (13.25, 9)]); // a word owns the space before it
        assert_eq!((l.lines[1].1.as_str(), l.words[1].len()), ("a <b> c", 0));
        assert_eq!(l.words[2], vec![(20.0, 0), (21.0, 3)]);
        assert_eq!(l.words[3], vec![(30.0, 0), (31.0, 3)]); // the repeat has its own times
        let at = |t| &l.lines[0].1[..sung(&l.words[0], 15, t)];
        assert_eq!([at(11.9), at(12.0), at(12.6), at(13.25), at(99.0)], ["", "Hello", "Hello big", "Hello big world", "Hello big world"]);
        assert_eq!(sung(&[], 7, 0.0), 7); // no word times: the whole line
        // an unsorted file must not break the search; offsets stay on character borders
        let u = parse("[00:01.00]<00:03.00>şa <00:02.00>ğı\n[offset:+1000]");
        assert_eq!(u.words[0], vec![(2.0, 0), (2.0, 3)]);
        assert_eq!(&u.lines[0].1[..3], "şa");
    }

    #[test]
    fn same_time_is_a_translation() {
        let l = parse("[00:01.00]bir\n[00:02.00]iki\n[00:02.00]two\n[00:03.00]\n[00:03.00]uc\n[00:04.00]a\n[00:04.00]a\n[00:04.00]b\n[00:04.00]c\n[00:04.00]d\n[00:04.00]b\n");
        assert_eq!(l.lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(), ["bir", "iki", "uc", "a"]);
        assert_eq!(l.trans, ["", "two", "", "b\nc / d"]);
        // repeated lines, each with its translation; word times stay with the line
        let r = parse("[00:01.00][00:05.00]<00:01.00>x <00:01.50>y\n[00:01.00][00:05.00]<00:01.00>z\n");
        assert_eq!((r.lines.len(), r.trans.clone(), r.words[1].len()), (2, vec!["z".to_string(); 2], 2));
        // no translation, no list; lines an offset moves to 0 stay apart
        let o = parse("[offset:9000]\n[00:01.00]a\n[00:02.00]b");
        assert!(o.trans.is_empty() && o.lines.len() == 2);
    }

    #[test]
    fn next_change_is_word_or_line() {
        let l = parse("[00:10.00]<00:10.00>a <00:11.00>b\n[00:12.00]c\n");
        let n = |cur, t| next_change(&l.lines, &l.words, cur, t);
        assert_eq!([n(None, 0.0), n(Some(0), 10.0), n(Some(0), 11.0), n(Some(1), 12.0)], [Some(10.0), Some(11.0), Some(12.0), None]);
    }

    #[test]
    fn offset_rewrite() {
        let t = "[ti:x]\r\n[offset:500]\r\n[00:01.00]a [offset:9]\r\n";
        let w = with_offset(t, -500);
        assert_eq!(w, "[offset:-500]\r\n[ti:x]\r\n[00:01.00]a [offset:9]\r\n");
        assert_eq!(parse(&w).lines[0].0, 1.5);
        assert_eq!(with_offset(&w, 0), "[ti:x]\r\n[00:01.00]a [offset:9]\r\n");
        assert_eq!(with_offset("[offset: 20][00:01.00]a", 1000), "[offset:+1000]\n[00:01.00]a");
        assert_eq!(parse("[offset:+1000]\n[00:03.00]a").lines[0].0, 2.0);
    }
}
