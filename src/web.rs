//! YouTube Music's and Spotify's own websites in a part of this window, each with its own sign-in,
//! kept by the system's web view. A script in the page tells what it plays and passes the buttons on
//! (see `web/page.js`).

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Result, anyhow};
use base64::Engine;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use serde::Deserialize;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

use crate::equalizer::{self, Curve};
use crate::follow::{Hearing, Now, Order, Other, Shared};
use crate::queue::Repeat;
use crate::spectrum::Tap;

/// What the script in the page says.
#[derive(Deserialize)]
struct Report {
    title: String,
    artist: String,
    album: String,
    art: String,
    playing: bool,
    position: f64,
    length: f64,
    ad: bool,
    shuffle: Option<String>,
    repeat: Option<String>,
    volume: Option<f64>,
    seek: bool,
    curve: String,
    plain: bool,
}

/// The program's own window, which the page goes into.
struct Parent(std::num::NonZeroIsize);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the window is there for as long as the app is, which has the page.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0))) })
    }
}

pub struct Page {
    view: WebView,
    /// The view needs it for as long as it is there.
    _context: Box<WebContext>,
    /// Where it shows, in pixels of the window, if it does.
    place: Option<[i32; 4]>,
    other: Other,
    /// When the equalizer was last sent, and since when it plays without being heard.
    sent: Option<Instant>,
    unheard: Option<Instant>,
}

/// Whose page this address is, as far as it matters: its host.
fn host(url: &str) -> Option<String> {
    reqwest::Url::parse(url).ok().filter(|u| u.scheme() == "https")?.host_str().map(Into::into)
}

fn of(host: &str, domains: &[&str]) -> bool {
    domains.iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|rest| rest.ends_with('.')))
}

/// Where the page may go: the service itself and what it signs in with. Anything else opens in the
/// browser, which shows whose it is.
fn stays(url: &str) -> bool {
    const SIGN_IN: [&str; 6] = ["youtube.com", "google.com", "spotify.com", "facebook.com", "apple.com", "gstatic.com"];
    if url == "about:blank" {
        return true;
    }
    // Google's sign-in passes by the country's own address, such as accounts.google.co.uk.
    host(url).is_some_and(|h| of(&h, &SIGN_IN) || h.starts_with("accounts.google."))
}

/// Whether a cover may be had from there.
fn art(url: &str) -> bool {
    host(url).is_some_and(|h| of(&h, &["googleusercontent.com", "ytimg.com", "ggpht.com", "scdn.co", "spotifycdn.com"]))
}

/// What a page needs from the app.
pub struct Needs {
    pub window: isize,
    /// Where the sign-ins are kept, and the artwork.
    pub data: PathBuf,
    pub art: PathBuf,
    pub rt: tokio::runtime::Handle,
    pub ctx: egui::Context,
    pub block_ads: bool,
}

impl Page {
    pub fn open(other: Other, url: &str, needs: Needs, shared: Arc<Mutex<Shared>>, heard: Arc<Hearing>, tap: Arc<Tap>) -> Result<Self> {
        let parent = Parent(std::num::NonZeroIsize::new(needs.window).ok_or_else(|| anyhow!("there is no window yet"))?);
        let mut context = Box::new(WebContext::new(Some(needs.data.join("web"))));
        let script = format!("const ADS = {};\n{}", needs.block_ads, include_str!("web/page.js"));
        // Kept to itself, or a page's own names could get in its way.
        let script = format!("(() => {{\n{script}\n}})();");
        let Needs { art: folder, rt, ctx, .. } = needs;
        let view = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(url)
            .with_bounds(Rect { position: PhysicalPosition::new(0, 0).into(), size: PhysicalSize::new(800, 500).into() })
            .with_visible(false)
            .with_focused(false)
            // What plays there is announced by Nightglass, once.
            .with_additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,HardwareMediaKeyHandling --autoplay-policy=no-user-gesture-required")
            .with_initialization_script_for_main_only(script, true)
            .with_navigation_handler(|url| {
                let stays = stays(&url);
                if !stays && host(&url).is_some() {
                    let _ = open::that(&url);
                }
                stays
            })
            .with_new_window_req_handler(|url, _| {
                // Signing in may take a window of its own.
                if stays(&url) {
                    return NewWindowResponse::Allow;
                }
                if host(&url).is_some() {
                    let _ = open::that(&url);
                }
                NewWindowResponse::Deny
            })
            .with_ipc_handler(move |message| {
                let from = message.uri().host().unwrap_or_default();
                let right = match other {
                    Other::YouTube => "music.youtube.com",
                    Other::Spotify => "open.spotify.com",
                };
                if from != right {
                    return;
                }
                if let Some(piece) = message.body().strip_prefix('s') {
                    if sounds(piece, &tap) {
                        heard.fed.store(true, Relaxed);
                    }
                    return;
                }
                let Ok(report) = serde_json::from_str::<Option<Report>>(message.body()) else { return };
                hear_of(other, report, &shared, &heard, &folder, &rt, &ctx);
            })
            .build_as_child(&parent)?;
        Ok(Self { view, _context: context, place: None, other, sent: None, unheard: None })
    }

    /// Shows the page there, in pixels of the window, or hides it. It goes on playing either way.
    pub fn place(&mut self, place: Option<[i32; 4]>) {
        if self.place == place {
            return;
        }
        if let Some([x, y, w, h]) = place {
            let size = PhysicalSize::new(w.max(1) as u32, h.max(1) as u32);
            let _ = self.view.set_bounds(Rect { position: PhysicalPosition::new(x, y).into(), size: size.into() });
        }
        if place.is_some() != self.place.is_some() {
            let _ = self.view.set_visible(place.is_some());
            if place.is_none() {
                self.let_go();
            }
        }
        self.place = place;
    }

    /// Gives the page the equalizer's curve when it has another one, and has it tell what it sounds
    /// like if Windows doesn't let that be heard.
    pub fn tend(&mut self, playing: bool, has: &str, equalizer: &Curve, heard: &Hearing) {
        let wanted = curve(equalizer);
        if wanted != has && self.sent.is_none_or(|t| t.elapsed().as_millis() > 400) {
            self.sent = Some(Instant::now());
            self.run(&format!("'curve', '{wanted}'"));
        }
        // YouTube's tells anyway.
        if self.other == Other::YouTube || !playing || heard.heard.load(Relaxed) || heard.fed.load(Relaxed) {
            self.unheard = None;
        } else if self.unheard.get_or_insert_with(Instant::now).elapsed().as_secs() >= 7 {
            self.unheard = None;
            self.run("'route'");
        }
    }

    fn run(&self, what: &str) {
        let _ = self.view.evaluate_script(&format!("window.nightglass?.do({what})"));
    }

    /// The keyboard goes back to the rest of the window.
    pub fn let_go(&self) {
        let _ = self.view.focus_parent();
    }

    pub fn load(&self, url: &str) {
        let _ = self.view.load_url(url);
    }

    pub fn url(&self) -> Option<String> {
        self.view.url().ok().filter(|url| stays(url))
    }

    pub fn order(&self, order: Order) {
        let what = match order {
            Order::Toggle => "'toggle'".into(),
            Order::Pause | Order::Expect => "'pause'".into(),
            Order::Next => "'next'".into(),
            Order::Prev => "'prev'".into(),
            Order::Seek(to) => format!("'seek', {:.3}", to.max(0.0)),
            Order::Shuffle(_) => "'shuffle'".into(),
            Order::Repeat(_) => "'repeat'".into(),
            Order::Volume(to) => format!("'volume', {:.0}", (to * 100.0).clamp(0.0, 100.0)),
        };
        self.run(&what);
    }
}

/// The equalizer as the page takes it: how loud all of it is, and each band in dB.
fn curve(equalizer: &Curve) -> String {
    let gains = if equalizer.on { equalizer.gains.map(|g| g.clamp(-equalizer::MOST, equalizer::MOST)) } else { Default::default() };
    let level = 10f32.powf(-equalizer::headroom(&gains) / 20.0);
    let gains: Vec<String> = gains.iter().map(|g| format!("{g:.1}")).collect();
    format!("{level:.3} {}", gains.join(" "))
}

/// Passes a piece of sound from the page on to the visualizers: its rate, and 16-bit samples of two
/// channels in base64.
fn sounds(piece: &str, tap: &Tap) -> bool {
    let Some((rate, samples)) = piece.split_once(',') else { return false };
    let (Ok(rate @ 8_000..=384_000), Ok(bytes)) = (rate.parse::<u32>(), base64::engine::general_purpose::STANDARD.decode(samples)) else { return false };
    tap.set_rate(rate);
    tap.push(bytes.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0), 2, 1.0);
    true
}

fn hear_of(
    other: Other,
    report: Option<Report>,
    shared: &Arc<Mutex<Shared>>,
    heard: &Hearing,
    folder: &Path,
    rt: &tokio::runtime::Handle,
    ctx: &egui::Context,
) {
    heard.playing.store(report.as_ref().is_some_and(|r| r.playing), Relaxed);
    let mut state = shared.lock().unwrap();
    if let Some(r) = &report {
        (state.curve, state.plain) = (r.curve.clone(), r.plain);
    }
    let now = report.map(|r| {
        let ad = r.ad;
        if r.art != state.art.0 {
            state.art = (r.art.clone(), None);
            state.waiting = None;
            if art(&r.art) && !ad {
                state.waiting = Some(Instant::now());
                let (shared, folder, ctx, url) = (shared.clone(), folder.to_path_buf(), ctx.clone(), r.art.clone());
                rt.spawn(async move {
                    let bytes = crate::tidal::fetch(&url).await.ok();
                    let id = bytes.and_then(|bytes| crate::follow::keep(&folder, &bytes));
                    let mut state = shared.lock().unwrap();
                    if state.art.0 == url {
                        (state.art.1, state.waiting) = (id, None);
                    }
                    drop(state);
                    ctx.request_repaint();
                });
            }
        }
        let on = |state: &Option<String>| state.as_deref().map(|s| s != "false");
        Now {
            title: if ad { "Advertisement".into() } else { r.title },
            artist: if ad { other.name().into() } else { r.artist },
            album: if ad { String::new() } else { r.album },
            cover: state.art.1.clone().filter(|_| !ad),
            length: if r.length.is_finite() { r.length.max(0.0) } else { 0.0 },
            position: if r.position.is_finite() { r.position.max(0.0) } else { 0.0 },
            at: Instant::now(),
            playing: r.playing,
            shuffle: on(&r.shuffle),
            repeat: on(&r.repeat).map(|on| match (on, r.repeat.as_deref()) {
                (false, _) => Repeat::Off,
                (true, Some("mixed")) => Repeat::One,
                _ => Repeat::All,
            }),
            can_seek: r.seek && !ad && r.length > 0.0,
            volume: r.volume.map(|v| (v / 100.0).clamp(0.0, 1.0)),
            ad,
        }
    });
    if state.update(now) {
        drop(state);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_service_and_its_sign_in_stay_inside() {
        for good in [
            "https://music.youtube.com/watch?v=1",
            "https://accounts.google.com/x",
            "https://accounts.google.co.uk/x",
            "https://accounts.spotify.com/login",
            "about:blank",
        ] {
            assert!(stays(good), "{good}");
        }
        for bad in
            ["https://example.com", "http://music.youtube.com", "https://notyoutube.com", "https://youtube.com.example.com", "file:///c:/x", "javascript:1"]
        {
            assert!(!stays(bad), "{bad}");
        }
        assert!(art("https://lh3.googleusercontent.com/a=w544") && art("https://i.ytimg.com/vi/1/x.jpg") && art("https://i.scdn.co/image/1"));
        assert!(!art("http://i.ytimg.com/1") && !art("https://192.168.0.1/1"));
    }

    #[test]
    fn the_curve_and_the_sound_cross_over() {
        assert_eq!(curve(&Curve::default()), "1.000 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0 0.0");
        let mut loud = Curve { on: true, ..Curve::default() };
        loud.gains[1] = 6.0;
        assert!(curve(&loud).starts_with("0.50") && curve(&loud).contains(" 6.0 "), "{}", curve(&loud));
        let tap = Tap::default();
        // Two frames: 0x4000 is half of full scale.
        assert!(sounds(&format!("48000,{}", base64::engine::general_purpose::STANDARD.encode([0, 0x40, 0, 0, 0, 0, 0, 0])), &tap));
        assert!((tap.loudest() - 0.5).abs() < 0.001);
        assert!(!sounds("48000,%%", &tap) && !sounds("no", &tap) && !sounds("1,AAAA", &tap));
    }

    #[test]
    fn what_the_page_says_is_understood() {
        let said = r#"{"title":"A","artist":"B","album":"","art":"","playing":true,"position":3.5,"length":200,"ad":false,"shuffle":"false","repeat":"mixed","volume":50,"seek":true,"curve":"","plain":false}"#;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let rt = tokio::runtime::Runtime::new().unwrap();
        let heard = Hearing::default();
        let tell = |said: &str| {
            hear_of(Other::YouTube, serde_json::from_str(said).unwrap(), &shared, &heard, Path::new("."), rt.handle(), &egui::Context::default());
            shared.lock().unwrap().now.clone()
        };
        let now = tell(said).unwrap();
        assert!(now.playing && now.can_seek && now.shuffle == Some(false) && now.repeat == Some(Repeat::One) && now.volume == Some(0.5));
        let ad = tell(&said.replace("\"ad\":false", "\"ad\":true")).unwrap();
        assert!(ad.ad && ad.title == "Advertisement" && !ad.can_seek);
        assert!(tell("null").is_none());
    }
}
