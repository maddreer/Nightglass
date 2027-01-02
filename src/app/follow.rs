//! Another app's music in this window: the page with what it plays, the playlists of other services
//! in the sidebar, and the same song on TIDAL.

use std::sync::atomic::Ordering::Relaxed;

use egui::{Color32, RichText, Ui, vec2};

use super::{Action, App, then};
use crate::follow::{self, Follow, Now, Order, Other};
use crate::links::Link;
use crate::player::Cmd;
use crate::theme::{Icon, p, semibold};
use crate::tidal::{self, Lyrics, Track};
use crate::widgets::{clickable, picture};

/// The app that is followed.
pub(super) struct Following {
    app: Follow,
    /// What it plays, as of this frame.
    pub now: Option<Now>,
    /// The song that TIDAL was asked for, and the same one there. None while it is looked for.
    sought: Option<Now>,
    found: Option<Option<Track>>,
}

impl Following {
    pub fn other(&self) -> Other {
        self.app.other
    }

    /// Whether its website shows inside this window.
    pub fn is_inside(&self) -> bool {
        self.app.is_inside()
    }

    pub fn has_equalizer(&self) -> bool {
        self.app.has_equalizer()
    }

    /// Whether its new song is better announced a moment later, together with the cover.
    pub fn waits(&self) -> bool {
        self.app.waits()
    }

    pub fn tap(&self) -> &crate::spectrum::Tap {
        &self.app.tap
    }

    /// The same song on TIDAL.
    pub fn same(&self) -> Option<&Track> {
        self.found.as_ref()?.as_ref()
    }
}

impl App {
    /// The track that shows: the one in the followed app, or else the queue's.
    pub(super) fn shown(&self) -> Option<Track> {
        match &self.following {
            Some(f) => f.now.as_ref().map(|n| n.track(f.same())),
            None => self.queue.current().cloned(),
        }
    }

    pub(super) fn is_playing(&self) -> bool {
        match &self.following {
            Some(f) => f.now.as_ref().is_some_and(|n| n.playing),
            None => self.player.status.playing.load(Relaxed),
        }
    }

    pub(super) fn position(&self) -> f64 {
        match &self.following {
            Some(f) => f.now.as_ref().map_or(0.0, Now::position),
            None => self.player.status.position(),
        }
    }

    /// Follows `other`, and shows its page. What plays here makes way.
    pub(super) fn follow(&mut self, other: Other) {
        if self.following.as_ref().is_none_or(|f| f.other() != other) {
            if self.player.status.playing.load(Relaxed) {
                self.player.send(Cmd::Toggle);
            }
            self.message = None;
            self.begin(other, other.address());
        }
        (self.follow_open, self.site, self.settings_open, self.lyrics_open) = (true, true, false, false);
    }

    /// Opens its website inside this window, or follows it wherever it is.
    fn begin(&mut self, other: Other, url: &str) {
        // One goes before the other comes.
        self.following = None;
        let app = self.inside(other, url).unwrap_or_else(|| Follow::start(other, self.cache.join("art"), self.ctx.clone()));
        self.following = Some(Following { app, now: None, sought: None, found: None });
        (self.lyrics, self.lyric_line, self.dragging) = (None, None, None);
    }

    #[cfg(windows)]
    fn inside(&mut self, other: Other, url: &str) -> Option<Follow> {
        if !self.settings.inside {
            return None;
        }
        let needs = crate::web::Needs {
            window: super::mini::WINDOW.load(Relaxed),
            data: self.data.clone(),
            art: self.cache.join("art"),
            rt: self.rt.handle().clone(),
            ctx: self.ctx.clone(),
            block_ads: self.settings.block_ads,
        };
        match Follow::inside(other, url, needs) {
            Ok(app) => Some(app),
            Err(e) => {
                self.fail(format!("{} can't show in here, so it is followed in your browser: {e:#}", other.name()));
                None
            }
        }
    }

    #[cfg(not(windows))]
    fn inside(&mut self, _: Other, _: &str) -> Option<Follow> {
        None
    }

    /// What the settings say about it has changed.
    pub(super) fn refollow(&mut self) {
        let Some(f) = &mut self.following else { return };
        let other = f.other();
        #[cfg(windows)]
        let url = f.app.page().and_then(|page| page.url());
        #[cfg(not(windows))]
        let url: Option<String> = None;
        self.begin(other, &url.unwrap_or_else(|| other.address().into()));
    }

    /// Once a frame, when all else is drawn: puts the website where its page is, or away when
    /// something else shows there or over it.
    pub(super) fn place_site(&mut self) {
        let place = self.site_place.take();
        #[cfg(windows)]
        if let Some(page) = self.following.as_mut().and_then(|f| f.app.page()) {
            let over = self.dialog.is_some() || egui::Popup::is_any_open(&self.ctx);
            let scale = self.ctx.pixels_per_point();
            page.place(place.filter(|_| !over).map(|r| {
                let r = r * scale;
                [r.left(), r.top(), r.width(), r.height()].map(|v| v.round() as i32)
            }));
            // A click out here takes the keyboard with it.
            if self.ctx.input(|i| i.pointer.any_pressed()) {
                page.let_go();
            }
        }
        #[cfg(not(windows))]
        let _ = place;
    }

    /// Back to TIDAL. The other app stops too if something else is to play.
    pub(super) fn unfollow(&mut self, quiet: bool) {
        if let Some(f) = self.following.take() {
            if quiet && f.now.as_ref().is_some_and(|n| n.playing) {
                f.app.order(Order::Pause);
            }
            (self.lyrics, self.lyric_line, self.dragging, self.follow_open) = (None, None, None, false);
        }
    }

    /// Passes an action on to the app that is followed, if it is one for it. Otherwise it comes back.
    pub(super) fn pass_on(&mut self, action: Action) -> Option<Action> {
        let Some(f) = &self.following else { return Some(action) };
        let order = match (&action, &f.now) {
            (Action::Toggle, _) => Some(Order::Toggle),
            (Action::Next, _) => Some(Order::Next),
            (Action::Prev, _) => Some(Order::Prev),
            (Action::Seek(to), now) => now.as_ref().filter(|n| n.can_seek).map(|_| Order::Seek(*to)),
            (Action::Shuffle, now) => now.as_ref().and_then(|n| n.shuffle).map(|on| Order::Shuffle(!on)),
            (Action::Repeat, now) => now.as_ref().and_then(|n| n.repeat).map(|r| Order::Repeat(r.next())),
            _ => return Some(action),
        };
        if let Some(order) = order {
            f.app.order(order);
        }
        None
    }

    pub(super) fn pass_volume(&self, to: f64) {
        if let Some(f) = &self.following {
            f.app.order(Order::Volume(to));
        }
    }

    /// Once a frame: what the followed app plays now, and the same on TIDAL when it is a new song.
    pub(super) fn tend_follow(&mut self) {
        let Some(f) = &mut self.following else { return };
        #[cfg(windows)]
        f.app.tend(&self.settings.equalizer);
        f.now = f.app.now();
        let Some(now) = f.now.clone().filter(|n| !n.ad) else { return };
        // The length often comes a moment after the title, and it tells recordings apart.
        let new = f.sought.as_ref().is_none_or(|s| s.differs(&now) || (s.length == 0.0 && now.length > 0.0));
        if !new {
            return;
        }
        if f.sought.as_ref().is_none_or(|s| s.differs(&now)) {
            (self.lyrics, self.lyric_line, self.dragging) = (None, None, None);
        }
        (f.sought, f.found) = (Some(now.clone()), None);
        let Some(tidal) = self.tidal.clone() else { return };
        self.spawn(async move {
            // Without an answer there simply is no such song.
            let shelves = tidal.search(&follow::query(&now)).await.unwrap_or_default();
            let found = shelves.iter().find_map(|s| follow::same(&now, &s.tracks)).cloned();
            Ok(then(move |app| {
                if let Some(f) = app.following.as_mut().filter(|f| f.sought.as_ref() == Some(&now)) {
                    f.found = Some(found);
                }
            }))
        });
    }

    /// Lyrics for a song that TIDAL doesn't have: none, once that is known.
    pub(super) fn no_lyrics(&mut self) {
        let Some(f) = &self.following else { return };
        if matches!(f.found, Some(None)) && self.lyrics.is_none() {
            self.lyrics = Some((0, Some(Ok(Lyrics::default()))));
        }
    }

    /// Plays a playlist of another service, and follows it.
    pub(super) fn play_link(&mut self, index: usize) {
        let Some(link) = self.settings.links.get(index).cloned() else { return };
        #[cfg(windows)]
        if self.settings.inside {
            if self.following.as_ref().is_none_or(|f| f.other() != link.of || !f.is_inside()) {
                if self.player.status.playing.load(Relaxed) {
                    self.player.send(Cmd::Toggle);
                }
                self.begin(link.of, &link.inside());
            } else if let Some(page) = self.following.as_mut().and_then(|f| f.app.page()) {
                page.load(&link.inside());
            }
        }
        self.follow(link.of);
        if self.following.as_ref().is_some_and(Following::is_inside) {
            return;
        }
        if let Some(f) = &self.following {
            f.app.order(Order::Expect);
        }
        if open::that(link.address()).is_err() {
            self.fail("Couldn't open the browser.".into());
        }
    }

    /// Puts a playlist of another service in the sidebar.
    pub(super) fn add_link(&mut self, text: &str) {
        let Some(link) = Link::read(text) else {
            return self.fail("That isn't a link to a YouTube Music or Spotify playlist.".into());
        };
        if let Some(there) = self.settings.links.iter().find(|l| (l.of, &l.id) == (link.of, &link.id)) {
            return self.note(Some(format!("{} is there already", there.title)));
        }
        self.settings.links.push(link.clone());
        self.settings.save(&self.data);
        // YouTube's own, such as the liked songs, have their name already.
        if link.id == "LM" {
            return self.note(Some(format!("Added {}", link.title)));
        }
        self.spawn(async move {
            let named = link.clone().named().await;
            Ok(then(move |app| {
                let Some(at) = app.settings.links.iter().position(|l| (l.of, &l.id) == (link.of, &link.id)) else { return };
                match named {
                    Ok(named) => {
                        app.note(Some(format!("Added {}", named.title)));
                        app.settings.links[at] = named;
                        app.settings.save(&app.data);
                    }
                    Err(_) => app.note(Some("Added. It may be private, so its name couldn't be read: right-click it to rename it".into())),
                }
            }))
        });
    }

    /// The page with what the followed app plays.
    pub(super) fn follow_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.site && self.following.as_ref().is_some_and(Following::is_inside) {
            self.site_place = Some(ui.available_rect_before_wrap().shrink2(vec2(2.0, 6.0)));
            return;
        }
        let Some(f) = &self.following else { return };
        let inside = f.is_inside();
        let (other, track, same) = (f.other(), self.shown(), f.same().cloned());
        let trouble = f.app.trouble();
        let full = ui.available_rect_before_wrap();
        // The words and buttons come first, then the bars.
        let depth = (full.height() * 0.5).min(360.0).min(full.height() - if full.width() < 620.0 { 245.0 } else { 205.0 }).max(0.0);
        if track.is_some() && depth > 60.0 {
            let low = egui::Rect::from_min_max(egui::pos2(full.left(), full.bottom() - depth), full.max - vec2(0.0, 6.0));
            self.paint_visual(ui, low, self.theater_style(), 0.95);
        }
        ui.add_space(18.0);
        ui.horizontal_top(|ui| {
            ui.add_space(14.0);
            if let Some(t) = &track {
                let side = (full.height() - depth - 10.0).clamp(120.0, 300.0).min(full.width() * 0.3);
                picture(ui, tidal::image(t.cover.as_deref(), 640), side, false);
                ui.add_space(22.0);
            }
            ui.vertical(|ui| {
                let plain = |text: &str, size: f32, color: Color32| egui::Label::new(RichText::new(text).size(size).color(color)).truncate();
                let big = |text: &str, size: f32| egui::Label::new(RichText::new(text).font(semibold(size)).color(p().text)).truncate();
                match &track {
                    Some(t) => {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            ui.add(Icon::Play.image(p().accent, 13.0));
                            let word = if self.is_playing() { "NOW PLAYING IN" } else { "PAUSED IN" };
                            ui.label(RichText::new(format!("{word} {}", other.name().to_uppercase())).font(semibold(12.0)).color(p().accent));
                        });
                        ui.add_space(4.0);
                        ui.add(big(&t.title, 32.0));
                        ui.add(plain(&t.artist, 17.0, p().secondary));
                        ui.add(plain(&t.album, 14.0, p().dim));
                    }
                    None => {
                        ui.add_space(24.0);
                        ui.add(big(&format!("Nothing is playing in {}", other.name()), 28.0));
                        ui.add_space(4.0);
                        let text = match other {
                            _ if inside => "Play something on its website, and it shows up here.",
                            Other::YouTube => "Play something in YouTube Music in your browser, and it shows up here.",
                            Other::Spotify => "Play something in Spotify, and it shows up here.",
                        };
                        ui.label(RichText::new(text).size(15.0).color(p().secondary));
                    }
                }
                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    let button = |ui: &mut Ui, text: &str, first: bool| {
                        let (ink, fill) = if first { (p().window, p().text) } else { (p().text, p().surface_hover) };
                        let button = egui::Button::new(RichText::new(text).font(semibold(13.0)).color(ink)).fill(fill).corner_radius(16);
                        clickable(ui.add(button.min_size(vec2(0.0, 32.0)))).clicked()
                    };
                    if inside {
                        if button(ui, "Show the website", track.is_none()) {
                            actions.push(Action::Site(true));
                        }
                    } else if button(ui, &format!("Open {}", other.name()), track.is_none()) {
                        let _ = open::that(other.address());
                    }
                    if let Some(same) = same
                        && button(ui, "Play it on TIDAL instead", false)
                    {
                        actions.push(Action::PlayHere(Box::new(same)));
                    }
                    if button(ui, "Back to TIDAL", false) {
                        actions.push(Action::Unfollow);
                    }
                });
                if let Some(trouble) = trouble {
                    ui.add_space(8.0);
                    ui.label(RichText::new(trouble).size(13.0).color(p().danger));
                }
            });
        });
    }
}
