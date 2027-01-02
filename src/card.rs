//! The listening card: what was heard in the last 7 days, 30 days or 12 months as one picture to share.
//! Read from the listening diary (diary.rs), drawn off-screen with the same Direct2D code as the window,
//! saved as a PNG in profile\nova\cards and opened in the default picture viewer. Nothing is uploaded.

use crate::diary::Entry;
use crate::draw::{BOLD, NORMAL, SEMIBOLD};
use crate::gfx::{Align, Color, Gfx, Rect};
use crate::lang::tr;
use crate::ui::id;
use std::collections::HashMap;

const W: f32 = 1080.0;
const H: f32 = 1350.0;
/// (menu command, days, label, file name part)
pub const SPANS: [(u32, u64, &str, &str); 3] = [(id::CARD0, 7, "Last 7 days", "week"), (id::CARD0 + 1, 30, "Last 30 days", "month"), (id::CARD0 + 2, 365, "Last 12 months", "year")];

#[derive(Default, Debug)]
struct Stats {
    secs: u64,
    plays: usize,
    artists: usize,
    /// (name, plays), most played first.
    top_artists: Vec<(String, usize)>,
    /// (title, artist, plays)
    top_tracks: Vec<(String, String, usize)>,
    /// (title, artist, path of one of its tracks)
    album: Option<(String, String, String)>,
    /// Most common format and its share of the plays in percent.
    codec: Option<(String, usize)>,
}

/// Keys by number of plays; equal ones by the time heard, then by name, so the same diary gives the same card.
fn ranked<'a>(v: &[&'a Entry], key: impl Fn(&Entry) -> String) -> Vec<(&'a Entry, usize)> {
    let mut m: HashMap<String, (&Entry, usize, u64)> = HashMap::new();
    for &e in v {
        let k = key(e).to_lowercase();
        if !k.trim_matches('\u{1}').is_empty() {
            let x = m.entry(k).or_insert((e, 0, 0));
            x.1 += 1;
            x.2 += e.secs as u64;
        }
    }
    let mut out: Vec<_> = m.into_iter().collect();
    out.sort_by(|(ka, a), (kb, b)| (b.1, b.2).cmp(&(a.1, a.2)).then(ka.cmp(kb)));
    out.into_iter().map(|(_, (e, n, _))| (e, n)).collect()
}

fn stats(all: &[Entry], since: u64) -> Stats {
    let v: Vec<&Entry> = all.iter().filter(|e| e.at >= since).collect();
    let artists = ranked(&v, |e| e.artist.clone());
    let codecs = ranked(&v, |e| e.codec.clone());
    Stats {
        secs: v.iter().map(|e| e.secs as u64).sum(),
        plays: v.len(),
        artists: artists.len(),
        top_artists: artists.iter().take(5).map(|(e, n)| (e.artist.clone(), *n)).collect(),
        top_tracks: ranked(&v, |e| format!("{}\u{1}{}", e.title, e.artist)).iter().take(5).map(|(e, n)| (e.title.clone(), e.artist.clone(), *n)).collect(),
        album: ranked(&v.iter().filter(|e| !e.album.is_empty()).copied().collect::<Vec<_>>(), |e| format!("{}\u{1}{}", e.album, e.artist)).first().map(|(e, _)| {
            let k = e.key.strip_prefix("file://").unwrap_or(&e.key);
            (e.album.clone(), e.artist.clone(), k.split('|').next().unwrap_or(k).to_string())
        }),
        codec: codecs.first().map(|(e, n)| (e.codec.clone(), n * 100 / v.len())),
    }
}

/// "YYYY-MM-DD" of a day counted from 1970-01-01 (UTC).
pub fn date(days: u64) -> String {
    let z = days as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + (m <= 2) as i64)
}

fn paint(g: &mut Gfx, s: &Stats, label: &str, accent: Color) {
    let (bg, text, dim) = (Color::hex(0x0D0D13), Color::hex(0xF6F4F8), Color::hex(0xB4B0BE));
    let pic = |p: &str, px: u32| crate::img::load_now(p, px);
    let cover = s.album.as_ref().and_then(|a| pic(&a.2, 640)).or_else(|| pic("nova:nocover", 640));
    let pal = cover.as_ref().and_then(|c| c.accent).filter(|_| s.album.is_some()).map_or([accent; 3], |p| p.map(|c| Color { r: c[0], g: c[1], b: c[2], a: 1.0 }));
    let a = pal[0];
    let full = Rect::new(0.0, 0.0, W, H);
    g.clear(bg);
    let (lw, lh) = crate::tv::SIZE;
    if let Some(b) = g.bitmap(lw as u32, lh as u32, &crate::tv::lights(40.0, bg, &pal)) {
        g.image(&b, full, 0.8, None);
    }
    let (x0, x1) = (76.0, W - 76.0);
    if let Some(b) = pic("nova:logo", 128).and_then(|i| g.bitmap(i.w, i.h, &i.px)) {
        g.image(&b, Rect::xywh(x0 - 6.0, 58.0, 60.0, 60.0), 1.0, None);
    }
    g.text("Nova", Rect::new(x0 + 66.0, 58.0, x0 + 300.0, 118.0), 34.0, BOLD, Align::Left, text);
    g.text(tr(label), Rect::new(x0 + 300.0, 58.0, x1, 118.0), 28.0, SEMIBOLD, Align::Right, dim);

    let time = tr("{h} h {m} min").replace("{h}", &(s.secs / 3600).to_string()).replace("{m}", &(s.secs / 60 % 60).to_string());
    g.text(&time, Rect::new(x0, 158.0, x1, 318.0), 124.0, BOLD, Align::Left, text);
    let mut line = vec![tr("{n} plays").replace("{n}", &s.plays.to_string()), tr("{n} artists").replace("{n}", &s.artists.to_string())];
    line.extend(s.codec.as_ref().map(|(c, p)| format!("{p}% {c}")));
    g.text(&line.join("   ·   "), Rect::new(x0, 322.0, x1, 372.0), 31.0, SEMIBOLD, Align::Left, a);

    let c = Rect::xywh(x0, 424.0, 320.0, 320.0);
    g.round(c.inset(-4.0, -4.0), 14.0, Color::hex(0).alpha(0.4));
    if let Some(b) = cover.as_ref().and_then(|i| g.bitmap(i.w, i.h, &i.px)) {
        g.image(&b, c, 1.0, None);
    }
    if let Some((album, artist, _)) = &s.album {
        let x = c.r + 44.0;
        g.text(tr("Most played album"), Rect::new(x, 480.0, x1, 516.0), 24.0, SEMIBOLD, Align::Left, dim);
        let size = (46.0 * (x1 - x) / g.measure(album, 46.0, BOLD, 10_000.0, false).0.max(1.0)).clamp(28.0, 46.0);
        g.text(album, Rect::new(x, 522.0, x1, 592.0), size, BOLD, Align::Left, text);
        g.text(artist, Rect::new(x, 594.0, x1, 644.0), 32.0, SEMIBOLD, Align::Left, a);
    }

    let mid = (x0 + x1) / 2.0;
    let mut list = |x: f32, r: f32, head: &str, rows: Vec<(&str, &str, usize)>| {
        g.text(tr(head), Rect::new(x, 796.0, r, 832.0), 24.0, SEMIBOLD, Align::Left, dim);
        let most = rows.first().map_or(1, |r| r.2).max(1) as f32;
        for (i, (name, sub, n)) in rows.into_iter().enumerate() {
            let y = 848.0 + i as f32 * 80.0;
            g.text(name, Rect::new(x, y, r - 56.0, y + 38.0), 27.0, SEMIBOLD, Align::Left, text);
            g.text(&n.to_string(), Rect::new(r - 56.0, y, r, y + 38.0), 24.0, SEMIBOLD, Align::Right, a);
            if !sub.is_empty() {
                g.text(sub, Rect::new(x, y + 34.0, r, y + 62.0), 19.0, NORMAL, Align::Left, dim);
            }
            g.round(Rect::xywh(x, y + 64.0, r - x, 4.0), 2.0, text.alpha(0.08));
            g.round(Rect::xywh(x, y + 64.0, (r - x) * n as f32 / most, 4.0), 2.0, a.alpha(0.85));
        }
    };
    list(x0, mid - 26.0, "Top artists", s.top_artists.iter().map(|(n, c)| (n.as_str(), "", *c)).collect());
    list(mid + 26.0, x1, "Top tracks", s.top_tracks.iter().map(|(t, a, c)| (t.as_str(), a.as_str(), *c)).collect());
    g.text("foobar2000 + Nova", Rect::new(x0, H - 78.0, x1, H - 40.0), 20.0, NORMAL, Align::Center, dim.alpha(0.7));
}

/// Draws the card into `file`. Runs on the UI thread: it is asked for by hand and takes a fraction of a second.
fn save(s: &Stats, label: &str, accent: Color, file: &std::path::Path) -> Option<()> {
    let mut g = Gfx::new()?;
    let bmp = crate::img::canvas(W as u32, H as u32)?;
    if !g.draw_to(&bmp) || !g.begin(std::ptr::null_mut()) {
        return None;
    }
    paint(&mut g, s, label, accent);
    if !g.end() {
        return None;
    }
    std::fs::create_dir_all(file.parent()?).ok()?;
    crate::img::save_png(&bmp, W as u32, H as u32, file)
}

/// A "Listening card" menu command; the app must not be borrowed.
pub fn run(cmd: u32) -> bool {
    let Some(&(_, days, label, part)) = SPANS.iter().find(|s| s.0 == cmd) else { return false };
    let Some((h, accent)) = crate::ui::with_app(|a| (a.hwnd, a.accent)) else { return true };
    let now = crate::stream::now_secs();
    let s = stats(&crate::diary::load(), now.saturating_sub(days * 86_400));
    let say = |t: &str| {
        let text = crate::gfx::utf16(&format!("{t}\0"));
        unsafe { crate::win::MessageBoxW(h, text.as_ptr(), crate::gfx::utf16("Nova\0").as_ptr(), 0x40 /*MB_ICONINFORMATION*/) };
    };
    if s.plays == 0 {
        say(tr("The listening diary has no plays from this time yet. A track counts once half of it was heard."));
        return true;
    }
    let file = crate::ui::nova_dir("cards").map(|d| d.join(format!("nova-{part}-{}.png", date(now / 86_400))));
    match file.filter(|f| save(&s, label, accent, f).is_some()) {
        Some(f) => crate::ui::open(h, &f.to_string_lossy()),
        None => say(tr("The card could not be saved.")),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn play(at: u64, artist: &str, title: &str, album: &str, codec: &str) -> Entry {
        Entry { at, secs: 200, artist: artist.into(), title: title.into(), album: album.into(), codec: codec.into(), key: format!("file://C:\\m\\{title}.flac|2"), ..Default::default() }
    }
    fn plays() -> Vec<Entry> {
        vec![
            play(10, "Old", "Gone", "Past", "MP3"),
            play(100, "Air", "Sexy Boy", "Moon Safari", "FLAC"),
            play(110, "air", "Remember", "Moon Safari", "FLAC"),
            play(120, "Zero 7", "Destiny", "Simple Things", "MP3"),
            play(130, "Zero 7", "Destiny", "Simple Things", "FLAC"),
            play(140, "Air", "Sexy Boy", "", "FLAC"),
        ]
    }

    #[test]
    fn counts_the_span() {
        let s = stats(&plays(), 100);
        assert_eq!((s.plays, s.artists, s.secs), (5, 2, 1000));
        assert_eq!(s.top_artists, [("Air".to_string(), 3), ("Zero 7".to_string(), 2)]);
        assert_eq!((s.top_tracks.len(), s.top_tracks[0].2), (3, 2));
        assert_eq!(s.codec, Some(("FLAC".to_string(), 80)));
        assert_eq!(s.album.unwrap().2, "C:\\m\\Sexy Boy.flac");
        assert_eq!(stats(&plays(), 1000).plays, 0);
        assert_eq!((date(0), date(19_782), date(20_820)), ("1970-01-01".into(), "2024-02-29".into(), "2027-01-02".into()));
    }

    #[test]
    fn draws_a_png() {
        let f = std::env::temp_dir().join(format!("nova-card-test-{}", std::process::id())).join("card.png");
        assert!(save(&stats(&plays(), 0), "Last 7 days", Color::hex(0xE0A050), &f).is_some());
        let b = std::fs::read(&f).unwrap();
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
        assert!(b.starts_with(b"\x89PNG") && b.len() > 20_000, "{}", b.len());
        assert_eq!((&b[16..20], &b[20..24]), (&1080u32.to_be_bytes()[..], &1350u32.to_be_bytes()[..]));
    }
}
