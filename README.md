# Nova for foobar2000

**A complete new interface for foobar2000: one file, 64-bit, written in Rust.**

[Download](../../releases/latest) · [Guide](docs/GUIDE.md) · [Türkçe](README.tr.md)

![Nova playing a FLAC album](docs/images/playlist.png)

Nova replaces the whole foobar2000 window. It needs no other component, draws with Direct2D and uses almost no CPU while idle.

## Highlights

- **Playing track:** synced lyrics with word highlighting, signal path, waveform seek bar, artist info.
- **Playlists:** folders, smart playlists, queue, custom columns and a search that forgives typos.
- **Library:** albums, artists, genres, years and folders, ratings, play counts, and a health check for your files.
- **Internet radio:** thousands of stations, by popularity and in 42 languages.
- **Sound:** 18-band equalizer, one-click device and DSP profiles, sleep timer, loudness meter.
- **Visuals:** ten visualisers, a TV mode for a second screen, a mini player and a floating hub.
- **Your look:** nine themes, a live designer and theme packs to share.
- **For streamers:** OBS overlay, phone remote, Stream Deck, chat song requests, Discord status.
- **12 languages**, full keyboard control and screen reader support.

| | |
|---|---|
| ![Library](docs/images/library.png)<br>**Library** | ![Radio](docs/images/radio.png)<br>**Internet radio** |
| ![Nova visualiser](docs/images/visuals-nova.png)<br>**Visuals** | ![TV mode](docs/images/tv.png)<br>**TV mode** |
| ![Command palette](docs/images/palette.png)<br>**Command palette** (Ctrl+K) | ![Equalizer](docs/images/equalizer.png)<br>**Equalizer** |

More pictures are in the [guide](docs/GUIDE.md#screenshots).

## Install

You need **foobar2000 2.x, 64-bit** on Windows 10 or 11.

1. Download `foo_nova.fb2k-component` from [Releases](../../releases/latest).
2. Double-click it and restart foobar2000.
3. Choose **Nova** when foobar2000 asks for the user interface.

To go back: **Preferences > Display > User interface module**.

Using Beefweb or another now-playing plugin? See [conflicts](docs/GUIDE.md#compatibility-and-conflicts).

## First steps

| Key | Action |
|---|---|
| Ctrl+K | Find any command, song, album or setting |
| Space | Play / pause |
| Ctrl+F | Search |
| Q | Add to the queue |
| F11 | TV mode |

Everything else is under **☰ > Settings**. [All shortcuts](docs/GUIDE.md#keyboard)

## Coming in the next version

Already in the source, not yet in the download:

- Endless play, star ratings without another component, an icon in the notification area
- Lyrics on the desktop, translated lines, visualisers behind the lyrics in TV mode
- A real folder tree, duplicate finder, and a guest link for the phone remote
- Right-click shortcuts to the settings of what is under the mouse, TV mode included

## New in 0.1.11

- Radio tab, equalizer window, command palette and sound profiles
- TV mode on a second screen, Galaxy and Horizon visualisers
- Word-by-word lyrics, click a line to jump to it, search lyrics by hand
- Playlist folders, deleted playlists, forgiving search, a queue that survives a restart
- Listening card, Rediscover, library health, A-B repeat, cue marks
- Redesigned settings

## Privacy

Nova sends no usage data. Only the lyrics download is on from the start; every other online service stays off until you switch it on. [What is sent, and where](docs/GUIDE.md#services-and-privacy)

## More

- [Guide](docs/GUIDE.md): every feature, streaming setup, themes, translations, HTTP API
- [Building from source](docs/GUIDE.md#building)
- [Report a problem](../../issues)

The spectrum's filter bank follows the idea of [pulsr](https://github.com/1337raspberry/pulsrweb) (MIT), rewritten in Rust.

Copyright (c) 2026 fevka. All rights reserved. No copying, modification or redistribution without written permission; see [LICENSE](LICENSE).
