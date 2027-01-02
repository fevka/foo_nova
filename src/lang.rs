//! UI language. English is the source text: every visible string goes through `tr()`.
//! The languages of `BUILTIN` are compiled in (Turkish below, the others in `lang/<code>.rs`);
//! `profile\nova\lang\<code>.lang` files ("English = Translation" per line) add languages or override
//! built-in lines. Web pages mark text as {{English}} and are translated when served.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::RwLock;

mod de;
mod es;
mod fr;
mod it;
mod ja;
mod ko;
mod pl;
mod pt;
mod ru;
mod zh;

/// Code, own name, Windows primary language id, table. Every table has every key of `TR` (tested).
type Table = &'static [(&'static str, &'static str)];
static BUILTIN: [(&str, &str, u16, Table); 11] = [
    ("de", "Deutsch", 0x07, de::T),
    ("es", "Español", 0x0A, es::T),
    ("fr", "Français", 0x0C, fr::T),
    ("it", "Italiano", 0x10, it::T),
    ("ja", "日本語", 0x11, ja::T),
    ("ko", "한국어", 0x12, ko::T),
    ("pl", "Polski", 0x15, pl::T),
    ("pt", "Português (Brasil)", 0x16, pt::T),
    ("ru", "Русский", 0x19, ru::T),
    ("tr", "Türkçe", 0x1F, TR),
    ("zh", "简体中文", 0x04, zh::T),
];

/// Counts language switches, so a window can drop fonts made for the old language.
static GEN: AtomicU32 = AtomicU32::new(0);
pub fn generation() -> u32 {
    GEN.load(Ordering::Relaxed)
}

type Map = HashMap<&'static str, &'static str>;
static CUR: RwLock<Option<Map>> = RwLock::new(None);
static CODE: RwLock<String> = RwLock::new(String::new());

/// The text in the active language; English (the key itself) when there is no translation.
pub fn tr(en: &str) -> &str {
    CUR.read().ok().and_then(|m| m.as_ref().and_then(|m| m.get(en).copied())).unwrap_or(en)
}

/// The text in every built-in language, for searching.
pub fn everywhere(en: &str) -> String {
    BUILTIN.iter().filter_map(|b| b.3.iter().find(|(k, _)| *k == en)).map(|(_, v)| *v).collect::<Vec<_>>().join(" ")
}

pub fn dir() -> Option<PathBuf> {
    crate::fb::profile_path().map(|p| PathBuf::from(p).join("nova").join("lang"))
}

/// The built-in language for a Windows UI language id, else English.
fn for_langid(id: u16) -> &'static str {
    if id & 0x3FF == 0x04 && !matches!(id, 0x0804 | 0x1004) {
        return "en"; // Taiwan, Hong Kong, Macau read traditional characters; the table is simplified
    }
    BUILTIN.iter().find(|b| b.2 == id & 0x3FF).map_or("en", |b| b.0)
}

/// Switches the language: "auto" (Windows UI language), "en", a built-in code or the name of a .lang file.
pub fn set(code: &str) {
    let code = match code {
        "auto" | "" => for_langid(unsafe { crate::win::GetUserDefaultUILanguage() }),
        c => c,
    };
    let mut map: Option<Map> = BUILTIN.iter().find(|b| b.0 == code).map(|b| b.3.iter().copied().collect());
    if code != "en" {
        if let Some(text) = dir().and_then(|d| std::fs::read(d.join(format!("{code}.lang"))).ok()) {
            // shortcut: the file text is leaked so its slices can live in the 'static map; one small leak per language switch
            let text: &'static str = Box::leak(crate::app::decode_text(&text).into_boxed_str());
            let m = map.get_or_insert_with(HashMap::new);
            for (k, v) in parse(text) {
                m.insert(k, v);
            }
        }
    }
    if let Ok(mut c) = CUR.write() {
        *c = map;
    }
    if let Ok(mut c) = CODE.write() {
        *c = code.to_string();
    }
    GEN.fetch_add(1, Ordering::Relaxed);
}

fn parse(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(';'))
        .filter_map(|l| l.split_once(" = ").or_else(|| l.split_once('=')))
        .map(|(k, v)| (k.trim(), v.trim()))
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
}

pub fn code() -> String {
    CODE.read().map(|c| c.clone()).unwrap_or_default()
}
#[cfg(test)]
pub fn choices_builtin() -> impl Iterator<Item = &'static str> {
    BUILTIN.iter().map(|b| b.0)
}

/// Choices for the settings page: auto, English, the built-in ones, then every other .lang file. Writes the
/// translation template the first time so anyone can start a new language from it.
pub fn choices() -> Vec<(String, String)> {
    let mut v = vec![("auto".to_string(), "Auto".to_string()), ("en".into(), "English".into())];
    v.extend(BUILTIN.iter().map(|b| (b.0.to_string(), b.1.to_string())));
    let Some(d) = dir() else { return v };
    if !d.exists() && std::fs::create_dir_all(&d).is_ok() {
        let mut t = String::from(
            "; Nova translation template. Copy this file to <language>.lang (for example nl.lang),\r\n\
             ; write the translation after each '=' and pick the language in Settings > Appearance.\r\n\
             ; Lines left empty stay English. A file named like a built-in language (de.lang) overrides its lines.\r\n",
        );
        for (en, _) in TR {
            t.push_str(&format!("{en} = \r\n"));
        }
        let _ = std::fs::write(d.join("_template.lang"), t);
    }
    let mut files: Vec<String> = std::fs::read_dir(&d)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            (p.extension()?.eq_ignore_ascii_case("lang") && !stem.starts_with('_') && stem != "en" && !BUILTIN.iter().any(|b| b.0 == stem)).then_some(stem)
        })
        .collect();
    files.sort();
    v.extend(files.into_iter().map(|f| (f.clone(), f)));
    v
}

/// Replaces every {{English}} in a web page with the active translation (quotes made safe for JS strings).
pub fn localize(page: &str) -> String {
    let mut out = String::with_capacity(page.len());
    let mut rest = page;
    while let Some(i) = rest.find("{{") {
        let Some(j) = rest[i..].find("}}") else { break };
        out.push_str(&rest[..i]);
        out.push_str(&tr(&rest[i + 2..i + j]).replace('\'', "’").replace('<', "&lt;"));
        rest = &rest[i + j + 2..];
    }
    out.push_str(rest);
    out
}

/// Built-in Turkish. Keys must match the English source text exactly.
pub static TR: &[(&str, &str)] = &[
    // main window
    ("Nothing playing yet", "Henüz bir şey çalmıyor"),
    ("Esc: exit   Space: play/pause   ↑↓: track   ←→: seek", "Esc: çık   Boşluk: oynat/duraklat   ↑↓: parça   ←→: sar"),
    ("Playlist", "Çalma listesi"),
    ("Library", "Kütüphane"),
    ("Double-click a track or press ▶", "Bir parçaya çift tıkla ya da ▶'e bas"),
    ("No lyrics found", "Şarkı sözü bulunamadı"),
    ("Lyrics will appear here", "Şarkı sözleri burada görünecek"),
    ("{n} tracks", "{n} parça"),
    ("{n} albums", "{n} albüm"),
    ("This playlist is empty — drag files or folders here or add them from the ☰ menu", "Bu liste boş — dosya veya klasörleri buraya sürükleyin ya da ☰ menüsünden ekleyin"),
    ("No tracks match the search", "Aramaya uyan parça yok"),
    ("(no album)", "(albüm yok)"),
    ("Your library looks empty", "Kütüphane boş görünüyor"),
    ("Add your music folders and albums show up here as a grid", "Müzik klasörlerini ekleyince albümler burada ızgara olarak görünür"),
    ("Add folder…", "Klasör ekle…"),
    ("No albums match the search", "Aramaya uyan albüm yok"),
    ("Show spectrum", "Spektrumu aç"),
    ("Search: song, artist, album", "Ara: şarkı, sanatçı, albüm"),
    ("In order", "Sıralı"),
    ("Repeat playlist", "Listeyi tekrarla"),
    ("Repeat track", "Parçayı tekrarla"),
    ("Random", "Rastgele"),
    ("Shuffle tracks", "Karışık (parça)"),
    ("Shuffle albums", "Karışık (albüm)"),
    ("Shuffle folders", "Karışık (klasör)"),
    ("NOW PLAYING", "ŞİMDİ ÇALIYOR"),
    ("Copied: ", "Kopyalandı: "),
    // menus
    ("File", "Dosya"),
    ("Edit", "Düzen"),
    ("View", "Görünüm"),
    ("Playback", "Çalma"),
    ("Help", "Yardım"),
    ("New playlist", "Yeni liste"),
    ("Rename\tF2", "Yeniden adlandır\tF2"),
    ("Duplicate", "Çoğalt"),
    ("Move up", "Yukarı taşı"),
    ("Move down", "Aşağı taşı"),
    ("Sort", "Sırala"),
    ("Undo\tCtrl+Z", "Geri al\tCtrl+Z"),
    ("Redo\tCtrl+Y", "Yinele\tCtrl+Y"),
    ("Delete playlist", "Listeyi sil"),
    ("Delete the playlist \"{name}\" ({n} tracks)?", "\"{name}\" listesi ({n} parça) silinsin mi?"),
    ("Play", "Oynat"),
    ("Pause", "Duraklat"),
    // signal path popover
    ("Signal path", "Sinyal yolu"),
    ("Source", "Kaynak"),
    ("Gain tags", "Kazanç etiketi"),
    ("Track", "Parça"),
    ("Not scanned", "Taranmamış"),
    ("Track gain", "Parça kazancı"),
    ("Album gain", "Albüm kazancı"),
    ("By playback order", "Çalma sırasına göre"),
    ("apply gain", "kazancı uygula"),
    ("apply gain, prevent clipping", "kazancı uygula, kırpılmayı önle"),
    ("prevent clipping only", "yalnız kırpılmayı önle"),
    ("None", "Yok"),
    ("Output", "Çıkış"),
    ("Exclusive mode: the Windows mixer is bypassed", "Özel mod: Windows karıştırıcısı atlanır"),
    ("Open folder", "Klasörü aç"),
    ("Remove from playlist", "Listeden kaldır"),
    ("Artist / album / track", "Sanatçı / albüm / parça"),
    ("Title", "Başlık"),
    ("Album", "Albüm"),
    ("Year", "Yıl"),
    ("File path", "Dosya yolu"),
    ("Shuffle", "Karıştır"),
    ("{name} (copy)", "{name} (kopya)"),
    ("Settings…", "Ayarlar…"),
    ("Full window", "Tam pencere"),
    ("Mini player", "Mini oynatıcı"),
    ("TV mode (F11)", "TV modu (F11)"),
    ("TV mode", "TV modu"),
    ("Theme", "Tema"),
    ("Open themes folder…", "Tema klasörünü aç…"),
    ("Language", "Dil"),
    ("Live frequency bars in the bottom bar, drawn only while playing.", "Alt çubukta canlı frekans çubukları; yalnızca çalarken çizilir."),
    ("The accent colour follows the album art.", "Vurgu rengi albüm kapağına uyar."),
    ("Picture…", "Resim…"),
    ("Darken picture / cover", "Resmi / kapağı koyulaştır"),
    ("A small strip at the screen edge; hover it for the controls.", "Ekran kenarında küçük bir şerit; kontroller için üstüne gel."),
    ("With the hub on, X keeps foobar running. Quit: Menu > File > Exit.", "Hub açıkken X foobar'ı kapatmaz. Çıkış: Menü > File > Exit."),
    ("Style", "Stil"),
    ("Size", "Boyut"),
    ("Align", "Hiza"),
    ("Layer", "Katman"),
    ("Phone and tablet remote, protected by a key. Windows Firewall may ask.", "Telefon ve tabletten kumanda, anahtarla korunur. Windows Güvenlik Duvarı sorabilir."),
    ("For overlays that read a file. Off: nothing is written to disk.", "Dosya okuyan overlay'ler için. Kapalı: diske hiçbir şey yazılmaz."),
    ("Request cooldown", "İstek bekleme süresi"),
    ("COPY TO CLIPBOARD", "PANOYA KOPYALA"),
    ("Show", "Göster"),
    ("Auto-hide", "Otomatik gizle"),
    ("Changes reach OBS at once; the address stays the same.", "Değişiklikler OBS'e anında yansır; adres değişmez."),
    ("Stream Deck, phone remote and OBS overlays. Off: no port is opened.", "Stream Deck, telefon kumandası ve OBS overlay'leri. Kapalı: hiçbir port açılmaz."),
    ("STREAM DECK", "STREAM DECK"),
    ("CORNERS", "KÖŞELER"),
    ("Sharp", "Keskin"),
    ("Round", "Yuvarlak"),
    ("SPECTRUM", "SPEKTRUM"),
    ("Bars", "Çubuk"),
    ("Thin", "İnce"),
    ("Peaks", "Tepe"),
    ("Copy OBS overlay URL", "OBS overlay adresini kopyala"),
    ("Copy now-playing URL (bot / !song)", "Şimdi çalıyor adresini kopyala (bot / !song)"),
    ("Copy song request URL (bot / !sr)", "Şarkı isteği adresini kopyala (bot / !sr)"),
    ("Copy remote URL", "Kumanda adresini kopyala"),
    ("Open remote in browser", "Kumandayı tarayıcıda aç"),
    ("Allow network access (phone, tablet)", "Ağdan erişime izin ver (telefon, tablet)"),
    ("Accept song requests", "Şarkı isteklerini kabul et"),
    ("Stream safe mode (skip NOSTREAM-tagged tracks)", "Yayın güvenli mod (NOSTREAM etiketlileri atla)"),
    ("Open stream files folder…", "Yayın dosyaları klasörünü aç…"),
    ("Streamer kit", "Yayıncı kiti"),
    // themes and styles
    ("Vinyl", "Vinil"),
    ("High contrast", "Yüksek kontrast"),
    ("Cyber", "Siber"),
    ("Card", "Kart"),
    ("Bottom band", "Alt bant"),
    ("Glass", "Cam"),
    // settings: sections
    ("Settings", "Ayarlar"),
    ("Appearance", "Görünüm"),
    ("Designer", "Tasarım"),
    ("Hub style", "Hub stili"),
    ("About", "Hakkında"),
    // settings: appearance
    ("THEME", "TEMA"),
    ("WINDOW", "PENCERE"),
    ("LANGUAGE", "DİL"),
    ("Auto", "Otomatik"),
    ("Other languages: copy profile\\nova\\lang\\_template.lang to <code>.lang and fill it in; it shows up here.", "Diğer diller: profile\\nova\\lang\\_template.lang dosyasını <kod>.lang adıyla kopyalayıp doldur; burada görünür."),
    ("Spectrum", "Spektrum"),
    ("Waveform seek bar", "Dalga biçimli ilerleme çubuğu"),
    ("Draws the track's waveform as the seek bar. It fills in as the track plays and is remembered for next time.", "İlerleme çubuğu olarak parçanın dalga biçimini çizer. Parça çaldıkça dolar ve bir dahaki sefer için saklanır."),
    ("Clear queue", "Sırayı temizle"),
    ("The queue is empty — press Q on a track or middle-click it", "Sıra boş — bir parçada Q'ya basın ya da orta tuşla tıklayın"),
    ("Sleep timer", "Uyku zamanlayıcısı"),
    ("End of current track", "Çalan parçanın sonunda"),
    ("After 1 more track", "1 parça daha sonra"),
    ("After {n} more tracks", "{n} parça daha sonra"),
    ("end of track", "parça sonu"),
    ("Fade out over the last 10 s", "Son 10 saniyede sesi kıs"),
    ("Playing", "Çalıyor"),
    ("Paused", "Duraklatıldı"),
    ("Stopped", "Durduruldu"),
    ("Press", "Bas"),
    ("Live frequency bars in the bottom bar (drawn only while playing).", "Alt çubukta canlı frekans çubukları (yalnızca çalarken çizilir)."),
    // settings: designer
    ("Edit the current theme; the player changes as you go. Save keeps it as a theme file of its own.", "Mevcut temayı düzenle; oynatıcı sen değiştirdikçe değişir. Kaydet, onu ayrı bir tema dosyası olarak saklar."),
    ("COLOURS (CLICK TO CHANGE)", "RENKLER (DEĞİŞTİRMEK İÇİN TIKLA)"),
    ("Background", "Arka plan"),
    ("Panels", "Paneller"),
    ("Lines", "Çizgiler"),
    ("Text", "Yazı"),
    ("Secondary", "İkincil"),
    ("Faint", "Soluk"),
    ("Accent", "Vurgu"),
    ("from cover", "kapaktan"),
    ("STYLE", "STİL"),
    ("Flat", "Düz"),
    ("GLOW", "IŞILTI"),
    ("Off", "Kapalı"),
    ("Soft", "Hafif"),
    ("Download lyrics", "Şarkı sözlerini indir"),
    ("Missing lyrics come from LRCLIB (lrclib.net) and are saved to profile\\lyrics.", "Eksik sözler LRCLIB'den (lrclib.net) gelir ve profile\\lyrics klasörüne kaydedilir."),
    ("Open album", "Albümü aç"),
    ("Albums", "Albümler"),
    ("Artists", "Sanatçılar"),
    ("Genres", "Türler"),
    ("Years", "Yıllar"),
    ("Folders", "Klasörler"),
    ("Most played", "En çok çalınan"),
    ("Recently added", "Son eklenen"),
    ("Artist", "Sanatçı"),
    ("Date added", "Eklenme tarihi"),
    ("(unknown)", "(bilinmiyor)"),
    ("{n} entries", "{n} kayıt"),
    ("Nothing matches the search", "Aramaya uyan bir şey yok"),
    ("Open", "Aç"),
    ("Play next", "Sıradaki olarak çal"),
    ("Add to playlist", "Listeye ekle"),
    ("Added {n} tracks to \"{name}\"", "\"{name}\" listesine {n} parça eklendi"),
    ("New smart playlist…", "Yeni akıllı liste…"),
    ("New smart playlist", "Yeni akıllı liste"),
    ("Smart playlist", "Akıllı liste"),
    ("Name", "Ad"),
    ("Query", "Sorgu"),
    (
        "Examples:  %rating% GREATER 3     genre HAS rock AND %date% GREATER 1999     %added% DURING LAST 2 WEEKS SORT BY %album%",
        "Örnekler:  %rating% GREATER 3     genre HAS rock AND %date% GREATER 1999     %added% DURING LAST 2 WEEKS SORT BY %album%",
    ),
    ("Create", "Oluştur"),
    ("Cancel", "İptal"),
    ("The query is empty or too long.", "Sorgu boş ya da çok uzun."),
    ("A quotation mark or % is not closed.", "Bir tırnak işareti ya da % kapatılmamış."),
    ("Only \"SORT BY pattern\" is supported here.", "Burada yalnızca \"SORT BY kalıp\" desteklenir."),
    (
        "Nova could not verify this query. Operators are upper case; put plain text in quotation marks.",
        "Nova bu sorguyu doğrulayamadı. İşleçler büyük harfle yazılır; düz metni tırnak içine al.",
    ),
    (
        "Open it in foobar2000's search window instead? It checks any query, and its ⋯ menu has \"Create autoplaylist\".",
        "Bunun yerine foobar2000'in arama penceresinde açılsın mı? O her sorguyu denetler; ⋯ menüsünde \"Create autoplaylist\" vardır.",
    ),
    ("Stop after current", "Bu parçadan sonra dur"),
    ("Medium", "Orta"),
    ("Strong", "Güçlü"),
    ("BACKGROUND", "ARKA PLAN"),
    ("Colour", "Renk"),
    ("Blurred cover", "Bulanık kapak"),
    ("Picture", "Resim"),
    ("Choose picture…", "Resim seç…"),
    ("DARKEN THE PICTURE / COVER", "RESMİ / KAPAĞI KOYULAŞTIR"),
    ("Accent from cover", "Vurguyu kapaktan al"),
    ("Save as theme…", "Tema olarak kaydet…"),
    ("Undo changes", "Değişiklikleri geri al"),
    ("Pick the accent colour", "Vurgu rengini seç"),
    ("Pictures", "Resimler"),
    ("Saved theme: ", "Tema kaydedildi: "),
    ("Could not save the theme", "Tema kaydedilemedi"),
    // settings: hub
    ("A small strip at the screen edge. Hover it to grow it and show the controls.", "Ekranın kenarında küçük şerit. Üstüne gelince büyür, kontroller açılır."),
    ("Show on track change", "Parça değişince göster"),
    ("On a new song the strip springs open for a few seconds.", "Yeni şarkıda şerit birkaç saniye esneyip büyür."),
    ("Hide in full screen", "Tam ekranda gizle"),
    ("Hidden while a game or video covers the whole screen.", "Oyun ya da video tüm ekranı kaplarken şerit görünmez."),
    ("Close to the taskbar", "Kapatınca görev çubuğuna küçült"),
    ("With the hub on, X does not quit foobar. To quit: Menu > File > Exit.", "Hub açıkken X foobar'ı kapatmaz. Çıkmak için: Menü > File > Exit."),
    ("LAYER", "KATMAN"),
    ("Always on top", "Her zaman üstte"),
    ("Normal", "Normal"),
    ("Below windows", "Pencerelerin altında"),
    ("Tip: right-click the strip to open this window, the mouse wheel changes the volume. The corner button on the open card sends the main window to the taskbar or brings it back.", "İpucu: şeride sağ tıklamak bu pencereyi açar, fare tekerleği sesi değiştirir. Açık karttaki köşe düğmesi ana pencereyi görev çubuğuna küçültür ya da geri getirir."),
    ("MODE", "MOD"),
    ("Island", "Ada"),
    ("Compact", "Kompakt"),
    ("Control", "Kontrol"),
    ("Black", "Siyah"),
    ("White", "Beyaz"),
    ("SIZE", "BOYUT"),
    ("POSITION", "KONUM"),
    ("Bottom", "Alt"),
    ("Top", "Üst"),
    ("ALIGN", "YATAY"),
    ("Left", "Sol"),
    ("Centre", "Orta"),
    ("Right", "Sağ"),
    ("Island: one line, hover opens the card. Compact: cover and bars only. Control: previous/play/next and progress on the line; it does not pop open, click to open the card. In Glass, Windows draws the blur.", "Ada: tek satır, üstüne gelince kart açılır. Kompakt: yalnız kapak ve çubuklar. Kontrol: satırda önceki/oynat/sonraki ve ilerleme; açılmaz, tıklayınca kart açılır. Cam stilinde bulanıklığı Windows çizer."),
    // settings: streamer kit
    ("Allow network access", "Ağdan erişime izin ver"),
    ("Remote control from phone and tablet. Protected by a key; Windows Firewall may ask.", "Telefon ve tabletten kumanda. Anahtarla korunur; Windows güvenlik duvarı izin isteyebilir."),
    ("A chat bot adds the track to the queue with !sr.", "Sohbet botu !sr komutuyla parçayı sıraya ekler."),
    ("Stream safe mode", "Yayın güvenli mod"),
    ("Tracks tagged NOSTREAM are skipped automatically.", "NOSTREAM etiketli parçalar yayında otomatik atlanır."),
    ("Write nowplaying.json", "nowplaying.json yaz"),
    ("For overlays that read a file (NowPlaying etc.). Off: nothing is written to disk.", "Dosya okuyan overlay'ler için (NowPlaying vb.). Kapalıyken diske hiç yazılmaz."),
    ("Writing: ", "Yazılıyor: "),
    ("REQUEST COOLDOWN (PER VIEWER)", "İSTEK BEKLEME SÜRESİ (KİŞİ BAŞI)"),
    ("{n} s", "{n} sn"),
    ("{n} min", "{n} dk"),
    ("ADDRESSES (CLICK TO COPY)", "ADRESLER (TIKLA, PANOYA KOPYALANIR)"),
    ("Now playing (!song)", "Şimdi çalıyor (!song)"),
    ("Song request (!sr)", "Şarkı isteği (!sr)"),
    ("Remote address", "Kumanda adresi"),
    ("Scan with your phone", "Telefonunla tara"),
    ("Phone does not open the page? Allow foobar2000 in Windows Firewall; phone and PC must be on the same network.", "Telefon sayfayı açmıyor mu? Windows Güvenlik Duvarı'nda foobar2000'e izin ver; telefon ve bilgisayar aynı ağda olmalı."),
    ("Turn on the web server and network access to get a QR code for your phone.", "Telefonun için QR kod: web sunucusunu ve ağdan erişimi aç."),
    ("No local network address was found.", "Yerel ağ adresi bulunamadı."),
    ("Stream files folder…", "Yayın dosyaları klasörü…"),
    // settings: requests & discord, their chat replies and web page texts
    ("Requests & Discord", "İstekler ve Discord"),
    ("Request moderation, history, Discord…", "İstek onayı, geçmiş, Discord…"),
    ("Approve requests first", "İstekleri önce onayla"),
    ("Requests wait below and on the phone remote until you approve them.", "İstekler, sen onaylayana kadar aşağıda ve telefon kumandasında bekler."),
    ("Longest requested track", "İstenebilecek en uzun parça"),
    ("No limit", "Sınırsız"),
    ("Banned users", "Yasaklı kullanıcılar"),
    ("Chat names separated by commas. Empty: nobody is banned.", "Virgülle ayrılmış sohbet adları. Boş: kimse yasaklı değil."),
    ("Banned words and tracks", "Yasaklı kelimeler ve parçalar"),
    ("Words separated by commas; a request or track with one is refused.", "Virgülle ayrılmış kelimeler; birini içeren istek ya da parça reddedilir."),
    ("Change", "Değiştir"),
    ("Save play history", "Çalma geçmişini kaydet"),
    ("Keeps the last 100 tracks in profile\\nova\\history.txt.", "Son 100 parçayı profile\\nova\\history.txt dosyasında tutar."),
    ("Discord Rich Presence", "Discord Rich Presence"),
    ("Shows the playing track on your Discord profile as \"Listening to\".", "Çalan parçayı Discord profilinde \"Dinliyor\" olarak gösterir."),
    ("Needs a Discord application ID (next row) before it can show anything.", "Bir şey gösterebilmesi için Discord uygulama kimliği gerekir (alt satır)."),
    ("Discord application ID", "Discord uygulama kimliği"),
    ("discord.com/developers/applications > New Application > Application ID", "discord.com/developers/applications > New Application > Application ID"),
    ("WAITING FOR APPROVAL", "ONAY BEKLEYENLER"),
    ("No requests are waiting.", "Bekleyen istek yok."),
    ("+{n} more", "+{n} tane daha"),
    ("Extras", "Ekler"),
    ("Lyric line", "Söz satırı"),
    ("Next up", "Sıradaki"),
    ("Requested by", "İsteyen"),
    ("@{user} cannot make requests.", "@{user} istek yapamaz."),
    ("That request is not allowed.", "Bu isteğe izin verilmiyor."),
    ("That track is too long (limit: {n} min).", "Bu parça çok uzun (sınır: {n} dk)."),
    ("Request received: {name} · waiting for approval", "İstek alındı: {name} · onay bekliyor"),
    ("The queue is empty.", "Sıra boş."),
    ("Up next: ", "Sırada: "),
    ("Last played: ", "Son çalan: "),
    ("Nothing was played before this.", "Bundan önce bir şey çalmadı."),
    ("History", "Geçmiş"),
    ("Requests", "İstekler"),
    ("Recently played", "Son çalınanlar"),
    ("Nothing played yet", "Henüz bir şey çalmadı"),
    ("Approve", "Onayla"),
    ("Reject", "Reddet"),
    // settings: overlay
    ("Bottom left", "Sol alt"),
    ("Bottom right", "Sağ alt"),
    ("Top left", "Sol üst"),
    ("Top right", "Sağ üst"),
    ("SHOW", "GÖSTER"),
    ("Cover", "Kapak"),
    ("Progress", "İlerleme"),
    ("Time", "Süre"),
    ("SHOW ON TRACK CHANGE, THEN HIDE", "PARÇA DEĞİŞİNCE GÖSTER, SONRA GİZLE"),
    ("Always", "Hep açık"),
    ("Changes reach the overlay in OBS at once; the address stays the same. A style in the address such as ?style=glass makes that source ignore this choice.", "Değişiklikler OBS'teki overlay'e anında yansır; adres değişmez. Adrese ?style=glass gibi bir stil yazılırsa o kaynak bu seçimi yok sayar."),
    ("Copy overlay URL", "Overlay adresini kopyala"),
    // settings: stream deck
    ("Nova speaks Beefweb's API at the same address. Your Stream Deck plugins (Foobar2000 Control, Foobar2000 Knobs) connect straight to Nova without another component.", "Nova, Beefweb'in API'sini aynı adreste konuşur. Stream Deck eklentilerin (Foobar2000 Control, Foobar2000 Knobs) ayrı bir bileşen kurmadan doğrudan Nova'ya bağlanır."),
    ("CONNECTION", "BAĞLANTI"),
    ("Listening: ", "Dinleniyor: "),
    ("Not running: another program holds the port, often the Beefweb plugin. Remove it: Nova has the same API.", "Çalışmıyor: port başka bir programda, çoğu zaman Beefweb eklentisinde. Onu kaldır: Nova aynı API'yi veriyor."),
    ("Note: 8880 was taken. Point FOOBAR_BASE in the plugins to this port, or close the program using 8880.", "Not: 8880 doluydu. Eklentilerdeki FOOBAR_BASE adresini bu porta çevir ya da 8880'i kullanan programı kapat."),
    ("Network address: ", "Ağdaki adres: "),
    (" (key required)", " (anahtar gerekir)"),
    ("SUPPORTED BUTTONS", "DESTEKLENEN DÜĞMELER"),
    ("Play / Pause, Stop, Next / Previous, Random, Volume +/− and mute, Volume knob, Seek, Playback order, Playlist select and browse, Now playing + cover, Favourite playlist, Sleep timer.", "Oynat / Duraklat, Dur, İleri / Geri, Rastgele, Ses +/− ve sessiz, Ses düğmesi (knob), Sarma, Çalma sırası, Playlist seçme ve gezinme, Şimdi çalıyor + kapak, Favori playlist, Uyku zamanlayıcı."),
    // settings: about
    ("A foobar2000 interface written from scratch in pure Rust. No outside components; it uses no CPU when idle and draws only when something changes.", "foobar2000 için sıfırdan, saf Rust ile yazılmış arayüz. Dış bileşen yok; boştayken işlemci kullanmaz, yalnızca bir şey değiştiğinde çizer."),
    ("Settings file", "Ayar dosyası"),
    ("Themes", "Temalar"),
    ("Languages", "Diller"),
    ("Stream files", "Yayın dosyaları"),
    ("Shortcuts", "Kısayollar"),
    ("F11 TV mode · Esc full window · Space play/pause", "F11 TV modu · Esc tam pencere · Boşluk oynat/duraklat"),
    // song requests (chat bot replies)
    ("Song requests are closed right now.", "Şarkı istekleri şu an kapalı."),
    ("Usage: !sr artist or song title", "Kullanım: !sr sanatçı ya da şarkı adı"),
    ("The player is not ready.", "Oynatıcı hazır değil."),
    ("The request queue is full, try again in a bit.", "İstek sırası dolu, biraz sonra tekrar dene."),
    ("@{user} wait a bit: you can request again in {n} s.", "@{user} biraz bekle: {n} sn sonra yeni istek atabilirsin."),
    ("\"{q}\" was not found in the library.", "\"{q}\" kütüphanede bulunamadı."),
    ("Queued: {name} · position {n}", "Sıraya eklendi: {name} · sırada {n}"),
    ("Nova: access key required (copy the remote URL from the Nova menu).", "Nova: erişim anahtarı gerekli (Nova menüsünden kumanda adresini kopyala)."),
    // web pages ("en" is the page's lang attribute)
    ("en", "tr"),
    ("Nova Remote", "Nova Kumanda"),
    ("Connection", "Bağlantı"),
    ("Position", "Konum"),
    ("Previous", "Önceki"),
    ("Play/pause", "Oynat/duraklat"),
    ("Next", "Sonraki"),
    ("Stop", "Durdur"),
    ("Volume", "Ses"),
    ("Playback order", "Çalma sırası"),
    ("List", "Liste"),
    ("Visuals", "Görsel"),
    ("Visualizer", "Görselleştirici"),
    ("Spectrogram", "Spektrogram"),
    ("Meters", "Seviye"),
    ("Scope", "Osiloskop"),
    ("Ridges", "Sırtlar"),
    ("Tunnel", "Tünel"),
    ("Play something to see the visuals", "Görselleri görmek için bir şey çal"),
    ("dB · bar: RMS · line: peak · marker: peak hold", "dB · çubuk: RMS · çizgi: tepe · işaret: tepe tutma"),
    ("LIBRARY LAYOUT", "KÜTÜPHANE GÖRÜNÜMÜ"),
    ("Large grid", "Büyük ızgara"),
    ("Small grid", "Küçük ızgara"),
    ("Web server", "Web sunucusu"),
    ("Stream Deck, phone remote and OBS overlays. Off: no port is opened, nothing listens.", "Stream Deck, telefon kumandası ve OBS overlay'leri. Kapalı: hiçbir port açılmaz, hiçbir şey dinlemez."),
    ("Off: no port is open.", "Kapalı: hiçbir port açık değil."),
    ("Off: OBS shows nothing until the web server is on.", "Kapalı: web sunucusu açılana kadar OBS'te hiçbir şey görünmez."),
    ("Off: remote, song requests and Stream Deck do not work until it is on.", "Kapalı: açılana kadar kumanda, şarkı istekleri ve Stream Deck çalışmaz."),
    ("Open in browser", "Tarayıcıda aç"),
    ("Search", "Ara"),
    ("Show more", "Daha fazla göster"),
    ("Song, artist, album…", "Şarkı, sanatçı, albüm…"),
    ("Not playing", "Çalmıyor"),
    ("Added to queue", "Sıraya eklendi"),
    ("Now playing", "Şimdi çalıyor"),
    ("Queue", "Sıra"),
    ("No results", "Sonuç yok"),
    ("Light", "Açık"),
    ("Midnight", "Gece yarısı"),
    ("Neon", "Neon"),
    ("Hologram", "Hologram"),
    ("Aurora", "Aurora"),
    ("AMOLED", "AMOLED"),
    ("Nova theme (*.ini)", "Nova teması (*.ini)"),
    ("My theme", "Temam"),
    ("Muted", "Sessiz"),
    ("Menu", "Menü"),
    ("Minimize", "Küçült"),
    ("Maximize / restore", "Büyüt / geri yükle"),
    ("Close", "Kapat"),
    ("Play / pause", "Oynat / duraklat"),
    ("Equalizer", "Ekolayzer"),
    ("Output device", "Çıkış aygıtı"),
    ("Mute", "Sesi kapat"),
    ("Add files, folders, playlists", "Dosya, klasör, liste ekle"),
    ("Remaining time / track length", "Kalan süre / parça süresi"),
    ("Add files…", "Dosya ekle…"),
    ("Add location…", "Konum ekle…"),
    ("Load playlist…", "Liste yükle…"),
    ("Save playlist…", "Listeyi kaydet…"),
    ("Add to queue\tQ", "Sıraya ekle\tQ"),
    ("Remove from queue", "Sıradan çıkar"),
    ("Remove from playlist\tDel", "Listeden kaldır\tDel"),
    // services: scrobbling, update check, backup, crash notice
    ("Services", "Servisler"),
    ("Scrobble to ListenBrainz", "ListenBrainz'e scrobble et"),
    ("Sends the artist, title, album and length of what you play to listenbrainz.org. Off: nothing is sent.", "Çaldığın parçanın sanatçısını, adını, albümünü ve süresini listenbrainz.org'a gönderir. Kapalı: hiçbir şey gönderilmez."),
    ("ListenBrainz token", "ListenBrainz anahtarı (token)"),
    ("Saved. It is never shown and is left out of backups.", "Kayıtlı. Hiç gösterilmez ve yedeklere girmez."),
    ("Not set. Copy your user token from listenbrainz.org/settings, then paste it here.", "Ayarlı değil. Kullanıcı anahtarını listenbrainz.org/settings sayfasından kopyala, sonra buraya yapıştır."),
    ("Paste token from clipboard", "Anahtarı panodan yapıştır"),
    ("Remove token", "Anahtarı sil"),
    ("The clipboard does not hold a ListenBrainz token. Copy it from listenbrainz.org/settings first.", "Panoda ListenBrainz anahtarı yok. Önce listenbrainz.org/settings sayfasından kopyala."),
    ("Check for updates", "Güncellemeleri denetle"),
    ("Once a day at start-up Nova asks GitHub for the newest release. Nothing is downloaded or installed.", "Nova günde bir kez, açılışta GitHub'a en yeni sürümü sorar. Hiçbir şey indirilmez ya da kurulmaz."),
    ("Update available: {v}", "Güncelleme var: {v}"),
    ("Open release page", "Sürüm sayfasını aç"),
    ("BACKUP", "YEDEK"),
    ("Export settings…", "Ayarları dışa aktar…"),
    ("Import settings…", "Ayarları içe aktar…"),
    ("Reset to defaults", "Varsayılanlara dön"),
    ("Nova settings backup (*.novabackup)", "Nova ayar yedeği (*.novabackup)"),
    ("Settings saved to: ", "Ayarlar kaydedildi: "),
    ("Could not write the backup file.", "Yedek dosyası yazılamadı."),
    ("This file is not a Nova settings backup.", "Bu dosya bir Nova ayar yedeği değil."),
    ("Replace the current settings with this backup? Themes and languages with the same name are overwritten.", "Mevcut ayarlar bu yedekle değiştirilsin mi? Aynı adlı temaların ve dillerin üzerine yazılır."),
    ("Reset all Nova settings to their defaults? Your themes and language files are kept.", "Tüm Nova ayarları varsayılanlara döndürülsün mü? Temaların ve dil dosyaların korunur."),
    ("CRASH REPORT", "ÇÖKME RAPORU"),
    ("Nova recovered from a crash", "Nova bir çökmeden sonra yeniden açıldı"),
    ("Nova recovered from a crash: see the ☰ menu", "Nova bir çökmeden sonra yeniden açıldı: ☰ menüsüne bak"),
    ("Open log", "Günlüğü aç"),
    ("Copy report", "Raporu kopyala"),
    ("Dismiss", "Yoksay"),
    ("Columns", "Sütunlar"),
    ("Pattern", "Desen"),
    ("Add column", "Sütun ekle"),
    ("Extra playlist columns, each a foobar2000 title formatting pattern such as %bpm%, %mood%, %codec%, %play_count% or %genre%.", "Çalma listesine ek sütunlar; her biri %bpm%, %mood%, %codec%, %play_count% ya da %genre% gibi bir foobar2000 başlık biçimlendirme desenidir."),
    ("A click on a column name above the playlist sorts the playlist by it. Columns that do not fit the window are hidden from the right.", "Listenin üstündeki bir sütun adına tıklamak listeyi o sütuna göre sıralar. Pencereye sığmayan sütunlar sağdan başlayarak gizlenir."),
    ("Find covers online", "Kapakları internette bul"),
    ("Adds \"Find cover online\" to the menu of an album without a cover: it asks MusicBrainz and saves the picture as cover.jpg in the album's folder.", "Kapaksız bir albümün menüsüne \"Kapağı internette bul\" ekler: MusicBrainz'e sorar ve resmi albümün klasörüne cover.jpg olarak kaydeder."),
    ("Find cover online", "Kapağı internette bul"),
    ("Cover saved: ", "Kapak kaydedildi: "),
    ("This album already has a cover file", "Bu albümün zaten bir kapak dosyası var"),
    ("No cover found online for this album", "Bu albüm için internette kapak bulunamadı"),
    ("Cover search failed: MusicBrainz or the Cover Art Archive could not be reached", "Kapak araması başarısız: MusicBrainz'e ya da Cover Art Archive'a ulaşılamadı"),
    ("Could not save the cover in the album's folder", "Kapak albümün klasörüne kaydedilemedi"),
    ("Looking for a cover online…", "Kapak internette aranıyor…"),
    ("A cover search is already running", "Zaten bir kapak araması sürüyor"),
    // Visualizer > Loudness
    ("Loudness", "Gürlük"),
    ("Momentary", "Anlık"),
    ("Short-term", "Kısa süreli"),
    ("Integrated", "Bütünleşik"),
    ("True peak", "Gerçek tepe"),
    ("ITU-R BS.1770 · integrated: this track, while this view is shown · 0 VU = -18 dBFS", "ITU-R BS.1770 · bütünleşik: bu parça, bu görünüm açıkken · 0 VU = -18 dBFS"),
    // artist info
    ("Artist info", "Sanatçı bilgisi"),
    ("Artist info from Wikipedia", "Wikipedia'dan sanatçı bilgisi"),
    ("The person button next to the playing artist opens their Wikipedia summary and photo. Asked for only when you open it; kept in profile\\nova\\bio for 30 days.", "Çalan sanatçının yanındaki kişi düğmesi Wikipedia özetini ve fotoğrafını açar. Yalnızca sen açınca sorulur; 30 gün profile\\nova\\bio klasöründe saklanır."),
    ("Loading artist info…", "Sanatçı bilgisi yükleniyor…"),
    ("Wikipedia has no article about this artist", "Wikipedia'da bu sanatçı hakkında makale yok"),
    ("Could not reach Wikipedia", "Wikipedia'ya ulaşılamadı"),
    ("From Wikipedia, CC BY-SA · open article", "Wikipedia'dan, CC BY-SA · makaleyi aç"),
    // theme packs
    ("Export pack…", "Paketi dışa aktar…"),
    ("Import pack…", "Paket içe aktar…"),
    ("Nova theme pack (*.novatheme)", "Nova tema paketi (*.novatheme)"),
    ("Only your own themes can be exported. Save this one with \"Save as theme…\" in the Designer first.", "Yalnızca kendi temaların dışa aktarılabilir. Önce bunu Tasarım sayfasında \"Tema olarak kaydet…\" ile kaydet."),
    ("Theme pack saved to: ", "Tema paketi kaydedildi: "),
    ("Could not write the theme pack.", "Tema paketi yazılamadı."),
    ("This file is not a Nova theme pack.", "Bu dosya bir Nova tema paketi değil."),
    ("Could not install the theme pack.", "Tema paketi kurulamadı."),
    ("The theme's picture could not be added (missing, over 12 MB or an unsuitable file name); the pack has the colours and settings only.", "Temanın resmi eklenemedi (yok, 12 MB'tan büyük ya da dosya adı uygun değil); pakette yalnızca renkler ve ayarlar var."),
    ("Theme installed: ", "Tema kuruldu: "),
    ("Listening diary", "Dinleme günlüğü"),
    ("Notes the date of every play in profile\\nova\\listens.txt, for the listening card and Rediscover. It stays on this computer.", "Her çalmanın tarihini profile\\nova\\listens.txt dosyasına yazar; dinleme kartı ve Yeniden keşfet bunu kullanır. Bu bilgisayarda kalır."),
    ("Command palette\tCtrl+K", "Komut paleti\tCtrl+K"),
    ("Type a command, song, album, theme, device…", "Komut, şarkı, albüm, tema, cihaz yaz…"),
    ("Nothing found", "Bir şey bulunamadı"),
    ("Random track", "Rastgele parça"),
    ("Radio: more like this track", "Radyo: bu parçaya benzeyenler"),
    ("Sound", "Ses"),
    ("foobar2000 preferences", "foobar2000 tercihleri"),
    ("Sound profile", "Ses profili"),
    ("DSP preset", "DSP ön ayarı"),
    ("Save device and DSP as a profile…", "Cihazı ve DSP'yi profil olarak kaydet…"),
    ("Remove the profile \"{name}\"", "\"{name}\" profilini kaldır"),
    ("This profile's device is not connected.", "Bu profilin cihazı bağlı değil."),
    ("No saved DSP preset is active: the profile will switch the device only. Save your DSP chain under a name in Preferences > DSP Manager to include it.", "Kayıtlı bir DSP ön ayarı etkin değil: profil yalnızca cihazı değiştirecek. DSP'yi de eklemek için zinciri Preferences > DSP Manager'da bir adla kaydet."),
    ("New sound profile", "Yeni ses profili"),
    ("Save", "Kaydet"),
    ("A-B repeat: set A, set B, clear", "A-B tekrarı: A koy, B koy, temizle"),
    ("Moving colours in TV mode", "TV modunda hareketli renkler"),
    ("The cover's colours drift slowly over the background while music plays.", "Müzik çalarken kapağın renkleri arka planda yavaşça gezinir."),
    ("Record in TV mode", "TV modunda plak"),
    ("The cover turns as a record while music plays.", "Müzik çalarken kapak bir plak gibi döner."),
    ("Listening card", "Dinleme kartı"),
    ("Last 7 days", "Son 7 gün"),
    ("Last 30 days", "Son 30 gün"),
    ("Last 12 months", "Son 12 ay"),
    ("{n} plays", "{n} çalma"),
    ("{n} artists", "{n} sanatçı"),
    ("Top artists", "En çok dinlenen sanatçılar"),
    ("Top tracks", "En çok dinlenen parçalar"),
    ("Most played album", "En çok çalınan albüm"),
    ("{h} h {m} min", "{h} sa {m} dk"),
    ("Rediscover", "Yeniden keşfet"),
    ("Health", "Sağlık"),
    ("No cover", "Kapağı yok"),
    ("No ReplayGain", "ReplayGain yok"),
    ("No year", "Yılı yok"),
    ("No genre", "Türü yok"),
    ("Low quality (lossy, under 192 kbps)", "Düşük kalite (kayıplı, 192 kbps altı)"),
    ("Nothing to fix", "Düzeltilecek bir şey yok"),
    ("checking…", "denetleniyor…"),
    ("Galaxy", "Galaksi"),
    ("Horizon", "Ufuk"),
    ("The listening diary has no plays from this time yet. A track counts once half of it was heard.", "Dinleme günlüğünde bu döneme ait çalma henüz yok. Bir parça yarısı dinlenince sayılır."),
    ("The card could not be saved.", "Kart kaydedilemedi."),
    ("OK", "Tamam"),
    ("Yes", "Evet"),
    ("Bass", "Bas"),
    ("Treble", "Tiz"),
    ("Vocal", "Vokal"),
    ("Rock", "Rock"),
    ("Electronic", "Elektronik"),
    ("Auto level", "Otomatik seviye"),
    ("Load…", "Yükle…"),
    ("Save…", "Kaydet…"),
    ("Equalizer preset (*.feq)", "Ekolayzer ayarı (*.feq)"),
    ("This file is not an equalizer preset.", "Bu dosya bir ekolayzer ayarı değil."),
    ("Could not write the file.", "Dosya yazılamadı."),
    ("TV mode screen", "TV modu ekranı"),
    ("Another screen: a window of its own.", "Diğer ekranda ayrı pencere olur."),
    ("All DSPs off", "Tüm DSP'leri kapat"),
    ("Enlarge the cover", "Kapağı büyüt"),
    ("No DSP is active.", "Etkin DSP yok."),
    ("This screen", "Bu ekran"),
    ("Search lyrics online", "Şarkı sözünü internette ara"),
    ("Use another result", "Başka bir sonuç kullan"),
    ("Lyrics 0.5 s earlier", "Sözler 0,5 sn erken"),
    ("Lyrics 0.5 s later", "Sözler 0,5 sn geç"),
    ("Remove these lyrics", "Bu sözleri kaldır"),
    ("What you enter here is sent to LRCLIB (lrclib.net).", "Buraya yazdıkların LRCLIB'e (lrclib.net) gönderilir."),
    ("Searching for lyrics…", "Şarkı sözü aranıyor…"),
    ("LRCLIB could not be reached", "LRCLIB'e ulaşılamadı"),
    ("Synced", "Senkron"),
    ("Not synced", "Senkron değil"),
    ("Replace this lyrics file? Nova did not write it.", "Bu söz dosyası değiştirilsin mi? Onu Nova yazmadı."),
    ("Delete the saved lyrics of this track?", "Bu parçanın kayıtlı sözleri silinsin mi?"),
    // Last.fm, internet radio
    ("Radio", "Radyo"),
    ("Internet radio", "İnternet radyosu"),
    ("Finds stations through radio-browser.info. What you search for goes there, and only while the Radio tab is open.", "İstasyonları radio-browser.info üzerinden bulur. Aradığın metin oraya gider, o da yalnızca Radyo sekmesi açıkken."),
    ("Switch on", "Aç"),
    ("Searching stations…", "İstasyonlar aranıyor…"),
    ("No stations found", "İstasyon bulunamadı"),
    ("radio-browser.info could not be reached. Click the Radio tab to try again.", "radio-browser.info adresine ulaşılamadı. Yeniden denemek için Radyo sekmesine tıkla."),
    ("Popular", "Popüler"),
    ("Trending", "Yükselen"),
    ("Top rated", "En beğenilen"),
    ("Favourites", "Favoriler"),
    ("All languages", "Tüm diller"),
    ("No stations found in this language", "Bu dilde istasyon bulunamadı"),
    ("No favourites yet. Click the star of a station to keep it here.", "Henüz favori yok. Bir istasyonu burada saklamak için yıldızına tıkla."),
    ("Add to favourites", "Favorilere ekle"),
    ("Remove from favourites", "Favorilerden çıkar"),
    ("Copy address", "Adresi kopyala"),
    ("The favourites could not be saved", "Favoriler kaydedilemedi"),
    ("Scrobble to Last.fm", "Last.fm'e scrobble et"),
    ("Sends the artist, title, album and length of what you play to last.fm. Off: nothing is sent.", "Çaldığın parçanın sanatçısını, adını, albümünü ve süresini last.fm'e gönderir. Kapalı: hiçbir şey gitmez."),
    ("Last.fm account", "Last.fm hesabı"),
    ("Create your own API key at last.fm/api/account/create, copy it, then paste it here.", "last.fm/api/account/create sayfasında kendi API anahtarını oluştur, kopyala, sonra buraya yapıştır."),
    ("API key saved. Now copy the shared secret from the same page and paste it.", "API anahtarı kaydedildi. Şimdi aynı sayfadaki gizli anahtarı (shared secret) kopyalayıp yapıştır."),
    ("Keys saved; they are never shown. Connect opens last.fm in your browser.", "Anahtarlar kaydedildi, hiç gösterilmez. Bağlan, last.fm'i tarayıcında açar."),
    ("Contacting Last.fm…", "Last.fm'e bağlanılıyor…"),
    ("Allow Nova in the browser, then come back and press Finish.", "Tarayıcıda Nova'ya izin ver, sonra geri gelip Bitir'e bas."),
    ("Connected as {name}.", "{name} olarak bağlı."),
    ("Paste API key", "API anahtarını yapıştır"),
    ("Paste shared secret", "Gizli anahtarı yapıştır"),
    ("Connect", "Bağlan"),
    ("Finish", "Bitir"),
    ("Disconnect", "Bağlantıyı kes"),
    ("Remove keys", "Anahtarları sil"),
    ("The clipboard does not hold a Last.fm key (32 letters and digits). Copy it from your Last.fm API account page first.", "Panoda bir Last.fm anahtarı yok (32 harf ve rakam). Önce Last.fm API hesabı sayfandan kopyala."),
    ("Last.fm did not accept the API key or the shared secret.", "Last.fm, API anahtarını ya da gizli anahtarı kabul etmedi."),
    ("Not allowed yet: allow Nova in the browser first, then press Finish.", "Henüz izin verilmedi: önce tarayıcıda Nova'ya izin ver, sonra Bitir'e bas."),
    ("Last.fm could not be reached. Try again later.", "Last.fm'e ulaşılamadı. Daha sonra yeniden dene."),
    ("Last.fm has ended the connection. Connect again in the settings.", "Last.fm bağlantıyı sonlandırdı. Ayarlardan yeniden bağlan."),
    ("Love this track on Last.fm", "Bu parçayı Last.fm'de beğen"),
    ("Loved on Last.fm", "Last.fm'de beğenildi"),
    ("Type to find a playlist", "Liste bulmak için yaz"),
    ("No playlist matches", "Eşleşen liste yok"),
    ("Deleted playlists", "Silinen listeler"),
    ("Move to folder", "Klasöre taşı"),
    ("New folder", "Yeni klasör"),
    ("No folder", "Klasörsüz"),
    ("Rename folder", "Klasörü yeniden adlandır"),
    ("Remove folder (its playlists stay)", "Klasörü kaldır (listeleri kalır)"),
    ("Disc {n}", "Disk {n}"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lang_file_and_page() {
        let v: Vec<_> = parse("; c\nHello = Merhaba\nA=B\nEmpty = \n").collect();
        assert_eq!(v, vec![("Hello", "Merhaba"), ("A", "B")]);
        let keys: std::collections::HashSet<_> = TR.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys.len(), TR.len(), "duplicate key in TR");
        assert_eq!(localize("<b>{{Nowhere text}}</b> x"), "<b>Nowhere text</b> x");
    }
    #[test]
    fn built_in_tables_are_complete() {
        // placeholders and the shortcut after a tab: what the program fills in or Windows aligns
        let fixed = |s: &str| {
            let mut v: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|p| p.0.to_string()).collect();
            v.sort();
            v.extend(s.split_once('\t').map(|p| p.1.to_string()));
            v
        };
        for (code, _, _, table) in BUILTIN {
            let map: HashMap<&str, &str> = table.iter().copied().collect();
            assert_eq!(map.len(), TR.len(), "{code}: key count");
            for (en, _) in TR {
                let v = map.get(en).unwrap_or_else(|| panic!("{code}: no translation of {en:?}"));
                assert!(!v.trim().is_empty() && fixed(en) == fixed(v), "{code}: {en:?} -> {v:?}");
                assert_eq!((en.starts_with(' '), en.ends_with(' ')), (v.starts_with(' '), v.ends_with(' ')), "{code}: spaces of {en:?}");
            }
        }
        assert_eq!([for_langid(0x0407), for_langid(0x0416), for_langid(0x0804), for_langid(0x0404), for_langid(0x0409)], ["de", "pt", "zh", "en", "en"]);
    }
}
