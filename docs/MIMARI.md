# Nova mimari raporu

Hazırlayan: nova-mimar ajanı, 2026-12-16. Kaynak `src/*.rs`, `assets/web/*.html` ve SDK başlıkları (scratchpad'deki `sdk/x/foobar2000/SDK`) okunarak yazıldı.

Kod çalıştırılmadı ve derlenmedi. Bu sırada başka bir oturum Nova'yı düzenliyordu. Bu yüzden satır numaraları okunduğu andaki halini gösterir.

"Doğrulanmadı" ile işaretli iddialar yalnızca başlık okunarak çıkarıldı. foobar2000 içinde denenmeleri gerekir.

---

## 1. Mimari özet

Nova tek bir `cdylib`'dir. Crate kullanmaz, C++ köprüsü yoktur. foobar2000'e iki servis verir:

- `componentversion`
- `user_interface`

Çekirdeğin servislerini elle kurulmuş MSVC vtable'ları üzerinden çağırır. Bunun için `fb::Ptr::slot(n)` ve `svc!` makrosu kullanılır.

Bütün foobar çağrıları ana (UI) iş parçacığında yapılır. Öteki iş parçacıkları (kapak, web) çekirdeğe hiç dokunmaz. Ana iş parçacığına mesaj göndererek iş isterler.

```
                      foobar2000.exe (çekirdek, ana iş parçacığı)
   ┌───────────────────────────────────────────────────────────────────────┐
   │ foobar2000_get_interface ─► lib.rs: Client ─► servis zinciri           │
   │      CV_FACTORY (componentversion) ─► UI_FACTORY (user_interface)       │
   │                                                                         │
   │ ui.rs  user_interface vtable: init/shutdown/activate/hide/statusbar     │
   │   └─ wndproc (NovaMain penceresi; çekirdeğin hook'u önce çalışır)       │
   │        ├─ WM_PAINT ─► draw.rs (Full / Mini / Tv) ─► gfx.rs (D2D+DWrite) │
   │        ├─ fare/klavye ─► app.rs (hit-test, seçim, sürükleme, menüler)   │
   │        ├─ WM_EVENTS ─► App::on_events(PENDING bitleri)                  │
   │        ├─ WM_WEB    ─► api.rs App::on_web (Beefweb + /nova/*)           │
   │        ├─ WM_COVER_READY ─► App::on_covers_ready                        │
   │        └─ WM_TIMER (33 ms, YALNIZCA çalarken) ─► konum, söz, spektrum   │
   │                                                                         │
   │ fb.rs  çekirdek servisleri: playback_control, playlist_manager,         │
   │        play_callback_manager, titleformat, library_manager,             │
   │        mainmenu_manager, menu_item_resolver, visualisation_manager      │
   │        + Rust'ta yazılmış: pfc::string_base, bit_array, list_base_const │
   │          play_callback, playlist_callback_single, audio_chunk           │
   └───────▲─────────────────────────────▲───────────────────────────────────┘
           │ PostMessage(WM_COVER_READY) │ PostMessage(WM_WEB) + mpsc yanıtı
   ┌───────┴─────────┐          ┌────────┴──────────────────────────────────┐
   │ img.rs          │          │ web.rs                                     │
   │ "nova-cover"    │          │ "nova-web"   accept döngüsü (127.0.0.1    │
   │ WIC çözme,      │          │              ya da LAN, :8880)             │
   │ FLAC/ID3/MP4    │          │ "nova-conn"  bağlantı başına (≤48)         │
   │ kapak okuma,    │          │ "nova-files" nowplaying.txt + cover.jpg    │
   │ vurgu rengi     │          │ SSE /api/query/updates (Condvar ile uyur)  │
   └─────────────────┘          └────────────────────────────────────────────┘
   theme.rs: yerleşik 6 tema + profile\nova\themes\*.ini
   win.rs:   Win32 bildirimleri.  Ayarlar: profile\nova.cfg (düz metin)
```

### Olay akışı

1. Çekirdek bir geri çağrı yapar. Bunlar `fb.rs` içindeki `pc_*` ve `pl_changed` fonksiyonlarıdır.
2. Geri çağrı `ui::event(Event)` fonksiyonunu çağırır. Bu fonksiyon `PENDING` değerine bir bit ekler (`fetch_or`).
3. `PENDING` önceden 0 idiyse pencereye tek bir `WM_EVENTS` mesajı gönderilir.
4. `WM_EVENTS` gelince `App::on_events(flags)` bütün bitleri tek seferde işler. Bu adım:
   - şimdi çalan parçayı, çalma durumunu ve sesi yeniden okur,
   - `pl.dirty = true` yapar,
   - `publish_web()` çağırır.
5. `publish_web()` web tarafındaki `PUB` sürümünü artırır. Bu, SSE istemcilerini ve dosya yazıcısını uyandırır.
6. Çalma listesi model olarak hemen kurulmaz. Bir sonraki `WM_PAINT` içinde `paint()` başında yeniden kurulur (`draw.rs:12`).

Uygulama nesnesi (`App`) `RefCell` içindedir. `with_app` o an ödünç alınmışsa iş yapmaz, mesajı yeniden kuyruğa koyar. Bu yöntem doğru bir yeniden giriş koruması sağlar.

### Web akışı

1. `nova-conn` iş parçacığı isteği ayrıştırır.
2. Ardından üç kontrol yapar:
   - Host kontrolü (DNS rebinding'e karşı)
   - Anahtar kontrolü (LAN'dan gelen isteklerde)
   - Origin kontrolü (POST isteklerinde)
3. `/api/*` ve `/nova/*` istekleri `INBOX` kuyruğuna eklenir ve pencereye `WM_WEB` gönderilir.
4. Ana iş parçacığı `App::api` ile cevabı üretir ve kanaldan geri yollar. Bekleme süresi en fazla 3 saniyedir.
5. Kapak baytları ana iş parçacığında okunmaz. Bağlantı iş parçacığında `read_art` ile okunur.

### Kullanılan foobar vtable yuvaları

Bütün sayılar SDK başlığındaki sanal fonksiyon sırasından sayıldı. `service_base` ilk üç yuvayı (0-2) kullanır.

| Servis | Yuva → yöntem | Kanıt |
|---|---|---|
| playback_control | 3 get_now_playing, 4 start, 5 stop, 6 is_playing, 7 is_paused, 8 pause, 11 set_volume, 12 get_volume, 16 seek, 18 can_seek, 19 get_position, 20 format_title | playback_control.h:38-100 |
| playlist_manager | 3 count, 4 active, 5 set_active, 9 create, 11 item_count, 12 enum_items, 13 focus, 14 get_name, 16 set_selection, 17 remove_items, 19 set_focus, 20 insert_items, 29 playing_location, 39/40/42/43 playback order, 45 queue_add_item_playlist, 47 queue_get_count, 50/52 register/unregister (single), 56 execute_default_action | playlist.h:95-245 |
| playlist_manager_v3 / v5 | 65 recycler_get_count, 67 recycler_get_name, 68 recycler_get_id, 70 recycler_restore; 73 playlist_get_guid (GUID gizli işaretçiyle döner). Hepsi yalnızca geçerli indeksle çağrılır; foobar2000 içinde denendi | playlist.h:505-540 |
| play_callback_manager | 3 register, 4 unregister | play_callback.h:66-69 |
| titleformat_compiler | 3 compile | (fb.rs yorumu, doğrulanmadı) |
| metadb_handle | 3 get_location, 4 format_title | metadb_handle.h:43,52 |
| library_manager | 7 enum_items, 14 show_preferences | library_manager.h:35,53 |
| mainmenu_manager | 3 instantiate, 4 generate_menu_win32, 5 execute_command | menu.h:81-89 |
| mainmenu_commands | 10 execute | menu.h:42-59 |
| menu_item_resolver | 4 resolve_main_command | contextmenu.h:262-263 |
| visualisation_stream | 3 get_absolute_time, 5 get_spectrum_absolute | vis.h:8-18 |

Her satır başlıkla karşılaştırıldı ve hepsi tutuyor. `audio_chunk` (11 yuva) ve `bit_array` (get ve find) Rust tarafında yazılmış. Bunların düzeni de başlıkla aynı (audio_chunk.h:94-125, pfc/bit_array.h:10-13).

Ek (2026-12-17, yayıncı ekleri): `playlist_manager` yuva 48 `queue_get_contents` (playlist.h:223) eklendi. Çekirdek bu çağrıda Nova'nın yazdığı bir `pfc::list_base_t<t_playback_queue_item>` nesnesini doldurur (`fb.rs` `QList`: 10 sanal yöntem, pfc/list.h:63-64 ve 259-266 sırasıyla). Doğrulanmadı: yalnızca başlıktan çıkarıldı, foobar2000 içinde denenmedi. Yalnızca "Sıradaki" overlay eki açıkken ve `/nova/queue` isteğinde çağrılır.

Yeni modüller: `stream.rs` (istek onayı, isteyen adı, çalma geçmişi, "sıradaki"; hepsi ana iş parçacığında, olayla tetiklenir) ve `discord.rs` (Discord Rich Presence; `\\.\pipe\discord-ipc-N` üzerinde tek arka plan iş parçacığı, güncellemeler arasında `recv` içinde uyur, çekirdeğe hiç dokunmaz).

---

## 2. Yetenek matrisi

Durum: **var**, **kısmi** ya da **yok**.

Bu tablo 2026-12-17'de, v0.1.6 koduna (ve `feat-services` dalına) göre yeniden yazıldı. Bölüm 3-5 ilk raporun (2026-12-16) planıdır; oradaki G1, G2, G4, G5, G10 ve R1, R5 bu arada yapıldı, bu tablo güncel durumu gösterir.

| Yetenek | Durum | Not |
|---|---|---|
| Çal/duraklat/dur/ileri/geri/rastgele | var | `fb::Playback`. Farenin geri/ileri düğmeleri de önceki/sonraki parça. |
| Ses, sessiz | kısmi | Masaüstünde sessiz önceki seviyeyi saklar (`toggle_mute`, `pre_mute`). Web API'de `isMuted:false` hâlâ 0 dB'ye sıçratır (`api.rs`). |
| Sarma (seek) | var | Seekbar, ←/→ tuşları ±5 sn |
| "Bu parçadan sonra dur" | var | Çalma sırası düğmesinin açılır listesinde (`stop_after_current`, yuva 9/10) |
| Çalma sırası (repeat/shuffle) | var | Alt çubuktaki açılır liste + API |
| Playlist oluşturma | var | "+" sekmesi, sekme sağ tık menüsü, "+" düğmesi menüsü |
| Playlist silme | var | Sekme sağ tık > Listeyi sil (dolu listede onay sorar), `plman.rs` |
| Playlist yeniden adlandırma | var | F2 ya da sağ tık; sekmenin üstünde satır içi EDIT |
| Playlist çoğaltma | var | Sekme sağ tık > Çoğalt |
| Playlist sekmelerini sıralama | kısmi | Sağ tık > Yukarı/Aşağı taşı. Sekme sürükleme yok. |
| Silinen listeyi geri alma (geri dönüşüm kutusu) | var | Liste seçicide *Silinen listeler…* (`folders.rs`). Çekirdek kutuyu yeniden başlatınca boşaltır; geri gelen liste yeni GUID alır, klasörü oturum boyunca hatırlanır. Boşaltma komutu yok. |
| Liste klasörleri, seçicide arama | var | `folders.rs`: `nova\folders.txt`, anahtar playlist GUID'i. Satırların ne yaptığı `Pop::acts` içinde; `Pop::head` kaymayan arama satırı. Çalan liste işaretli. |
| Disk satırları | var | `LineKind::Disc(ilk satır)`, `disc_starts` (`app.rs`); birden çok diski olan albüm grubunda. |
| Kuyruğun yeniden başlatmada korunması | var | `queue_save` / `queue_restore` (`queue.rs`): `nova\queue.txt`; liste + sıra + yol aynıysa geri eklenir. Listesiz eklenenler (Kütüphane, istekler) korunmaz. |
| Parça silme | var | Del tuşu + sağ tık "Listeden kaldır" |
| Parça taşıma / sürükleyerek sıralama | var | Seçili satırlar sürüklenir (`Drag::Rows`, `move_selected`, `reorder_order`) |
| Kopyala/kes/yapıştır | var | Ctrl+C/X/V. Çekirdekte Düzen komutu yoksa Nova kendi listesini tutar (yalnızca Nova içinde yapışır). |
| Geri al / yinele | var | Ctrl+Z / Ctrl+Y ve sekme menüsü (`undo_backup` her değişiklikten önce) |
| Listeyi sıralama | var | Sekme sağ tık > Sırala: 6 desen (`playlist_sort_by_format`) |
| Otomatik/akıllı listeler | var (`smart.rs`) | `autoplaylist_manager` C++ istisnası atar, bkz. Risk R4 |
| Kütüphane görünümü | kısmi | Albüm duvarı (büyük ızgara / küçük ızgara / liste) ve albüm sayfası. `library_callback` ile kendiliğinden yenilenir (500 ms toplu). Sanatçı, tür ve klasör görünümleri yok. |
| Kuyruk (queue) görüntüleme | var | Playlist listesindeki *Sıra* görünümü (`queue.rs`) ve listede sıra numaraları. `queue_get_contents` yuva 48, Rust'ta yazılmış `pfc::list_base_t` (`fb::QList`, 10 yuva); tek uygulama: `fb::Playlists::queue_contents` (sıra görünümü, `/nova/queue`, `/api/playqueue`, overlay "Sıradaki"). |
| Kuyruğa ekleme | var | Q tuşu, orta tık, sağ tık > Sıraya ekle, web ve `!sr` |
| Kuyruktan çıkarma/temizleme/sıralama | var | Q (aç/kapa), sağ tık > Sıradan çıkar; sıra görünümünde Del, *Sırayı temizle*, sürükleme ya da Alt+↑/↓. Sıralama API'si yok: boşaltılıp yeniden eklenir (yuva 44, 45/46). |
| Uyku zamanlayıcısı | var | `sleep.rs`: kuruluyken tek seferlik tek zamanlayıcı (TIMER_SLEEP), son parçada çekirdeğin stop-after-current'ı; isteğe bağlı 10 sn ses kısma. |
| Dalga biçimli seekbar | var (kapalı gelir) | `wave.rs`: SDK ile önceden çözme yapılmaz (input_decoder C++ istisnası atar, R4); tepeler çalarken görselleştirme akışından toplanır, `nova\waveforms\` içinde saklanır (50 MB). |
| Özellikler / etiket düzenleme | var | foobar'ın bağlam menüsü üzerinden (Properties) |
| Bağlam menüsü (sağ tık) | var | Nova'nın öğeleri + foobar'ın `contextmenu_manager` menüsü (liste satırları, kütüphane albümleri ve parçaları) |
| Ana menü | var | ☰: Nova alt menüsü + Dosya, Düzen, Görünüm, Çalma, Kütüphane, Yardım (`mainmenu_manager`) |
| "+" düğmesi | var | Dosya / klasör / konum ekle, liste yükle / kaydet, yeni liste |
| Arama | kısmi | `find.rs`: aksansız, kelime sırası serbest, tam eşleşme yoksa yazım hatası toleranslı; liste, kütüphane, palet, kumanda. Yazarak bulma (type-to-find). foobar'ın sorgu sözdizimi (`%genre% IS rock`) yok. |
| ReplayGain | var | Bağlam menüsü (tarama) + ana menü > Çalma |
| Çıkış cihazı seçimi | var | Alt çubuktaki düğme, açılır liste (`output_manager_v2` yuva 4/6/7) |
| DSP / ekolayzer | var | `eq.rs`: Nova'nın ekolayzer penceresi, foobar'ın `foo_dsp_eq` ön ayarını DSP zincirinde düzenler; zincirin geri kalanı ana menü > Çalma üzerinden. |
| Klavye kısayolları (foobar'ın) | var | `keyboard_shortcut_manager_v2::process_keydown_simple`. Liste gezinme tuşları ve Ctrl+F Nova'da kalır. |
| İpuçları (tooltip) | var | Simge düğmelerinde, gecikmeli (`TIMER_TIP`) |
| Ayar penceresi | var | `settings.rs`, 10 bölüm: Görünüm, Temalar, Tasarım, Hub, Yayıncı kiti, Overlay, Stream Deck, İstekler ve Discord, Servisler, Hakkında. `np_format` ve `web_port` hâlâ yalnızca nova.cfg'de. |
| Skin / tema | kısmi | 9 yerleşik tema, canlı tasarımcı (renkler, düz/cam/siber stil, köşeler, ışıltı, arka plan resmi ya da bulanık kapak), .ini temalar. Düzen önayarları (kokpit vb.) ve yazı tipi seçimi yok. |
| Mini oynatıcı | var | 440×148, hep üstte, boş yerinden sürüklenir |
| TV modu | var | F11, `tv.rs`: arka plan seçilir (`tv_back`): renkler, kapak ya da görsel (Nova, Tünel, Galaksi; `vis::visual_in`, kendi `Vis` durumu, 30 kare/sn); gezinen renkler 40×24 piksellik bir resmin büyütülmüş hali (10 kare/sn), plak yalnızca kendi alanını çizer (30 kare/sn); ikisi de yalnızca çalarken |
| Komut paleti | var | Ctrl+K, `palette.rs`: liste açılınca bir kez kurulur |
| Tüm DSP'leri kapatma | var | `profile.rs`: zincir önce nova.cfg'ye (`dsp_off=`) yazılır, sonra çekirdekten çıkarılır |
| Ses profili (cihaz + DSP) | var | `profile.rs`: `output_manager_v2` + `dsp_config_manager_v2` (yuva 12); DSP kısmı kayıtlı ön ayar ister |
| A-B tekrarı, CUE işaretleri | var | `abloop.rs` (çalma zamanlayıcısında denetlenir), `cue.rs` (dosyanın yanındaki .cue) |
| Dinleme günlüğü ve kartı | var | `diary.rs` → `nova\listens.txt`; `card.rs` bellekte çizer, WIC ile PNG yazar |
| Kütüphane sağlığı, Yeniden keşfet | var | `health.rs` (kapak taraması ayrı iş parçacığında, dosyaya yazmaz), `library.rs` |
| Hub (ekran kenarı şeridi) | var | `hub.rs`: Ada / Kompakt / Kontrol, alt ya da üst kenar, 4 stil, 3 boyut, katman seçimi, tam ekranda gizlenir |
| Bildirimler (parça değişti) | kısmi | Hub parça değişince birkaç saniye açılır. Windows bildirimi yok. |
| Çoklu monitör / DPI | var | `WM_DPICHANGED` ile monitör başına DPI; pencere kayıtlı konumda, çalışma alanına sığdırılır |
| Erişilebilirlik | kısmi | Yüksek kontrast teması. `a11y.rs`: Tab / Shift+Tab odak halkası, Space/Enter; WM_GETOBJECT'e 28 yuvalı statik IAccessible (MSAA, 6 sabit çocuk: 4 çalma düğmesi, çalan parça, odaklı satır). Tam ağaç için UI Automation gerekir. |
| Koyu mod (foobar diyalogları) | kısmi | Açılır menüler temaya uyar (`menus_follow_theme`). `user_interface_v2/v3` ve `ui_config_manager` yok: Tercihler ve Özellikler açık renk kalabilir (doğrulanmadı). |
| Diller | var | İngilizce (kaynak) + Türkçe yerleşik, `.lang` dosyalarıyla başka diller (`lang.rs`) |
| Explorer'dan sürükle-bırak | var | Bırakılan satırın önüne ekler (`fb::add_locations`); eski çekirdekte `/add` komut satırı |
| Şarkı sözü | var | Yerel .lrc, etiket, `profile\lyrics`; eksikler LRCLIB'den indirilir (anahtarı var, `lyrics.rs`). Senkron. |
| Çeviri satırı | var | Aynı zaman damgalı satırlar `lrc.rs`'te birleşir (`trans`, en çok iki satır); satır yükseklikleri `lyrui::Rows`'ta hesaplanır. Web, OBS ve telefona yalnızca asıl satır gider |
| Masaüstü sözleri | var | `desklyr.rs`: `UpdateLayeredWindow` ile saydam pencere, kendi zamanlayıcısı yok; `desk_sync` yalnızca satır, kelime ya da renk değişince çizer. Ana pencere küçükken TIMER_WORD satır başlarına kurulur |
| Söz etkileşimi | var | `lrc.rs` ayrıştırır (satır ve kelime zamanları, `[offset:]`), `lyrui.rs` tıklama, tekerlek, menü ve elle arama. Kelime zamanı varsa bir sonraki kelimeye tek seferlik zamanlayıcı (TIMER_WORD 45) kurulur, yalnızca o satır çizilir; yoksa ek iş yok. Nova'nın yazdığı dosya `[re:Nova]`, elle seçilen `[re:Nova chosen]` ile başlar (müziğin yanındaki dosyadan önce gelir); boş .lrc: kaldırıldı, yeniden indirilmez. |
| Görselleştirme | var | Alt çubukta spektrum (4 stil) + Görsel sekmesi: spektrum, spektrogram, tepe/RMS, osiloskop, gürlük (`vis.rs`, hesap `loud.rs`). Yalnızca çalarken. |
| Sanatçı bilgisi | var | Varsayılan kapalı. Çalan sanatçının yanındaki kişi düğmesi Wikipedia özetini açar; önbellek `profile\nova\bio`, 30 gün (`bio.rs`). |
| Tema paketi | var | `.novatheme`: tema .ini + resmi tek dosyada, yedek arşivi biçiminde (`designer.rs`). |
| Kapak | kısmi | Yalnızca FLAC, ID3v2 ve MP4 gömülü kapakları ile klasör resimleri. APE/WavPack/Ogg/Opus gömülü kapakları ve akış kapakları çekirdek API'si kullanılmadığı için yok. |
| Çökme güvenliği | kısmi | `panic=abort` + `nova-panic.log`; nova.cfg geçici dosya + yeniden adlandırma ile yazılır. Bkz. R2-R4. |
| Çökme bildirimi | var | Açılışta `nova-panic.log` son onaylanandan yeniyse: üst çubukta bir satır, ☰ > Nova menüsünde ve Ayarlar > Servisler'de "Günlüğü aç / Raporu kopyala / Yoksay". Otomatik gönderim yok (`services.rs`). |
| Scrobbling (ListenBrainz) | var | Varsayılan kapalı. Parça başında `playing_now`, süresinin yarısı ya da 4 dk dinlenince (parça ≥ 30 sn) parça bitince `single`. Gönderilemeyenler `profile\nova\scrobble-queue.txt` içinde bekler (en çok 200), sonraki parçada ve açılışta yeniden denenir (`scrobble.rs`). |
| Scrobbling (Last.fm) | yok | 2027-01-02'de kaldırıldı: Last.fm yeni API anahtarı için ücretli Pro üyelik istiyor. Kod git geçmişinde: `5dd21f4`, `src/lastfm.rs`. |
| İnternet radyosu | var | Varsayılan kapalı. Üst çubukta Radyo sekmesi: popüler / yükselen / en beğenilen, 42 dil, radio-browser.info araması, favoriler `profile\nova\radio.txt`, çalınan istasyon "Radio" listesine eklenir (`radio.rs`). |
| Ayar yedeği / geri yükleme / sıfırlama | var | Ayarlar > Servisler > Yedek. Tek dosya (`.novabackup`, biçimi `backup.rs` başında): nova.cfg + temalar + dil dosyaları. Web anahtarı, ListenBrainz anahtarı ve pencere konumu dışarı çıkmaz. |
| Güncelleme denetimi | var | Varsayılan kapalı. Günde en çok bir kez, açılışta, arka planda GitHub `releases/latest`. Yeni sürüm varsa ☰ > Nova menüsünde ve Servisler sayfasında bir satır; hiçbir şey indirilmez (`update.rs`). |
| Yayıncı: OBS overlay | var | `/overlay`, 5 stil (kart, bant, minimal, vinil, cam), ayarlardan canlı değişir, SSE |
| Yayıncı: nowplaying.txt + cover.jpg | var | `profile\nova\stream` |
| Yayıncı: `nowplaying.json` (Now Playing Simple biçimi) | var | Anahtarı var; arka plan iş parçacığında, atomik yazım (`npfile.rs`) |
| Yayıncı: !song / !sr | var | Bekleme süresi ayarlanır (30 sn - 5 dk), kuyruk sınırı 20 |
| Yayın güvenli mod | var | NOSTREAM etiketli parçaları atlar |
| Telefon kumandası | var | `/remote`, PWA manifest, LAN anahtarı |
| Stream Deck (Beefweb API) | var | Web sunucusu varsayılan kapalı; açılınca Beefweb uyumlu uçlar (aşağıdaki tablo) |

### Servisler (ağ ve yedek): mimari notu

- `net.rs`: tek bir `request(method, host, path, headers, body)` fonksiyonu (WinHTTP, sistem proxy'si ve sertifikaları). Bloklar; yalnızca arka plan iş parçacıklarından çağrılır. `lyrics.rs` de bunu kullanır.
- `plays.rs`: çalma sayacı. `metadb_display_field_provider` olarak `%play_count%` alanını foobar2000'e verir; foo_playcount yüklüyse alan verilmez, sayma sürer. `plays.txt` sona eklenir, açılışta gerekirse sıkıştırılır. Aynı dosya biçimiyle `ratings.txt` yıldızları tutar ve `%rating%` alanını verir.
- `endless.rs`: liste kendiliğinden bitince benzer parçalarla sürdürme (durma nedeni 1; "bundan sonra dur" ve uyku zamanlayıcısı sayılmaz).
- `dups.rs`: yinelenen parçalar (katlanmış sanatçı + ad, süre farkı en çok 2 sn); karma tablosuyla, ikili karşılaştırma yok.
- `tray.rs`: bildirim alanı simgesi; açıkken X pencereyi gizler, gizli pencere çizmez.
- `ftree.rs`: Kütüphane > Klasörler ağacı; kütüphane değişince bir kez kurulur, yalnızca görünen satırlar çizilir.
- `guest.rs`: telefon kumandasının misafirleri; ayrı anahtar ve çerez, yöntem + yol izin listesi, kendi sabit yanıtlı `/guest/...` yolları.
- `scrobble.rs`: "nova-scrobble" iş parçacığı ilk işte başlar, kanal üzerinde uyur (zamanlayıcı yok). Dinleme süresi olaylardan (yeni parça, duraklat, dur) duvar saatiyle hesaplanır; pencere simge durumundayken de doğrudur. Kapanışta bekleyen dinleme kuyruk dosyasına ana iş parçacığında yazılır.
- `update.rs`: "nova-update" iş parçacığı günde en çok bir kez, tek istek. Sonuç bir `Mutex<String>` içinde durur; menü açılırken okunur, pencereye mesaj gönderilmez.
- `radio.rs`: sunucu DNS SRV kaydından seçilir. Yalnızca sekme açıkken, yazma durduktan 400 ms sonra kısa ömürlü bir iş parçacığı sorar; sonuç `WM_RADIO` (WM_APP+41). Sekme açılışta geri yüklenmez, böylece açılışta istek yoktur. Tıklama sayımı (`/json/url`) bilerek gönderilmez.
- `backup.rs`: kendi arşiv biçimi; geri yüklemede adlar beyaz listeden geçer (`nova.cfg`, `nova/themes/*`, `nova/lang/*.lang`). Geri yükleme ve sıfırlama `App::apply_config(varsayılanlar)` + `apply_config(yedek)` ile yeniden başlatmadan uygulanır; varsayılan metin `App::new` içinde, ayar dosyası okunmadan önce `config_text()` ile alınır.
- `services.rs`: nova.cfg anahtarları (`scrobble_lb`, `lb_token`, `update_check`, `update_day`, `update_new`, `crash_ack`, `radio`), komut kimlikleri (900-911), ☰ menüsü satırları ve çökme bildirimi.
- `bio.rs`: panel açılınca "nova-bio" iş parçacığı en çok 5 başlık dener, sonucu önbelleğe yazar ve `WM_BIO_READY` (WM_APP+11) gönderir. 200 ve 404 dışındaki yanıtlar önbelleğe yazılmaz.
- `loud.rs`: `Spectrum::pcm_since` ile kendi konumunu tutar; filtre bankasının `pcm_new` konumunu değiştirmez. Yalnızca Gürlük görünümü ekrandayken çalışır.
- Her ağ servisi varsayılan kapalıdır ve Ayarlar'da anahtarı vardır: LRCLIB sözleri (tek istisna: varsayılan açık), ListenBrainz, internet radyosu, Wikipedia, GitHub güncelleme denetimi.

### Beefweb uçları: Stream Deck eklentilerinin çağırdıkları

Bu tablo `C:\Users\Black\Desktop\foobar\*.sdPlugin\index.html` dosyalarına göre hazırlandı.

| Uç | Kim çağırıyor | Nova |
|---|---|---|
| GET `/api/player?columns=...` | ikisi de | var |
| POST `/api/player/pause/toggle`, `/play`, `/pause`, `/stop`, `/next`, `/previous`, `/play/random` | control | var |
| POST `/api/player/volume/up`, `/volume/down` | knobs | var (±2 dB) |
| POST `/api/player` `{isMuted}` `{volume}` `{playbackMode}` `{position}` | ikisi de | var. `isMuted:false` sesi 0 dB'ye sıçratıyor (bkz. üstteki "Ses, sessiz" satırı). |
| GET `/api/playlists` | ikisi de | var. Kimlik `p{indeks}`: liste silinir ya da taşınırsa "favori liste" tuşu başka bir listeyi açar. |
| POST `/api/playlists` `{current}` | ikisi de | var |
| GET `/api/playlists/{id}/items/{off}:{n}?columns=` | knobs | var. Tek bir pencere için bile listenin tamamını dolaşıyor. |
| POST `/api/player/play/{id}/{i}` | ikisi de | var |
| GET `/api/artwork/{id}/{i}` | knobs | var |
| `openfoobar` (dosya URL'si açar) | control | Nova'yı ilgilendirmez. Eklentinin varsayılan yolu `Program Files (x86)`; x64 kurulumda yanlış (eklenti tarafında düzeltilmeli). |

Beefweb'de olup Nova'da olmayan uçlar (hazır telefon uygulamaları bunları kullanır):

- `/api/playlists/add`, `remove/{id}`, `move/{id}/{i}`
- POST `/api/playlists/{id}` `{title}`
- `/api/playlists/{id}/items/add|remove|move|copy|sort`, `/clear`
- `/api/playqueue/remove`, `/api/playqueue/clear`
- `/api/outputs`, `/api/browser/*`, `/api/clientconfig/*`

Dosya okuyan overlay'ler, Now Playing Simple eklentisinin yazdığı `nowplaying.json` dosyasını saniyede bir okur. Biçim:

```
{ "nowplaying": { playing, paused, albumartist, album, artist, title, tracknumber, length, elapsed, path },
  "config": { "fadeout": 10 } }
```

Kapağı `"/" + path + "/folder.jpg"` adresinden okur. Nova bu dosyayı yazmıyor.

---

## 3. Öncelikli eksik listesi

Maliyet: S = birkaç saat, M = 1-2 gün, L = birkaç gün.

Performans notunda "boşta" Nova'nın hiçbir şey çalmadığı ve kullanıcı etkileşimi olmadığı durumu anlatır.

### G1. Sağ tık = foobar'ın bağlam menüsü (en yüksek değer)

- **Değer:** Tek bir değişiklik foobar'ın ve kurulu bütün bileşenlerin parça komutlarını açar:
  - Özellikler (etiket düzenleme)
  - ReplayGain taraması
  - Dönüştür
  - Dosya işlemleri
  - Kuyruğa ekle
  - Playback Statistics
  - "Sonra çal" ve benzerleri

  Matristeki 6 "yok" maddesi böylece kapanır.
- **Maliyet:** M.
- **Dosyalar:** `fb.rs` (yeni `ContextMenu`), `ui.rs` (`Popup::RowMenu` yerine), `app.rs` (seçili handle listesi).
- **foobar yuvaları:** `contextmenu_manager` (GUID: guids.cpp:116)
  - 3 `init_context(list, flags)` ya da 4 `init_context_playlist(flags)`
  - 5 `get_root`
  - 6 `find_by_id`
  - 9 `init_context_now_playing` (kapağa sağ tık için)

  Bu yuvalar contextmenu_manager.h:102-122'de. `contextmenu_node`'un service_base'i yok, yuvaları 0-9 arası (contextmenu_manager.h:66-75):
  - 0 get_type
  - 1 get_name
  - 2 get_num_children
  - 3 get_child
  - 4 get_display_flags
  - 5 get_id
  - 6 execute

  SDK'daki `win32_build_menu` yardımcısı sanal değil. Ağacı dolaşıp `AppendMenuW` ile menüyü kuran kod (yaklaşık 40 satır) Rust'ta yeniden yazılmalı.
- **Uygulama:** Seçili satırlar için `HandleList` hazır. Nova'nın kendi 3 öğesi menünün başında kalabilir.

  `init_context_playlist` en kolay yoldur: core aktif listenin seçimini kendisi okur. Ama Nova'da arama filtresi açıkken görünen seçim ile listedeki seçim aynı olmalı. Şu an zaten aynılar.
- **Performans:** Yalnızca menü açılırken çalışır. Boşta 0.

### G2. Çalma listesi yönetimi: sil, adlandır, taşı, geri al

- **Değer:** Kullanıcının açık şikâyeti: "ekleme var, silme yok".
- **Maliyet:** M.
- **Dosyalar:** `fb.rs` (yeni yöntemler), `app.rs` (`Hit::PlTab` sağ tık, çift tık ile yeniden adlandırma, sekme sürükleme), `ui.rs` (`Popup::TabMenu`), `draw.rs` (sürükleme göstergesi).
- **foobar yuvaları** (playlist.h):

  | Yuva | Yöntem | Satır |
  |---|---|---|
  | 8 | remove_playlists(bit_array) | :107 |
  | 22 | playlist_rename | :150 |
  | 10 | reorder | :116 |
  | 15 | playlist_reorder_items | :130 |
  | 23 | undo_backup | :154 |
  | 24 | undo_restore | :157 |
  | 25 | redo_restore | :160 |
  | 26 | is_undo_available | :162 |
  | 27 | is_redo_available | :164 |
  | 30 | playlist_sort_by_format | :190 |
  | 6 | get_playing_playlist | :103 |

  Geri dönüşüm kutusu için playlist_manager_v3 (GUID: guids.cpp:1214) yuvaları 65-70 kullanılır (playlist.h:526-531). Bu yuva numaraları v2'nin 8 yöntemi sayılarak bulundu. Doğrulanmadı: önce `service_query` ile v3 alınmalı, `recycler_get_count` çağrısıyla sınanmalı.
- **Kurallar:**
  - Her değiştirici çağrıdan önce `undo_backup` çağrılmalı. foobar'ın Ctrl+Z davranışı bunu bekler.
  - Silme onayı: geri dönüşüm kutusu varsa onay sormadan sil ve durum çubuğunda "Geri al" göster.
  - Kilitli listelerde (`playlist_lock_is_present`, yuva 35) silme düğmesi gri gösterilmeli.
- **Yeniden adlandırma:** Arama kutusundaki gibi bir native EDIT, sekmenin üstüne konur.
- **Performans:** Yalnızca eylem anında çalışır. 0.

### G3. Çökme güvenliği düzeltmeleri

- **Değer:** Nova'daki her panik foobar'ı kapatır (`panic=abort`). Ayrıntılar Bölüm 4'te: R1, R2, R4, R5.
- **Maliyet:** S.
- **Dosyalar:** `app.rs`, `img.rs`, `web.rs`.
- **Performans:** 0.

### G4. Nova Ayarları penceresi

- **Değer:** Kullanıcının isteği: "tüm ayarlar o pencereden yönetilsin". Bugün ayarlar Nova menüsü, tema menüsü ve nova.cfg arasında dağınık.
- **Maliyet:** M-L.
- **Dosyalar:**
  - yeni `settings.rs` (pencere + sayfa modeli)
  - `ui.rs` (menü girişi, `Hit::Settings` düğmesi)
  - `app.rs` (ayar alanları, `save_config`)
  - `draw.rs` (ortak çizim parçaları)
  - `theme.rs` (önizleme)
- **Tasarım:**
  - Ayrı bir `WS_POPUP` + `WS_EX_TOOLWINDOW` pencere. Aynı `Gfx`'i kullanır, yeni bir D2D fabrikası açmaz.
  - Solda sekmeler: Görünüm, Tema/Skin, Liste, Kütüphane, Yayıncı, Kumanda/Web, Kısayollar, Gelişmiş.
  - Seçenek türleri: anahtar (toggle), kaydırıcı, renk, metin (native EDIT) ve "foobar Tercihleri'ni aç" düğmesi.
  - foobar Tercihleri `ui_control` (GUID: guids.cpp:128) yuva 8 `show_preferences(GUID)` ile açılır (ui.h:119).
  - Her değişiklik anında uygulanır. Kayıt yaklaşık 300 ms gecikmeyle tek seferde yapılır.
  - Ayar modeli tek bir tabloya toplanmalı: anahtar, tür, varsayılan, etiket. Böylece `load_config`/`save_config` ve pencere aynı listeyi kullanır. Bugün her yeni ayar için üç yer elle düzenleniyor.
- **Performans:** Pencere kapalıyken bellek 0. Açıkken yalnızca olay olduğunda çizer.

### G5. Hub modu: ekranın üstüne yapışan bar

- **Değer:** Kullanıcının isteği. Ekranın üst kenarında ince bir bar durur. Fare gelince büyür ve mini oynatıcının üst bar hali olur (WoW addon hub'ı gibi).
- **Maliyet:** M.
- **Dosyalar:**
  - `app.rs`: `Mode::Hub`, `btn`/`hit`/`seek_rect` düzeni, `set_mode`
  - `draw.rs`: `fn hub()`
  - `ui.rs`: `WM_MOUSEMOVE`/`WM_MOUSELEAVE` ile genişle/daral, `WM_NCHITTEST`, Nova menüsüne "Hub" ekleme
  - `win.rs`: `SHAppBarMessage`, `GWL_EXSTYLE`, `WS_EX_TOOLWINDOW|WS_EX_TOPMOST|WS_EX_NOACTIVATE`
- **Tasarım:**
  - Kapalı hal: monitörün `rcWork` üst kenarında, ortada yaklaşık 420×6 DIP'lik bir şerit. Vurgu renginde bir ilerleme çizgisi gösterir.
  - Fare girince yaklaşık 120 ms'de 420×64 DIP'e açılır: kapak, başlık, 3 düğme, seek, ses. Fare çıktıktan sonra 600 ms bekler ve kapanır.
  - Animasyon zamanlayıcısı yalnızca animasyon sürerken çalışır.
  - İsteğe bağlı "yer ayır" seçeneği: `SHAppBarMessage(ABM_NEW/ABM_SETPOS)` ile pencereler barın altına itilir.
  - Tam ekran bir uygulama açıldığında bar gizlenir (`ABN_FULLSCREENAPP`). Oyun ve yayın sırasında önemlidir.
  - Monitör seçimi ve kenar seçimi (üst/alt) ayar penceresinden yapılır.
- **Performans:**
  - Kapalı halde yalnızca ilerleme çizgisi için saniyede 1 piksel güncellemesi. Saniyede bir küçük bir invalidate; 33 ms zamanlayıcı gerekmez.
  - Açık halde mini oynatıcıyla aynı maliyet.

### G6. Kuyruk: görüntüleme ve düzenleme (arayüz ve API)

- **Değer:**
  - Yayıncılar `!sr` ile kuyruğa ekliyor ama ne sırada olduğunu göremiyor.
  - Beefweb istemcileri boş kuyruk görüyor.
- **Maliyet:** M.
- **Dosyalar:** `fb.rs`, `api.rs` (`/api/playqueue`, `/remove`, `/clear`), `app.rs`/`draw.rs` (yan panelde ya da liste üstünde "Sırada" bölümü, satırda kuyruk numarası), `ui.rs` (sağ tık "Sıraya ekle", G1 ile gelir).
- **foobar yuvaları:**
  - 48 `queue_get_contents(list_base_t<t_playback_queue_item>&)`, playlist.h:223
  - 44 `queue_remove_mask`
  - 46 `queue_add_item`
  - 49 `queue_find_index`

  `pfc::list_base_t` vtable'ı büyüktür (pfc/list.h:248-264 ve sonrası). Rust'ta en az yuvalarla yazılmalı ve testle sınanmalı. `t_playback_queue_item` yapısı: `{metadb_handle_ptr, size_t playlist, size_t item}`.

  Değişiklik bildirimi için `playback_queue_callback` servisi gerekir (GUID: guids.cpp:931). Bu servis için ikinci bir factory zinciri girdisi eklenmeli (`lib.rs`).
- **Performans:** Kuyruk yalnızca değişince okunur. 0.

### G7. Çalma listesi performansı: artımlı yeniden kurma

- **Değer:** Bugün her seçim ve odak değişikliği (`on_items_selection_change`, `on_item_focus_change`) `pl.dirty` yapıyor. Sonraki paint'te bütün liste yeniden okunuyor: her satır için 9 alanlı titleformat ve gruplama.

  20-50 bin satırlık bir listede her tıklama ve her ↑/↓ tuşu bu işi baştan yapar (doğrulanmadı, ölçülmeli).

  `publish_web()` de her seçim değişikliğinde SSE istemcilerini uyandırıyor. Her istemci playlists JSON'ını yeniden istiyor.
- **Maliyet:** M.
- **Dosyalar:** `fb.rs` (bayrağa göre ayrı olay bitleri), `ui.rs` (`ev::SELECTION`, `ev::ITEMS`, `ev::PLAYLISTS`), `app.rs` (`rebuild_playlist` → `refresh_selection` + tam kurma).
- **Uygulama:**
  - `pl_changed` yerine ayrı geri çağrı fonksiyonları yazılmalı: seçim/odak, öğe ekleme/çıkarma/değişiklik, liste değişimi/yeniden adlandırma.
  - Seçim değişince yalnızca `playlist_enum_items` ile seçim bitleri okunmalı. Alternatif olarak `playlist_get_selection_mask` kullanılabilir; bu sanal değil, yardımcı bir fonksiyon. Titleformat çalıştırılmamalı.
  - `publish_web()` seçim değişikliğinde çağrılmamalı.
  - `/nova/search` ve `!sr` her istekte bütün listeleri biçimlendiriyor (`api.rs:282`). Satır metinleri `PlRow`'dan ya da tek seferlik bir önbellekten alınmalı.
- **Performans:** Bu değişikliğin kendisi bir performans kazancıdır: tıklama başına O(n·titleformat) iş O(n) bit okumaya iner.

### G8. Yayıncı uyumu

Kapsam: Beefweb'in eksik uçları, kalıcı liste kimliği, sessiz düzeltmesi ve `nowplaying.json`.

- **Değer:** Popüler Stream Deck ve telefon istemcileri Nova ile sorunsuz çalışır. Dosya okuyan mevcut overlay'ler değişmeden çalışır.
- **Maliyet:** M.
- **Dosyalar:** `api.rs`, `web.rs` (dosya yazıcı), `fb.rs`, `ui.rs` (menü), `app.rs` (ayar).
- **İşler:**
  1. Sessiz: `isMuted` için `playback_control` yuva 15 `volume_mute_toggle` kullanılmalı (playback_control.h:69). Ya da Nova önceki seviyeyi kendisi saklamalı. Bugün sesi açmak 0 dB'ye sıçratıyor, bu bir hata.

     Ses artırma ve azaltma için yuva 13/14 kullanılabilir. Bunlar çekirdeğin adım ayarına uyar (`playback_control_v2::get_volume_step`).
  2. Kalıcı liste kimliği: `playlist_manager_v5` (GUID: guids.cpp:1528) kullanılır:
     - yuva 73 `playlist_get_guid` (GUID döndürür, gizli dönüş işaretçisi)
     - yuva 74 `find_playlist_by_guid`

     playlist.h:549-550; yuvalar hesaplandı, doğrulanmadı. Kimlik yine `p…` biçiminde kalabilir ama GUID'den türetilmeli. Eski `p{indeks}` biçimi geriye uyum için kabul edilmeye devam etmeli.
  3. Eksik uçlar: playlists add/remove/rename/move, items add/remove/move/sort/clear. Bunlar G2'nin `fb.rs` yöntemlerini kullanır.
  4. `nowplaying.json` yazıcı:
     - Ayardan bir klasör seçilir (örneğin `C:\NowPlaying`). Biçim Bölüm 2'deki gibidir.
     - `path` olarak Nova'nın stream klasörü verilir ve oraya `folder.jpg` da yazılır. Böylece gömülü kapak da overlay'de görünür.
     - `elapsed` alanı saniyede bir değişmeli. Yazım yalnızca çalarken ve özellik açıkken, 1 Hz ile `nova-files` iş parçacığında yapılır. Zamanlayıcının saniye sınırını geçtiğinde zaten bir `PUB` sürümü üretmesi yeterli.
     - Yazım geçici dosyaya yazıp yeniden adlandırarak yapılmalı. Aksi halde OBS yarım bir JSON okuyabilir.
- **Performans:**
  - JSON yazıcı açıkken çalarken saniyede bir küçük disk yazımı yapar. Kapalıyken 0.
  - Diğer işler istek başına çalışır.

### G9. Skin v2: resimli ve fütüristik tema paketi

- **Değer:** Kullanıcının isteği: "resimli skinler, yana düğmeler, daha fütüristik".
- **Maliyet:** L.
- **Dosyalar:**
  - `theme.rs`: paket biçimi
  - `draw.rs`: düzen önayarları, düğme stilleri
  - `gfx.rs`: 9-slice resim çizimi, `CreateLinearGradientBrush`, glow (gaussian blur efekti yerine önceden üretilmiş yarı saydam resim)
  - `img.rs`: tema resimlerini çözme
  - `app.rs`: düzen hesapları (`btn`, `side`, `main`)
- **Tasarım:**
  - Tema bir klasör olur: `themes\<ad>\theme.ini` + `*.png`. Eski tek dosyalık `.ini` temalar çalışmaya devam eder.
  - Yeni anahtarlar:
    - `layout = klasik | kokpit | kompakt`. "Kokpit" düzeninde transport düğmeleri dikey olarak yan panelde durur.
    - `radius`, `font`, `font_scale`
    - `button_style = düz | cam | neon`
    - `bg_image`, `panel_image` (9-slice kenar değerleriyle), `glow` (renk/yarıçap)
    - `spectrum_style = çubuk | ayna | çizgi`
  - Resimler tema seçilince bir kez çözülür ve D2D bitmap olarak tutulur. Ekran boyutundan büyük olanlar küçültülür.
  - Tema galerisi ayar penceresinde (G4) önizlemeyle sunulur. Paket olarak dışa/içe aktarma: zip yerine tek klasör (sıfır bağımlılık).
  - Görselleri kullanıcı Gemini'de üretebilir. Kural gereği JAM3'ten görsel alınmaz.
- **Performans:**
  - Resim başına bellek (4 bayt/piksel; 1920×1080 ≈ 8 MB). Bu yüzden tema başına bir üst sınır konmalı (örneğin 16 MB).
  - Resimsiz temaların maliyeti bugünküyle aynı.
  - Glow için çizim sırasında bulanıklaştırma yapılmamalı, CPU/GPU'yu tekrar tekrar harcatır. Önceden hazırlanmış resim kullanılmalı.

### G10. foobar kısayolları ve çıkış cihazı/DSP seçimi

- **Değer:**
  - Kullanıcının foobar'da tanımladığı yerel kısayollar Nova penceresinde de çalışır.
  - Çıkış cihazını değiştirmek için Tercihler'e girmek gerekmez (kulaklık ↔ hoparlör).
- **Maliyet:** S (kısayol) + M (cihaz menüsü).
- **Dosyalar:** `ui.rs` (`WM_KEYDOWN`/`WM_SYSKEYDOWN`), `fb.rs`, `app.rs`/`draw.rs` (alt çubukta cihaz düğmesi).
- **foobar yuvaları:**
  - Kısayollar: `keyboard_shortcut_manager_v2` (GUID: guids.cpp:297), yuva 6 `process_keydown_simple(keycode)` (contextmenu_manager.h:19-53). Nova'nın kendi tuşlarından sonra, `DefWindowProc`'tan önce çağrılır. Önce çekirdeğin hook'unun bunu zaten yapıp yapmadığı denenmeli (doğrulanmadı).
  - Cihazlar: `output_manager_v2` (GUID: guids.cpp:1411), yuva 7 `listDevices(callback&)` ve yuva 6 `setCoreConfigDevice(GUID,GUID)` (output.h:486-495, doğrulanmadı). Callback düz bir arayüzdür, tek yuvası vardır: `onDevice`.
  - DSP: ana menü > Çalma > DSP alt menüsü zaten çekirdekte var. Hızlı erişim için o grup bir düğmeye bağlanabilir.
- **Performans:** 0.

### Sonraki adaylar (11-16)

11. **Kapak için çekirdek API'si:** `now_playing_album_art_notify_manager` (GUID: guids.cpp:1377) yuva 5 `current()` (album_art.h:238-247). APE, WavPack, Ogg, Opus ve akış kapaklarını çözer, `img.rs` parserlarına güvenmeyi azaltır. S-M.
12. **Kütüphane değişiklik geri çağrısı:** `library_manager_v3` (GUID: guids.cpp:1204) yuva 22/23 register/unregister (library_manager.h:93-94). `library_callback_dynamic` 3 yuvalıdır (library_callbacks.h:37-45). Kütüphane görünümü kendiliğinden güncellenir. Ayrıca sanatçı/tür görünümleri ve foobar sorgu sözdizimiyle arama (`library_search_ui::show`, GUID: guids.cpp:1281) eklenebilir. M.
13. **"Bu parçadan sonra dur":** yuva 9/10. Yayıncılar için menü ve API ucu. S.
14. **Otomatik listeler:** "en çok dinlenen", "son eklenen" (`autoplaylist_manager` yuva 7). R4 çözülmeden yapılmamalı. M.
15. **Koyu mod bildirimi:** `user_interface_v2/v3` + `ui_config_manager`. Tercihler ve Özellikler diyalogları Nova'nın temasına uyar. Doğrulanmadı. M.
16. **Erişilebilirlik:** Ekran okuyucu için temel UIA sağlayıcısı (liste ve düğmeler). Klavyeyle sekme gezintisi. L.

---

## 4. Riskler ve önerilen düzeltmeler

### R1. Eski satır dizini ile panik (foobar çöker). Yüksek, S.

`rebuild_playlist` yalnızca `WM_PAINT` içinde çalışıyor (`draw.rs:12`). `pl.dirty = true` ile sonraki paint arasında gelen tıklamalar ve tuşlar eski `pl.rows` dizisini kullanıyor.

`click_line` (`app.rs:1287-1310`) `sel` dizisini o anki `item_count` boyunda kuruyor (`n`). Ama sonra korumasız olarak `sel[self.pl.rows[r].index] = …` yazıyor. Satırlar başka bir yerden silindiyse dizin `n`'i aşıyor ve panik oluşuyor. `panic=abort` olduğu için foobar kapanıyor.

Satırlar şu yollarla silinebilir:

- web API
- `play_album`
- başka bir bileşen
- çekirdeğin ölü dosya temizliği

Aynı bayat model ↑/↓ tuşlarını (`on_key`) ve `on_right_up`'ı da etkiliyor.

**Düzeltme:** Her girdi işleyicisinin başında `if self.pl.dirty { self.rebuild_playlist() }` çağrılmalı (on_down, on_right_up, on_key, on_wheel). Ayrıca `sel` yazımlarına `if idx < n` koruması eklenmeli.

### R2. Bozuk dosyada bellek patlaması veya takılma. Orta, S.

Yerler `img.rs`'de:

- `mp4_covr`, `data` kutusunun boyutuna güveniyor ve `vec![0; len]` ayırıyor (en çok yaklaşık 4 GB). Ayırma başarısız olursa işlem kapanır (abort).
- `pos += size`, 64 bitlik `size` değeriyle taşabilir ve döngü uzun süre dönebilir. Sürüm derlemesinde taşma denetimi yok.
- ID3 etiketi en çok 256 MB, FLAC bloğu 16 MB okuyabilir.

**Düzeltme:**

- Bütün uzunlukları dosya boyutu ve sabit bir üst sınırla (örneğin 32 MB) karşılaştır.
- `checked_add` kullan.
- Kapak iş parçacığındaki bir panik de bütün süreci kapatır. Parserlar için küçük bir fuzz/sınır testi eklenmeli.

### R3. Origin "null" ile yerel kontrol (CSRF/veri okuma). Orta, S-M.

`web.rs:276-287`, `Origin: null` olan POST'lara izin veriyor ve `Access-Control-Allow-Origin: null` döndürüyor. Bunu Stream Deck ve OBS'teki `file://` sayfaları için yapıyor.

Ama herhangi bir web sitesi, sandbox'lı bir iframe içinden aynı `Origin: null` başlığıyla `http://127.0.0.1:8880` adresine istek atabilir. Loopback'te anahtar istenmediği için o site:

- oynatıcıyı kontrol edebilir,
- liste ve parça bilgilerini okuyabilir.

Ayrıca `GET /nova/request` yan etkisi olan bir GET isteği. Şarkı istekleri açıkken herhangi bir sitedeki bir `<img>` etiketi kuyruğa şarkı ekletebilir.

**Düzeltme (en az maliyetli):**

- `Origin: null` ve `file://` için POST'ları ancak "Eklenti erişimi" ayarı açıksa kabul et. Ayar varsayılan olarak açık olabilir ama ayar penceresinde açıklanmalı.
- Ya da bu kaynaklardan gelen istekler için `User-Agent` içinde "StreamDeck" veya "OBS" ara. Bu zayıf bir kontroldür.
- `/nova/request` için `Origin`/`Referer` başlığı varsa reddet. Sohbet botları bu başlığı göndermez.

### R4. C++ istisnası Rust çerçevesinden geçerse ne olur? Yüksek (gelecekteki işler için), S (kural).

foobar API'lerinin bir kısmı C++ istisnası atar:

- `autoplaylist_manager` (exception_autoplaylist)
- `metadb_io`
- `file`
- `album_art_extractor` (exception_io)

Rust'ın `extern "system"` çerçeveleri bir yabancı istisnanın içlerinden geçip açılmasına (unwind) izin vermez. Sonuç anında kapanma ya da tanımsız davranıştır.

**Kural:** İstisna atabilen API'ler yalnızca çekirdeğin kendi sarmalayıcıları üzerinden çağrılmalı. Örnekler:

- etiket yazmak için bağlam menüsü komutu,
- autoplaylist için ana menü komutu.

Ya da girdi önceden doğrulanmalı. `docs` içinde "istisna atan yuvalar" listesi tutulmalı.

**İstisna atan yuvalar (Nova'nın çağırdıkları):**

- `autoplaylist_manager::add_client_simple` (yuva 7), akıllı listeler. Bozuk sorguda `exception_autoplaylist` atar; atmayan bir doğrulama API'si yoktur (`search_filter_manager::create` de atar). Koruma: `src/smart.rs` içindeki `check`. Sorgu dilinin yalnızca emin olunan alt kümesini kabul eder (alan, `HAS / IS / GREATER / LESS / EQUAL / MISSING / PRESENT / BEFORE / AFTER / SINCE / DURING`, `AND / OR / NOT`, parantez, `SORT BY`); geri kalan her şey çağrıya hiç ulaşmaz ve foobar'ın kendi arama penceresine (`library_search_ui::show`) yönlendirilir. Doğrulayıcının kabul kümesi çekirdek dilbilgisinin alt kümesi olmak zorundadır: `check`'i gevşeten her değişiklik foobar içinde denenmeli.

### R5. Ayar dosyası bozulması. Düşük, S.

`save_config` doğrudan `std::fs::write` kullanıyor. Yazma sırasında çökme olursa `nova.cfg` yarım kalır ve web anahtarı kaybolur.

**Düzeltme:** `nova.cfg.tmp` dosyasına yaz, sonra `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` ile yerine koy. Aynı yöntem `nowplaying.txt`/`json` için de kullanılmalı (OBS yarım dosya okumasın).

### R6. vtable sürüm yuvaları. Orta, kural.

`fb::get` taban GUID ile servis alır. v2 ve sonrası yuvalar (v3 recycler, v5 GUID, library_manager_v3 callback) çağrılmadan önce:

- servis ilgili sürüm GUID'iyle `service_query` (yuva 2) üzerinden istenmeli,
- `None` dönerse özellik gizlenmeli.

Böylece eski bir foobar sürümünde yanlış yuvaya atlanmaz.

Ek kural: Her yeni yuva için `fb.rs`'ye "başlık:satır" yorumu yazılmalı. foobar içinde bir duman testi yapılmalı (örneğin `recycler_get_count` makul bir sayı döndürüyor mu).

### R7. Ana iş parçacığını bloklayan web işleri. Orta, M (G7 ile birlikte).

- `find_tracks` her `/nova/search` ve `!sr` isteğinde bütün listeleri titleformat ile biçimlendiriyor. Kumandada her tuş vuruşu bir istek gönderiyor.
- `/api/playlists/{id}/items/…` tek bir pencere için bütün listeyi dolaşıyor.
- `/api/artwork/{pl}/{i}` tek bir parça için bütün listeyi dolaşıyor. Bunun yerine `playlist_enum_items` maskeyle (`BitsKind::One`) ya da `playlist_get_item_handle` mantığıyla tek öğe okunmalı.

Büyük kütüphanelerde UI takılır. İsteğin 3 saniyelik zaman aşımı dolarsa 503 döner.

**Düzeltme:**

- Arama dizini: yeniden kurulumda `PlRow` metinleri zaten var, kullanılmalı.
- Tek öğe okuma: `BitsKind::One` hazır ama hiçbir yerde kullanılmıyor.
- Remote tarafında aramaya 200 ms debounce eklenmeli (remote.html, doğrulanmadı).

### R8. Gereksiz geri çağrılar. Düşük, S.

- `register_callbacks` `flag_on_playback_time`'a (256) abone oluyor ama `Event::Time` hemen atılıyor. Gereksiz ama saniyede yalnızca 1 çağrı.
- `dynamic_info` (64) yorumda "hariç" deniyor ama bayraklarda var.

**Düzeltme:** Bayraklar `0x3FF & !(1 | 256)` olmalı. Yorum düzeltilmeli.

### R9. Ölü kod. Düşük.

- `win.rs:132`'de `SetWinEventHook`/`UnhookWinEvent` bildirildi ama kullanılmıyor (okunduğu ana göre).
- `Event::LibraryChanged` hiç üretilmiyor.

Hub modu (G5) tam ekran algılaması için `SetWinEventHook` kullanacaksa kalabilir. Kullanmayacaksa silinmeli.

### R10. Yeniden giriş ve yaşam döngüsü. Şimdilik sağlam, not.

- `with_app` + yeniden kuyruğa alma deseni doğru.
- Menüler `App` ödünç alınmadan açılıyor.
- `ui_shutdown` sırası doğru: web durur → geri çağrılar kaldırılır → App bırakılır → pencere yok edilir.

Yeni pencereler (ayarlar, hub) bu deseni bozmamalı. Kendi `RefCell`'leri olmamalı; aynı `APP` üzerinden çalışmalılar.

---

## 5. Önerilen uygulama sırası

| Faz | İçerik | Büyüklük | Kabul şartı |
|---|---|---|---|
| **0: Güvenlik ve çökme** | R1, R2, R5, R8; R3'teki "eklenti erişimi" anahtarı ve `/nova/request` Origin reddi; R6 kuralı `fb.rs`'ye | S (1 gün) | Satırlar silinirken hızlı tıklama ve ↑/↓ ile çökme yok. 4 GB'lık sahte bir `.m4a` foobar'ı kapatmıyor. |
| **1: foobar'ın gücünü aç** | G1 (bağlam menüsü), G2 (liste sil/adlandır/taşı/geri al/çöp kutusu), G10'un kısayol kısmı, `ui_control::show_preferences` | M+M+S | Sağ tık → Özellikler açılıyor. Liste silinip Ctrl+Z ya da "Geri al" ile geri geliyor. |
| **2: Hız ve kuyruk** | G7 (artımlı liste), R7 (web işleri), G6 (kuyruk arayüzü ve API) | M+M | 50 bin satırlık listede tıklama < 5 ms (ölçülecek). Boşta CPU %0. `/api/playqueue` gerçek içerik döndürüyor. |
| **3: Yayıncı** | G8 (sessiz düzeltmesi, kalıcı kimlik, eksik Beefweb uçları, nowplaying.json), sonraki adaylardan 13 ("sonra dur") | M | İki Stream Deck eklentisinin bütün tuşları çalışıyor. Dosya okuyan overlay ayar değişikliği olmadan Nova'dan besleniyor. Sesi açmak önceki seviyeye dönüyor. |
| **4: Ayarlar ve Hub** | G4 (Nova Ayarları), G5 (Hub modu), G10'un cihaz menüsü | M-L + M | Bütün nova.cfg anahtarları pencereden değiştirilebiliyor. Hub kapalıyken CPU %0. Tam ekran oyunda hub görünmüyor. |
| **5: Skin v2** | G9 (paket biçimi, düzen önayarları, kokpit düzeni, düğme stilleri, galeri), sonraki adaylardan 11 (çekirdek kapak API'si) | L | En az 2 yeni resimli tema. Tema değişince bellek artışı tema sınırının altında. 4K'da keskin görüntü. |
| **6: Kütüphane ve diğerleri** | Sonraki adaylardan 12, 14, 15, 16 | M-L | |

Her fazda geçerli kurallar:

- Yeni zamanlayıcı yalnızca bir şey hareket ederken çalışır.
- Disk ve ağ işleri ana iş parçacığında yapılmaz.
- Her yeni vtable yuvası "başlık:satır" yorumuyla eklenir ve foobar içinde bir kez denenir.
- Arayüz metinleri Türkçedir.
