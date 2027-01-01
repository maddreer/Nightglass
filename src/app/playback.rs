use std::future::Future;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use anyhow::Result;
use fastframe_now_playing as np;

use super::{Action, App, Source, then};
use crate::cache;
use crate::decode::Decoder;
use crate::lastfm;
use crate::player::{Cmd, Event, Opened};
use crate::queue::Repeat;
use crate::tidal;

/// What is to follow the playing track: which, over which, how loud, and with how much overlap.
#[derive(Clone, PartialEq)]
pub(super) struct Lined {
    /// The track it follows, by id and by how many were sent before.
    after: (u64, u64),
    id: u64,
    quality: tidal::Quality,
    gain: f32,
    fade: f32,
}

/// How long a new track waits for its cover before the system is told of it without.
const COVER_WAIT: Duration = Duration::from_secs(4);

impl App {
    pub(super) fn play(&mut self, index: usize) {
        self.play_at(index, None);
    }

    /// Plays the track at `index`, or with `resume`, picks it up at that position, playing or
    /// paused: a track reloaded in another quality, or the queue restored from last time.
    pub(super) fn play_at(&mut self, index: usize, resume: Option<(f64, bool)>) {
        let Some(tidal) = self.tidal.clone() else { return };
        self.unfollow(true);
        self.restored = None;
        // Picking a track up again is still the same listen.
        if resume.is_none() {
            self.scrobble(self.player.status.position());
        }
        self.lined = None;
        self.queue.index = Some(index);
        self.message = None;
        let (dir, quality) = (self.cache.clone(), self.settings.quality);
        let id = self.queue.tracks[index].id;
        let next = self.queue.tracks.get(index + 1).map(|t| t.id);
        cache::keep_only(&[id, next.unwrap_or(id)].map(|id| cache::path(&dir, id, quality)));
        let evicting = dir.clone();
        self.rt.spawn_blocking(move || cache::evict(&evicting, crate::CACHE_BYTES));
        self.spawn(async move {
            let reader = crate::stream::track(&tidal, &dir, id, quality)?;
            let download = reader.download();
            // Opening reads the stream's first bytes, so it happens here rather than on the audio thread.
            let decoder = tokio::task::spawn_blocking(move || Decoder::open(reader)).await??;
            Ok(then(move |app| {
                app.download = Some(download);
                app.ready(id, Box::new(decoder), resume)
            }))
        });
    }

    /// A track opened and ready: it plays (or waits, paused, after a quality change), and its listen begins.
    fn ready(&mut self, id: u64, decoder: Box<Decoder>, resume: Option<(f64, bool)>) {
        if self.queue.current().is_none_or(|t| t.id != id) {
            return;
        }
        let gain = self.queue.current().map_or(1.0, |t| self.gain(t));
        let (at, play) = resume.map_or((None, true), |(at, play)| (Some(at), play));
        self.player.send(Cmd::Load((decoder, gain), play, at.filter(|at| *at > 0.05)));
        self.sent = (Some(id), self.sent.1 + 1);
        self.tell_position_soon();
        self.listen();
    }

    /// The current track's listen begins, unless it is still going on.
    fn listen(&mut self) {
        if self.listening.is_none()
            && let Some(track) = self.queue.current().cloned()
        {
            self.listening = Some((track.clone(), tidal::now()));
            if let Some(lastfm) = self.scrobbler() {
                self.run(async move { lastfm.now_playing(&track).await });
            }
        }
    }

    /// Once a frame: opens what follows the playing track as soon as that one is downloaded, and has
    /// it wait in line, so that it starts right as the last one ends, or fades in over it.
    pub(super) fn line_up(&mut self) {
        let (Some(tidal), Some(playing), Some(download)) = (self.tidal.clone(), self.queue.current(), self.download.clone()) else { return };
        // Not before the player has the current one.
        if self.restored.is_some() || self.sent.0 != Some(playing.id) {
            return;
        }
        let index = if self.queue.repeat == Repeat::One { self.queue.index } else { self.queue.after() };
        let wanted = index.and_then(|i| self.queue.tracks.get(i)).map(|next| {
            // Next to each other on an album: one may run into the other already.
            let together = self.settings.albums_whole && next.album_id.is_some() && next.album_id == playing.album_id && !self.queue.shuffled();
            let short = playing.duration.min(next.duration) as f32 / 3.0;
            let fade = if together || next.id == playing.id { 0.0 } else { self.settings.crossfade.min(short) };
            Lined { after: (playing.id, self.sent.1), id: next.id, quality: self.settings.quality, gain: self.gain(next), fade }
        });
        if self.lined == wanted {
            return;
        }
        if self.lined.is_some() {
            self.player.send(Cmd::Next(None));
        }
        self.lined = wanted.clone();
        let Some(wanted) = wanted else { return };
        let dir = self.cache.clone();
        self.spawn(async move {
            // It doesn't slow the playing one down.
            download.finished().await;
            let reader = crate::stream::track(&tidal, &dir, wanted.id, wanted.quality)?;
            let download = reader.download();
            // The track may be gone from TIDAL; that is said when its turn comes.
            let Ok(decoder) = tokio::task::spawn_blocking(move || Decoder::open(reader)).await? else { return Ok(then(|_| ())) };
            Ok(then(move |app| {
                if app.lined.as_ref() == Some(&wanted) {
                    let opened: Opened = (Box::new(decoder), wanted.gain);
                    app.player.send(Cmd::Next(Some((opened, wanted.fade))));
                    app.coming = Some(download);
                }
            }))
        });
    }

    /// The track lined up is heard now; the last one was left at `ended`.
    fn advanced(&mut self, ended: f64) {
        self.scrobble(ended);
        let Some(lined) = self.lined.take() else { return };
        let follows = if self.queue.repeat == Repeat::One { self.queue.index } else { self.queue.after() };
        let at = follows.filter(|i| self.queue.tracks.get(*i).is_some_and(|t| t.id == lined.id));
        self.queue.index = at.or_else(|| self.queue.tracks.iter().position(|t| t.id == lined.id));
        self.sent = (Some(lined.id), self.sent.1 + 1);
        if let Some(download) = self.coming.take() {
            self.download = Some(download);
        }
        self.lyric_line = None;
        let dir = self.cache.clone();
        self.rt.spawn_blocking(move || cache::evict(&dir, crate::CACHE_BYTES));
        self.listen();
        self.tell_position_soon();
    }

    /// After a jump the media controls hear the new position even while the window is hidden and
    /// draws nothing by itself: a moment later, as they take one a second.
    pub(super) fn tell_position_soon(&self) {
        self.ctx.request_repaint_after(Duration::from_millis(1100));
    }

    pub(super) fn player_event(&mut self, event: Event) {
        match event {
            Event::Ended if self.queue.repeat == Repeat::One => {
                if let Some(i) = self.queue.index {
                    self.play(i);
                }
            }
            Event::Ended => self.next(),
            Event::Advanced(ended) => self.advanced(ended),
            // It is sent again with the next frame.
            Event::Forgotten => self.lined = None,
            Event::Error(e) => self.fail(e),
        }
    }

    /// The scale that brings a track to TIDAL's loudness, if that is wanted.
    fn gain(&self, track: &tidal::Track) -> f32 {
        track.gain.filter(|_| self.settings.normalize).unwrap_or(1.0)
    }

    pub(super) fn apply_gain(&self) {
        if let Some(t) = self.queue.current() {
            self.player.send(Cmd::Gain(self.gain(t)));
            // What waits to be heard has the old loudness: it is made again.
            if self.restored.is_none() && self.download.as_ref().is_some_and(cache::Download::done) {
                self.player.send(Cmd::Seek(self.player.status.position()));
            }
        }
    }

    pub(super) fn scrobbler(&self) -> Option<lastfm::LastFm> {
        self.lastfm.clone().filter(|l| l.session.is_some())
    }

    /// A scrobble for the track that was playing, if enough of it played.
    pub(super) fn finish_listening(&mut self, played: f64) -> Option<impl Future<Output = Result<()>> + Send + 'static> {
        let (track, started) = self.listening.take()?;
        let lastfm = self.scrobbler()?;
        lastfm::counts(&track, played).then_some(async move { lastfm.scrobble(Some((&track, started))).await })
    }

    fn scrobble(&mut self, played: f64) {
        if let Some(scrobble) = self.finish_listening(played) {
            self.run(scrobble);
        }
    }

    pub(super) fn stop(&mut self) {
        self.scrobble(self.player.status.position());
        self.lined = None;
        self.queue.index = None;
        self.player.send(Cmd::Stop);
    }

    /// The next track, or radio from the last one when the queue runs out (autoplay), unless the
    /// queue was a radio already: that ends where it ends.
    pub(super) fn next(&mut self) {
        let radio = matches!(self.queue.from, Some((Source::TrackRadio(_) | Source::ArtistRadio(_), _)));
        match (self.queue.after(), self.queue.current().map(|t| t.id), self.tidal.clone()) {
            (Some(i), ..) => self.play(i),
            (None, Some(id), Some(tidal)) if !radio => self.spawn(async move {
                let radio = tidal.track_radio(id).await?;
                Ok(then(move |app| {
                    if app.queue.current().is_some_and(|t| t.id == id) {
                        match app.queue.extend_new(radio) {
                            Some(i) => app.play(i),
                            None => app.stop(),
                        }
                    }
                }))
            }),
            _ => self.stop(),
        }
    }

    pub(super) fn prev(&mut self) {
        match self.queue.index {
            Some(i) if i > 0 && self.player.status.position() < 3.0 => self.play(i - 1),
            Some(_) => {
                self.player.send(Cmd::Seek(0.0));
                self.tell_position_soon();
            }
            None => {}
        }
    }

    /// The system's media keys and overlay, commands in and what is playing out; and what is playing
    /// on Discord.
    pub(super) fn media_keys(&mut self) {
        // What plays on a website in this window is Nightglass's to announce, too.
        let inside = self.following.as_ref().is_some_and(|f| f.is_inside());
        let playing = if inside { self.is_playing() } else { self.player.status.playing.load(Relaxed) };
        for command in self.controls.commands() {
            // These buttons are for Nightglass's own music: it is back with them.
            if !inside && matches!(command, np::Command::PlayPause | np::Command::Play | np::Command::Next | np::Command::Previous) {
                self.unfollow(true);
            }
            match command {
                np::Command::PlayPause => self.apply(Action::Toggle),
                np::Command::Play if !playing => self.apply(Action::Toggle),
                np::Command::Pause | np::Command::Stop if playing => self.apply(Action::Toggle),
                np::Command::Next if inside => self.apply(Action::Next),
                np::Command::Previous if inside => self.apply(Action::Prev),
                np::Command::Next => self.next(),
                np::Command::Previous => self.prev(),
                np::Command::SetPosition { position, .. } => self.apply(Action::Seek(position.as_secs_f64())),
                np::Command::Raise => self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus),
                _ => {}
            }
        }
        let current = if inside { self.shown() } else { self.queue.current().cloned() };
        let playback = match (&current, playing) {
            (None, _) => np::Playback::Stopped,
            (Some(_), true) => np::Playback::Playing,
            (Some(_), false) => np::Playback::Paused,
        };
        // The cover as a file, which is all that Windows takes.
        let cover = current.as_ref().and_then(|t| t.cover.clone());
        if self.cover_file.0 != cover {
            self.cover_file = (cover.clone(), None);
            self.cover_wait = None;
            if let Some(uri) = tidal::image(cover.as_deref(), 640) {
                self.cover_wait = Some(Instant::now() + COVER_WAIT);
                let dir = self.cache.join("art");
                self.spawn(async move {
                    let file = crate::art::file(dir, uri).await;
                    Ok(super::then(move |app| {
                        if app.cover_file.0 == cover {
                            app.cover_file.1 = file;
                            app.cover_wait = None;
                        }
                    }))
                });
            }
        }
        // The next track's cover is there before its turn.
        let next = self.queue.after().and_then(|i| self.queue.tracks.get(i)).and_then(|t| t.cover.clone());
        if self.cover_wait.is_none() && self.cover_next != next {
            self.cover_next = next.clone();
            if let Some(uri) = tidal::image(next.as_deref(), 640) {
                let dir = self.cache.join("art");
                self.rt.spawn(crate::art::file(dir, uri));
            }
        }
        // The controls are told every frame; they pass on what changed, and the position now and
        // then. Until the track's own sound is in, the player still has the last one's position.
        let at = match self.restored {
            _ if inside => self.position(),
            Some(at) => at,
            None if current.as_ref().map(|t| t.id) == self.sent.0 && self.player.status.loads.load(Relaxed) == self.sent.1 => self.player.status.position(),
            None => 0.0,
        };
        let track = current.as_ref().map(|t| np::Track {
            // On a website songs have no number.
            id: if inside { format!("{} {}", t.title, t.artist) } else { t.id.to_string() },
            title: t.title.clone(),
            artists: vec![t.artist.clone()],
            album: t.album.clone(),
            duration: Some(Duration::from_secs(t.duration.into())),
            // Without one of its own it gets Nightglass's, or it would keep the last track's.
            art_file: self.cover_file.1.clone().or_else(|| self.cover_none.clone()),
            art_url: tidal::image(t.cover.as_deref(), 640),
            ..Default::default()
        });
        // A track is announced together with its cover. Windows goes on showing the last cover until it
        // is given another, and some of what reads it (Kitsune UI) looks only once, as the title changes.
        let left = self.cover_wait.map_or(Duration::ZERO, |until| until.saturating_duration_since(Instant::now()));
        if self.following.as_ref().is_some_and(|f| f.waits()) {
            self.ctx.request_repaint_after(Duration::from_millis(200));
        } else if left.is_zero() {
            self.controls.update(np::State { playback, track, position: Duration::from_secs_f64(at.max(0.0)), ..Default::default() });
        } else {
            self.ctx.request_repaint_after(left);
        }
        let started = tidal::now() as i64 - at.round() as i64;
        // Discord links to TIDAL, so it has to be there.
        self.discord.show(current.as_ref().filter(|t| playing && t.id != 0 && self.settings.discord).map(|t| (t, started)));
    }
}
