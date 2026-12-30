use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use fastframe_audio::{Buffer, BufferSize, Device, Maintained, Output, OutputOptions, Render};

use crate::decode::Sound;
use crate::engine::{Consumer, Engine};
use crate::equalizer::{self, Equalizer};
use crate::spectrum::Tap;
use crate::tidal::Quality;

/// A track opened and ready to play, and the scale that brings it to the reference loudness.
pub type Opened = (Box<dyn Sound>, f32);

/// Commands for the audio thread. It never waits on the network: decoders arrive already opened,
/// and a seek into a track still downloading is held until the download is done.
pub enum Cmd {
    /// A track to play from its start or from this position, playing or paused.
    Load(Opened, bool, Option<f64>),
    /// What follows the playing track, and for how many seconds the two overlap; or nothing.
    Next(Option<(Opened, f32)>),
    /// The playing track's loudness.
    Gain(f32),
    Toggle,
    Seek(f64),
    Stop,
    /// Play through this device (by name), or the system default.
    Device(Option<String>),
}

pub enum Event {
    Ended,
    /// The track lined up is the one heard now. The one before it was left at this position.
    Advanced(f64),
    /// What was lined up isn't any more, and has to be sent again.
    Forgotten,
    Error(String),
}

/// What the UI reads without talking to the audio thread.
pub struct Status {
    pub playing: AtomicBool,
    volume: AtomicU32,
    pub equalizer: equalizer::Shared,
    /// How loud the music last sent to the output was (RMS, before the volume), as f32 bits.
    level: AtomicU32,
    /// The sound just sent to the output, for the visualizer.
    pub tap: Tap,
    /// Samples the output took since playback last jumped, and what to add for the place in the track.
    pub heard: AtomicU64,
    pub base: AtomicI64,
    /// How many tracks have been taken in: until it matches those sent, `position` is the last one's.
    pub loads: AtomicU64,
    pub samples_per_second: AtomicU64,
    /// A seek waiting for the download to finish, as f64 bits (NaN when none).
    pending_seek: AtomicU64,
    /// The tier and format actually playing, which can be lower than the one asked for.
    pub format: Mutex<(Quality, String)>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            playing: AtomicBool::new(false),
            volume: AtomicU32::new(1.0f32.to_bits()),
            equalizer: Default::default(),
            level: AtomicU32::new(0),
            tap: Tap::default(),
            heard: AtomicU64::new(0),
            base: AtomicI64::new(0),
            loads: AtomicU64::new(0),
            samples_per_second: AtomicU64::new(1),
            pending_seek: AtomicU64::new(f64::NAN.to_bits()),
            format: Mutex::new((Quality::Max, String::new())),
        }
    }
}

impl Status {
    /// Where playback is, or where it's waiting to seek to.
    pub fn position(&self) -> f64 {
        self.pending_seek().unwrap_or_else(|| {
            let samples = self.heard.load(Relaxed) as i64 + self.base.load(Relaxed);
            samples.max(0) as f64 / self.samples_per_second.load(Relaxed).max(1) as f64
        })
    }

    /// A seek waiting for the track to download far enough.
    fn pending_seek(&self) -> Option<f64> {
        Some(f64::from_bits(self.pending_seek.load(Relaxed))).filter(|s| !s.is_nan())
    }

    /// Sets the volume from the slider's position, on a curve that sounds even across its range.
    pub fn set_volume(&self, slider: f32) {
        self.volume.store((slider * slider).to_bits(), Relaxed);
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Relaxed))
    }

    pub fn set_pending_seek(&self, seconds: Option<f64>) {
        self.pending_seek.store(seconds.unwrap_or(f64::NAN).to_bits(), Relaxed);
    }
}

pub struct Player {
    tx: mpsc::Sender<Cmd>,
    pub status: Arc<Status>,
}

impl Player {
    pub fn start(device: Option<String>, events: impl Fn(Event) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Status::default());
        let shared = status.clone();
        std::thread::spawn(move || {
            if let Err(e) = run(device, rx, shared, &events) {
                events(Event::Error(format!("audio output: {e:#}")));
            }
        });
        Self { tx, status }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}

struct Sink {
    rx: Consumer,
    status: Arc<Status>,
    channels: usize,
    equalizer: Equalizer,
}

impl Render for Sink {
    fn configure(&mut self, sample_rate: u32, channels: u16) {
        self.status.tap.set_rate(sample_rate);
        self.equalizer.configure(sample_rate);
        self.channels = usize::from(channels);
    }

    fn render(&mut self, out: &mut [f32]) {
        let Ok(mut rx) = self.rx.try_lock() else { return out.fill(0.0) };
        let volume = f32::from_bits(self.status.volume.load(Relaxed));
        let n = rx.slots().min(out.len());
        let (sound, rest) = out.split_at_mut(n);
        if let Ok(chunk) = rx.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            sound[..a.len()].copy_from_slice(a);
            sound[a.len()..].copy_from_slice(b);
            chunk.commit_all();
            self.equalizer.run(&self.status.equalizer, sound, self.channels);
            let energy: f32 = sound.iter().map(|s| s * s).sum();
            self.status.tap.push(sound.iter().copied(), self.channels, 1.0);
            sound.iter_mut().for_each(|s| *s *= volume);
            let level = if n > 0 { (energy / n as f32).sqrt() } else { 0.0 };
            self.status.level.store(level.to_bits(), Relaxed);
        }
        rest.fill(0.0);
        self.status.heard.fetch_add(n as u64, Relaxed);
    }
}

fn set_playing(status: &Status, output: &mut Output<Sink>, play: bool) {
    status.playing.store(play, Relaxed);
    if play { output.resume() } else { output.pause() }
}

fn run(mut device: Option<String>, rx: mpsc::Receiver<Cmd>, status: Arc<Status>, events: &impl Fn(Event)) -> Result<()> {
    let consumer: Consumer = Arc::new(Mutex::new(rtrb::RingBuffer::new(1).1));
    // The chosen device, or when it can't be opened (unplugged, turned off), the system default.
    let open = |device: Option<String>| {
        let output = |device: Device| {
            let buffer = Buffer::FixedOnWindows(BufferSize::Duration(Duration::from_millis(100)));
            let sink = Sink { rx: consumer.clone(), status: status.clone(), channels: 2, equalizer: Equalizer::default() };
            Output::open(OutputOptions { device, buffer, ..Default::default() }, sink)
        };
        match device {
            Some(name) => output(Device::Named(name.clone())).or_else(|e| {
                events(Event::Error(format!("{name} isn't available, so the system default plays: {e:#}")));
                output(Device::Default)
            }),
            None => output(Device::Default),
        }
    };
    let mut output = open(device.clone())?;
    output.pause();
    // The output's rate and channels change when it moves to another device.
    let format_of = |output: &Output<Sink>| (output.sample_rate(), usize::from(output.channels()));
    let mut engine = Engine::new(status.clone(), consumer.clone(), format_of(&output));
    // A fresh output on `device`, the track carried over to its format from `at`: for another
    // device, or to let go of a `held` moment.
    let reopen = |output: &mut Output<Sink>, engine: &mut Engine, device: Option<String>, at: f64| -> Result<()> {
        match open(device) {
            Ok(fresh) => *output = fresh,
            // Not even the default opens: the output there is carries on.
            Err(e) => {
                events(Event::Error(format!("audio output: {e:#}")));
                return Ok(());
            }
        }
        set_playing(&status, output, status.playing.load(Relaxed));
        let fresh = format_of(output);
        if fresh != engine.format { engine.reformat(fresh, at, events) } else { Ok(()) }
    };
    // A paused output keeps a moment of what it was playing, which resuming sounds. After a pause or
    // stop that moment is held: the right thing to resume, but not once playback jumps (another
    // track, a seek), when a fresh output plays instead. A track's ending is never held, as it is
    // what comes before the next track.
    let mut held = false;
    loop {
        // Wake when about half the buffered audio has played (commands still wake at once).
        let timeout = match engine.loaded() {
            true if status.pending_seek().is_some() => 10,
            true if status.playing.load(Relaxed) => engine.due(),
            _ => 1000,
        };
        match rx.recv_timeout(Duration::from_millis(timeout)) {
            Ok(Cmd::Load((sound, gain), play, at)) => {
                engine.load(sound, gain)?;
                // Before any of its beginning is heard, if it is all there.
                status.set_pending_seek(at);
                if std::mem::take(&mut held) {
                    reopen(&mut output, &mut engine, device.clone(), 0.0)?;
                }
                set_playing(&status, &mut output, play);
            }
            Ok(Cmd::Next(next)) => engine.line_up(next.map(|((sound, gain), fade)| (sound, gain, fade)), events)?,
            Ok(Cmd::Gain(gain)) => engine.set_gain(gain),
            Ok(Cmd::Toggle) if engine.loaded() => {
                held = status.playing.load(Relaxed);
                set_playing(&status, &mut output, !held);
            }
            // The seek happens below, as soon as the track has downloaded far enough.
            Ok(Cmd::Seek(seconds)) if engine.loaded() => status.set_pending_seek(Some(seconds)),
            Ok(Cmd::Stop) => {
                engine.stop();
                held |= status.playing.load(Relaxed);
                set_playing(&status, &mut output, false);
            }
            Ok(Cmd::Device(chosen)) => {
                (device, held) = (chosen, false);
                reopen(&mut output, &mut engine, device.clone(), status.position())?;
            }
            Ok(Cmd::Toggle | Cmd::Seek(_)) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if let Maintained::Reopened { sample_rate, channels, .. } = output.maintain()
            && (sample_rate, usize::from(channels)) != engine.format
        {
            engine.reformat((sample_rate, usize::from(channels)), status.position(), events)?;
        }
        if let Some(seconds) = status.pending_seek()
            && engine.can_seek()
        {
            engine.seek(seconds, events)?;
            if std::mem::take(&mut held) {
                reopen(&mut output, &mut engine, device.clone(), seconds)?;
            }
        }
        if status.playing.load(Relaxed) && engine.loaded() {
            engine.work(events);
            if !engine.loaded() {
                set_playing(&status, &mut output, false);
            }
        }
    }
}
