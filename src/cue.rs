//! Track marks for an album, a concert or a DJ set played as one file: the start times from the cue sheet
//! next to it ("set.cue" or "set.flac.cue" for "set.flac"). foobar2000 splits the sheet itself when the .cue
//! is what was added to the playlist; then there is nothing to mark.

use std::path::Path;

/// Start times in seconds of every track after the first. None for a sheet about more than one file.
fn parse(text: &str) -> Option<Vec<f64>> {
    let (mut files, mut out) = (0, Vec::new());
    for l in text.lines() {
        let mut w = l.split_whitespace();
        match w.next().map(str::to_ascii_uppercase).as_deref() {
            Some("FILE") => files += 1,
            Some("INDEX") if w.next().and_then(|n| n.parse::<u32>().ok()) == Some(1) => {
                // mm:ss:ff, 75 frames a second
                let t: Vec<u32> = w.next()?.split(':').map_while(|x| x.parse().ok()).collect();
                let [m, s, f] = t[..] else { return None };
                out.push(m as f64 * 60.0 + s as f64 + f as f64 / 75.0);
            }
            _ => {}
        }
    }
    out.retain(|t| *t > 0.0);
    (files <= 1).then_some(out)
}

/// The marks for a playing track (fb::track_location).
pub fn marks(track: &Option<(String, u32)>) -> Vec<f64> {
    let Some((path, 0)) = track else { return Vec::new() };
    let Some(file) = path.strip_prefix("file://") else { return Vec::new() };
    let p = Path::new(file);
    [p.with_extension("cue"), format!("{file}.cue").into()]
        .iter()
        .filter(|c| std::fs::metadata(c).is_ok_and(|m| m.len() < 1 << 20))
        .find_map(|c| parse(&crate::app::decode_text(&std::fs::read(c).ok()?)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_index_one() {
        let sheet = "PERFORMER \"X\"\r\nFILE \"set.flac\" WAVE\r\n  TRACK 01 AUDIO\r\n    INDEX 01 00:00:00\r\n  TRACK 02 AUDIO\r\n    INDEX 00 03:58:00\r\n    index 01 04:00:15\r\n  TRACK 03 AUDIO\r\n    INDEX 01 61:30:00\r\n";
        assert_eq!(parse(sheet), Some(vec![240.2, 3690.0]));
        assert_eq!(parse(&format!("{sheet}FILE \"b.flac\" WAVE\r\n")), None);
        assert_eq!(parse("INDEX 01 1:x:2"), None);
        assert!(marks(&Some(("file://C:\\a.flac".into(), 2))).is_empty() && marks(&None).is_empty());
    }
}
