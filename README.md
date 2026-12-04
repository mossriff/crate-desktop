<p align="center"><img src="native/assets/crate.svg" width="96" alt="crate icon"></p>

<h1 align="center">crate</h1>

<p align="center">A desktop music player for your own music library on Linux. (For now)<br>
It plays from <a href="https://www.navidrome.org/">Navidrome</a>, lets you search for songs you don't have,
  and feels like the streaming apps you're used to.</p>

<p align="center"><img src="docs/screenshots/home.png" alt="crate's home page"></p>

<p align="center"><sub>The library in these pictures is made up: real album details and covers, silent songs.</sub></p>

---

## What this is (and isn't)

crate is a **personal project**. I made it for myself because self-hosting music meant having to manage ten
different pieces of software and all of it being incredibly inconvenient. crate puts the important parts in
one window, searching, downloading, playlists, organizing, playing music, all done in crate.

I'm sharing it because I have no reason not to. **There are no promises:** no support, no
roadmap, no guarantee it works on your setup. If it breaks, well you've been warned beforehand. Issues
and fixes are welcome, but I may be slow to respond. Though speaking from experience, I have no issues
whatsoever with it on my system. (Arch + KDE)

### About AI

I'll be upfront: **most of crate's code was written with an AI assistant** (Claude).
I described what I wanted, used it, and changed it until it worked the way I wanted. I
did make sure it runs efficiently, as I know many "vibe coded" apps can be in the gutter when it comes to
performance and stability: it idles at well under 1% CPU and plays music in about
50 MB of memory. Which is better than Spotify's app by a big margin.

I'm largely against the use of AI in most subjects. This was a small thing I wanted for my own
convenience, and that's the context it was made in.

What does that mean for you:

- **There is no AI in the app.** crate doesn't generate, recommend, "enhance" or analyze
  anything with AI, and it never sends your music or listening anywhere for that.
- **Nothing in it is made up.** Your songs, covers, lyrics and catalog data all come from
  services and people listed below. crate just puts them together.

## Features

- **Your library, modern.** Playlists, albums and artists, search, a queue, shuffle and
  repeat, gapless playback and media keys all similar in style to Spotify's layout. Artist and
  album names link to their pages everywhere, including the player bar.
- **Discord status.** With [mprisence](https://github.com/lazykern/mprisence) running, Discord shows
  what you're playing: album art, song, artist and album. It also works with media keys and your
  desktop's "now playing" widget.

<p align="center"><img src="docs/screenshots/playlist.png" width="85%" alt="A playlist, with the queue open"></p>

- **Find what you don't have.** Search the catalog sourced from Deezer and click a song to get it. crate
  downloads it from Soulseek (or YouTube if Soulseek doesn't have it), tags it with proper
  artist, album, cover and track details, files it into your library, and adds it to the
  playlist you picked.
- **YouTube for the niche stuff.** When the catalog doesn't have a song, crate searches YouTube
  for it (or click "Search YouTube" under any results, or paste a video link). For plain videos
  crate guesses the artist and title from the video's name and lets you fix them before it
  downloads.
- **Playlists other people made.** Search playlists on Deezer and YouTube, or paste a link to
  one. Play the songs you already have, or save it as your own playlist, with or without
  downloading the rest.
- **Recommended songs** at the bottom of your playlists, by artists that fans of the playlist's
  artists also listen to. These come from Deezer's "fans also like" lists, not AI. Songs you
  have are added straight away, the rest are downloaded.
- **Import from Spotify.** Export your playlists with [Exportify](https://exportify.net) and give
  crate the CSV files. Songs you already have go straight in, the rest are downloaded into the
  playlist.

<p align="center"><img src="docs/screenshots/search.png" width="85%" alt="Search: songs in your library first, then songs you can get"></p>

- **Fix library.** Finds songs you have twice by how they *sound* (audio fingerprints), merges
  albums split across two spellings, and fills in missing covers and details. It shows you
  everything first, moves duplicates to a review folder instead of deleting them, and can be
  undone.
- **Synced lyrics**, with romaji under Japanese lyrics if you want it.
- **Volume normalization** while playing. Your files are never changed for this.
- **Playlist editing**: drag to reorder, multi-select, rename, your own cover picture, and undo.
  The sidebar's playlists can be dragged into your own order or sorted, and **+** makes a new one.

<p align="center"><img src="docs/screenshots/album.png" width="85%" alt="An album page"></p>

- **Themes** (dark, OLED black, dim, light), accent colours (including one taken from the album
  art), text size, row density, and optional animations.
- **No damn Electron.** Written in everyone's favorite, Rust, with a GPU-drawn interface (gpui), with no web
  browser inside.

<p align="center"><img src="docs/screenshots/light.png" width="85%" alt="The light theme"></p>

## Requirements

- **Linux**, on Wayland or X11, with a working GPU driver (Vulkan).
- **Navidrome.** crate can install and run one for you, or sign in to one you already have.
- **ffmpeg** and **fpcalc** (Chromaprint), from your package manager. If they're missing, setup
  installs them for you and your system asks for your password.
- **sockseek** and **yt-dlp** for downloads. crate can download these itself during setup.
- A **Soulseek account** for downloads. Setup creates one for you, since Soulseek has no
  sign-up page.
- The [Inter](https://rsms.me/inter/) font looks best (most distros package it).

## Install

**The easy way:** download the AppImage from
[Releases](https://github.com/mossriff/crate-desktop/releases), make it executable, and run it:

```sh
chmod +x crate-*.AppImage
./crate-*.AppImage
```

To get it in your app launcher, use [Gear Lever](https://flathub.org/apps/it.mijorus.gearlever) or
[AppImageLauncher](https://github.com/TheAssassin/AppImageLauncher). crate doesn't update itself;
download a new AppImage when you want a newer version.

**From source:** you need a Rust toolchain ([rustup.rs](https://rustup.rs)).

```sh
git clone https://github.com/mossriff/crate-desktop
cd crate-desktop
native/tools/install.sh
```

This builds crate (the first build takes a while) and installs `~/.local/bin/crate`, its icon,
and a "crate" entry in your app launcher.

The first time you open it, setup walks you through:

1. checking the helper programs,
2. Navidrome: "set it up for me" or "I already have one",
3. your Soulseek account,
4. optionally, importing your Spotify playlists.

You can redo any of these later in **Settings → Accounts**.

## Where things are kept

| What | Where |
| --- | --- |
| Navidrome sign-in (a salted token, never your password) | `~/.config/crate/config.json` |
| Soulseek sign-in (read by sockseek) | `~/.config/sockseek/sockseek.conf` |
| Settings | `~/.config/crate/desktop-settings.json` |
| A Navidrome that crate set up | `~/.local/share/crate/navidrome/` (runs as the user service `crate-navidrome`) |
| Downloaded helper programs | `~/.local/share/crate/bin/` |
| Audio, cover, lyrics and loudness caches | `~/.cache/crate/` (audio is capped at 1 GB) |
| Duplicates moved by Fix library | `~/music-dupes-review/` |

Both sign-in files are readable only by you.

## Who actually does the work

crate is glue. Everything below belongs to other people, please give them your love as they are the
ones who even allowed this to be possible:

- [Navidrome](https://www.navidrome.org/) stores and serves your library.
- [Soulseek](https://www.slsknet.org/), and the people sharing their collections on it, are where
  the music comes from. [sockseek](https://github.com/fiso64/sockseek) does the searching and
  downloading.
- [yt-dlp](https://github.com/yt-dlp/yt-dlp) downloads from YouTube, and YouTube Music's search
  finds songs and playlists the catalog doesn't have.
- The [Deezer API](https://developers.deezer.com/) provides catalog search, playlists,
  recommendations, tags and covers.
  crate doesn't stream anything from Deezer.
- [LRCLIB](https://lrclib.net/) provides lyrics.
- [Chromaprint](https://acoustid.org/chromaprint) does the audio fingerprints, and
  [FFmpeg](https://ffmpeg.org/) handles conversion and loudness.
- [Exportify](https://exportify.net) gets your playlists out of Spotify.
- [gpui](https://www.gpui.rs/), [gpui-component](https://github.com/longbridge/gpui-component),
  [rodio](https://github.com/RustAudio/rodio), [lindera](https://github.com/lindera/lindera)
  (IPADIC dictionary) and kakasi are the libraries crate is built on.

## Please be decent

crate downloads from a peer-to-peer network and from YouTube. **What you download, and whether
you're allowed to, is your responsibility** under the laws where you live. If you love an
artist, buy their music, go to their shows, and support them directly. Bandcamp is great for
that.

## For developers

crate is a Cargo workspace:

- `core/` has everything that isn't UI: the Navidrome client, audio engine, downloads, the
  library fixer, lyrics and romaji, setup and import. Its `examples/` folder has small test
  programs.
- `native/` is the app (gpui).

`native/tools/shot.sh` runs crate inside an invisible, private KWin session and screenshots it,
so you can check the UI without a window opening on your desktop. `native/tools/measure.sh`
reports its CPU and memory use the same way. `native/tools/demo-shots.sh` makes the screenshots
from a made-up library, and `native/tools/appimage.sh` builds the AppImage (releases are
built by GitHub Actions on an older Ubuntu, so they run on more systems).

## License

[GPL-3.0-or-later](LICENSE). You can use, study, share and change crate. If you share a changed
version, share its source under the same license.
