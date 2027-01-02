# Nova kılavuzu

*English: [GUIDE.md](GUIDE.md) · [Ana sayfaya](../README.tr.md) dön*

## İçindekiler

- [Özellikler](#özellikler)
- [Ekran görüntüleri](#ekran-görüntüleri)
- [Uyumluluk ve çakışmalar](#uyumluluk-ve-çakışmalar)
- [Kullanım](#kullanım)
- [Yayın](#yayın)
- [Servisler ve gizlilik](#servisler-ve-gizlilik)
- [Temalar](#temalar)
- [Çeviri](#çeviri)
- [Nova'nın yazdığı dosyalar](#novanın-yazdığı-dosyalar)
- [Derleme](#derleme)

## Özellikler

### Çalan parça ve sözler

- **Şimdi çalıyor:** büyük kapak, başlık / sanatçı / albüm / yıl, biçim satırı (örn. FLAC · 24-bit · 44.1 kHz),
  `.lrc` dosyalarından ve etiketlerden senkron şarkı sözü; eksik olanlar LRCLIB'den (lrclib.net) bir kez indirilip
  `profile\lyrics` klasörüne kaydedilir (anahtar: Ayarlar > Görünüm > Şarkı sözlerini indir), seekbar, ses, çalma sırası.
- **Şarkı sözleri:** senkron bir satıra tıklayınca oraya gidilir (TV modunda da), tekerlekle ileri okunur; kelime zamanlı
  (Enhanced LRC) dosyalarda her kelime söylendikçe renklenir. Sözlere sağ tık: LRCLIB'de elle arama, başka bir sonuç,
  0,5 sn kaydırma (yalnızca `profile\lyrics` içindeki dosyalar) ve kaldırma.
- **Çevirili sözler:** bir `.lrc` dosyasında aynı zamanlı ikinci bir satır varsa Nova onu ana satırın altında daha küçük
  gösterir. Kapatmak için sözlere sağ tık > *Çeviri satırlarını göster*.
- **Masaüstü sözleri** (varsayılan kapalı): çalan satır, Nova küçültülmüşken bile diğer pencerelerin üstünde durur.
  Ayarlar > Görünüm'den, sözlere sağ tıklayarak ya da komut paletinden açılır. Sürükleyerek taşı, tekerlekle boyutunu
  değiştir; sağ tıkla kilitleyince tıklamalar alttaki pencereye geçer, kilidi palet ya da söz menüsü açar.
- **Sanatçı bilgisi** (varsayılan kapalı): çalan sanatçının yanındaki kişi düğmesi, şarkı sözlerinin yerinde
  sanatçının Wikipedia özetini ve fotoğrafını açar ([Servisler ve gizlilik](#servisler-ve-gizlilik)).
- **Büyük kapak:** çalan kapağa çift tıkla, pencereyi doldursun; tık ya da Esc kapatır.
- **Dalga biçimli seekbar** (Ayarlar > Görünüm, varsayılan kapalı): seekbar parçanın dalga biçimini gösterir.
  Parça çalarken sesten oluşturulur; bu yüzden bir parçanın tüm dalga biçimi ikinci dinleyişten itibaren görünür.
  `profile\nova\waveforms` klasörüne kaydedilir (en çok 50 MB, en eskiler önce silinir).
- **A-B tekrarı:** Ctrl+B ya da seekbar'a sağ tık önce A'yı, sonra B'yi koyar, sonra temizler. Aradaki bölüm
  tekrar tekrar çalar.
- **CUE işaretleri:** tek dosya olarak çalan bir albümde ya da sette, yanındaki `.cue` dosyasında yazan parça
  başlangıçları seekbar'da görünür.

### Çalma listeleri ve arama

- **Playlist'ler:** liste seçici (çift tık yeniden adlandırır) ve yanında **+** düğmesi: dosya / klasör /
  konum ekleme, liste yükleme / kaydetme, yeni (akıllı) liste; çoklu seçim (Ctrl / Shift), satırları
  sürükleyerek sıralama, Explorer'dan bir satırın üstüne dosya bırakma, kes / kopyala / yapıştır, Delete,
  geri al / yinele, arama (Enter ilk eşleşmeyi çalar), foobar2000'in tam parça menüsüyle sağ tık, sıra
  işaretleri (Q ya da orta tık), her simge düğmesinde ipucu. foobar2000'in kendi kısayolları (Ctrl+P,
  Alt+Enter, kendi tanımladıkların) Nova'da da çalışır.
- **Liste klasörleri ve arama:** liste seçici açıkken yazmaya başla, liste bulunur (Enter en iyi eşleşeni açar, Esc
  temizler). Listeye sağ tık > *Klasöre taşı*; klasöre sağ tık: yeniden adlandır ya da kaldır. ▶ çalan listeyi
  gösterir. *Silinen listeler…* foobar2000 açıldığından beri silinen listeleri geri getirir.
- **Akıllı listeler:** playlist "+" menüsü > *Yeni akıllı liste…* bir ad ve bir foobar2000 sorgusu alır
  (`%rating% GREATER 3`, `genre HAS rock AND %date% GREATER 1999 SORT BY %album%`) ve gerçek bir foobar2000
  autoplaylist'i oluşturur; liste seçicide ✦ ile işaretlenir. Nova yalnızca kendi doğrulayabildiği sorgulardan
  oluşturur; diğerlerini foobar2000'in "Create autoplaylist" seçeneği olan kendi arama penceresine yollar.
- **Sıra (kuyruk):** playlist listesinin başındaki *Sıra* çalma kuyruğunu açar: kaldır (Delete), sırala (sürükle ya da
  Alt+↑ / Alt+↓), *Sırayı temizle*, çift tıkla kuyruktaki parçayı hemen çal. Bir listeden
  sıraya eklenen parçalar yeniden başlatınca da sırada kalır.
  *Liste olarak kaydet* sırayı yeni bir listeye kopyalar.
- **Bitince benzerleriyle sürdür** (çalma sırası menüsü, varsayılan kapalı): liste kendiliğinden bitince *Nova*
  listesinde en çok 50 benzer parça çalmaya devam eder; orada Ctrl+Z eski içeriği geri getirir.
- **Yinelenenleri kaldır** (listeye sağ tık): sonraki kopyaları yalnızca o listeden çıkarır; geri alınabilir.
- **Özel sütunlar** (Ayarlar > Sütunlar): çalma listesine en çok 4 ek sütun; her biri bir ad, bir başlık
  biçimlendirme deseni (`%bpm%`, `%mood%`, `%codec%`, `%play_count%`, foobar2000'in biçimlendirdiği her şey)
  ve bir genişlik (S / M / L). Satırların üstündeki çizgi sütun adlarını gösterir; bir ada tıklamak listeyi o
  desene göre sıralar (Ctrl+Z geri alır). Dar pencereye sığmayan sütunlar sağdan başlayarak gizlenir.
- **Disk satırları:** birden çok diskli albümde küçük *Disk 1*, *Disk 2* satırları; tıklamak o diski seçer.
- **Komut paleti** (Ctrl+K): her şey için tek kutu. Komut, şarkı, albüm, playlist, tema, ayar sayfası,
  görselleştirme ya da çıkış cihazının adından bir parça yazıp Enter'a bas. *Radyo: bu parçaya benzeyenler*
  aynı türden en çok 50 rastgele parça çalar.
- **Hoşgörülü arama:** kelimeler istediğin sırada, aksan fark etmez ("sigur ros", "Sigur Rós"u bulur); yazdığın
  gibi bulunan bir şey yoksa küçük yazım hataları hoş görülür ("metalica"). Çalma listesi, kütüphane, palet,
  telefon kumandası ve şarkı isteklerinde.

### Kütüphane ve istatistikler

- **Kütüphane:** medya kütüphanesinden (ya da tüm playlist'lerden) albüm duvarı; büyük ızgara / küçük ızgara / liste.
  Sekmelerle **Albümler / Sanatçılar / Türler / Yıllar / Klasörler** olarak gezilir: albüm ve parça sayılı bir
  liste, tıklanan grubun albümlerini açar (Backspace ya da üstteki yol geri döner). Albümler sanatçıya, albüme,
  yıla ya da eklenme tarihine göre sıralanır. Tık seçer, oklar / Page / Home / End gezdirir, Enter ya da çift tık
  açar; albüme, parçaya ya da bütün bir gruba sağ tıkla: **Oynat**, **Sıradaki olarak çal** (kuyruk),
  **Listeye ekle**.
- **Klasör ağacı** (Kütüphane > Klasörler): ok ya da → / ← tuşları klasörü açıp kapatır; çift tık ya da Enter, alt
  klasörleriyle birlikte içindeki her şeyi çalar. Arama kutusu eşleşen dalları açar; sağ tık klasörü sıraya ya da bir
  listeye ekler, Gezgin'de gösterir.
- **Puanlar:** çalma listesinde (fare satırın üstündeyken görünür) ve çalan parçanın altında beş yıldız. Tık puanlar, aynı
  yıldıza tekrar tık siler. `profile\nova\ratings.txt` içinde tutulur, müzik dosyalarına yazılmaz; sen puan verene kadar
  dosyadaki `RATING` etiketi görünür. foo_playcount kuruluysa onun puanları kullanılır ve **Son eklenen** sekmesi (ilk 100) açılır.
- **Çalma sayacı:** Nova çalmaları kendisi sayar: parçanın yarısı ya da 4 dakikası dinlenince sayı bir artar. Sayı
  foobar2000'in her yerinde `%play_count%` olarak görünür: sütun, Kütüphane'deki **En çok çalınan** sekmesi
  (ilk 100), akıllı listeler.
  `profile\nova\plays.txt` içinde tutulur, müzik dosyalarına yazılmaz; adı ya da yeri değişen dosya sıfırdan
  başlar. foo_playcount kuruluysa onun sayıları gösterilir.
- **Yeniden keşfet** (Kütüphane sekmesi): her gün en çok 100 parça: yarım yıldır dinlemediğin favoriler (iki kez
  çalınmış ya da 4+ yıldızlı) ve hiç çalmadıkların.
- **Kütüphane sağlığı** (Kütüphane sekmesi): kapağı, ReplayGain'i, yılı ya da türü eksik albümler ve 192 kbps
  altındaki kayıplı dosyalar. Yalnızca gösterir, hiçbir dosyayı değiştirmez.
  *Yinelenen parçalar*, sanatçısı ve adı aynı, süresi en çok 2 saniye farklı parçaları biçimi ve klasörüyle listeler.
- **Dinleme kartı** (☰ > Dinleme kartı): son 7 gün, 30 gün ya da 12 ay, paylaşılacak tek bir resimde: süre,
  çalma sayısı, en çok dinlenen sanatçılar, parçalar ve albüm. Bilgisayarında hazırlanır, `profile\nova\cards`
  içine kaydedilir. Kaynağı **dinleme günlüğü**: bundan sonra sayılan her çalmanın tarihini yazar (anahtar:
  Ayarlar > Servisler).
- **Kapağı internette bul** (kapalı gelir, Ayarlar > Servisler): Kütüphane'de kapaksız bir albüme ya da boş
  çalan parça kapağına sağ tıkla. Nova albümü MusicBrainz'de arar ve ön kapağını Cover Art Archive'dan
  albümün klasörüne `cover.jpg` olarak kaydeder. Hiçbir dosyanın üstüne yazmaz, ses dosyalarına yazmaz;
  yalnızca o tıklamada, aynı anda tek arama.

### Radyo

- **İnternet radyosu** (üst çubukta kendi sekmesi var, sen açana kadar kapalı): *Popüler*, *Yükselen*, *En beğenilen* ve
  *Favoriler*, seçtiğin dilde (42 dil; başta Nova'nın dili). Ücretsiz radio-browser.info dizininde ada ya da etikete
  göre ara, çift tıkla çal. İstasyonlar *Radio* adlı çalma listesine eklenir.

### Ses

- **Sinyal yolu:** biçim satırının yanındaki küçük simge, dosyadan aygıta giden yolu açar: kaynak biçimi, dosyanın
  kazanç etiketleri, ReplayGain modu, etkin DSP'ler ve çıkış aygıtı.
- **Ses profilleri:** çıkış cihazı listesi, o anki cihazı ve DSP ön ayarını bir adla kaydeder; tek tık ikisini
  birden değiştirir. DSP kısmı için ön ayarın Preferences > DSP Manager'da kayıtlı olması gerekir.
- **Tüm DSP'leri kapat:** çıkış cihazı listesinde ve palette; aynı tık hepsini ayarlarıyla geri getirir.
- **Uyku zamanlayıcısı:** çalma sırası listesinde ve ☰ menüsünde: 15 - 90 dakika, çalan parçanın sonu ya da
  1 - 5 parça sonra; isteğe bağlı olarak son 10 saniyede ses kısılır (sonra eski düzeyine döner). Kalan süre
  sıra düğmesinin üstünde görünür.
- **Gürlük ölçer** (Görsel > *Gürlük*): ITU-R BS.1770'e göre LUFS olarak anlık (400 ms) ve kısa süreli (3 sn)
  gürlük, parçanın bütünleşik gürlüğü (iki eşikle; bu görünüm açıkken çalan bölümü kapsar), sol ve sağ kanalın
  gerçek tepesi (Nova'nın kendi filtresiyle 4 kat örnekleme; sertifikalı bir ölçerden birkaç ondalık dB
  sapabilir) ve bir çift analog VU ibresi (0 VU = -18 dBFS).
- **Ekolayzer:** ekolayzer düğmesi Nova'nın kendi ekolayzer penceresini temanın renklerinde açar: 18 bant, hazır eğriler, otomatik seviye, foobar2000'in `.feq` dosyalarını yükleme ve kaydetme. Sesi yine foobar2000 ile gelen Equalizer (`foo_dsp_eq`) işler; diğer DSP'lerin olduğu gibi kalır. Bir banda çift tıklayınca 0 olur; ok tuşları ve tekerlek de çalışır.

### Görseller, pencereler ve temalar

- **Görselleştirmeler:** stereo spektrum, spektrogram, tepe / RMS göstergeleri, osiloskop, **Nova**
  (nabız gibi atan bir kürenin çevresinde kaleydoskop), **Sırtlar** (son saniyeler üst üste dizilmiş bir
  dağ silsilesi), **Tünel** (geçmiş spektrumlar merkeze doğru uçar), **Galaksi** (iki sarmal kolda, her biri bir
  banda bağlı yıldızlar), **Ufuk** (akan bir ızgara üstünde güneş) ve **Gürlük**; spektrum biçimi çubuk / ince / LED /
  tepe. Bantlar FFT yerine her bant için ayrı bir filtreyle hesaplanır, bu yüzden bas notaları çalındıkları
  anda görünür; yalnızca ekranda bir spektrum varken çalışır.
- **Sağ tık kısayolları:** farenin altındaki şeyin ayarları, Ayarlar'ı açmadan: TV modunda arka plan, plak ve ekran;
  Görsel'de görselleştirme; sol alttaki çubukların biçimi; kapakta ve tema düğmesinde kapak renkleri; kütüphanenin
  boş yerinde görünüm.
- **Pencere modları:** tam pencere, her zaman üstte mini oynatıcı, TV modu (F11).
- **TV modu:** ikinci ekran ya da televizyon için tam ekran: büyük kapak ya da dönen plak, sığdığı kadar söz satırı ve
  kapaktan gelen, yavaşça gezinen renkler; yalnızca müzik çalarken çizilirler.
  İki ya da daha çok monitörde Ayarlar > Görünüm > *TV modu ekranı* onu seçilen monitörde ayrı bir pencere olarak açar; ana pencere kullanılmaya devam eder.
  *TV modu arka planı* renkleri, kapağı ya da hareketli bir görseli (Nova, Tünel, Galaksi) seçer; görseller daha çok
  işlemci kullanır, en çok da Tünel, ve duraklatınca durur.
- **Hub:** ekran kenarında küçük yüzen bir şerit (Ada / Kompakt / Kontrol modları); üstüne gelince oynatıcı
  kartına dönüşür, istenirse diğer pencerelerin altında kalır.
- **Görev çubuğu:** önizlemenin altında önceki / oynat-duraklat / sonraki düğmeleri, görev çubuğu simgesinde parçanın
  ilerlemesi (duraklatınca sarı).
- **Bildirim alanı** (Ayarlar > Görünüm, varsayılan kapalı): X pencereyi gizler, müzik sürer. Saatin yanındaki simgeye tık
  Nova'yı gösterir ya da gizler; sağ tık çalma komutlarını ve Çıkış'ı açar.
- **Temalar:** 9 hazır tema, canlı tasarım ekranı (renkler, düz / cam / siber stil, köşeler, ışıltı, arka plan
  resmi ya da bulanık kapak), kendi `.ini` temaların ve onları paylaşmak için tema paketleri.

### Yayın ve servisler

- **Yayıncı kiti** (web sunucusu açılana kadar kapalı):
  - 5 stilli OBS overlay'i, ayarlardan canlı değişir.
  - Tarayıcıda telefon / tablet kumandası; adresi ayarlardaki QR koddan taranır.
  - Stream Deck: Beefweb API'sini konuşur, Beefweb Stream Deck eklentileri doğrudan bağlanır.
  - Sohbet botu şarkı istekleri (`!sr`) ve bekleme süresi, yayın güvenli mod (`NOSTREAM` etiketli parçaları
    atlar), dosya okuyan overlay'ler için isteğe bağlı `nowplaying.json`.
  - İstek onayı: istekleri ayarlardan ya da telefon kumandasından onayla / reddet; yasaklı kullanıcılar,
    yasaklı kelimeler / parçalar, en uzun parça süresi; isteyenin adı sıradaki parçayla birlikte tutulur.
  - Overlay ekleri (her biri ayrı anahtar): o anki söz satırı, "Sıradaki", "İsteyen".
  - Çalma geçmişi (son 100 parça): `!last` / `!queue` sohbet komutları ve kumandadaki *Geçmiş* sekmesi için.
- **Discord Rich Presence** (varsayılan kapalı): "Dinliyor" başlık / sanatçı / albüm, geçen ve kalan
  süreyle. Kendi Discord uygulama kimliğini ister ([Yayın](#yayın) bölümüne bak).
- **Servisler** (her biri sen açana kadar kapalı): ListenBrainz'e scrobble, internet radyosu, günlük güncelleme denetimi,
  ayar yedeği / geri yükleme / sıfırlama ve çökmeden sonra günlüğü gösteren bildirim.

### Diller ve erişilebilirlik

- **Diller:** İngilizce (asıl dil), Almanca, İspanyolca, Fransızca, İtalyanca, Lehçe, Portekizce (Brezilya), Rusça, Türkçe,
  Japonca, Korece ve Basitleştirilmiş Çince içinde; *Otomatik* Windows'un dilini izler. Başka diller ve satır
  düzeltmeleri `.lang` dosyasıyla eklenir.
- **Erişilebilirlik:** Tab / Shift+Tab görünür bir odak halkasını üst çubuk, arama, liste ve çalma düğmeleri
  arasında gezdirir; Space ya da Enter odaktaki düğmeye basar. Ekran okuyucular (MSAA) çalma düğmelerini,
  çalan parça metnini ve playlist ya da kuyruktaki odaklı satırı okur.

## Ekran görüntüleri

| | |
|---|---|
| ![Kütüphane](images/library.png)<br>**Kütüphane**: albüm, sanatçı, tür, yıl, klasör ve fazlası, üç görünümde. | ![Radyo](images/radio.png)<br>**Radyo**: seçtiğin dilde popüler, yükselen, en beğenilen ve favoriler. |
| ![Sıra](images/queue.png)<br>**Sıra**: Q ya da orta tıkla eklenen parçalar, çalma sırasıyla. | ![Komut paleti](images/palette.png)<br>**Komut paleti**: komutlar, şarkılar, albümler, temalar ve cihazlar tek kutuda. |
| ![Görsel > Nova](images/visuals-nova.png)<br>**Görsel > Nova**: nabız gibi atan kürenin çevresinde spektrum kaleydoskopu. | ![Görsel > Sırtlar](images/visuals.png)<br>**Görsel > Sırtlar**: son saniyeler üst üste dizilmiş bir dağ silsilesi. |
| ![Görsel > Tünel](images/visuals-tunnel.png)<br>**Görsel > Tünel**: geçmiş spektrumlar merkeze uçar. | ![Görsel > Galaksi](images/visuals-galaxy.png)<br>**Görsel > Galaksi**: her yıldız bir banda bağlı. |
| ![Görsel > Ufuk](images/visuals-horizon.png)<br>**Görsel > Ufuk**: güneşin önünde tepeler halinde spektrum. | ![Görsel > Gürlük](images/visuals-loudness.png)<br>**Görsel > Gürlük**: VU ibreleri, LUFS ve gerçek tepe. |
| ![TV modu](images/tv.png)<br>**TV modu**: plak ve kapaktan gelen, gezinen renkler. | ![Ekolayzer](images/equalizer.png)<br>**Ekolayzer**: temanın renklerinde 18 bant. |
| ![Mini oynatıcı](images/mini.png)<br>**Mini oynatıcı**: hep üstte duran küçük pencere. | ![Sinyal yolu](images/signal-path.png)<br>**Sinyal yolu**: dosyadan cihaza kadar sese ne olduğu. |

<img src="images/card.png" alt="Dinleme kartı" width="360">

**Dinleme kartı** (örnek veri).

## Uyumluluk ve çakışmalar

Nova başka bir bileşene ihtiyaç duymaz: çalma, kütüphane, şarkı sözü, görselleştirme ve yayıncı kitinin tamamı içinde. Aynı işi yapan eklentileri yanına kurma:

| Eklenti | Neden kurulmamalı |
|---|---|
| **Beefweb** (foo_beefweb) | Aynı portu (8880) kullanır. Port Beefweb'deyse Nova bir sonraki boş portu alır ve bunu **Ayarlar > Stream Deck** sayfasında yazar; eklentilerini o porta yönlendir ya da Beefweb'i kaldır. Nova Beefweb uyumlu API'yi zaten veriyor. |
| **foo_nowplaying2** ve benzeri | Nova `nowplaying.txt` / `.json` dosyalarını kendisi yazar; iki eklenti aynı dosyalara yazar. |
| **ESLyric, OpenLyrics** | Nova sözleri etiketlerden, `.lrc` ve `profile\lyrics\*.txt` dosyalarından okur, eksikleri kendisi indirir. Zararları yok ama gösterecekleri bir panel de yok. |
| **Columns UI, Default UI düzenleri** | Aynı anda tek arayüz çalışır. Nova seçiliyken hiç yüklenmezler; geri dönmeyeceksen kaldır. |

## Kullanım

| Nerede | Ne |
|---|---|
| ☰ (sol üst) | foobar2000'in tam ana menüsü, temalar, pencere modları, **Ayarlar** |
| Üst sekmeler | Playlist · Kütüphane · Radyo · Görsel |
| Alt çubuk | spektrum, çalma sırası ve uyku zamanlayıcısı, önceki / oynat / sonraki / dur, ekolayzır, çıkış aygıtı, ses, seekbar |

### Klavye

| Tuş | İşlev |
|---|---|
| Space | Oynat / duraklat |
| ← / → | 5 sn sar (Shift ile 30 sn); seekbar üstünde fare tekerleği de sarar |
| Ctrl+↑ / Ctrl+↓, + / - | Sesi 1 dB aç / kıs |
| ↑ / ↓, Home / End, Page Up / Page Down | Playlist'te gezin (Shift seçimi genişletir) |
| Harf yazmak | O harflerle başlayan ilk parçaya atla |
| Ctrl+C / Ctrl+X / Ctrl+V | Parçaları kopyala / kes / yapıştır |
| Q, orta tık | Çalma sırasına ekle / sıradan çıkar |
| Farenin geri / ileri tuşları | Önceki / sonraki parça |
| Enter | Seçili parçayı çal |
| Delete | Seçili parçaları kaldır |
| Ctrl+A | Tümünü seç |
| Ctrl+F | Ara |
| Ctrl+K | Komut paleti |
| Ctrl+B | A-B tekrarı: A koy, B koy, temizle |
| Ctrl+Z / Ctrl+Y | Playlist değişikliğini geri al / yinele |
| F2 | Playlist'i yeniden adlandır |
| Tab / Shift+Tab | Sonraki / önceki denetim (Space ya da Enter basar; ↑ / ↓ açık listede gezinir) |
| Alt+↑ / Alt+↓ | Sıra görünümü: seçili parçayı yukarı / aşağı taşı |
| F11 | TV modu aç / kapat |
| Esc | Tam pencereye dön |

### Ayarlar (☰ > Ayarlar)

- **Görünüm:** dil, spektrum, dalga biçimli seekbar, pencere modu, kütüphane görünümü, TV modu efektleri.
- **Temalar:** karta tıklayınca uygulanır; *Tema klasörünü aç…*, *Paketi dışa aktar…*, *Paket içe aktar…*.
- **Tasarım:** renkler, stil, köşeler, spektrum, ışıltı, arka plan; *Tema olarak kaydet…*.
- **Hub:** aç/kapa, mod, konum (alt / üst), stil, boyut, hiza, katman, kapatınca görev çubuğuna küçült.
- **Yayıncı kiti:** ağdan erişim, şarkı istekleri, yayın güvenli mod, `nowplaying.json`, kopyalama düğmeleri,
  telefon kumandasının QR kodu.
- **Overlay:** stil, köşe, gösterilen bilgiler, ekler (söz satırı, sıradaki, isteyen), otomatik gizleme, boyut.
- **Stream Deck:** web sunucusunu açma/kapama ve bağlantı durumu.
- **İstekler ve Discord:** istekleri önce onayla, istenebilecek en uzun parça, yasaklı kullanıcılar,
  yasaklı kelimeler ve parçalar, çalma geçmişini kaydet, Discord Rich Presence ve uygulama kimliği,
  onay bekleyen istekler listesi. Yazı satırları tıklanınca düzenleme kutusu açar (Enter kaydeder, Esc vazgeçer).
- **Servisler:** ListenBrainz scrobble, internet radyosu, güncelleme denetimi, kapakları internette bulma, Wikipedia'dan sanatçı bilgisi, dinleme günlüğü, ayar yedeği, çökme raporu.
- **Sütunlar:** özel liste sütunları: ekle, sil, yukarı taşı, genişlik; düzenlemek için ada ya da desene tıkla.

Görsel ayarların her biri, neyi değiştirdiğini gösteren küçük bir çizimden seçilir (görüntülerdeki arayüz İngilizce):

| | |
|---|---|
| ![Temalar sayfası](images/settings-themes.png) | ![Tasarım sayfası](images/settings-designer.png) |
| **Temalar**: tek tıkla tema uygulanır; kendi `.ini` temaların da burada görünür. | **Tasarım**: renkler, kapaktan vurgu rengi, stil, köşeler, spektrum görünümü, ışıltı ve arka plan. *Tema olarak kaydet…* bunu dosyaya yazar. |
| ![Hub sayfası](images/settings-hub.png) | ![Overlay sayfası](images/settings-overlay.png) |
| **Hub**: ekran kenarındaki yüzen şerit: mod, konum, stil, boyut, hiza ve diğer pencerelerin üstünde mi altında mı duracağı. | **Overlay**: OBS overlay'inin stili, köşesi, gösterdiği bilgiler, otomatik gizleme ve boyutu; ayrıca gerektirdiği web sunucusu anahtarı. |
| ![İstekler ve Discord sayfası](images/settings-requests.png) | ![Servisler sayfası](images/settings-services.png) |
| **İstekler ve Discord**: önce onayla modu, en uzun parça, yasaklı kullanıcılar ve kelimeler, çalma geçmişi, Discord Rich Presence ve uygulama kimliği, onay bekleyen istekler. | **Servisler**: ListenBrainz scrobble ve anahtarı, internet radyosu, güncelleme denetimi, kapaklar, sanatçı bilgisi, ayarları dışa / içe aktarma ve sıfırlama. Her servis açılana kadar kapalıdır. |
| ![Sütunlar sayfası](images/settings-columns.png) | ![Görünüm](images/settings-appearance.png) |
| **Sütunlar**: çalma listesine en çok dört ek sütun; her biri bir ad, bir başlık biçimlendirme deseni ve bir genişlik. | **Görünüm**: dil, spektrum, dalga biçimi, pencere modu, kütüphane görünümü ve TV modu ekranı. |

## Yayın

![OBS overlay'i, kart stili](images/overlay.png)

*OBS overlay'i (kart stili): kapak, başlık, sanatçı, albüm, ilerleme ve süre. Parça değişince kayarak gelir, istenirse 10–30 saniye sonra kendini gizler.*

1. **Ayarlar > Stream Deck > Web sunucusu**'nu aç. Nova `http://127.0.0.1:8880` adresini dinler
   (8880 doluysa bir sonraki boş portu; sayfada hangisi olduğu yazar).
2. **OBS:** *Tarayıcı kaynağı* ekle, adres `http://127.0.0.1:8880/overlay`. Stil ve konum
   **Ayarlar > Overlay**'den gelir ve anında değişir; adres hiç değişmez.
3. **Telefon kumandası:** **Yayıncı kiti > Ağdan erişime izin ver**, sonra o sayfadaki QR kodu telefonla
   tara ya da *Kumanda adresi* ile bağlantıyı kopyala. İkisi de erişim anahtarını içerir: yayında gösterme.
   Windows Güvenlik Duvarı bir kez sorar; *İzin ver*'i seç. Telefon sayfayı açamıyorsa güvenlik duvarı
   foobar2000'i engelliyordur: *Windows Güvenliği > Güvenlik duvarı ve ağ koruması > Bir uygulamanın güvenlik
   duvarını geçmesine izin ver* yolunda foobar2000'i kendi ağ türün için işaretle. Evde Wi-Fi'ı Windows'ta
   *Özel ağ* yapıp yalnızca *Özel* kutusunu işaretlemek yeterli. Telefon ve bilgisayar aynı ağda olmalı; modemde port açmak gerekmez.
   **Misafir bağlantısı** (aynı sayfada, varsayılan kapalı) misafirlere ayrı bir adres verir: çalan parçayı, söz satırını ve
   sıradakileri görür, şarkı arayıp isteyebilirler, ama hiçbir şeyi yönetemezler. Şarkı isteklerinin açık olması gerekir;
   yasakların, bekleme süren ve onayın geçerlidir. *Yeni misafir bağlantısı* eskisini bilen herkesi dışarıda bırakır.
4. **Stream Deck:** Beefweb tabanlı bir foobar2000 Stream Deck eklentisi kur ve `http://127.0.0.1:8880`
   adresine yönlendir. Başka foobar bileşeni gerekmez.
5. **Sohbet botu:** *Şarkı isteği (!sr)* ve *Şimdi çalıyor (!song)* hazır bot komutlarını kopyalar.
   `/nova/last` bir önceki parçayı, `/nova/queue` sıradaki parçaları düz metin olarak verir
   (`!last` ve `!queue` komutları için).
6. **İstek onayı:** **İstekler ve Discord > İstekleri önce onayla**. İstekler, sen onaylayana ya da
   reddedene kadar o sayfada ve kumandanın *İstekler* sekmesinde bekler. Yasaklı kullanıcılar ve yasaklı
   kelimeler virgülle ayrılmış listelerdir; yasaklı kelime, sanatçı, başlık ya da albümünde geçen parçaları da engeller.
7. **Discord Rich Presence:** <https://discord.com/developers/applications> adresinde bir uygulama oluştur
   (adı, Discord'da "Dinliyor" yazısından sonra görünen addır; resim için `nova` adlı bir görsel yükle),
   *Application ID*'sini **İstekler ve Discord > Discord uygulama kimliği** satırına yapıştır ve
   *Discord Rich Presence*'ı aç. Nova yalnızca bu bilgisayardaki Discord masaüstü uygulamasıyla konuşur;
   Discord çalışmıyorsa bir sonraki parçada yeniden dener.

### HTTP API

Beefweb uyumlu: `/api/player`, `/api/player/play|pause|pause/toggle|stop|next|previous|play/random`,
`/api/player/volume/up|down`, `/api/playlists`, `/api/playqueue`, `/api/query`, `/api/query/updates`
(server-sent events), `/api/artwork/current`. Nova'ya özel: `/api/nowplaying`, `/nova/request`,
`/nova/search`, `/overlay`, `/remote` ve:

| Uç nokta | Yanıt |
|---|---|
| `GET /nova/last` | metin: şimdikinden önce çalan parça |
| `GET /nova/queue` | metin: sıradaki beş parça ve isteyenleri |
| `GET /api/nova/history` | JSON: `{"history":[{"time","artist","title","album","by"}]}`, en yenisi başta (dosya yolu yok) |
| `GET /nova/requests` | JSON: `{"moderation":bool,"pending":[{"id","user","name"}]}` |
| `POST /nova/requests/approve?id=N`, `POST /nova/requests/reject?id=N` | 204; bilinmeyen kimlik ya da kaybolmuş parça için 404 (kimlik JSON gövdesinde de olabilir: `{"id":N}`) |

`/api/player` yanıtında `nova.next`, `nova.by` (çalan parçayı isteyen) ve `nova.pending` (sayı) bulunur.

Varsayılan olarak yalnızca bu bilgisayar bağlanabilir. Başka web sayfalarından gelen istekler reddedilir;
ağdan erişim anahtar ister.

## Servisler ve gizlilik

Nova internete yalnızca aşağıdaki servisler için çıkar. Her birinin anahtarı vardır, arka plan iş
parçacığında çalışır ve listelenenden başka hiçbir şey göndermez. Geri kalan her şey (web sunucusu, overlay,
kumanda) bilgisayarında ya da kendi ağında kalır.

| Servis | Varsayılan | Anahtar | Ne, nereye gönderilir |
|---|---|---|---|
| Şarkı sözü indirme | açık | Ayarlar > Görünüm > Şarkı sözlerini indir | Sözü olmayan parçanın sanatçısı ve adı, `lrclib.net` adresine. |
| Şarkı sözü arama | yalnızca istediğinde | Sözlere sağ tık > Şarkı sözünü internette ara / Başka bir sonuç kullan | Yazdığın (ya da parçanın) sanatçı ve adı, `lrclib.net` adresine. |
| Scrobble | kapalı | Ayarlar > Servisler > ListenBrainz'e scrobble et | Parçanın sanatçısı, adı, albümü, süresi, başladığı an ve anahtarın, `api.listenbrainz.org` adresine. |
| İnternet radyosu | kapalı | Ayarlar > Servisler > İnternet radyosu ya da Radyo sekmesindeki düğme | Yalnızca o sekme açıkken: aradığın metin ve seçtiğin dil bir `radio-browser.info` sunucusuna. Çalınca istasyonun kendisine bağlanılır. |
| Güncelleme denetimi | kapalı | Ayarlar > Servisler > Güncellemeleri denetle | Günde bir kez, açılışta `api.github.com` adresine Nova'nın en yeni sürüm etiketi sorulur. Sen ya da müziğin hakkında veri gitmez. |
| Kapak arama | kapalı | Ayarlar > Servisler > Kapakları internette bul | Yalnızca *Kapağı internette bul*'a tıkladığında: albüm sanatçısı ve albüm adı `musicbrainz.org` adresine (saniyede en çok bir istek), sonra seçilen sürüm kimliği `coverartarchive.org` adresine. |
| Sanatçı bilgisi | kapalı | Ayarlar > Servisler > Wikipedia'dan sanatçı bilgisi | Yalnızca kişi düğmesine basınca çalan sanatçının adı, `en.wikipedia.org` adresine; fotoğraf `thumb.wikimedia.org` ya da `upload.wikimedia.org` adresinden gelir. |

**Scrobble (ListenBrainz).** Kullanıcı anahtarını (token) <https://listenbrainz.org/settings/> sayfasından
kopyala, **Ayarlar > Servisler > Anahtarı panodan yapıştır** de ve scrobble'ı aç. Anahtar `nova.cfg` içinde durur ve hiç gösterilmez.
Nova parça başlayınca *şimdi çalıyor* bilgisini, parça bitince de (yarısını ya da 4 dakikasını dinlediysen)
tek bir dinleme kaydı gönderir; 30 saniyeden kısa parçalar ve radyo yayınları sayılmaz. Gönderilemeyen
kayıtlar `profile\nova\scrobble-queue.txt` dosyasında bekler (en çok 200) ve sonraki parçada ya da sonraki
açılışta gider.

**Güncelleme denetimi.** Daha yeni bir sürüm varsa ☰ > Nova menüsünde ve Servisler sayfasında
*Güncelleme var: vX* görünür; tıklayınca sürüm sayfası açılır. Nova hiçbir şeyi kendiliğinden indirmez ya da kurmaz.

**Sanatçı bilgisi.** Nova sanatçının adını taşıyan makaleyi arar (sonra "(band)", "(musician)" vb. ekleriyle) ve
yalnızca bir müzisyen ya da grup hakkındaysa gösterir; anlam ayrımı sayfaları atlanır. Yaygın adlarda yanlış
eşleşme yine de olabilir. Metin İngilizcedir; metin ve fotoğraf `profile\nova\bio` klasöründe saklanır, 30 gün
sonra yeniden sorulur. Metin Wikipedia'dan, CC BY-SA lisansıyla gelir; altındaki satır makaleyi açar.

**Yedek.** *Ayarları dışa aktar…* tek bir `.novabackup` dosyası yazar: `nova.cfg`, temaların (resimleriyle)
ve dil dosyaların. *Ayarları içe aktar…* onay aldıktan sonra yeniden başlatmadan geri yükler; aynı adlı
temaların ve dillerin üzerine yazılır. *Varsayılanlara dön* her ayarı varsayılanına çevirir, tema ve dil
dosyalarına dokunmaz. Web erişim anahtarı, ListenBrainz anahtarı ve pencere konumu dışa aktarılmaz; içe
aktarma ve sıfırlama sendekileri korur. Dosya biçimi basittir: `NOVA-BACKUP 1` satırı, her dosya için
`file <bayt> <ad>` satırı ve ardından tam o kadar bayt ile bir satır sonu, en sonda `end`.

**Çökme raporu.** Nova çökerse foobar2000 profilinde `nova-panic.log` kalır. Sonraki açılışta Nova bunu üst
çubukta söyler; **☰ > Nova > Nova bir çökmeden sonra yeniden açıldı** (Servisler sayfasında da var)
*Günlüğü aç*, *Raporu kopyala* ve *Yoksay* seçeneklerini sunar. Hiçbir şey kendiliğinden gönderilmez.

## Temalar

Temalar `profile\nova\themes\*.ini` içindedir ve dosya adıyla listelenir. Yazılmayan değerler `base` temadan gelir.

```ini
base = Midnight          ; başlangıç olarak alınan hazır tema
bg = #101820             ; renkler: #RRGGBB ya da #RRGGBBAA
panel = #FFFFFF0C
line = #FFFFFF16
text = #F2F5F8
dim = #93A1B0
faint = #5C6875
accent = #FF6A3D         ; ya da: accent = cover (albüm kapağından)
cover_bg = 1             ; 1 = bulanık kapak arka planı, 0 = düz renk
overlay = 0.82           ; tema renginin kapağı ne kadar örttüğü, 0..1
image = Nebula.jpg       ; isteğe bağlı arka plan resmi (.ini'nin yanında)
image_dim = 0.7          ; resmi koyulaştır, 0..1
style = flat             ; flat | glass | cyber
glow = 0.3               ; 0..1
corners = 1.0            ; 0 keskin .. 2.5 çok yuvarlak
bars = led               ; bars | thin | led | peaks
```

Hazır temalar: Midnight, Light, AMOLED, Vinyl, Neon, High contrast, Cyber, Hologram, Aurora.
Tasarım ekranı bu dosyayı senin yerine yazar (*Tema olarak kaydet…*).

**Tema paketleri.** *Ayarlar > Temalar > Paketi dışa aktar…* kullanılan temayı ve resmini tek bir `.novatheme`
dosyasına yazar; *Paket içe aktar…* bir paketi kurar ve uygular. Yalnızca kendi temaların dışa aktarılabilir
(hazır bir temayı önce Tasarım sayfasından kaydet). İçe aktarma hiçbir şeyin üzerine yazmaz: alınmış bir ad
*Ad (2)* olur. 24 MB'tan büyük, güvensiz dosya adı taşıyan ya da bir tema ve bir resimden başka şey içeren
paketler reddedilir.

## Çeviri

`profile\nova\lang\_template.lang` dosyasını `<kod>.lang` adıyla kopyala (örn. `nl.lang`), sağ tarafları doldur
ve **Ayarlar > Görünüm > Dil**'den seç.

## Nova'nın yazdığı dosyalar

| Yol (foobar2000 profilinin içinde) | İçerik |
|---|---|
| `nova.cfg` | ayarlar ve pencere konumu |
| `nova\themes\` | temaların (örnek olarak Ember oluşturulur) |
| `nova\lang\_template.lang` | çeviri şablonu |
| `nova\stream\` | yayın dosyaları, yalnızca o seçenek açıksa |
| `nova\waveforms\` | çalınan parçaların dalga biçimleri, yalnızca dalga biçimli seekbar açıksa (en çok 50 MB) |
| `nova\bio\` | açtığın sanatçıların Wikipedia özetleri ve fotoğrafları, yalnızca sanatçı bilgisi açıksa |
| `nova\folders.txt` | liste klasörleri: adları ve içlerindeki listeler (foobar2000'in liste kimliğiyle) |
| `nova\queue.txt` | çalma sırası, kapanıştan bir sonraki açılışa kadar |
| `nova\ratings.txt` | verdiğin yıldızlar (puan ve dosya yolu) |
| `nova\plays.txt` | her parçanın kaç kez çalındığı (sayı ve dosya yolu) |
| `nova\listens.txt` | dinleme günlüğü: sayılan her çalmanın tarihi, dinlenen saniye, sanatçı, başlık, albüm, tür, biçim ve dosya yolu; yalnızca açıkken |
| `nova\cards\` | hazırladığın dinleme kartları |
| `nova\scrobble-queue.txt` | ListenBrainz'e henüz gönderilmemiş dinlemeler, yalnızca scrobble açıkken |
| `nova\radio.txt` | favori istasyonların, her satırda bir tane (sekmeyle ayrılmış) |
| `nova-panic.log` | varsa son çökmenin nedeni |
| Albüm klasöründe `cover.jpg` (profilin dışında) | *Kapağı internette bul* ile istediğin kapak; var olan bir dosyanın üstüne asla yazılmaz |
| `nova\history.txt` | son çalınan parçalar (her biri sekmeyle ayrılmış bir satır), yalnızca *Çalma geçmişini kaydet* açıksa |

## Derleme

Rust (MSVC araç zinciri, x86_64) ve Visual Studio Build Tools gerekir.

```powershell
cargo test --release           # öz testler
powershell -File package.ps1   # derler ve dist\foo_nova.fb2k-component dosyasını yazar
```

Kaynak haritası: `lib.rs` (bileşen girişi), `fb.rs` (foobar2000 servisleri, elle yazılmış vtable'lar), `ui.rs`
(user_interface, pencere işlemcisi), `app.rs` (durum ve girdi), `draw.rs` / `gfx.rs` (Direct2D çizimi),
`vis.rs` / `bank.rs` (görselleştirmeler, filtre bankası), `library.rs`, `cols.rs` (özel sütunlar), `plays.rs` (çalma sayacı), `diary.rs` (dinleme günlüğü), `card.rs` (dinleme kartı), `health.rs`, `palette.rs` (Ctrl+K), `profile.rs` (ses profilleri), `tv.rs`, `abloop.rs`, `cue.rs`, `cover.rs` (kapak arama), `loud.rs` (gürlük ölçer), `bio.rs` (sanatçı bilgisi), `taskbar.rs`, `qr.rs`, `hub.rs`, `settings.rs`, `designer.rs`, `theme.rs`, `lang.rs`, `web.rs` / `api.rs`
(HTTP sunucusu ve API), `npfile.rs`, `net.rs` (HTTPS), `scrobble.rs`, `radio.rs` (internet radyosu), `update.rs`, `backup.rs`, `services.rs`. Mimari notları: [MIMARI.md](MIMARI.md).

foobar2000 SDK'sı yalnızca ikili arayüz için başvuru olarak kullanıldı; hiçbir parçası bu kodda yok.
