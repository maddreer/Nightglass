Based on Riptide 0.2.0 by pherber3 (MIT, see LICENSE).

- Renamed Nightglass, with its own logo.
- The app draws its own title bar and window buttons.
- Visualizer: Bars, Blocks, Mirror, Wave, Needles, 3D stage, 3D skyline and 3D ring, in four colour modes.
- Bars behind the player bar on every page.
- New files: `src/spectrum.rs`, `src/visual.rs`, `src/solid.rs`.

## 0.2.0
- A Windows installer (`packaging/windows`).
- The system's media controls, and Kitsune UI, get the cover and always the right position, which its lyrics follow.
- Sign-in in a window that closes by itself; Discord status with its own name, and what went wrong with it in the settings.

## 0.3.0
- The visualizer on the whole screen (F11), with the song in the corner.
- Nightglass looks for new versions and installs them when you click the button.
- C steps through the visualizer's colours.

## 0.3.1
- Updates come from the `builds` branch.

## 0.4.0
- Themes: Classic, Wave, Cards, Fluid, Bloom, Flair and Coast, next to Nightglass's own.
- Glass that bends and blurs your wallpaper, a landscape or the album cover: Clear, Liquid, Soft, Frosted, Water drop, Milky and Dusk.
- "Match Kitsune UI" wears the style, glass and colours of the desktop and changes along with it.

## 0.5.0
- See through the window: what is really behind it, other windows too, and moving if you like. Both are switches, off to begin with.
- The glass bends outwards, magnifies a little and splits colours as Kitsune UI's does, and every theme has its measurements: corners, spaces, grounds, play buttons and bars.

## 0.6.0
- Gapless: the next track is opened ahead of time and starts on the very next sample. Songs streamed as AAC (Low) can keep a trace of a gap.
- Crossfade, from 1 to 12 seconds. Tracks that follow each other on an album stay whole, unless you turn that off.
- A ten-band equalizer in the player bar and the settings, with a switch. It turns everything down as far as the loudest band goes up, so nothing distorts.
- A mini player (Ctrl+M) that stays above other windows. The wheel over it turns the volume.
- Resuming a song from last time starts right where it was left, without a snippet of its beginning first.

## 0.6.1
- The cover in Kitsune UI and Windows' media controls no longer gets stuck on the last song's: a song is announced together with its own cover, and the next one's is fetched ahead of time.

## 0.6.2
- What moves behind the window moves smoothly: up to 60 pictures a second instead of 15. The graphics card now copies, shrinks and blurs them.

## 0.6.3
- New versions are found within minutes: Nightglass looks every ten minutes while it is open, not only when it starts, and never gets an outdated answer.
- They are downloaded in the background and installed when Nightglass closes, or right away with the button. The Updates switch in the settings turns that off.

## 0.6.4
- Closing Nightglass really closes it: the window goes at once, and nothing that is slow to end can keep it on the screen.

## 0.7.0
- Follow YouTube Music and Spotify: what plays there shows in Nightglass, with its buttons, and the visualizers, the mini player and the glass go along. Nightglass takes nothing from these services; Windows passes on what plays and the buttons. (Windows only)
- If TIDAL has the same song, its synced lyrics show and the heart works, and one click plays it on TIDAL instead.
- Playlists of YouTube Music and Spotify stand in the sidebar beside TIDAL's: the plus there adds one by its link.
- The whole sidebar scrolls in a low window.

## 0.8.0
- YouTube Music and Spotify open inside Nightglass, each on its own page with its own sign-in. The player bar, media keys, visualizers, lyrics and mini player go with them. Following them in the browser or their app is still there, in the settings.
- An ad blocker for YouTube Music's page, off unless you turn it on.
- Spotify's playlists have a heading of their own in the sidebar.

## 0.8.1
- The equalizer works on YouTube Music and Spotify inside Nightglass, from its button in the player bar.
- The visualizers get YouTube Music's sound straight from its page, so they move with it whatever the sound goes out through. Spotify's too, when Windows doesn't let it be heard.
