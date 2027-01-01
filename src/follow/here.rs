//! How Windows tells what other programs play, passes on their buttons, and lets them be heard.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode as Mode;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Error, Interface, Ref, Result};

use super::{Now, Order, Other, Shared};
use crate::queue::Repeat;
use crate::spectrum::Tap;

/// How often it looks what is playing.
const LOOK: Duration = Duration::from_millis(250);
/// When a new song's cover is read: some apps bring it after the title, or the last one's at first.
const COVER: [Duration; 4] = [Duration::ZERO, Duration::from_millis(700), Duration::from_secs(2), Duration::from_secs(5)];
/// How long something just opened is waited for.
const EXPECT: Duration = Duration::from_secs(20);
/// A cover bigger than this isn't one.
const BIG: u64 = 16 << 20;

/// What the thread that listens has to know.
#[derive(Default)]
struct Heard {
    over: AtomicBool,
    playing: AtomicBool,
    /// The program to listen to, or 0 when it isn't known: then to all but this one.
    program: AtomicU32,
}

pub fn start(other: Other, art: PathBuf, shared: Arc<Mutex<Shared>>, tap: Arc<Tap>, orders: Receiver<Order>, ctx: egui::Context) {
    let heard = Arc::new(Heard::default());
    let listening = {
        let (heard, shared) = (heard.clone(), shared.clone());
        std::thread::Builder::new().name("hear another app".into()).spawn(move || listen(&heard, &tap, &shared))
    };
    let watching = std::thread::Builder::new().name("follow another app".into()).spawn(move || {
        watch(other, &art, &shared, &heard, &orders, &ctx);
        heard.over.store(true, Relaxed);
    });
    // Without threads there is nothing to be done about it either.
    drop((listening, watching));
}

/// What Windows says about it, or at least its number.
fn words(e: &Error) -> String {
    Some(e.message()).filter(|m| !m.trim().is_empty()).unwrap_or_else(|| format!("error {:#010x}", e.code().0))
}

fn free() {
    // SAFETY: each thread of this module says once how it uses COM.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

fn watch(other: Other, art: &Path, shared: &Mutex<Shared>, heard: &Heard, orders: &Receiver<Order>, ctx: &egui::Context) {
    free();
    let mut manager = None;
    let mut eye = Eye { other, art, id: String::new(), last: None, since: Instant::now(), read: 0, expect: None };
    loop {
        let order = match orders.recv_timeout(LOOK) {
            Ok(order) => Some(order),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let got = match &manager {
            Some(manager) => eye.look(manager, order, heard),
            None => Manager::RequestAsync().and_then(|m| m.join()).and_then(|m| eye.look(manager.insert(m), order, heard)),
        };
        let (now, trouble) = match got {
            Ok(now) => (now, None),
            Err(e) => {
                manager = None;
                (None, Some(format!("Windows doesn't say what is playing: {}", words(&e))))
            }
        };
        heard.playing.store(now.as_ref().is_some_and(|n| n.playing), Relaxed);
        let mut shared = shared.lock().unwrap();
        // The clock goes on by itself: only what it can't know is news.
        let news = match (&shared.now, &now) {
            (Some(a), Some(b)) => {
                let same = Now { position: b.position, at: b.at, ..a.clone() } == *b;
                !same || (a.position() - b.position()).abs() > 0.7
            }
            (None, None) => false,
            _ => true,
        };
        if news {
            shared.now = now;
        }
        let trouble_news = trouble.is_some() && shared.trouble != trouble;
        if trouble_news {
            shared.trouble = trouble;
        }
        drop(shared);
        if news || trouble_news {
            ctx.request_repaint();
        }
    }
}

struct Eye<'a> {
    other: Other,
    art: &'a Path,
    /// The app it was last, by the name Windows has for it.
    id: String,
    last: Option<Now>,
    /// Since when the song is this one, and how often its cover was read.
    since: Instant,
    read: usize,
    /// The song that was there before another is to come, and since when.
    expect: Option<(String, Instant)>,
}

impl Eye<'_> {
    fn look(&mut self, manager: &Manager, order: Option<Order>, heard: &Heard) -> Result<Option<Now>> {
        let Some(session) = self.pick(manager)? else {
            if matches!(order, Some(Order::Expect)) {
                self.expect = Some((String::new(), Instant::now()));
            }
            self.last = None;
            return Ok(None);
        };
        let id = session.SourceAppUserModelId()?.to_string();
        if id != self.id || heard.program.load(Relaxed) == 0 && self.read < COVER.len() {
            heard.program.store(program(&id).and_then(|name| root(&name)).unwrap_or(0), Relaxed);
            self.id = id;
        }
        if let Some(order) = order {
            // One that is refused changes nothing, and shows as such.
            let _ = self.pass_on(&session, order);
        }
        let now = self.read(&session);
        // An app that is just closing: gone with the next look.
        let now = now.unwrap_or(None);
        if let (Some(now), Some((before, since))) = (&now, &self.expect) {
            if since.elapsed() > EXPECT || (now.playing && now.title != *before) {
                self.expect = None;
            } else if now.title != *before {
                let _ = session.TryPlayAsync();
                self.expect = None;
            }
        }
        self.last.clone_from(&now);
        Ok(now)
    }

    /// The session of the app that is followed.
    fn pick(&self, manager: &Manager) -> Result<Option<Session>> {
        let mut best: Option<(u32, Session)> = None;
        for session in manager.GetSessions()? {
            let Ok(id) = session.SourceAppUserModelId() else { continue };
            let id = id.to_string();
            let Some(mut score) = fits(self.other, &id) else { continue };
            score += u32::from(session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == Status::Playing)) * 2;
            score += u32::from(id == self.id);
            if best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, session));
            }
        }
        Ok(best.map(|(_, session)| session))
    }

    fn pass_on(&mut self, session: &Session, order: Order) -> Result<()> {
        // None of them is waited for: what comes of it shows at the next look.
        match order {
            Order::Toggle => drop(session.TryTogglePlayPauseAsync()?),
            Order::Pause => drop(session.TryPauseAsync()?),
            Order::Next => drop(session.TrySkipNextAsync()?),
            Order::Prev => drop(session.TrySkipPreviousAsync()?),
            Order::Seek(to) => drop(session.TryChangePlaybackPositionAsync((to.max(0.0) * 1e7) as i64)?),
            Order::Shuffle(on) => drop(session.TryChangeShuffleActiveAsync(on)?),
            Order::Repeat(to) => {
                let mode = match to {
                    Repeat::Off => Mode::None,
                    Repeat::One => Mode::Track,
                    Repeat::All => Mode::List,
                };
                drop(session.TryChangeAutoRepeatModeAsync(mode)?);
            }
            Order::Expect => {
                self.expect = Some((self.last.as_ref().map_or_else(String::new, |n| n.title.clone()), Instant::now()));
                drop(session.TryPauseAsync()?);
            }
        }
        Ok(())
    }

    fn read(&mut self, session: &Session) -> Result<Option<Now>> {
        let about = session.TryGetMediaPropertiesAsync()?.join()?;
        let (title, artist, album) = (about.Title()?.to_string(), about.Artist()?.to_string(), about.AlbumTitle()?.to_string());
        if title.is_empty() {
            return Ok(None);
        }
        let info = session.GetPlaybackInfo()?;
        let (playing, can) = (info.PlaybackStatus()? == Status::Playing, info.Controls()?);
        let known = self.last.as_ref().filter(|l| (&l.title, &l.artist) == (&title, &artist));
        let mut cover = known.and_then(|l| l.cover.clone());
        if known.is_none() {
            (self.since, self.read) = (Instant::now(), 0);
        }
        if COVER.get(self.read).is_some_and(|due| self.since.elapsed() >= *due) {
            self.read += 1;
            if let Ok(id) = about.Thumbnail().and_then(|t| picture(&t)).and_then(|bytes| keep(self.art, &bytes)) {
                cover = Some(id);
            }
        }
        let (mut length, mut position) = (0.0, 0.0);
        if let Ok(line) = session.GetTimelineProperties() {
            let seconds = |t: windows::Foundation::TimeSpan| t.Duration as f64 / 1e7;
            let from = line.StartTime().map_or(0.0, seconds);
            length = (line.EndTime().map_or(0.0, seconds) - from).max(0.0);
            position = (line.Position().map_or(0.0, seconds) - from).max(0.0);
            // It was there when that was last said, which may be a while ago.
            let said = line.LastUpdatedTime().map_or(0.0, |t| t.UniversalTime as f64 / 1e7 - 11_644_473_600.0);
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
            if playing && said > 0.0 && (0.0..length.max(1.0)).contains(&(now - said)) {
                position = (position + now - said).min(length);
            }
        }
        let shuffle = can.IsShuffleEnabled()?.then(|| info.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false));
        let repeat = can.IsRepeatEnabled()?.then(|| match info.AutoRepeatMode().and_then(|v| v.Value()) {
            Ok(Mode::Track) => Repeat::One,
            Ok(Mode::List) => Repeat::All,
            _ => Repeat::Off,
        });
        let can_seek = length > 0.0 && can.IsPlaybackPositionEnabled()?;
        Ok(Some(Now { title, artist, album, cover, length, position, at: Instant::now(), playing, shuffle, repeat, can_seek }))
    }
}

fn picture(from: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let stream = from.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > BIG {
        return Err(Error::empty());
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    let got = reader.LoadAsync(size as u32)?.join()?;
    let mut bytes = vec![0; got as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// Puts a cover among the artwork, and returns its id there.
fn keep(art: &Path, bytes: &[u8]) -> Result<String> {
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    let id = format!("follow-{:016x}", hash.finish());
    crate::art::put(art, &id, bytes).map_err(|_| Error::empty())?;
    Ok(id)
}

/// How well the app with this name fits, if it can be the one.
fn fits(other: Other, id: &str) -> Option<u32> {
    let id = id.to_lowercase();
    let has = |names: &[&str]| names.iter().any(|n| id.contains(n));
    match other {
        Other::Spotify => has(&["spotify"]).then_some(0),
        // Players and the like, this one among them.
        Other::YouTube
            if has(&["spotify", "nightglass", "tidal", "vlc", "foobar", "musicbee", "itunes", "apple", "zune", "winamp", "aimp", "discord", "deezer"]) =>
        {
            None
        }
        Other::YouTube if has(&["youtube"]) => Some(8),
        Other::YouTube if program(&id).is_some() => Some(4),
        Other::YouTube => Some(0),
    }
}

/// The program behind a name that Windows has for an app.
fn program(id: &str) -> Option<String> {
    let id = id.to_lowercase();
    if id.ends_with(".exe") {
        return id.rsplit(['\\', '/']).next().map(Into::into);
    }
    // Part of another program, and which one the name doesn't say.
    if id.contains("webview") {
        return None;
    }
    let known = [
        ("spotify", "spotify.exe"),
        ("brave", "brave.exe"),
        ("vivaldi", "vivaldi.exe"),
        ("opera", "opera.exe"),
        ("firefox", "firefox.exe"),
        ("308046b0af4a39cb", "firefox.exe"),
        ("chrome", "chrome.exe"),
        ("edge", "msedge.exe"),
        ("music.youtube", "msedge.exe"),
    ];
    known.iter().find(|(part, _)| id.contains(part)).map(|(_, program)| (*program).into())
}

/// The running program of this name that started the others of the same name.
fn root(name: &str) -> Option<u32> {
    let mut all = Vec::new();
    // SAFETY: the list is closed after it was read, and the entry says how big it is.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut entry);
        while more.is_ok() {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(name) {
                all.push((entry.th32ProcessID, entry.th32ParentProcessID));
            }
            more = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    all.iter().find(|(_, parent)| !all.iter().any(|(id, _)| id == parent)).map(|(id, _)| *id)
}

/// Whom to listen to. Each is tried when the one before it can't be had.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Whom {
    Only(u32),
    AllBut(u32),
    /// What goes to the speakers, for a Windows that can't tell programs apart.
    Everything,
}

fn listen(heard: &Heard, tap: &Tap, shared: &Mutex<Shared>) {
    free();
    // A program that was said to play while nothing came from it.
    let mut deaf = 0;
    while !heard.over.load(Relaxed) {
        if !heard.playing.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let program = heard.program.load(Relaxed);
        let mut whom = if program == 0 || program == deaf { Whom::AllBut(std::process::id()) } else { Whom::Only(program) };
        let trouble = loop {
            let end = hear(whom, heard, tap);
            if matches!((whom, &end), (Whom::Only(_), Ok(End::Silent))) {
                deaf = program;
            }
            whom = match (whom, end) {
                (_, Ok(End::Changed)) => break None,
                (Whom::Only(_), _) => Whom::AllBut(std::process::id()),
                (Whom::AllBut(_), Err(_)) => Whom::Everything,
                (_, Ok(End::Silent)) => break None,
                (Whom::Everything, Err(e)) => break Some(format!("The visualizers can't hear it: {}", words(&e))),
            };
        };
        if trouble.is_some() {
            shared.lock().unwrap().trouble = trouble;
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

enum End {
    /// Another app plays now, or none.
    Changed,
    /// It is said to play, but nothing comes.
    Silent,
}

const RATE: u32 = 48_000;

/// Passes what is heard on to the visualizers until it ends.
fn hear(whom: Whom, heard: &Heard, tap: &Tap) -> Result<End> {
    let program = heard.program.load(Relaxed);
    let event = Event::new()?;
    // SAFETY: the client and what it gives out live until the end of this function, and each packet
    // is given back before the next one is asked for.
    unsafe {
        let client = match whom {
            Whom::Only(id) => client(id, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE)?,
            Whom::AllBut(id) => client(id, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE)?,
            Whom::Everything => {
                let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate::<IAudioClient>(CLSCTX_ALL, None)?
            }
        };
        // Two channels of 32-bit floating point numbers.
        let format =
            WAVEFORMATEX { wFormatTag: 3, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
        let flags =
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &format, None)?;
        client.SetEventHandle(event.0)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        tap.set_rate(RATE);
        let mut last = Instant::now();
        let end = loop {
            if heard.over.load(Relaxed) || !heard.playing.load(Relaxed) || heard.program.load(Relaxed) != program {
                break End::Changed;
            }
            if WaitForSingleObject(event.0, 50) != WAIT_OBJECT_0 && last.elapsed() > Duration::from_millis(120) {
                // Nothing at all comes while it is silent.
                tap.push(std::iter::repeat_n(0.0, RATE as usize / 10), 2, 1.0);
            }
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut about) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut about, None, None)?;
                let samples = frames as usize * 2;
                if about & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    tap.push(std::iter::repeat_n(0.0, samples), 2, 1.0);
                } else {
                    let samples = std::slice::from_raw_parts(data.cast::<f32>(), samples);
                    if samples.iter().any(|s| s.abs() > 1e-5) {
                        last = Instant::now();
                    }
                    tap.push(samples.iter().copied(), 2, 1.0);
                }
                capture.ReleaseBuffer(frames)?;
            }
            // Perhaps it is another program after all that makes the sound.
            if last.elapsed() > Duration::from_secs(4) && matches!(whom, Whom::Only(_)) {
                break End::Silent;
            }
        };
        let _ = client.Stop();
        Ok(end)
    }
}

struct Event(HANDLE);

impl Event {
    fn new() -> Result<Self> {
        // SAFETY: closed when it is dropped.
        unsafe { CreateEventW(None, false, false, None) }.map(Self)
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: as above.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[windows::core::implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// What hears one program and those it started, or all the others.
fn client(program: u32, mode: PROCESS_LOOPBACK_MODE) -> Result<IAudioClient> {
    let mut wanted = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: program, ProcessLoopbackMode: mode },
        },
    };
    let blob = BLOB { cbSize: size_of_val(&wanted) as u32, pBlobData: (&raw mut wanted).cast() };
    // It points to `wanted`, which isn't Windows' to free: it is never dropped.
    let inner = PROPVARIANT_0_0 { vt: VT_BLOB, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { blob } };
    let wish = std::mem::ManuallyDrop::new(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: std::mem::ManuallyDrop::new(inner) } });
    let (done, ready) = channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Done(done).into();
    // SAFETY: `wanted` and `wish` are there until it is done, or has failed to be.
    unsafe {
        let asked = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*wish), &handler)?;
        let _ = ready.recv_timeout(Duration::from_secs(5));
        let (mut result, mut client) = (windows::core::HRESULT(0), None);
        asked.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client.ok_or_else(Error::empty)?.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_told_apart_by_their_names() {
        let yt = |id| fits(Other::YouTube, id);
        assert!(yt("music.youtube.com-AAA_zzz!App") > yt("Chrome") && yt("Chrome") > yt("SomePlayer"));
        assert_eq!((yt("Spotify.exe"), yt("nightglass"), yt("com.squirrel.TIDAL.TIDAL")), (None, None, None));
        assert_eq!(fits(Other::Spotify, "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), Some(0));
        assert_eq!(fits(Other::Spotify, "Chrome"), None);
        let program = |id| program(id).unwrap_or_default();
        assert_eq!(program("C:\\Apps\\Oxide-Browser.exe"), "oxide-browser.exe");
        assert_eq!((program("MSEdge"), program("308046B0AF4A39CB"), program("MSEdgeWebView2")), ("msedge.exe".into(), "firefox.exe".into(), String::new()));
    }

    #[test]
    fn a_running_program_is_found_by_its_name() {
        let me = std::env::current_exe().unwrap();
        assert_eq!(root(me.file_name().unwrap().to_str().unwrap()), Some(std::process::id()));
        assert_eq!(root("no such program.exe"), None);
    }

    /// Needs something that plays; says what it gets.
    #[test]
    #[ignore]
    fn it_follows_what_plays() {
        let dir = std::env::temp_dir().join("nightglass-follow");
        std::fs::create_dir_all(&dir).unwrap();
        for other in Other::ALL {
            let follow = super::super::Follow::start(other, dir.clone(), egui::Context::default());
            std::thread::sleep(Duration::from_secs(6));
            println!("{other:?}: {:?}\n  trouble: {:?}", follow.now(), follow.trouble());
        }
        free();
        for whom in [Whom::Only(std::process::id()), Whom::AllBut(std::process::id()), Whom::Everything] {
            let (heard, tap) = (Arc::new(Heard::default()), Tap::default());
            heard.playing.store(true, Relaxed);
            let stop = heard.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                stop.over.store(true, Relaxed);
            });
            let got = hear(whom, &heard, &tap).map(|_| ());
            println!("{whom:?}: {got:?}, loudest {}", tap.loudest());
        }
    }
}
