//! Listening diary: when each counted play started and how long it was heard. Read by the listening card
//! and the Library's "Rediscover" tab. Stays on this computer, in profile\nova\listens.txt; can be switched off.
//!
//! One line per play: "<unix start>\t<seconds heard>\t<artist>\t<title>\t<album>\t<genre>\t<codec>\t<path key>".

use std::io::Write;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub at: u64,
    pub secs: u32,
    pub artist: String,
    pub title: String,
    pub album: String,
    pub genre: String,
    pub codec: String,
    /// plays.rs key: the path, "|n" for a track of a cue sheet.
    pub key: String,
}

/// The line starts with its break, so one cut short by a power loss cannot spoil the next.
fn line(e: &Entry) -> String {
    let c = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    format!("\n{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", e.at, e.secs, c(&e.artist), c(&e.title), c(&e.album), c(&e.genre), c(&e.codec), c(&e.key))
}
fn parse(l: &str) -> Option<Entry> {
    let f: Vec<&str> = l.split('\t').collect();
    let [at, secs, artist, title, album, genre, codec, key] = f[..] else { return None };
    let s = str::to_string;
    Some(Entry { at: at.parse().ok()?, secs: secs.parse().ok()?, artist: s(artist), title: s(title), album: s(album), genre: s(genre), codec: s(codec), key: s(key) })
}

pub fn add(e: &Entry) {
    let Some(f) = crate::ui::nova_dir("listens.txt") else { return };
    let _ = f.parent().map(std::fs::create_dir_all);
    let _ = std::fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut f| f.write_all(line(e).as_bytes()));
}

/// Every play, oldest first. Read when something asks for it, never at start-up.
pub fn load() -> Vec<Entry> {
    let text = crate::ui::nova_dir("listens.txt").and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    String::from_utf8_lossy(&text).lines().filter_map(parse).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_survive() {
        let e = Entry { at: 1_798_000_000, secs: 201, artist: "Sigur\tRós".into(), title: "A\nB".into(), codec: "FLAC".into(), key: "file://C:\\x.cue|3".into(), ..Default::default() };
        let text = format!("{}{}\n17", line(&e), line(&e)); // the last line was cut short
        let v: Vec<Entry> = text.lines().filter_map(parse).collect();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].artist.as_str(), v[0].title.as_str(), v[0].secs, &v[0].key), ("Sigur Rós", "A B", 201, &e.key));
    }
}
