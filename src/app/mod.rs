pub mod equalizer;
mod follow;
mod library;
mod mini;
mod page;
mod panels;
mod panes;
mod playback;
mod theater;
mod views;
mod window;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use anyhow::Result;
use egui::{Key, Ui};
use fastframe_now_playing as np;

pub use library::Library;
pub use page::{Body, Head, Page, Source};
pub use window::surface_request;

use crate::art::Art;
use crate::cache;
use crate::dialogs::{self, Dialog};
use crate::lastfm::LastFm;
use crate::player::{Cmd, Player};
use crate::queue::Queue;
use crate::settings::Settings;
use crate::theme;
use crate::tidal::{self, Item, Lyrics, Quality, Tidal, Track};
use crate::view::{Sort, View};
use page::{History, Kept, load};

/// How long typing has to pause before searching, in seconds.
const SEARCH_PAUSE: f64 = 0.25;

/// What a finished background task does to the app, on the UI thread.
type Update = Box<dyn FnOnce(&mut App) + Send>;

fn then(update: impl FnOnce(&mut App) + Send + 'static) -> Update {
    Box::new(update)
}

pub enum Action {
    Open(Source),
    /// Open a page in place of the one showing, without a history entry: another edition of the
    /// same album, or results that refine the search showing.
    Replace(Source),
    Play(Source),
    /// Play these tracks from `index`, or shuffled (true) with that one first.
    PlayTracks(Vec<Track>, usize, bool),
    /// Queue a track next (true) or last.
    Enqueue(Track, bool),
    Jump(usize),
    Move(usize, usize),
    Remove(usize),
    /// Save something to the collection, or take it out.
    Save(Item, bool),
    /// Add a track to one of the user's playlists (by id).
    AddToPlaylist(String, u64),
    /// Remove the track at this position from one of the user's playlists.
    RemoveFromPlaylist(String, usize),
    /// Move a track of the user's playlist from one position to another.
    MoveInPlaylist(String, usize, usize),
    /// Move a playlist into a folder (by id; ROOT is the top level).
    MovePlaylist(String, String),
    DeletePlaylist(String),
    DeleteFolder(String),
    Dialog(Box<Dialog>),
    /// Show a track's credits (id and title).
    Credits(u64, String),
    CopyLink(String),
    ConnectLastFm,
    DisconnectLastFm,
    Toggle,
    Next,
    Prev,
    Seek(f64),
    Shuffle,
    Repeat,
    /// Sort by a column: then the other way, then back to the list's own order.
    Sort(Sort),
    ResetSort,
    /// Back (true) or forward through history.
    Step(bool),
    /// Open or close the settings.
    Settings,
    Quality(Quality),
    /// Show or hide the queue panel.
    Queue,
    /// Open or close the full-window lyrics.
    Lyrics,
    /// Steps to the visualizer's next style.
    Visualizer,
    /// Steps to the visualizer's next colours.
    VisualizerColors,
    /// The visualizer on the whole screen, or back.
    Theater,
    /// The mini player, or back.
    Mini,
    /// Follow what another app plays (see `follow`), or no more.
    Follow(crate::follow::Other),
    Unfollow,
    /// Show its website (true) or what plays there.
    Site(bool),
    /// Play this track here, in place of the same one in the app that is followed.
    PlayHere(Box<Track>),
    /// Play the playlist of another service at this place in the sidebar, or take it out.
    PlayLink(usize),
    RemoveLink(usize),
    CheckUpdates,
    /// Install the new version that was found.
    Update,
}

/// A sign-in in the browser. The address it lands on is taken from the clipboard once copied, or
/// pasted in by hand.
struct BrowserLogin {
    flow: tidal::Login,
    pasted: String,
    /// The clipboard as it was before, in case it still holds an older sign-in's address.
    before: Option<String>,
    /// When the clipboard was last looked at (egui time).
    looked: f64,
}

fn clipboard() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub struct App {
    rt: tokio::runtime::Runtime,
    ctx: egui::Context,
    tx: Sender<Update>,
    rx: Receiver<Update>,
    /// Where the sign-in, settings, queue and Last.fm files are kept.
    data: PathBuf,
    cache: PathBuf,
    settings: Settings,
    tidal: Option<Tidal>,
    /// A sign-in in the user's browser, waiting for the address it lands on.
    login: Option<BrowserLogin>,
    /// A sign-in in a window of its own is open.
    signing_in: bool,
    busy: bool,
    /// A line for the top bar, and whether it is an error.
    message: Option<(String, bool)>,
    player: Player,
    controls: np::NowPlaying,
    /// The playing track's cover, as its id there and its file once it has one.
    cover_file: (Option<String>, Option<PathBuf>),
    /// Until when that file is waited for, the next track's cover that was asked for, and the picture
    /// for a track without one.
    cover_wait: Option<std::time::Instant>,
    cover_next: Option<String>,
    cover_none: Option<PathBuf>,
    /// The track last sent to the player, which trails the queue while the next one loads, and how
    /// many were sent.
    sent: (Option<u64>, u64),
    /// What was lined up to follow it, its download, and the playing one's.
    lined: Option<playback::Lined>,
    coming: Option<cache::Download>,
    download: Option<cache::Download>,
    page: Option<Page>,
    history: History,
    /// Where the page scrolls to on its next frame: the top of a page just opened, or where a page
    /// from history was left.
    scroll_to: Option<f32>,
    kept: Kept,
    loading: bool,
    query: String,
    /// When to search for what's being typed (egui time), once typing pauses.
    search_due: Option<f64>,
    queue: Queue,
    /// Where the restored queue's current track was left, until it plays again.
    restored: Option<f64>,
    /// The track being listened to and when it started (Unix seconds), to scrobble when it ends.
    listening: Option<(Track, u64)>,
    library: Library,
    dialog: Option<Dialog>,
    queue_open: bool,
    lyrics_open: bool,
    /// The visualizer has the whole screen, and when the pointer last moved there (egui time).
    theater: bool,
    pointer_moved: f64,
    /// The window is the mini player, and until when a change of that is still under way (egui time).
    mini: bool,
    settling: f64,
    /// Something to do once the window has become what it is becoming, and when.
    after_that: Option<(f64, Action)>,
    /// A newer version, and whether it is being downloaded.
    update: Option<(crate::updates::Release, bool)>,
    /// The app that is followed, and whether its page shows.
    following: Option<follow::Following>,
    follow_open: bool,
    /// That page shows the app's website where it is inside this window, rather than what plays; and
    /// where that goes this frame.
    site: bool,
    site_place: Option<egui::Rect>,
    /// How loud that was just made, and when (egui time): the website says so itself a moment later.
    made_loud: Option<(f64, f64)>,
    /// The settings show in place of the page.
    settings_open: bool,
    /// Lyrics for a track id: None while they load, or why they couldn't be had.
    lyrics: Option<(u64, Option<Result<Lyrics, String>>)>,
    lyric_line: Option<usize>,
    tide: crate::widgets::Tide,
    analyzer: crate::spectrum::Analyzer,
    /// What Kitsune UI looks like, and when it was last looked at (egui time).
    kitsune: crate::skin::Kitsune,
    looked: f64,
    /// The picture behind the glass, and the playing cover's colour if the look follows it.
    backdrop: Option<crate::backdrop::Order>,
    cover_color: Option<egui::Color32>,
    /// The seek bar's position while it is being dragged.
    dragging: Option<f64>,
    /// The volume before muting, which unmuting goes back to.
    unmuted: Option<f32>,
    tray: Option<fastframe_tray::Tray>,
    hidden: bool,
    quitting: bool,
    /// Scrobbling, when `data/lastfm.txt` has an API account.
    lastfm: Option<LastFm>,
    discord: crate::discord::Discord,
    /// The palette files in `data/themes`, the shared ones among them.
    themes: fastframe_theme::Catalog<theme::Palette>,
}

impl App {
    /// The app in `home` (see `main::home`): `data` for small files, `cache` for audio and art.
    pub fn new(cc: &eframe::CreationContext<'_>, home: &Path, settings: Settings) -> Result<Self> {
        let ctx = cc.egui_ctx.clone();
        #[cfg(windows)]
        if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(cc)
            && let raw_window_handle::RawWindowHandle::Win32(window) = handle.as_raw()
        {
            crate::through::start(window.hwnd.get(), ctx.clone());
            mini::WINDOW.store(window.hwnd.get(), Relaxed);
        }
        let data = home.join("data");
        // The chosen theme is read now, so the first frame is already in its colours.
        let file = settings.theme.as_ref().and_then(|name| std::fs::read_to_string(theme::folder(&data).join(name)).ok());
        theme::install(&ctx, file.and_then(|text| fastframe_theme::parse_palette(&text).ok()).unwrap_or(theme::DARK));
        let mut themes = fastframe_theme::Catalog::default();
        themes.enable_desktop_themes(fastframe_theme::DesktopThemes {
            slug: "nightglass",
            omarchy_template: fastframe_theme::omarchy::BASE_TEMPLATE,
            omarchy_previous_templates: &[],
            presets: true,
        });
        crate::fonts::install(&ctx);
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let cache = home.join("cache");
        std::fs::create_dir_all(&cache)?;
        let art_dir = cache.join("art");
        let cover_none = crate::art::own(&art_dir);
        let evicting = (cache.clone(), art_dir.clone());
        rt.spawn_blocking(move || {
            let _ = cache::evict(&evicting.0, crate::CACHE_BYTES);
            let _ = cache::evict(&evicting.1, crate::ART_BYTES);
        });
        ctx.add_image_loader(Arc::new(Art::new(art_dir, rt.handle().clone())));
        let (tx, rx) = channel::<Update>();
        let player = Player::start(settings.device.clone(), {
            let (tx, ctx) = (tx.clone(), ctx.clone());
            move |event| {
                let _ = tx.send(then(move |app| app.player_event(event)));
                ctx.request_repaint();
            }
        });
        player.status.set_volume(settings.volume);
        player.status.equalizer.set(&settings.equalizer);
        let controls = np::NowPlaying::start(np::App::new("nightglass", "Nightglass"), {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        });
        let (queue, restored) = Queue::load(&data.join("queue.json")).map_or((Queue::default(), None), |(q, at)| (q, Some(at)));
        let mut app = Self {
            themes,
            busy: false,
            lastfm: LastFm::load(LastFm::path(&data)),
            discord: Default::default(),
            tray: window::tray(&ctx),
            rt,
            ctx,
            tx,
            rx,
            data,
            cache,
            settings,
            tidal: None,
            login: None,
            signing_in: false,
            message: None,
            player,
            controls,
            cover_file: (None, None),
            cover_wait: None,
            cover_next: None,
            cover_none,
            sent: (None, 0),
            lined: None,
            coming: None,
            download: None,
            page: None,
            history: History::default(),
            scroll_to: None,
            kept: Kept::default(),
            loading: true,
            query: String::new(),
            search_due: None,
            queue,
            restored,
            listening: None,
            library: Library::default(),
            dialog: None,
            queue_open: false,
            lyrics_open: false,
            theater: false,
            pointer_moved: 0.0,
            mini: false,
            settling: 0.0,
            after_that: None,
            update: None,
            following: None,
            follow_open: false,
            site: true,
            site_place: None,
            made_loud: None,
            settings_open: false,
            lyrics: None,
            lyric_line: None,
            tide: Default::default(),
            analyzer: Default::default(),
            kitsune: Default::default(),
            looked: 0.0,
            backdrop: None,
            cover_color: None,
            unmuted: None,
            dragging: None,
            hidden: false,
            quitting: false,
        };
        // Scrobbles left over from last time, if any.
        if let Some(lastfm) = app.scrobbler() {
            app.run(async move { lastfm.scrobble(None).await });
        }
        app.scan_themes();
        app.kitsune.refresh();
        app.apply_theme();
        if app.settings.updates {
            app.check_updates();
        }
        app.keep_checking();
        let session = tidal::session_path(&app.data);
        if session.exists() {
            app.sign_in(async move { Tidal::load(&session).await });
        }
        Ok(app)
    }

    /// Runs `task` in the background; what it returns is applied on the UI thread, and an error
    /// shows in the top bar.
    fn spawn(&self, task: impl Future<Output = Result<Update>> + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            let update = task.await.unwrap_or_else(|e| then(move |app| app.fail(format!("{e:#}"))));
            let _ = tx.send(update);
            ctx.request_repaint();
        });
    }

    /// A background call with no result; an error shows in the top bar.
    fn run(&self, task: impl Future<Output = Result<()>> + Send + 'static) {
        self.spawn(async move {
            task.await?;
            Ok(then(|_| {}))
        });
    }

    /// A change to the library: after `task`, the library is fetched again, and so is the open page
    /// if the change `shows` on it.
    fn changed(&self, task: impl Future<Output = Result<()>> + Send + 'static, notice: Option<String>, shows: impl Fn(&Source) -> bool) {
        let Some(tidal) = self.tidal.clone() else { return };
        let source = self.page.as_ref().map(|p| p.source.clone()).filter(|s| shows(s));
        self.spawn(async move {
            task.await?;
            let library = Library::load(&tidal).await?;
            let page = if let Some(source) = source { Some(load(tidal, source).await?) } else { None };
            Ok(then(move |app| {
                app.library = library;
                app.note(notice);
                // The page as it is now, in place: no history, and the same filter and sort.
                if let (Some(mut page), Some(open)) = (page, app.page.as_mut())
                    && page.source == open.source
                {
                    page.view = open.view.take();
                    *open = page;
                }
            }))
        });
    }

    /// Lists the palette files again, picking up any added or edited.
    fn scan_themes(&mut self) {
        let ctx = self.ctx.clone();
        let waker = fastframe_theme::Waker::new(move || ctx.request_repaint());
        self.themes.start(theme::folder(&self.data), self.settings.theme.clone(), &waker);
    }

    /// Plays a new queue, remembering the page it came from.
    fn start(&mut self, tracks: Vec<Track>, index: usize, shuffle: bool, from: Option<(Source, String)>) {
        if !tracks.is_empty() {
            let start = self.queue.replace(tracks, index, shuffle);
            self.queue.from = from;
            self.play(start);
        }
    }

    fn note(&mut self, notice: Option<String>) {
        if let Some(text) = notice {
            self.message = Some((text, false));
        }
    }

    fn fail(&mut self, error: String) {
        (self.busy, self.signing_in, self.loading, self.message) = (false, false, false, Some((error, true)));
    }

    /// Hidden in the tray or minimized: nothing drawn would be seen.
    fn out_of_sight(&self) -> bool {
        self.hidden || self.ctx.input(|i| i.viewport().minimized == Some(true))
    }

    /// Signs in with the account `signing` gives, showing that it's busy until then.
    fn sign_in(&mut self, signing: impl Future<Output = Result<Tidal>> + Send + 'static) {
        (self.busy, self.message) = (true, None);
        self.spawn(async move {
            let tidal = signing.await?;
            Ok(then(move |app| app.signed_in(tidal)))
        });
    }

    /// Signs in through a window of the app's own, which closes by itself once done. Where there is
    /// none to be had, the browser takes over.
    #[cfg(windows)]
    fn sign_in_here(&mut self) {
        (self.busy, self.signing_in, self.message) = (true, true, None);
        let (flow, session) = (tidal::Login::start(), tidal::session_path(&self.data));
        self.spawn(async move {
            let url = flow.url.clone();
            Ok(match tokio::task::spawn_blocking(move || crate::signin::ask(&url)).await? {
                Ok(Some(landed)) => {
                    let tidal = flow.finish(&landed, &session).await?;
                    then(move |app| app.signed_in(tidal))
                }
                Ok(None) => then(|app| (app.busy, app.signing_in) = (false, false)),
                Err(_) => then(|app| {
                    (app.busy, app.signing_in) = (false, false);
                    app.sign_in_browser();
                }),
            })
        });
    }

    #[cfg(not(windows))]
    fn sign_in_here(&mut self) {
        self.sign_in_browser();
    }

    fn sign_in_browser(&mut self) {
        let flow = tidal::Login::start();
        let _ = open::that(&flow.url);
        self.message = None;
        self.login = Some(BrowserLogin { flow, pasted: String::new(), before: clipboard(), looked: 0.0 });
    }

    fn signed_in(&mut self, tidal: Tidal) {
        (self.busy, self.signing_in, self.login) = (false, false, None);
        self.tidal = Some(tidal.clone());
        self.apply(Action::Open(Source::Home));
        self.spawn(async move {
            let library = Library::load(&tidal).await?;
            Ok(then(move |app| app.library = library))
        });
    }

    /// Shows a page, in its kind's remembered sort. The page it replaces goes into history, unless
    /// `replace` says not to, or the new page is a fresh copy of it.
    fn show(&mut self, mut page: Page, replace: bool) {
        page.view = page.source.sort_key().map(|key| View::new(key, self.settings.sorts.get(key).copied().unwrap_or_default()));
        let same = self.page.as_ref().is_some_and(|p| p.source == page.source);
        if !(same || replace) {
            self.scroll_to = Some(0.0);
        }
        self.history.open(&mut self.page, page, same || replace);
        // A page opened from the settings takes their place.
        (self.loading, self.settings_open, self.follow_open) = (false, false, false);
    }

    /// Steps through history like a browser.
    fn step(&mut self, back: bool) {
        self.history.step(&mut self.page, back);
        self.scroll_to = self.page.as_ref().map(|p| p.scroll);
    }

    /// What reopening restores: settings, window, queue and position.
    fn save_state(&self) {
        self.settings.save(&self.data);
        self.queue.save(&self.data.join("queue.json"), self.restored.unwrap_or_else(|| self.player.status.position()));
    }

    /// Searches once typing pauses (or at Enter), unless those results are already showing.
    fn search(&mut self, ctx: &egui::Context) {
        let Some(due) = self.search_due else { return };
        let now = ctx.input(|i| i.time);
        if now < due {
            return ctx.request_repaint_after(Duration::from_secs_f64(due - now));
        }
        self.search_due = None;
        let query = self.query.trim().to_string();
        // Results that refine the ones showing replace them, so typing doesn't fill the history.
        let searching = self.page.as_ref().map(|p| &p.source);
        if !query.is_empty() && !matches!(searching, Some(Source::Search(q)) if *q == query) {
            let refine = matches!(searching, Some(Source::Search(_)));
            self.apply(if refine { Action::Replace(Source::Search(query)) } else { Action::Open(Source::Search(query)) });
        }
    }

    /// Opens a page (see `Action::Open` and `Action::Replace`). A page kept from last time shows
    /// at once and is only fetched again once it's stale; opening the page showing fetches it again.
    fn open(&mut self, tidal: Tidal, source: Source, replace: bool) {
        (self.loading, self.message, self.lyrics_open) = (true, None, false);
        let showing = self.page.as_ref().map(|p| p.source.clone());
        let kept = if showing.as_ref() == Some(&source) { None } else { self.kept.get(&source) };
        // What must still be showing when the page arrives for it to go in: the page it refreshes or
        // replaces. Search results are checked against what's typed instead.
        let must_show = match &source {
            Source::Search(_) => None,
            _ if showing.as_ref() == Some(&source) || kept.is_some() => Some(source.clone()),
            _ if replace => showing,
            _ => None,
        };
        if let Some((page, fresh)) = kept {
            self.show(page, replace);
            if fresh {
                return;
            }
            self.loading = true;
        }
        self.spawn(async move {
            let page = load(tidal, source).await?;
            Ok(then(move |app| {
                app.kept.keep(&page);
                let moved_on = must_show.is_some_and(|must| app.page.as_ref().is_none_or(|p| p.source != must));
                let stale_search = matches!(&page.source, Source::Search(q) if *q != app.query.trim());
                if moved_on {
                    app.loading = false;
                } else if !stale_search {
                    app.show(page, replace);
                }
            }))
        });
    }

    fn apply(&mut self, action: Action) {
        let Some(tidal) = self.tidal.clone() else { return };
        let Some(action) = self.pass_on(action) else { return };
        match action {
            Action::Open(source) => self.open(tidal, source, false),
            Action::Replace(source) => self.open(tidal, source, true),
            Action::Play(source) => self.spawn(async move {
                let page = load(tidal, source).await?;
                let from = page.origin();
                let tracks = page.body.tracks().to_vec();
                Ok(then(move |app| match tracks.is_empty() {
                    true => app.fail("Nothing to play here.".into()),
                    false => app.start(tracks, 0, false, from),
                }))
            }),
            Action::PlayTracks(tracks, index, shuffle) => {
                let from = self.page.as_ref().and_then(Page::origin);
                self.start(tracks, index, shuffle, from);
            }
            Action::Enqueue(track, next) => {
                if !self.queue.enqueue(track, next) {
                    self.play(0);
                }
            }
            Action::Jump(i) => self.play(i),
            Action::Move(from, to) => self.queue.move_track(from, to),
            Action::Remove(i) => self.queue.remove(i),
            Action::Dialog(dialog) => self.dialog = Some(*dialog),
            Action::Credits(id, title) => self.spawn(async move {
                let credits = tidal.credits(id).await?;
                Ok(then(move |app| app.dialog = Some(Dialog::Credits(title, credits))))
            }),
            Action::CopyLink(link) => {
                self.ctx.copy_text(link);
                self.note(Some("Link copied".into()));
            }
            // The key and secret are read again here, in case they were added since Nightglass started.
            Action::ConnectLastFm => match self.lastfm.clone().or_else(|| LastFm::load(LastFm::path(&self.data))) {
                Some(lastfm) => {
                    self.note(Some("Approve Nightglass in the Last.fm page that just opened".into()));
                    self.spawn(async move {
                        let lastfm = lastfm.connect().await?;
                        Ok(then(move |app| {
                            app.note(lastfm.session.as_ref().map(|(_, user)| format!("Scrobbling to Last.fm as {user}")));
                            app.lastfm = Some(lastfm);
                        }))
                    });
                }
                None => self.fail(format!("Add your Last.fm API key and secret to {} first", LastFm::path(&self.data).display())),
            },
            Action::DisconnectLastFm => {
                if let Some(Err(e)) = self.lastfm.as_mut().map(LastFm::disconnect) {
                    self.fail(format!("{e:#}"));
                }
            }
            // A queue restored from last time starts where it was left.
            Action::Toggle => match (self.restored, self.queue.index) {
                (Some(at), Some(i)) => self.play_at(i, Some((at, true))),
                _ => self.player.send(Cmd::Toggle),
            },
            Action::Next => self.next(),
            Action::Prev => self.prev(),
            Action::Seek(seconds) if self.restored.is_some() => self.restored = Some(seconds),
            Action::Seek(seconds) => {
                self.player.send(Cmd::Seek(seconds));
                self.tell_position_soon();
            }
            Action::Shuffle => self.queue.set_shuffle(!self.queue.shuffled()),
            Action::Repeat => self.queue.cycle_repeat(),
            Action::Sort(_) | Action::ResetSort => {
                if let Some(view) = self.page.as_mut().and_then(|p| p.view.as_mut()) {
                    (view.sort, view.reverse) = match action {
                        Action::Sort(sort) if view.sort != sort => (sort, false),
                        Action::Sort(sort) if !view.reverse => (sort, true),
                        _ => (Sort::Added, false),
                    };
                    self.settings.sorts.insert(view.key.into(), (view.sort, view.reverse));
                    self.settings.save(&self.data);
                }
            }
            // Back from the settings closes them.
            Action::Step(_) if self.settings_open => self.settings_open = false,
            Action::Step(true) if self.follow_open => self.follow_open = false,
            Action::Step(back) => {
                (self.lyrics_open, self.follow_open) = (false, false);
                self.step(back);
            }
            Action::Settings => {
                (self.settings_open, self.lyrics_open) = (!self.settings_open, false);
                if self.settings_open {
                    self.scan_themes();
                }
            }
            Action::Quality(quality) => {
                self.settings.quality = quality;
                self.settings.save(&self.data);
                // Reload the current track in the new quality, as it was: same spot, playing or
                // paused. A track restored from last time isn't loaded yet, so it just waits.
                if let (None, Some(i)) = (self.restored, self.queue.index) {
                    let status = &self.player.status;
                    self.play_at(i, Some((status.position(), status.playing.load(Relaxed))));
                }
            }
            Action::Queue => self.queue_open = !self.queue_open,
            Action::Visualizer => {
                self.settings.visualizer = self.settings.visualizer.next();
                if self.theater && self.settings.visualizer == crate::visual::Style::Off {
                    self.settings.visualizer = self.settings.visualizer.next();
                }
                self.settings.save(&self.data);
            }
            Action::VisualizerColors => {
                self.settings.visualizer_colors = self.settings.visualizer_colors.next();
                self.settings.save(&self.data);
            }
            Action::Theater => {
                // One change of the window at a time.
                if self.mini {
                    self.set_mini(false);
                    self.after_that = Some((self.ctx.input(|i| i.time) + 0.4, Action::Theater));
                } else {
                    self.set_theater(!self.theater);
                }
            }
            Action::Mini if self.theater => {
                self.set_theater(false);
                self.after_that = Some((self.ctx.input(|i| i.time) + 0.4, Action::Mini));
            }
            Action::Mini => self.set_mini(!self.mini),
            Action::Follow(other) => self.follow(other),
            Action::Unfollow => self.unfollow(false),
            Action::Site(on) => (self.site, self.follow_open) = (on, true),
            Action::PlayHere(track) => self.start(vec![*track], 0, false, None),
            Action::PlayLink(at) => self.play_link(at),
            Action::RemoveLink(at) => {
                if at < self.settings.links.len() {
                    self.settings.links.remove(at);
                    self.settings.save(&self.data);
                }
            }
            Action::CheckUpdates => {
                crate::updates::note("Looking for a new version...");
                self.check_updates();
            }
            Action::Update => self.install_update(),
            Action::Lyrics => {
                (self.lyrics_open, self.lyric_line) = (!self.lyrics_open, None);
                // Lyrics that couldn't be had are asked for again.
                if matches!(self.lyrics, Some((_, Some(Err(_))))) {
                    self.lyrics = None;
                }
            }
            library => self.edit(tidal, library),
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        #[cfg(windows)]
        crate::leave::hide(mini::WINDOW.load(Relaxed));
        crate::leave::soon(Duration::from_secs(8));
        crate::through::stop();
        // The website closes as it should, which keeps its sign-in.
        self.following = None;
        if let Some(gl) = gl {
            crate::glass::close(gl);
        }
        self.save_state();
        if let Some(scrobble) = self.finish_listening(self.player.status.position()) {
            let _ = self.rt.block_on(tokio::time::timeout(Duration::from_secs(3), scrobble));
        }
        // Last, as the setup waits only so long for the app to be gone.
        if let Some((release, _)) = self.update.take().filter(|_| self.settings.updates) {
            let _ = release.start(false);
        }
        // Everything is saved: what else there is to put away has this long.
        crate::leave::soon(Duration::from_secs(2));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        while let Ok(update) = self.rx.try_recv() {
            update(self);
        }
        let ctx = ui.ctx().clone();
        if self.themes.poll() {
            self.apply_theme();
        }
        self.search(&ctx);
        self.line_up();
        self.media_keys();
        crate::art::sweep(&ctx);
        self.tend_backdrop();
        if !self.theater && !crate::skin::skin().plain() {
            crate::glass::pane(ui, ctx.content_rect(), crate::glass::Part::Ground, None, None);
        }
        if self.tidal.is_none() {
            // The window's own business (closing to the tray and the like) goes on here too.
            self.window(&ctx, &mut Vec::new());
            // Signed out, the new version waits for the settings.
            window::title_bar(ui, None, None);
            self.login_ui(ui);
            return window::resize_edges(&ctx);
        }
        let mut actions = Vec::new();
        self.window(&ctx, &mut actions);
        self.keys(ui, &mut actions);
        if let Some((due, _)) = &self.after_that {
            let left = due - ctx.input(|i| i.time);
            if left <= 0.0 {
                actions.extend(self.after_that.take().map(|(_, action)| action));
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            }
        }
        self.tend_follow();
        self.fetch_lyrics();
        // While the lyrics are open the window takes on the artwork's colour, as in Tidal.
        let cover = self.shown().filter(|_| self.lyrics_open || self.theater).and_then(|t| tidal::image(t.cover.as_deref(), 640));
        let mood = cover.and_then(|url| crate::art::tint(&url));
        // The bar takes the tint too, where its text stays light on it.
        self.measure(&ctx);
        if !self.theater && !self.mini {
            let update =
                self.update.as_ref().map(|(release, coming)| if *coming { "Updating...".to_string() } else { format!("Update to {}", release.version) });
            if window::title_bar(ui, mood, update.as_deref()) {
                actions.push(Action::Update);
            }
            self.player_bar(ui, mood.filter(|_| theme::p().dark), &mut actions);
        }
        if self.mini {
            self.mini_ui(ui, &mut actions);
        } else if self.theater {
            self.theater_ui(ui, mood, &mut actions);
        } else if self.lyrics_open {
            self.now_playing(ui, mood, &mut actions);
        } else {
            self.sidebar(ui, &mut actions);
            self.queue_panel(ui, &mut actions);
            let before = self.settings_open.then(|| self.settings.clone());
            self.content(ui, &mut actions);
            if let Some(before) = before.filter(|before| *before != self.settings) {
                self.settings_changed(&before);
            }
        }
        self.drag_label(&ctx);
        if let Some(dialog) = &mut self.dialog
            && let Some(accepted) = dialogs::show(&ctx, dialog)
        {
            match (self.dialog.take(), accepted) {
                (Some(Dialog::Confirm { then, .. }), true) => actions.push(then),
                (Some(Dialog::Form(form)), true) => self.save_form(form),
                (Some(Dialog::About { open: Some(to), .. }), true) => actions.push(Action::Open(to)),
                _ => {}
            }
        }
        for action in actions {
            self.apply(action);
        }
        self.place_site();
        self.wake_while_playing();
        window::resize_edges(&ctx);
    }
}

impl App {
    /// Space plays and pauses, Escape closes the lyrics; the mouse's side buttons, Alt+arrows and
    /// the keyboard's Back key step through history, as in a web browser.
    fn keys(&self, ui: &Ui, actions: &mut Vec<Action>) {
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        ui.input(|i| {
            if i.key_pressed(Key::Space) && !typing {
                actions.push(Action::Toggle);
            }
            let watching = (self.lyrics_open || self.theater) && !typing && i.modifiers.is_none();
            if i.key_pressed(Key::V) && watching {
                actions.push(Action::Visualizer);
            }
            if i.key_pressed(Key::C) && watching {
                actions.push(Action::VisualizerColors);
            }
            // As the key went down: a quick press is over by now.
            let mini = |e: &egui::Event| matches!(e, egui::Event::Key { key: Key::M, pressed: true, repeat: false, modifiers, .. } if modifiers.command);
            if i.events.iter().any(mini) {
                actions.push(Action::Mini);
            }
            if i.key_pressed(Key::F11) || (i.key_pressed(Key::Escape) && self.theater) {
                actions.push(Action::Theater);
            } else if i.key_pressed(Key::Escape) && self.lyrics_open {
                actions.push(Action::Lyrics);
            }
            let alt = |key| i.modifiers.alt && i.key_pressed(key);
            if i.pointer.button_pressed(egui::PointerButton::Extra1) || alt(Key::ArrowLeft) || i.key_pressed(Key::BrowserBack) {
                actions.push(Action::Step(true));
            }
            if i.pointer.button_pressed(egui::PointerButton::Extra2) || alt(Key::ArrowRight) {
                actions.push(Action::Step(false));
            }
        });
    }

    /// Looks for a newer version. A look that fails says so only in the settings. If updates are on,
    /// what it finds is downloaded too, to be installed when the app closes.
    fn check_updates(&mut self) {
        self.spawn(async {
            let found = crate::updates::check().await;
            Ok(then(move |app| match found {
                Ok(Some(release)) => app.found_update(release),
                Ok(None) => crate::updates::note("This is the newest version"),
                Err(e) => crate::updates::note(format!("Couldn't look for a new version: {e:#}")),
            }))
        });
    }

    fn found_update(&mut self, mut release: crate::updates::Release) {
        // Known already, and here or on its way.
        if let Some((known, coming)) = &self.update
            && (*coming || known.version == release.version)
        {
            return crate::updates::note(known.words());
        }
        let version = release.version.clone();
        crate::updates::note(release.words());
        self.update = Some((release.clone(), false));
        if self.settings.updates {
            self.spawn(async move {
                // The button tries again, and says what is wrong.
                let here = release.fetch().await.unwrap_or(false);
                Ok(then(move |app| {
                    if here && app.update.as_ref().is_some_and(|(known, coming)| !coming && known.version == version) {
                        crate::updates::note(release.words());
                        app.update = Some((release, false));
                    }
                }))
            });
        }
    }

    /// Looks for a newer version every now and then, for as long as the app runs.
    fn keep_checking(&self) {
        self.spawn(async {
            tokio::time::sleep(Duration::from_secs(600)).await;
            Ok(then(|app| {
                if app.settings.updates {
                    app.check_updates();
                }
                app.keep_checking();
            }))
        });
    }

    /// Gets the new version's setup and makes way for it, or shows its page where this copy
    /// can't be replaced.
    fn install_update(&mut self) {
        let Some((release, coming)) = &mut self.update else { return };
        if std::mem::replace(coming, true) {
            return;
        }
        let mut release = release.clone();
        self.spawn(async move {
            let started = match release.fetch().await {
                Ok(true) => release.start(true).map(|()| true),
                other => other,
            };
            Ok(then(move |app| {
                app.update = Some((release.clone(), false));
                match started {
                    Ok(true) => {
                        // Not once more on the way out.
                        app.update = None;
                        app.quitting = true;
                        app.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Ok(false) => _ = open::that(&release.page),
                    Err(e) => app.message = Some((format!("Update: {e:#}"), true)),
                }
            }))
        });
    }

    /// The playing track's lyrics, fetched once the lyrics view is open.
    fn fetch_lyrics(&mut self) {
        self.no_lyrics();
        if self.lyrics_open
            && let (Some(id), Some(tidal)) = (self.shown().map(|t| t.id).filter(|id| *id != 0), self.tidal.clone())
            && self.lyrics.as_ref().is_none_or(|(loaded, _)| *loaded != id)
        {
            self.lyrics = Some((id, None));
            self.spawn(async move {
                let lyrics = tidal.lyrics(id).await.map_err(|e| format!("{e:#}"));
                Ok(then(move |app| (app.lyrics, app.lyric_line) = (Some((id, Some(lyrics))), None)))
            });
        }
    }

    /// What the settings page changed takes effect, and is kept.
    fn settings_changed(&mut self, before: &Settings) {
        if before.device != self.settings.device {
            self.player.send(Cmd::Device(self.settings.device.clone()));
        }
        self.apply_theme();
        if (before.inside, before.block_ads) != (self.settings.inside, self.settings.block_ads) {
            self.refollow();
        }
        if before.normalize != self.settings.normalize {
            self.apply_gain();
        }
        self.player.status.equalizer.set(&self.settings.equalizer);
        self.settings.save(&self.data);
    }

    /// The clock moves once a second; open lyrics also wake for their next line. Nothing to redraw
    /// while the window can't be seen.
    fn wake_while_playing(&self) {
        if self.is_playing() && !self.out_of_sight() {
            let position = self.position();
            let lyrics = self.lyrics.as_ref().and_then(|(_, l)| l.as_ref()?.as_ref().ok()).filter(|_| self.lyrics_open);
            let next_line = lyrics.and_then(|l| l.synced.iter().find(|(at, _)| *at > position)).map(|(at, _)| at - position);
            self.ctx.request_repaint_after(Duration::from_secs_f64(next_line.unwrap_or(1.0).clamp(0.02, 1.0)));
        }
    }
}
