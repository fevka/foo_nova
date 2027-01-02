# Nova guide

*Türkçe: [KILAVUZ.md](KILAVUZ.md) · Back to the [front page](../README.md)*

## Contents

- [Features](#features)
- [Screenshots](#screenshots)
- [Compatibility and conflicts](#compatibility-and-conflicts)
- [Using Nova](#using-nova)
- [Streaming](#streaming)
- [Services and privacy](#services-and-privacy)
- [Themes](#themes)
- [Translations](#translations)
- [Files Nova writes](#files-nova-writes)
- [Building](#building)

## Features

### Now playing and lyrics

- **Now playing:** large cover, title / artist / album / year, format line (e.g. FLAC · 24-bit · 44.1 kHz),
  synced lyrics from `.lrc` files and tags; missing ones are downloaded from LRCLIB (lrclib.net) once and
  saved to `profile\lyrics` (switch: Settings > Appearance > Download lyrics), seek bar, volume, playback order.
- **Lyrics:** click a synced line to go there (TV mode too), turn the wheel to read ahead; Enhanced LRC files with word
  times colour each word as it is sung. Right-click the lyrics to search LRCLIB by hand, use another result, shift the
  lyrics by 0.5 s (only files in `profile\lyrics`) or remove them.
- **Translated lyrics:** when an `.lrc` file has a second line with the same time, Nova shows it below the main line,
  smaller. Right-click the lyrics > *Show translated lines* turns it off.
- **Desktop lyrics** (off by default): the current line above all other windows, also while Nova is minimised. Switch it
  on in Settings > Appearance, with a right-click on the lyrics or in the command palette. Drag to move, wheel for the
  size; a right-click locks it so that clicks pass through, and the palette or the lyrics menu unlocks it.
- **Artist info** (off by default): the person button next to the playing artist opens their Wikipedia summary and
  photo in place of the lyrics (see [Services and privacy](#services-and-privacy)).
- **Big cover:** double-click the playing cover to fill the window with it; a click or Esc closes it.
- **Waveform seek bar** (Settings > Appearance, off by default): the seek bar shows the track's waveform. It
  is built from the audio as the track plays, so a track shows its whole waveform from the second listen on;
  saved in `profile\nova\waveforms` (at most 50 MB, oldest removed first).
- **A-B repeat:** Ctrl+B or a right-click on the seek bar sets A, then B, then clears. The part between them
  plays again and again.
- **Cue sheet marks:** for an album or a set played as one file, the seek bar shows where the tracks of the
  `.cue` file next to it start.

### Playlists and search

- **Playlists:** a playlist selector (double-click renames) with a **+** button for add files / folder /
  location, load / save playlist and new (smart) playlist; multi-select (Ctrl / Shift), drag rows to reorder,
  drop files from Explorer onto a row, cut / copy / paste, Delete, undo / redo, search (Enter plays the first
  match), right-click menu with foobar2000's full track menu, queue badges (Q or middle-click), tooltips on
  every icon button. foobar2000's own keyboard shortcuts (Ctrl+P, Alt+Enter, your own) work in Nova.
- **Playlist folders and search:** type while the playlist selector is open to find a playlist (Enter opens the
  best match, Esc clears). Right-click a playlist > *Move to folder*; right-click a folder to rename or remove it.
  ▶ marks the playlist that is playing. *Deleted playlists…* brings back playlists deleted since foobar2000 started.
- **Smart playlists:** playlist "+" menu > *New smart playlist…* takes a name and a foobar2000 query
  (`%rating% GREATER 3`, `genre HAS rock AND %date% GREATER 1999 SORT BY %album%`) and creates a real
  foobar2000 autoplaylist, marked ✦ in the playlist selector. Nova creates it only from queries it can verify
  itself; anything else is handed to foobar2000's own search window, which has "Create autoplaylist".
- **Queue:** *Queue* at the top of the playlist list opens the play queue: remove (Delete), reorder (drag or
  Alt+↑ / Alt+↓), *Clear queue*, double-click to play a queued track now. Tracks queued from a playlist are still queued
  after a restart.
  *Save as playlist* copies the queue into a new playlist.
- **Endless play** (playback order menu, off by default): when a list ends by itself, up to 50 similar tracks go on in
  the playlist *Nova*; Ctrl+Z there brings its old content back.
- **Remove duplicates** (right-click a playlist): takes the later copies out of that playlist only; undo brings them back.
- **Custom columns** (Settings > Columns): up to 4 extra playlist columns, each a name, a title formatting
  pattern (`%bpm%`, `%mood%`, `%codec%`, `%play_count%`, anything foobar2000 formats) and a width (S / M / L).
  A line above the rows shows their names; a click on a name sorts the playlist by that pattern (undo
  with Ctrl+Z). Columns that do not fit a narrow window are hidden from the right.
- **Disc lines:** an album with more than one disc gets a small *Disc 1*, *Disc 2* line; a click selects the disc.
- **Command palette** (Ctrl+K): one box for everything. Type part of a command, song, album, playlist, theme,
  settings page, visualiser or output device and press Enter. *Radio: more like this track* plays up
  to 50 random tracks of the same genre.
- **Forgiving search:** words in any order, accents don't matter ("sigur ros" finds "Sigur Rós"), and when nothing
  matches as typed, small typos are forgiven ("metalica"). In the playlist, library, palette, phone remote and
  song requests.

### Library and statistics

- **Library:** album wall built from the media library (or from all playlists), large grid / small grid / list.
  Tabs browse it by **Albums / Artists / Genres / Years / Folders**: a list with album and track counts that
  opens the group's albums (Backspace or the breadcrumb goes back). Albums sort by artist, album, year or
  date added. Click selects, arrows / Page / Home / End move, Enter or a double-click opens; right-click an
  album, a track or a whole group for **Play**, **Play next** (queue) and **Add to playlist**.
- **Folder tree** (Library > Folders): the arrow or → / ← opens and closes a folder; a double-click or Enter plays
  everything in it, subfolders included. The search box opens the matching branches; a right-click queues the folder,
  adds it to a playlist or shows it in Explorer.
- **Ratings:** five stars in the playlist (they appear under the mouse) and under the now-playing text. A click rates, a
  click on the same star clears. Kept in `profile\nova\ratings.txt`, never in the music files; until you rate a track
  its `RATING` tag shows. With foo_playcount installed its ratings are used, and a **Recently added** tab (top 100) appears.
- **Play counter:** Nova counts plays itself: a track counts once half of it or 4 minutes were heard. The count
  is `%play_count%` everywhere in foobar2000: a column, the Library's **Most played** tab (top 100), smart
  playlists. It is kept in
  `profile\nova\plays.txt`, never in the music files; a renamed or moved file starts again from zero. With
  foo_playcount installed, that component's numbers are shown instead.
- **Rediscover** (Library tab): up to 100 tracks a day: favourites (played twice or rated 4+) you have not heard
  for half a year, and tracks you never played.
- **Library health** (Library tab): albums without a cover, ReplayGain, year or genre, and lossy files under
  192 kbps. It only shows them; no file is changed.
  *Duplicates* lists tracks with the same artist and title and lengths within 2 seconds, with format and folder.
- **Listening card** (☰ > Listening card): the last 7 days, 30 days or 12 months as one picture to share: time,
  plays, top artists, tracks and album. Made on your computer and saved in `profile\nova\cards`. It is drawn
  from the **listening diary**, which notes the date of every counted play from now on (switch: Settings > Services).
- **Find cover online** (off by default, Settings > Services): right-click an album without a cover in the
  Library, or the empty now-playing cover. Nova looks the album up on MusicBrainz and saves its front
  cover from the Cover Art Archive as `cover.jpg` in the album's folder. It never overwrites a file and
  never writes into audio files; only on that click, one search at a time.

### Radio

- **Internet radio** (its own tab in the top bar, off until you switch it on): *Popular*, *Trending*, *Top rated* and
  *Favourites*, in the language you choose (42 languages; Nova's own language at first). Search the free
  radio-browser.info directory by name or tag, double-click to play. Stations go into a playlist named *Radio*.

### Sound

- **Signal path:** the small icon after the format line opens the way from file to device: source format, the
  file's gain tags, the ReplayGain mode, the active DSPs and the output device.
- **Sound profiles:** the output device list can save the current device and DSP preset under a name; one click
  switches both. The DSP part needs a preset saved in Preferences > DSP Manager.
- **All DSPs off:** in the output device list and the palette; the same click brings them back with their settings.
- **Sleep timer:** in the playback order list and the ☰ menu: 15 to 90 minutes, the end of the current track,
  or after 1 to 5 more tracks; optional fade-out over the last 10 seconds (the volume is put back afterwards).
  The time left is shown above the order button.
- **Loudness meter** (Visuals > *Loudness*): momentary (400 ms) and short-term (3 s) loudness in LUFS after
  ITU-R BS.1770, integrated loudness of the track (with both gates; it covers the part played while this view
  is open), true peak of the left and right channel (4x oversampling with Nova's own filter, so a reading can
  be a few tenths of a dB off a certified meter) and a pair of analogue VU needles (0 VU = -18 dBFS).
- **Equalizer:** the equalizer button opens Nova's own equalizer window in the colours of your theme: 18 bands, ready-made curves, auto level, and loading and saving foobar2000's `.feq` presets. The sound itself is still made by foobar2000's Equalizer (`foo_dsp_eq`), which ships with foobar2000; your other DSPs stay as they are. Double-click a band to set it to 0; the arrow keys and the wheel work too.

### Visuals, windows and themes

- **Visualisations:** stereo spectrum, spectrogram, peak / RMS meters, oscilloscope, **Nova** (a
  kaleidoscope round a pulsing orb), **Ridges** (the last seconds stacked into a mountain range),
  **Tunnel** (past spectra flying into the centre), **Galaxy** (stars on two spiral arms, each tuned to one
  band), **Horizon** (a sun over a moving grid) and **Loudness**; spectrum style bars / thin / LED / peaks. The bands come
  from a filter bank, one band-pass filter per band instead of an FFT, so bass notes show as they are
  played; it runs only while a spectrum is on screen.
- **Right-click shortcuts:** the settings of what is under the mouse, without opening Settings: backgrounds, record and
  screen in TV mode; the visual in Visuals; the style of the bars at the bottom left; cover colours on the cover and
  the theme button; the layout on free space in the library.
- **Window modes:** full window, always-on-top mini player, TV mode (F11).
- **TV mode:** full screen for a second monitor or a television: big cover or a turning record, as many lyric
  lines as fit, and slowly moving colours from the cover, drawn only while music plays. With two or more monitors, *TV mode screen* in Settings > Appearance
  opens it in a window of its own on the chosen one, and the main window stays usable.
  *TV mode background* picks the colours, the cover or a moving visual (Nova, Tunnel, Galaxy); the visuals need more
  processor time, Tunnel the most, and stop on pause.
- **Hub:** a small floating strip at the screen edge (Island / Compact / Control modes) that opens into a
  player card on hover; can stay below other windows.
- **Taskbar:** previous / play-pause / next buttons under the taskbar preview, and the track's progress on the
  taskbar button (yellow while paused).
- **Notification area** (Settings > Appearance, off by default): X hides the window and the music goes on. Click the icon
  to show or hide Nova; right-click it for playback and Exit.
- **Themes:** 9 built-in themes, a live designer (colours, flat / glass / cyber style, corners, glow,
  background picture or blurred cover), your own `.ini` themes, and theme packs to share them.

### Streaming and services

- **Streamer kit** (off until you switch on the web server):
  - OBS overlay with 5 styles, configurable live from the settings.
  - Phone / tablet remote in the browser; scan its address as a QR code from the settings.
  - Stream Deck: speaks the Beefweb API, so Beefweb Stream Deck plugins connect directly.
  - Chat bot song requests (`!sr`) with cooldown, stream-safe mode (skips tracks tagged `NOSTREAM`),
    optional `nowplaying.json` for file-based overlays.
  - Request moderation: approve or reject requests in the settings or on the phone remote, banned users,
    banned words / tracks, a maximum track length; the requester's name stays with the queued track.
  - Overlay extras (each a switch): current lyric line, "Next up", "Requested by".
  - Play history (last 100 tracks) for `!last` / `!queue` chat commands and the remote's *History* tab.
- **Discord Rich Presence** (off by default): "Listening to" title / artist / album with elapsed and
  remaining time. Needs your own Discord application ID (see [Streaming](#streaming)).
- **Services** (each off until you switch it on): scrobbling to ListenBrainz, internet radio, a daily update check,
  settings backup / restore / reset, and a notice with the log after a crash.

### Languages and accessibility

- **Languages:** English (source), German, Spanish, French, Italian, Polish, Brazilian Portuguese, Russian, Turkish,
  Japanese, Korean and Simplified Chinese built in; *Auto* follows Windows. Add more, or change a line, with a `.lang` file.
- **Accessibility:** Tab / Shift+Tab move a visible focus ring over the top bar, search, list and transport;
  Space or Enter press the focused button. Screen readers (MSAA) get the transport buttons, the now-playing
  text and the focused row of the playlist or queue.

## Screenshots

| | |
|---|---|
| ![Library](images/library.png)<br>**Library**: albums, artists, genres, years, folders and more, in three layouts. | ![Radio](images/radio.png)<br>**Radio**: popular, trending, top rated and favourites in the language you choose. |
| ![Queue](images/queue.png)<br>**Queue**: tracks added with Q or a middle-click, in play order. | ![Command palette](images/palette.png)<br>**Command palette**: commands, songs, albums, themes and devices in one box. |
| ![Visuals > Nova](images/visuals-nova.png)<br>**Visuals > Nova**: a kaleidoscope of the spectrum round a pulsing orb. | ![Visuals > Ridges](images/visuals.png)<br>**Visuals > Ridges**: the last seconds stacked into a mountain range. |
| ![Visuals > Tunnel](images/visuals-tunnel.png)<br>**Visuals > Tunnel**: past spectra fly into the centre. | ![Visuals > Galaxy](images/visuals-galaxy.png)<br>**Visuals > Galaxy**: every star is tuned to one band. |
| ![Visuals > Horizon](images/visuals-horizon.png)<br>**Visuals > Horizon**: the spectrum as hills in front of a sun. | ![Visuals > Loudness](images/visuals-loudness.png)<br>**Visuals > Loudness**: VU needles, LUFS and true peak. |
| ![TV mode](images/tv.png)<br>**TV mode**: the record and the cover's moving colours. | ![Equalizer](images/equalizer.png)<br>**Equalizer**: 18 bands in the colours of your theme. |
| ![Mini player](images/mini.png)<br>**Mini player**: a small window that stays on top. | ![Signal path](images/signal-path.png)<br>**Signal path**: what happens to the sound between file and device. |

<img src="images/card.png" alt="Listening card" width="360">

**Listening card** (example data).

## Compatibility and conflicts

Nova needs no other component: playback, library, lyrics, visualizers and the whole streamer kit are built in. Do not install plugins that do the same job next to it:

| Plugin | Why not |
|---|---|
| **Beefweb** (foo_beefweb) | Uses the same port, 8880. If Beefweb already holds it, Nova takes the next free port and says so in **Settings > Stream Deck**; point your plugins to that port or remove Beefweb. Nova already serves the Beefweb-compatible API. |
| **foo_nowplaying2**, other now-playing writers | Nova writes `nowplaying.txt` / `.json` itself; two writers fight over the same files. |
| **ESLyric, OpenLyrics** | Nova reads lyrics from tags, `.lrc` and `profile\lyrics\*.txt` files and downloads missing ones itself. They do no harm but have no panel to show in. |
| **Columns UI, Default UI layouts** | Only one user interface runs at a time. With Nova selected they are never loaded; uninstall them if you do not switch back. |

## Using Nova

| Where | What |
|---|---|
| ☰ (top left) | foobar2000's full main menu, themes, window modes, **Settings** |
| Top tabs | Playlist · Library · Radio · Visuals |
| Bottom bar | spectrum, playback order and sleep timer, previous / play / next / stop, equalizer, output device, volume, seek bar |

### Keyboard

| Key | Action |
|---|---|
| Space | Play / pause |
| ← / → | Seek 5 s (with Shift: 30 s); the mouse wheel over the seek bar also seeks |
| Ctrl+↑ / Ctrl+↓, + / - | Volume up / down 1 dB |
| ↑ / ↓, Home / End, Page Up / Page Down | Move in the playlist (Shift extends the selection) |
| Typing letters | Jump to the first track that starts with them |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste tracks |
| Q, middle-click | Add to / remove from the playback queue |
| Mouse back / forward buttons | Previous / next track |
| Enter | Play the selected track |
| Delete | Remove selected tracks |
| Ctrl+A | Select all |
| Ctrl+F | Search |
| Ctrl+K | Command palette |
| Ctrl+B | A-B repeat: set A, set B, clear |
| Ctrl+Z / Ctrl+Y | Undo / redo playlist changes |
| F2 | Rename playlist |
| Tab / Shift+Tab | Next / previous control (Space or Enter presses it; ↑ / ↓ walk an open list) |
| Alt+↑ / Alt+↓ | Queue view: move the selected track up / down |
| F11 | TV mode on / off |
| Esc | Back to the full window |

### Settings (☰ > Settings)

- **Appearance:** language, spectrum, waveform seek bar, window mode, library layout, TV mode effects.
- **Themes:** click a card to apply; *Open themes folder…*, *Export pack…*, *Import pack…*.
- **Designer:** colours, style, corners, spectrum, glow, background; *Save as theme…*.
- **Hub:** on/off, mode, position (bottom / top), style, size, alignment, layer, close to the taskbar.
- **Streamer kit:** network access, song requests, stream-safe mode, `nowplaying.json`, copy buttons, QR code of the
  phone remote.
- **Overlay:** style, corner, shown fields, extras (lyric line, next up, requested by), auto-hide, size.
- **Stream Deck:** web server on/off and connection status.
- **Requests & Discord:** approve requests first, longest requested track, banned users, banned words
  and tracks, save play history, Discord Rich Presence and its application ID, the list of requests
  waiting for approval. Text rows open an edit box when clicked (Enter keeps, Esc cancels).
- **Services:** ListenBrainz scrobbling, internet radio, update check, find covers online, artist info from Wikipedia, listening diary, settings backup, crash report.
- **Columns:** custom playlist columns: add, remove, move up, width; click a name or pattern to edit it.

Each visual option is picked from a small drawing of what it changes:

| | |
|---|---|
| ![Themes page](images/settings-themes.png) | ![Designer page](images/settings-designer.png) |
| **Themes**: one click applies a theme; your own `.ini` themes appear here too. | **Designer**: colours, accent from the cover, style, corners, spectrum look, glow and background. *Save as theme…* writes it as a file. |
| ![Hub page](images/settings-hub.png) | ![Overlay page](images/settings-overlay.png) |
| **Hub**: the floating strip at the screen edge: mode, position, style, size, alignment and whether it stays above or below other windows. | **Overlay**: the OBS overlay's style, corner, fields, auto-hide and size, plus the web server switch it needs. |
| ![Requests & Discord page](images/settings-requests.png) | ![Services page](images/settings-services.png) |
| **Requests & Discord**: approve-first mode, longest track, banned users and words, play history, Discord Rich Presence and its application ID, and the requests waiting for approval. | **Services**: ListenBrainz scrobbling with its token, internet radio, the update check, covers, artist info, and settings export / import / reset. Every service is off until switched on. |
| ![Columns page](images/settings-columns.png) | ![Appearance](images/settings-appearance.png) |
| **Columns**: up to four extra playlist columns, each a name, a title formatting pattern and a width. | **Appearance**: language, spectrum, waveform, window mode, library layout and the TV mode screen. |

## Streaming

![OBS overlay, card style](images/overlay.png)

*The OBS overlay (card style): cover, title, artist, album, progress and time. It slides in on track changes and can hide itself after 10 to 30 seconds.*

1. **Settings > Stream Deck > Web server**: switch it on. Nova listens on `http://127.0.0.1:8880`
   (the next free port if 8880 is taken; the page shows which).
2. **OBS:** add a *Browser source* with `http://127.0.0.1:8880/overlay`. Style and position come from
   **Settings > Overlay** and change live; the address never changes.
3. **Phone remote:** **Streamer kit > Allow network access**, then scan the QR code on that page with the
   phone, or copy the link with *Remote address*. Both hold the access key: do not show them on stream.
   Windows Firewall asks once; choose *Allow*. If the phone cannot open the page, the firewall is blocking
   foobar2000: open *Windows Security > Firewall & network protection > Allow an app through firewall* and
   tick foobar2000 for your network type. At home, set the Wi-Fi to *Private network* in Windows and allow
   *Private* only. Phone and PC must be on the same network; the router needs no open port.
   **Guest link** (same page, off by default) gives visitors an address of their own: they see the playing track, the
   lyric line and what is next, and can search and request songs, but control nothing. *Accept song requests* must be on;
   your bans, waiting time and approval apply. *New guest link* locks out everyone who has the old one.
4. **Stream Deck:** install a Beefweb-based foobar2000 Stream Deck plugin and point it at
   `http://127.0.0.1:8880`. No other foobar component is needed.
5. **Chat bot:** *Song request (!sr)* and *Now playing (!song)* copy ready-made bot commands.
   `/nova/last` answers with the previously played track and `/nova/queue` with the next queued tracks
   (plain text, for `!last` and `!queue` commands).
6. **Request moderation:** **Requests & Discord > Approve requests first**. Requests then wait in that
   page and in the remote's *Requests* tab until you approve or reject them. Banned users and banned
   words are comma-separated lists; a banned word also blocks tracks whose artist, title or album holds it.
7. **Discord Rich Presence:** create an application at <https://discord.com/developers/applications>
   (its name is what Discord shows after "Listening to"; upload an art asset named `nova` for the picture),
   paste its *Application ID* into **Requests & Discord > Discord application ID** and switch
   *Discord Rich Presence* on. Nova talks to the Discord desktop app on this PC only; if Discord is not
   running, it tries again at the next track.

### HTTP API

Beefweb-compatible: `/api/player`, `/api/player/play|pause|pause/toggle|stop|next|previous|play/random`,
`/api/player/volume/up|down`, `/api/playlists`, `/api/playqueue`, `/api/query`, `/api/query/updates`
(server-sent events), `/api/artwork/current`. Nova's own: `/api/nowplaying`, `/nova/request`,
`/nova/search`, `/overlay`, `/remote`, and:

| Endpoint | Answer |
|---|---|
| `GET /nova/last` | text: the track played before the current one |
| `GET /nova/queue` | text: the next five queued tracks with their requesters |
| `GET /api/nova/history` | JSON: `{"history":[{"time","artist","title","album","by"}]}`, newest first (no file paths) |
| `GET /nova/requests` | JSON: `{"moderation":bool,"pending":[{"id","user","name"}]}` |
| `POST /nova/requests/approve?id=N`, `POST /nova/requests/reject?id=N` | 204; 404 for an unknown id or a track that is gone (the id may also be a JSON body `{"id":N}`) |

`/api/player` carries `nova.next`, `nova.by` (requester of the playing track) and `nova.pending` (count).

By default only this computer can connect. Requests from other web pages are refused; network access needs the key.

## Services and privacy

Nova talks to the internet only for the services below. Each has a switch, runs on a background thread and
sends nothing beyond what is listed. Everything else (web server, overlay, remote) stays on your computer
or your own network.

| Service | Default | Switch | What is sent, and where |
|---|---|---|---|
| Lyrics download | on | Settings > Appearance > Download lyrics | Artist and title of a track that has no lyrics, to `lrclib.net`. |
| Lyrics search | only when you ask | Right-click the lyrics > Search lyrics online / Use another result | The artist and title you enter (or those of the track), to `lrclib.net`. |
| Scrobbling | off | Settings > Services > Scrobble to ListenBrainz | Artist, title, album and length of the track, the time it started and your token, to `api.listenbrainz.org`. |
| Internet radio | off | Settings > Services > Internet radio, or the button in the Radio tab | Only while that tab is open: your search text and the chosen language to a `radio-browser.info` server. Playing connects to the station itself. |
| Update check | off | Settings > Services > Check for updates | One request a day at start-up to `api.github.com` for Nova's newest release tag. No data about you or your music. |
| Cover search | off | Settings > Services > Find covers online | Only when you click *Find cover online*: the album artist and title to `musicbrainz.org` (at most one request a second), then the chosen release id to `coverartarchive.org`. |
| Artist info | off | Settings > Services > Artist info from Wikipedia | The name of the playing artist, to `en.wikipedia.org`, only when you press the person button; the photo comes from `thumb.wikimedia.org` or `upload.wikimedia.org`. |

**Scrobbling (ListenBrainz).** Copy your user token from <https://listenbrainz.org/settings/>, then
**Settings > Services > Paste token from clipboard** and switch scrobbling on. The token is kept in `nova.cfg` and never shown.
Nova sends *now playing* when a track starts and one listen when it ends, if you heard half of it or
4 minutes (tracks under 30 seconds and radio streams never count). Listens that could not be sent wait in
`profile\nova\scrobble-queue.txt` (at most 200) and go out with the next track or the next start.

**Update check.** When a newer release exists, the ☰ > Nova menu and the Services page show
*Update available: vX*; clicking it opens the release page. Nova never downloads or installs anything.

**Artist info.** Nova looks for an article with the artist's name (then "(band)", "(musician)" and so on) and
shows it only when it is about a musical act; disambiguation pages are skipped. A wrong match is still possible
for common names. Text and photo are kept in `profile\nova\bio` and asked for again after 30 days. The text is
from Wikipedia under CC BY-SA; the line under it opens the article.

**Backup.** *Export settings…* writes one `.novabackup` file with `nova.cfg`, your themes (with their
pictures) and your language files. *Import settings…* restores it after a confirmation, without a restart;
themes and languages with the same name are overwritten. *Reset to defaults* returns every setting to
its default and keeps your theme and language files. The web access key, the ListenBrainz token and the
window position are never exported, and importing or resetting keeps the ones you have.
The file is plain: a line `NOVA-BACKUP 1`, then for each file a line `file <bytes> <name>` followed by
exactly that many bytes and a line break, then `end`.

**Crash report.** If Nova crashed, foobar2000's profile holds `nova-panic.log`. On the next start Nova says
so in the top bar; **☰ > Nova > Nova recovered from a crash** (also on the Services page) offers *Open log*,
*Copy report* and *Dismiss*. Nothing is uploaded: you decide whether to send the report.

## Themes

Themes live in `profile\nova\themes\*.ini` and show up by file name. Any value left out comes from `base`.

```ini
base = Midnight          ; a built-in theme to start from
bg = #101820             ; colours: #RRGGBB or #RRGGBBAA
panel = #FFFFFF0C
line = #FFFFFF16
text = #F2F5F8
dim = #93A1B0
faint = #5C6875
accent = #FF6A3D         ; or: accent = cover (taken from the album art)
cover_bg = 1             ; 1 = blurred cover background, 0 = flat colour
overlay = 0.82           ; how much the theme colour covers the cover, 0..1
image = Nebula.jpg       ; optional background picture next to the .ini
image_dim = 0.7          ; darken the picture, 0..1
style = flat             ; flat | glass | cyber
glow = 0.3               ; 0..1
corners = 1.0            ; 0 sharp .. 2.5 very round
bars = led               ; bars | thin | led | peaks
```

Built-in: Midnight, Light, AMOLED, Vinyl, Neon, High contrast, Cyber, Hologram, Aurora.
The Designer writes this file for you (*Save as theme…*).

**Theme packs.** *Settings > Themes > Export pack…* writes the theme in use and its picture into one
`.novatheme` file; *Import pack…* installs one and applies it. Only your own themes can be exported (save a
built-in one from the Designer first). An import never overwrites: a name that is taken becomes
*Name (2)*. Packs over 24 MB, with unsafe file names or with anything but one theme and one picture are refused.

## Translations

Copy `profile\nova\lang\_template.lang` to `<code>.lang` (e.g. `nl.lang`), fill in the right-hand side and
pick it in **Settings > Appearance > Language**. A file named like a built-in language (`de`, `es`, `fr`, `it`, `ja`,
`ko`, `pl`, `pt`, `ru`, `tr`, `zh`) needs only the lines you want to change.

## Files Nova writes

| Path (inside the foobar2000 profile) | Contents |
|---|---|
| `nova.cfg` | settings and window position |
| `nova\themes\` | your themes (Ember is created as an example) |
| `nova\lang\_template.lang` | translation template |
| `nova\stream\` | stream files, only when that option is on |
| `nova\waveforms\` | waveforms of played tracks, only with the waveform seek bar on (at most 50 MB) |
| `nova\bio\` | Wikipedia summaries and photos of artists you opened, only with artist info on |
| `nova\folders.txt` | playlist folders: their names and the playlists in them (by foobar2000's playlist id) |
| `nova\queue.txt` | the play queue, from exit to the next start |
| `nova\ratings.txt` | your star ratings (stars and file path) |
| `nova\plays.txt` | how often each track was played (count and file path) |
| `nova\listens.txt` | listening diary: date, seconds heard, artist, title, album, genre, format and path of every counted play, only while it is switched on |
| `nova\cards\` | listening cards you made |
| `nova\scrobble-queue.txt` | listens not yet sent to ListenBrainz, only while scrobbling is on |
| `nova\radio.txt` | your favourite stations, one tab-separated line each |
| `nova-panic.log` | the reason of the last crash, if there was one |
| `cover.jpg` in an album folder (outside the profile) | a cover you asked for with *Find cover online*; never over an existing file |
| `nova\history.txt` | the last played tracks (one tab-separated line each), only when *Save play history* is on |

## Building

Needs Rust (MSVC toolchain, x86_64) and the Visual Studio Build Tools.

```powershell
cargo test --release     # self-tests
powershell -File package.ps1   # builds and writes dist\foo_nova.fb2k-component
```

Source map: `lib.rs` (component entry), `fb.rs` (foobar2000 services, hand-written vtables), `ui.rs`
(user_interface, window procedure), `app.rs` (state and input), `draw.rs` / `gfx.rs` (Direct2D drawing),
`vis.rs` / `bank.rs` (visualisations, filter bank), `library.rs`, `cols.rs` (custom columns), `plays.rs` (play counter), `diary.rs` (listening diary), `card.rs` (listening card), `health.rs`, `palette.rs` (Ctrl+K), `profile.rs` (sound profiles), `tv.rs`, `abloop.rs`, `cue.rs`, `cover.rs` (cover search), `loud.rs` (loudness meter), `bio.rs` (artist info), `taskbar.rs`, `qr.rs`, `hub.rs`, `settings.rs`, `designer.rs`, `theme.rs`, `lang.rs`, `web.rs` / `api.rs`
(HTTP server and API), `npfile.rs`, `net.rs` (HTTPS), `scrobble.rs`, `radio.rs` (internet radio), `update.rs`, `backup.rs`, `services.rs`. The architecture notes are in [MIMARI.md](MIMARI.md) (Turkish).

The foobar2000 SDK was used only as a reference for the binary interface; none of it is part of this code.
