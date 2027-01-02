# Nightglass

A native TIDAL player for Windows and Linux, written in Rust, with 3D music visualizers.

[![Highlights from the Nightglass video](docs/promo.webp)](https://github.com/maddreer/Nightglass/blob/main/docs/Nightglass-promo.mp4)

**[▶ Watch the full video, with sound](https://github.com/maddreer/Nightglass/blob/main/docs/Nightglass-promo.mp4)** (46 seconds)

**[Download the Windows installer](https://github.com/maddreer/Nightglass/raw/builds/Nightglass-Setup.exe)**
(Windows 10 or 11, 64-bit). It isn't code-signed, so Windows may warn: choose **More info > Run anyway**.
After that Nightglass finds its own updates.

- Lossless FLAC up to 24-bit/192 kHz, as your TIDAL plan allows
- Gapless playback, and crossfade if you like, which leaves albums whole
- A ten-band equalizer with nine curves to start from, and a switch to turn it off
- A mini player that stays above other windows
- Eight visualizers with floor reflections in 3D, in four colour modes; F11 fills the screen
- Eight themes with real bending glass over your wallpaper or whatever is behind the window, and a switch to match [Kitsune UI](https://github.com/maddreer/Dynamio-Install)
- Your library, search, playlists, queue, radio and synced lyrics
- YouTube Music and Spotify in the same window, or followed wherever they play, with the player bar, the visualizers and, where TIDAL has the song, synced lyrics (Windows)
- Discord status, Last.fm, media keys and the system's media controls
- One small program: no browser or Electron inside

![The mini player](docs/mini.jpg)

| | |
|---|---|
| ![The Wave theme](docs/wave.jpg) | ![The Coast theme](docs/coast.jpg) |
| ![The Bloom theme](docs/bloom.jpg) | ![The 3D ring](docs/ring.jpg) |

![The 3D skyline on the whole screen](docs/skyline.jpg)

## Works with Kitsune UI

![Nightglass on a Kitsune UI desktop, both showing the same cover and lyrics](docs/kitsune.jpg)

[Kitsune UI](https://github.com/maddreer/Dynamio-Install) is a whole new desktop for Windows 10 and 11, by the same
maker. It shows what Nightglass plays, with the cover and live lyrics, right on the desktop. Turn on **Match Kitsune UI**
in Nightglass's settings and the player wears the desktop's style, glass and colours, and changes along with it.

**[Get Kitsune UI](https://github.com/maddreer/Dynamio-Install#download)**. Windows Defender flags it, so read the
install notes on its page first. Nightglass works fine without it.

## YouTube Music and Spotify

Pick one under "Other music" and its own website opens inside Nightglass, with its own sign-in. Nightglass shows the song in the player bar, controls it, and the visualizers move to its sound, which is measured and never kept. Or turn off "Show them inside Nightglass" in the settings, and it follows what plays in your browser or the Spotify app through Windows' own media controls.

Nothing is downloaded from these services but covers and the names of playlists you add by their link. Each song's title is looked up on TIDAL to find its lyrics. The equalizer works on both inside Nightglass; crossfade is for TIDAL only. An ad blocker for YouTube Music's page is in the settings; it is off unless you turn it on, as YouTube's terms don't allow them.

## Good to know

Nightglass is unofficial and not affiliated with TIDAL. It needs a paid TIDAL subscription, streams
only, and uses TIDAL's private API, so TIDAL could stop it working at any time.

![The equalizer](docs/equalizer.jpg)

## Keys

| Key | What it does |
|---|---|
| F11 | Visualizer on the whole screen, or back |
| V, C | Next style, next colours (lyrics view and full screen) |
| Ctrl+M | Mini player, or back (double-clicking it does that too) |
| Space | Play or pause |
| Esc | Leave full screen, close the lyrics |

## Build

- **Windows:** run `BUILD-WINDOWS.bat`. It needs Rust (rustup.rs) and the Visual Studio C++ Build Tools.
  The player is then `app\nightglass.exe`, and its sign-in, settings and cache are kept beside it.
- **Windows installer, built on Linux:** `packaging/windows/build.sh Nightglass-Setup.exe`.
- **Linux:** `cargo build --release`. On Debian or Ubuntu, first install `pkg-config cmake libclang-dev
  libasound2-dev libpulse-dev libdbus-1-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev`.

## Sign in

On Windows, click **Sign in with Tidal** and log in: the window closes by itself. With **Use my browser
instead**, and on Linux, you land on a page that doesn't work: copy its address and Nightglass picks it up.

## Credit

The Coast theme's letters are [Oswald](https://github.com/googlefonts/OswaldFont), under the SIL Open Font License
(`assets/fonts/Oswald-OFL.txt`).

Based on [Riptide](https://github.com/pherber3/riptide) by pherber3, under the MIT licence (see `LICENSE`).
