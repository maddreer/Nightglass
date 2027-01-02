//! Following another app: what plays in YouTube Music or Spotify shows and is controlled here, and
//! the visualizers move to it. Nothing is taken from those services: Windows tells every program
//! what is playing and passes on its buttons (as on its own volume panel), and lets it hear what
//! another one plays. That is only measured for the visualizers, never kept.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::queue::Repeat;
use crate::spectrum::Tap;
use crate::tidal::Track;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Other {
    YouTube,
    Spotify,
}

impl Other {
    pub const ALL: [Self; 2] = [Self::YouTube, Self::Spotify];

    pub fn name(self) -> &'static str {
        match self {
            Self::YouTube => "YouTube Music",
            Self::Spotify => "Spotify",
        }
    }

    /// What opens it.
    pub fn address(self) -> &'static str {
        match self {
            Self::YouTube => "https://music.youtube.com",
            Self::Spotify => "https://open.spotify.com",
        }
    }
}

/// Whether other apps can be followed here.
pub fn possible() -> bool {
    cfg!(windows)
}

/// What the other app is playing.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The cover, as an id that `tidal::image` knows; its file is among the artwork already.
    pub cover: Option<String>,
    /// How long it is in seconds, or 0, and where it was at `at`.
    pub length: f64,
    pub position: f64,
    pub at: Instant,
    pub playing: bool,
    /// None where the app doesn't let others change it.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub can_seek: bool,
    /// Its volume, where it can be changed from here.
    pub volume: Option<f64>,
    /// An advertisement rather than music.
    pub ad: bool,
}

impl Now {
    pub fn position(&self) -> f64 {
        let gone = if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        let at = self.position + gone;
        if self.length > 0.0 { at.min(self.length) } else { at }
    }

    /// Whether it is another song than `other`.
    pub fn differs(&self, other: &Self) -> bool {
        (&self.title, &self.artist) != (&other.title, &other.artist)
    }

    /// As a track, with what TIDAL has to add to it if it has the same one.
    pub fn track(&self, same: Option<&Track>) -> Track {
        Track {
            id: same.map_or(0, |t| t.id),
            title: self.title.clone(),
            artist: self.artist.clone(),
            artist_id: same.and_then(|t| t.artist_id),
            album: if self.album.is_empty() { same.map_or_else(String::new, |t| t.album.clone()) } else { self.album.clone() },
            album_id: same.and_then(|t| t.album_id),
            cover: same.and_then(|t| t.cover.clone()).or_else(|| self.cover.clone()),
            duration: self.length as u32,
            added: None,
            gain: None,
        }
    }
}

/// Something for the other app to do.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Order {
    Toggle,
    Pause,
    Next,
    Prev,
    Seek(f64),
    Shuffle(bool),
    Repeat(Repeat),
    Volume(f64),
    /// Something else is about to be opened in it: this one stops, and that plays once it is there.
    Expect,
}

#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Shared {
    pub now: Option<Now>,
    /// Why it can't be followed, or not heard.
    trouble: Option<String>,
    /// For a page inside this window: its cover's address, and its id once it is here; and since when
    /// it is waited for.
    pub art: (String, Option<String>),
    pub waiting: Option<Instant>,
    /// The equalizer's curve as that page has it, and whether its sound can't go through one.
    pub curve: String,
    pub plain: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Shared {
    /// Takes in what plays now, and says whether that is news.
    pub fn update(&mut self, now: Option<Now>) -> bool {
        // The clock goes on by itself: only what it can't know is news.
        let news = match (&self.now, &now) {
            (Some(a), Some(b)) => {
                let same = Now { position: b.position, at: b.at, ..a.clone() } == *b;
                !same || (a.position() - b.position()).abs() > 0.7
            }
            (None, None) => false,
            _ => true,
        };
        if news {
            self.now = now;
        }
        news
    }
}

/// Puts a cover among the artwork, and returns its id there.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn keep(art: &Path, bytes: &[u8]) -> Option<String> {
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    let id = format!("follow-{:016x}", hash.finish());
    crate::art::put(art, &id, bytes).ok()?;
    Some(id)
}

/// What the thread that listens has to know.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Hearing {
    pub over: AtomicBool,
    pub playing: AtomicBool,
    /// The program to listen to, or 0 when it isn't known: then to all but this one.
    pub program: AtomicU32,
    /// Something was heard of it; and the page itself says what it sounds like, so listening isn't needed.
    pub heard: AtomicBool,
    pub fed: AtomicBool,
}

/// An app being followed, until this is dropped.
pub struct Follow {
    pub other: Other,
    shared: Arc<Mutex<Shared>>,
    orders: Sender<Order>,
    pub tap: Arc<Tap>,
    /// Its website inside this window, and what listens to that.
    #[cfg(windows)]
    page: Option<(crate::web::Page, Arc<Hearing>)>,
}

impl Follow {
    /// Covers go to `art`, where artwork is kept.
    pub fn start(other: Other, art: PathBuf, ctx: egui::Context) -> Self {
        let (orders, coming) = channel();
        let me = Self {
            other,
            shared: Default::default(),
            orders,
            tap: Default::default(),
            #[cfg(windows)]
            page: None,
        };
        #[cfg(windows)]
        here::start(other, art, me.shared.clone(), me.tap.clone(), coming, ctx);
        #[cfg(not(windows))]
        drop((art, ctx, coming));
        me
    }

    /// Opens its website inside this window, at `url`.
    #[cfg(windows)]
    pub fn inside(other: Other, url: &str, needs: crate::web::Needs) -> anyhow::Result<Self> {
        let (shared, tap, heard): (Arc<Mutex<Shared>>, Arc<Tap>, Arc<Hearing>) = Default::default();
        // The page's programs were started by this one.
        heard.program.store(std::process::id(), std::sync::atomic::Ordering::Relaxed);
        let page = crate::web::Page::open(other, url, needs, shared.clone(), heard.clone(), tap.clone())?;
        here::hear_it(heard.clone(), tap.clone(), shared.clone());
        Ok(Self { other, shared, orders: channel().0, tap, page: Some((page, heard)) })
    }

    #[cfg(windows)]
    pub fn page(&mut self) -> Option<&mut crate::web::Page> {
        self.page.as_mut().map(|(page, _)| page)
    }

    /// Once a frame: the equalizer for the page, and a way to its sound if it can't be heard otherwise.
    #[cfg(windows)]
    pub fn tend(&mut self, equalizer: &crate::equalizer::Curve) {
        let Some((page, heard)) = &mut self.page else { return };
        let state = self.shared.lock().unwrap();
        if let Some(now) = &state.now {
            page.tend(now.playing, &state.curve, equalizer, heard);
        }
    }

    /// Whether its sound goes through the equalizer.
    pub fn has_equalizer(&self) -> bool {
        self.is_inside() && !self.shared.lock().unwrap().plain
    }

    /// Whether it is inside this window.
    pub fn is_inside(&self) -> bool {
        #[cfg(windows)]
        return self.page.is_some();
        #[cfg(not(windows))]
        false
    }

    /// Whether the new song's cover is on its way, and worth waiting for.
    pub fn waits(&self) -> bool {
        self.shared.lock().unwrap().waiting.is_some_and(|since| since.elapsed().as_secs() < 3)
    }

    pub fn now(&self) -> Option<Now> {
        self.shared.lock().unwrap().now.clone()
    }

    pub fn trouble(&self) -> Option<String> {
        self.shared.lock().unwrap().trouble.clone()
    }

    pub fn order(&self, order: Order) {
        #[cfg(windows)]
        if let Some((page, _)) = &self.page {
            return page.order(order);
        }
        let _ = self.orders.send(order);
    }
}

#[cfg(windows)]
impl Drop for Follow {
    fn drop(&mut self) {
        if let Some((_, heard)) = &self.page {
            heard.over.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// A title or name without what is only said on the side, in small letters and digits.
fn plain(text: &str) -> String {
    const SIDE: [&str; 15] =
        ["feat", "ft.", "with ", "official", "video", "audio", "lyric", "remaster", "explicit", "visualizer", "hd", "hq", "4k", "mono", "stereo"];
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find(['(', '[']) {
        out.push_str(&rest[..open]);
        let close = rest[open..].find([')', ']']).map_or(rest.len(), |c| open + c + 1);
        let side = rest[open..close].to_lowercase();
        // A remix or a live version is another recording.
        if !SIDE.iter().any(|s| side.contains(s)) {
            out.push_str(&rest[open..close]);
        }
        rest = &rest[close..];
    }
    out.push_str(rest);
    let mut low = out.to_lowercase();
    for cut in [" feat. ", " ft. ", " featuring ", " - topic", " - remaster", " | "] {
        if let Some(at) = low.find(cut) {
            low.truncate(at);
        }
    }
    low.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// What to look for on TIDAL to find the same song.
pub fn query(now: &Now) -> String {
    let side = |s: &str| s.split(['(', '[', '|']).next().unwrap_or_default().trim().to_string();
    let artist = now.artist.trim_end_matches(" - Topic").split(',').next().unwrap_or_default().trim();
    let title = side(&now.title);
    if plain(&title).contains(&plain(artist)) { title } else { format!("{title} {artist}") }
}

/// The one of `tracks` that is the same song, if there is one.
pub fn same<'a>(now: &Now, tracks: &'a [Track]) -> Option<&'a Track> {
    let (title, artist) = (plain(&now.title), plain(&now.artist));
    let off = |t: &Track| if now.length > 0.0 { (now.length - f64::from(t.duration)).abs() } else { 0.0 };
    let fits = |t: &&Track| {
        let (its, by) = (plain(&t.title), plain(&t.artist));
        if its.is_empty() || by.is_empty() {
            return false;
        }
        // Videos are often called "Artist - Title", by whoever put them there.
        let close = its == title && !artist.is_empty() && (artist.contains(&by) || by.contains(&artist));
        let whole = title == format!("{by}{its}") || title == format!("{its}{by}");
        (close || whole) && off(t) <= 20.0
    };
    tracks.iter().filter(fits).min_by(|a, b| off(a).total_cmp(&off(b)))
}

#[cfg(windows)]
mod here;

#[cfg(test)]
mod tests {
    use super::*;

    fn now(title: &str, artist: &str, length: f64) -> Now {
        Now {
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            cover: None,
            length,
            position: 0.0,
            at: Instant::now(),
            playing: true,
            shuffle: None,
            repeat: None,
            can_seek: true,
            volume: None,
            ad: false,
        }
    }

    fn track(id: u64, title: &str, artist: &str, duration: u32) -> Track {
        Track { id, duration, ..now(title, artist, 0.0).track(None) }
    }

    #[test]
    fn the_same_song_is_found_under_other_spellings() {
        let there = [
            track(1, "Harbor Lights (Live)", "Low Orbit Club", 300),
            track(2, "Harbor Lights", "Somebody Else", 241),
            track(3, "Harbor Lights (feat. Juno)", "Low Orbit Club", 241),
            track(4, "Harbor Lights", "Low Orbit Club", 250),
        ];
        let found = |t, a, l| same(&now(t, a, l), &there).map(|t| t.id);
        assert_eq!(found("Harbor Lights", "Low Orbit Club", 240.0), Some(3));
        assert_eq!(found("Harbor Lights", "Low Orbit Club - Topic", 251.0), Some(4));
        assert_eq!(found("Low Orbit Club - Harbor Lights (Official Video)", "LowOrbitVEVO", 244.0), Some(3));
        assert_eq!(found("Harbor Lights (Live)", "Low Orbit Club, Juno", 299.0), Some(1));
        assert_eq!(found("Harbor Lights", "Low Orbit Club", 500.0), None);
        assert_eq!(found("Harbor", "Low Orbit Club", 240.0), None);
        assert_eq!(found("", "", 0.0), None);
    }

    #[test]
    fn the_search_has_the_title_and_one_artist() {
        assert_eq!(query(&now("Harbor Lights [Lyrics]", "Low Orbit Club, Juno", 0.0)), "Harbor Lights Low Orbit Club");
        assert_eq!(query(&now("Low Orbit Club - Harbor Lights (Official Video)", "Low Orbit Club", 0.0)), "Low Orbit Club - Harbor Lights");
    }
}
