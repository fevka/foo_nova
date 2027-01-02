# foobar2000 için Nova

**foobar2000 için baştan sona yeni bir arayüz: tek dosya, 64-bit, Rust ile yazıldı.**

[İndir](../../releases/latest) · [Kılavuz](docs/KILAVUZ.md) · [English](README.md)

![Bir FLAC albümünü çalan Nova](docs/images/playlist.png)

Nova, foobar2000 penceresinin tamamının yerine geçer. Başka bileşen istemez, Direct2D ile çizer ve boştayken işlemciyi neredeyse hiç kullanmaz.

## Öne çıkanlar

- **Çalan parça:** kelime kelime vurgulanan senkron sözler, sinyal yolu, dalga biçimli seekbar, sanatçı bilgisi.
- **Çalma listeleri:** klasörler, akıllı listeler, sıra, özel sütunlar ve yazım hatasını hoş gören arama.
- **Kütüphane:** albüm, sanatçı, tür, yıl ve klasörler, puanlar, çalma sayıları ve dosyaların için sağlık denetimi.
- **İnternet radyosu:** binlerce istasyon, popülerliğe göre ve 42 dilde.
- **Ses:** 18 bantlı ekolayzer, tek tıkla cihaz ve DSP profilleri, uyku zamanlayıcısı, gürlük ölçer.
- **Görseller:** on görselleştirme, ikinci ekran için TV modu, mini oynatıcı ve yüzen hub.
- **Kendi görünümün:** dokuz tema, canlı tasarım ekranı ve paylaşılabilen tema paketleri.
- **Yayıncılar için:** OBS overlay, telefon kumandası, Stream Deck, sohbetten şarkı isteği, Discord durumu.
- **12 dil**, tam klavye kontrolü ve ekran okuyucu desteği.

| | |
|---|---|
| ![Kütüphane](docs/images/library.png)<br>**Kütüphane** | ![Radyo](docs/images/radio.png)<br>**İnternet radyosu** |
| ![Nova görselleştirmesi](docs/images/visuals-nova.png)<br>**Görseller** | ![TV modu](docs/images/tv.png)<br>**TV modu** |
| ![Komut paleti](docs/images/palette.png)<br>**Komut paleti** (Ctrl+K) | ![Ekolayzer](docs/images/equalizer.png)<br>**Ekolayzer** |

Diğer resimler [kılavuzda](docs/KILAVUZ.md#ekran-görüntüleri). Görüntülerdeki arayüz İngilizce; Nova Türkçe de çalışır.

## Kurulum

Windows 10 ya da 11'de **foobar2000 2.x, 64-bit** gerekir.

1. [Releases](../../releases/latest) sayfasından `foo_nova.fb2k-component` dosyasını indir.
2. Dosyaya çift tıkla ve foobar2000'i yeniden başlat.
3. foobar2000 arayüzü sorunca **Nova**'yı seç.

Geri dönmek için: **Preferences > Display > User interface module**.

Beefweb ya da başka bir "şimdi çalıyor" eklentisi mi kullanıyorsun? [Çakışmalara](docs/KILAVUZ.md#uyumluluk-ve-çakışmalar) bak.

## İlk adımlar

| Tuş | İşlev |
|---|---|
| Ctrl+K | Her komutu, şarkıyı, albümü ya da ayarı bul |
| Space | Oynat / duraklat |
| Ctrl+F | Ara |
| Q | Sıraya ekle |
| F11 | TV modu |

Geri kalan her şey **☰ > Ayarlar** içinde. [Bütün kısayollar](docs/KILAVUZ.md#klavye)

## Sonraki sürümde

Kaynak kodda hazır, indirilen pakette henüz yok:

- Liste bitince benzerleriyle sürdürme, ek bileşen istemeyen yıldızlar, bildirim alanında simge
- Masaüstünde sözler, çeviri satırları, TV modunda sözlerin arkasında görselleştirme
- Gerçek klasör ağacı, yinelenen parçaları bulma ve telefon kumandası için misafir bağlantısı
- Farenin altındaki şeyin ayarlarına sağ tıkla ulaşma, TV modunda da

## 0.1.11'de yeni

- Radyo sekmesi, ekolayzer penceresi, komut paleti ve ses profilleri
- İkinci ekranda TV modu, Galaksi ve Ufuk görselleştirmeleri
- Kelime kelime sözler, tıklanan satıra atlama, elle söz arama
- Liste klasörleri, silinen listeler, hoşgörülü arama, yeniden başlatınca korunan sıra
- Dinleme kartı, Yeniden keşfet, kütüphane sağlığı, A-B tekrarı, CUE işaretleri
- Yenilenen ayarlar

## Gizlilik

Nova kullanım verisi göndermez. Baştan açık gelen tek çevrimiçi servis şarkı sözü indirmedir; diğerleri sen açana kadar kapalıdır. [Ne, nereye gönderilir](docs/KILAVUZ.md#servisler-ve-gizlilik)

## Daha fazlası

- [Kılavuz](docs/KILAVUZ.md): bütün özellikler, yayın kurulumu, temalar, çeviriler, HTTP API
- [Kaynaktan derleme](docs/KILAVUZ.md#derleme)
- [Sorun bildir](../../issues)

Spektrumun filtre bankası [pulsr](https://github.com/1337raspberry/pulsrweb) (MIT) projesinin fikrini izler; Rust ile yeniden yazıldı.

Copyright (c) 2026 fevka. Tüm hakları saklıdır. Yazılı izin olmadan kopyalanamaz, değiştirilemez ve dağıtılamaz; bkz. [LICENSE](LICENSE).
