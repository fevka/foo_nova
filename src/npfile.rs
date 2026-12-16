//! `nowplaying.json` for file-based stream overlays (format of Farpenoodle's OBS/XSplit overlay,
//! which polls the file once a second). Off by default: no disk writes unless a folder is set.

use crate::app::App;
use crate::web::js;
use std::path::{Path, PathBuf};

pub const FILE: &str = "nowplaying.json";

/// Folder offered when the feature is switched on: the overlay folder if it exists, else profile\nova.
pub fn default_dir() -> Option<PathBuf> {
    let f = PathBuf::from(r"F:\NowPlaying");
    if f.join("nowplaying.html").is_file() {
        return Some(f);
    }
    crate::fb::profile_path().map(|p| PathBuf::from(p).join("nova"))
}

/// Writes through a temp file + rename so the overlay never reads half a file.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

pub fn render(playing: bool, paused: bool, np: &crate::app::NowPlaying, elapsed: f64) -> String {
    let dir = Path::new(&np.path).parent().map(|d| d.display().to_string()).unwrap_or_default();
    let (p, len, el) = if playing { (1, np.length.floor() as u64, elapsed.floor() as u64) } else { (0, 0, 0) };
    // shortcut: tracknumber is always 0 (the overlay does not show it); add it to np_tf if a consumer needs it
    format!(
        "{{\"nowplaying\":{{\"playing\":{p},\"paused\":{},\"albumartist\":{},\"album\":{},\"artist\":{},\"title\":{},\"tracknumber\":0,\"length\":{len},\"elapsed\":{el},\"path\":{}}},\"config\":{{\"fadeout\":10}}}}",
        (playing && paused) as u8,
        js(&np.album_artist),
        js(&np.album),
        js(&np.artist),
        js(&np.title),
        js(&dir),
    )
}

impl App {
    /// Rewrites the file when its content would change (state, track or whole second).
    pub fn np_file_update(&mut self) {
        if self.np_dir.is_empty() {
            return;
        }
        let s = render(self.playing, self.paused, &self.np, self.pos);
        if s == self.np_file_last {
            return;
        }
        if write_atomic(&Path::new(&self.np_dir).join(FILE), s.as_bytes()).is_ok() {
            self.np_file_last = s;
        }
    }

    pub fn np_file_toggle(&mut self) {
        if self.np_dir.is_empty() {
            self.np_dir = default_dir().map(|d| d.display().to_string()).unwrap_or_default();
            let _ = std::fs::create_dir_all(&self.np_dir);
            self.np_file_last.clear();
            self.np_file_update();
        } else {
            self.np_dir.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nowplaying_json_shape() {
        let np = crate::app::NowPlaying {
            title: "Bad \"Liar\"".into(),
            artist: "Imagine Dragons".into(),
            album: "Origins".into(),
            album_artist: "Imagine Dragons".into(),
            length: 260.7,
            path: r"H:\Music\ID\01.flac".into(),
            ..Default::default()
        };
        let s = render(true, false, &np, 12.9);
        assert!(s.contains(r#""title":"Bad \"Liar\"""#));
        assert!(s.contains(r#""length":260,"elapsed":12"#));
        assert!(s.contains(r#""path":"H:\\Music\\ID""#));
        assert!(s.contains(r#""playing":1,"paused":0"#));
        assert!(render(false, false, &np, 5.0).contains(r#""playing":0"#));
    }
}
