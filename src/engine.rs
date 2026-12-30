//! What is heard, in order: the playing track and the one lined up after it, joined without a gap or
//! faded into each other, as one stream of samples for the output. It knows nothing of the device.

use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use anyhow::Result;

use crate::decode::{Resampler, Sound, map_channels};
use crate::player::{Event, Status};
use crate::tidal::Quality;

/// The most that waits to be heard: four seconds at 48 kHz.
pub const RING: usize = 192_000 * 2;

/// The reading end, which the output holds.
pub type Consumer = Arc<Mutex<rtrb::Consumer<f32>>>;

pub struct Track {
    sound: Box<dyn Sound>,
    resampler: Resampler,
    mapped: Vec<f32>,
    /// Decoded, for the output's format, and not yet sent.
    ready: VecDeque<f32>,
    ended: bool,
    /// The resampler has given out everything it had.
    flushed: bool,
    /// The scale that brings it to the reference loudness.
    gain: f32,
}

impl Track {
    fn new(sound: Box<dyn Sound>, gain: f32, (rate, channels): (u32, usize)) -> Result<Self> {
        let resampler = Resampler::new(sound.info().sample_rate, rate, channels)?;
        Ok(Self { sound, resampler, mapped: Vec::new(), ready: VecDeque::new(), ended: false, flushed: false, gain })
    }

    /// Decodes one more packet.
    fn decode(&mut self, channels: usize) -> Result<()> {
        let from = self.sound.info().channels;
        match self.sound.next()? {
            Some(samples) if from == channels => self.resampler.push(samples, &mut self.ready)?,
            Some(samples) => {
                self.mapped.clear();
                map_channels(samples, from, channels, &mut self.mapped);
                self.resampler.push(&self.mapped, &mut self.ready)?;
            }
            None => self.ended = true,
        }
        Ok(())
    }

    /// The tier and format it plays in.
    fn label(&self) -> (Quality, String) {
        let i = self.sound.info();
        let bits = i.bits.map_or(String::new(), |b| format!("{b}-bit "));
        let tier = match (i.codec, i.bits, i.sample_rate) {
            ("flac", Some(16), ..=48_000) => Quality::High,
            ("flac", ..) => Quality::Max,
            _ => Quality::Low,
        };
        (tier, format!("{} {bits}{:.1} kHz", i.codec.to_uppercase(), i.sample_rate as f32 / 1000.0))
    }
}

/// Two loud tracks at once can be more than there is room for: the very top is rounded off.
fn rounded(s: f32) -> f32 {
    const KNEE: f32 = 0.9;
    let over = s.abs() - KNEE;
    if over > 0.0 { (KNEE + (1.0 - KNEE) * (over / (1.0 - KNEE)).tanh()).copysign(s) } else { s }
}

/// The end of the last track, still sounding under the start of this one.
struct Fade {
    tail: VecDeque<f32>,
    length: usize,
}

/// A change of tracks that is in the ring but hasn't been heard yet.
struct Change {
    /// How many samples of this ring come before it.
    at: u64,
    /// The track before it, to go back into.
    before: Track,
}

pub struct Engine {
    status: Arc<Status>,
    consumer: Consumer,
    ring: rtrb::Producer<f32>,
    /// Samples put into this ring.
    sent: u64,
    pub format: (u32, usize),
    current: Option<Track>,
    /// What follows, and for how many seconds the two overlap.
    next: Option<(Track, f32)>,
    fade: Option<Fade>,
    change: Option<Change>,
}

impl Engine {
    pub fn new(status: Arc<Status>, consumer: Consumer, format: (u32, usize)) -> Self {
        let mut engine = Self { status, consumer, ring: rtrb::RingBuffer::new(1).0, sent: 0, format, current: None, next: None, fade: None, change: None };
        engine.set_format(format);
        engine
    }

    pub fn loaded(&self) -> bool {
        self.current.is_some()
    }

    fn set_format(&mut self, format: (u32, usize)) {
        self.format = format;
        self.status.samples_per_second.store(u64::from(format.0) * format.1 as u64, Relaxed);
        self.fresh(0.0);
    }

    /// An empty ring, which drops whatever was waiting to be heard, for sound from `seconds` on.
    fn fresh(&mut self, seconds: f64) {
        let (ring, rx) = rtrb::RingBuffer::new(RING);
        let base = (seconds * f64::from(self.format.0)) as i64 * self.format.1 as i64;
        // The output can't take a sample between these: it needs the lock for that.
        let mut consumer = self.consumer.lock().unwrap();
        *consumer = rx;
        self.status.heard.store(0, Relaxed);
        self.status.base.store(base, Relaxed);
        drop(consumer);
        (self.ring, self.sent, self.fade) = (ring, 0, None);
    }

    pub fn load(&mut self, sound: Box<dyn Sound>, gain: f32) -> Result<()> {
        let track = Track::new(sound, gain, self.format)?;
        *self.status.format.lock().unwrap() = track.label();
        (self.current, self.next, self.change) = (Some(track), None, None);
        self.fresh(0.0);
        self.status.set_pending_seek(None);
        self.status.loads.fetch_add(1, Relaxed);
        Ok(())
    }

    pub fn stop(&mut self) {
        (self.current, self.next, self.change) = (None, None, None);
        self.fresh(0.0);
        self.status.set_pending_seek(None);
    }

    /// Lines up what follows the playing track, overlapping it for `fade` seconds; or nothing. When
    /// the change to another one is already on its way, it is called back.
    pub fn line_up(&mut self, next: Option<(Box<dyn Sound>, f32, f32)>, events: &impl Fn(Event)) -> Result<()> {
        if self.change.is_some() {
            self.seek(self.status.position(), events)?;
        }
        self.next = match next {
            Some((sound, gain, fade)) => Some((Track::new(sound, gain, self.format)?, fade)),
            None => None,
        };
        Ok(())
    }

    pub fn can_seek(&self) -> bool {
        self.change.as_ref().map(|c| &c.before).or(self.current.as_ref()).is_some_and(|t| t.sound.can_seek())
    }

    /// Goes to `seconds` in the track that is heard.
    pub fn seek(&mut self, seconds: f64, events: &impl Fn(Event)) -> Result<()> {
        self.call_back(events);
        let Some(t) = &mut self.current else { return Ok(()) };
        if let Err(e) = t.sound.seek(seconds) {
            events(Event::Error(format!("seek failed: {e:#}")));
        }
        (t.ended, t.flushed) = (false, false);
        self.restart(seconds)?;
        self.status.set_pending_seek(None);
        Ok(())
    }

    /// The track that is still heard is the current one again, and what was to follow it is asked for anew.
    fn call_back(&mut self, events: &impl Fn(Event)) {
        if let Some(change) = self.change.take() {
            (self.current, self.next) = (Some(change.before), None);
            events(Event::Forgotten);
        }
    }

    fn restart(&mut self, at: f64) -> Result<()> {
        if let Some(t) = &mut self.current {
            t.resampler = Resampler::new(t.sound.info().sample_rate, self.format.0, self.format.1)?;
            t.ready.clear();
        }
        self.fresh(at);
        Ok(())
    }

    /// The output moved to another rate or channel count: the track carries on from `at`, by seeking
    /// there, or while it is still downloading, with what is decoded next.
    pub fn reformat(&mut self, format: (u32, usize), at: f64, events: &impl Fn(Event)) -> Result<()> {
        self.set_format(format);
        self.call_back(events);
        if self.next.take().is_some() {
            events(Event::Forgotten);
        }
        if self.can_seek() { self.seek(at, events) } else { self.restart(at) }
    }

    /// The loudness the current track is brought to, from here on.
    pub fn set_gain(&mut self, gain: f32) {
        if let Some(t) = &mut self.current {
            t.gain = gain;
        }
    }

    /// Fills the ring as far as it goes, and says what happened: a change of tracks that has been
    /// heard, or the end of everything.
    pub fn work(&mut self, events: &impl Fn(Event)) {
        let heard = self.status.heard.load(Relaxed);
        if let Some(change) = self.change.take_if(|c| heard >= c.at) {
            let ended = self.status.position() - (heard - change.at) as f64 / self.status.samples_per_second.load(Relaxed).max(1) as f64;
            // The clock starts over at the moment of the change.
            self.status.base.store(-(change.at as i64), Relaxed);
            if let Some(t) = &self.current {
                *self.status.format.lock().unwrap() = t.label();
            }
            self.status.loads.fetch_add(1, Relaxed);
            events(Event::Advanced(ended));
        }
        if let Err(e) = self.fill() {
            events(Event::Error(format!("playback stopped: {e:#}")));
            if let Some(t) = &mut self.current {
                t.ended = true;
            }
        }
        let done = self.current.as_ref().is_some_and(|t| t.ended && t.ready.is_empty());
        if done && self.next.is_none() && self.change.is_none() && self.ring.slots() == RING {
            self.current = None;
            events(Event::Ended);
        }
    }

    /// In how many milliseconds there is something to do again: about half the waiting sound has
    /// played, or the next track starts.
    pub fn due(&self) -> u64 {
        let per_second = self.status.samples_per_second.load(Relaxed).max(1);
        let half = ((RING - self.ring.slots()) as u64 * 500 / per_second).clamp(10, 250);
        let change = self.change.as_ref().map_or(half, |c| c.at.saturating_sub(self.status.heard.load(Relaxed)) * 1000 / per_second + 1);
        half.min(change.max(5))
    }

    fn fill(&mut self) -> Result<()> {
        let channels = self.format.1;
        loop {
            let room = self.ring.slots() / channels * channels;
            let Some(t) = &mut self.current else { return Ok(()) };
            if room == 0 {
                return Ok(());
            }
            // The end of a track that fades is held back until the next one goes over it. That takes
            // decoding ahead, which only a finished download can do without waiting.
            let hold = match &self.next {
                Some((_, fade)) if self.change.is_none() && self.fade.is_none() && t.sound.can_seek() => (*fade * self.format.0 as f32) as usize * channels,
                _ => 0,
            };
            // Into an empty ring goes a quarter of a second at once: an output that finds only the
            // first bit there would play that, then silence, then the rest.
            let least = if self.ring.slots() == RING { self.format.0 as usize / 4 * channels } else { 0 };
            while !t.ended && t.ready.len() <= hold.max(least) {
                t.decode(channels)?;
            }
            if t.ended && !t.flushed {
                // Without a fade and at the same rate, the resampler itself carries on into the next
                // track, as if the two were one.
                let rate = t.sound.info().sample_rate;
                let whole = self.change.is_none() && self.next.as_ref().is_some_and(|(next, fade)| *fade == 0.0 && next.sound.info().sample_rate == rate);
                if !whole {
                    t.resampler.flush(&mut t.ready)?;
                    t.flushed = true;
                }
            }
            if t.ended && self.change.is_none() && self.next.is_some() && (t.ready.is_empty() || t.ready.len() <= hold) {
                self.advance();
                continue;
            }
            let held = if t.ended && t.ready.len() <= hold { 0 } else { hold };
            let n = room.min(t.ready.len() - held);
            if n == 0 {
                return Ok(());
            }
            let gain = t.gain;
            let fade = &mut self.fade;
            let mut at = 0;
            let chunk = self.ring.write_chunk_uninit(n).expect("free slots were counted");
            chunk.fill_from_iter(t.ready.drain(..n).map(|s| {
                let mut s = s * gain;
                if let Some(f) = fade.as_mut().filter(|f| !f.tail.is_empty()) {
                    // Equal power: neither a dip nor a bump in the middle.
                    let part = (f.length - f.tail.len() - at % channels) as f32 / f.length as f32;
                    let (up, down) = (part * std::f32::consts::FRAC_PI_2).sin_cos();
                    s = rounded(s * up + f.tail.pop_front().unwrap_or(0.0) * down);
                    at += 1;
                }
                s
            }));
            self.sent += n as u64;
            self.fade.take_if(|f| f.tail.is_empty());
        }
    }

    /// The next track is the current one from here on, over what is left of the last.
    fn advance(&mut self) {
        let (Some(mut before), Some((mut next, _))) = (self.current.take(), self.next.take()) else { return };
        let gain = before.gain;
        let tail: VecDeque<f32> = std::mem::take(&mut before.ready).into_iter().map(|s| s * gain).collect();
        self.fade = (!tail.is_empty()).then(|| Fade { length: tail.len(), tail });
        let mut at = self.sent;
        if !before.flushed {
            at += before.resampler.owed() * self.format.1 as u64;
            std::mem::swap(&mut before.resampler, &mut next.resampler);
        }
        self.change = Some(Change { at, before });
        self.current = Some(next);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::decode::Info;

    /// `frames` of a steady level or a tone, `rate` a second.
    struct Fake {
        info: Info,
        at: usize,
        frames: usize,
        make: fn(usize, u32) -> f32,
        block: Vec<f32>,
    }

    impl Sound for Fake {
        fn info(&self) -> &Info {
            &self.info
        }
        fn can_seek(&self) -> bool {
            true
        }
        fn seek(&mut self, seconds: f64) -> Result<()> {
            self.at = (seconds * f64::from(self.info.sample_rate)) as usize;
            Ok(())
        }
        fn next(&mut self) -> Result<Option<&[f32]>> {
            let n = (self.frames - self.at.min(self.frames)).min(1000);
            self.block = (self.at..self.at + n).flat_map(|i| [(self.make)(i, self.info.sample_rate); 2]).collect();
            self.at += n;
            Ok((n > 0).then_some(&self.block))
        }
    }

    fn fake(rate: u32, seconds: f64, make: fn(usize, u32) -> f32) -> Box<dyn Sound> {
        let info = Info { sample_rate: rate, channels: 2, bits: Some(16), codec: "flac" };
        Box::new(Fake { info, at: 0, frames: (seconds * f64::from(rate)) as usize, make, block: Vec::new() })
    }

    struct Bench {
        engine: Engine,
        status: Arc<Status>,
        consumer: Consumer,
        events: RefCell<Vec<Event>>,
        heard: Vec<f32>,
    }

    impl Bench {
        fn new() -> Self {
            let status = Arc::new(Status::default());
            let consumer: Consumer = Arc::new(Mutex::new(rtrb::RingBuffer::new(1).1));
            Self { engine: Engine::new(status.clone(), consumer.clone(), (48_000, 2)), status, consumer, events: RefCell::default(), heard: Vec::new() }
        }

        /// Plays for `seconds`, 10 ms at a time, and keeps the left channel.
        fn play(&mut self, seconds: f64) {
            for _ in 0..(seconds * 100.0).round() as usize {
                self.engine.work(&|e| self.events.borrow_mut().push(e));
                let mut rx = self.consumer.lock().unwrap();
                for i in 0..960 {
                    let Ok(s) = rx.pop() else { break };
                    self.status.heard.fetch_add(1, Relaxed);
                    if i % 2 == 0 {
                        self.heard.push(s);
                    }
                }
            }
        }

        fn line_up(&mut self, sound: Box<dyn Sound>, fade: f32) {
            self.engine.line_up(Some((sound, 1.0, fade)), &|e| self.events.borrow_mut().push(e)).unwrap();
        }

        fn advanced(&self) -> Vec<f64> {
            self.events.borrow().iter().filter_map(|e| if let Event::Advanced(at) = e { Some(*at) } else { None }).collect()
        }
    }

    const LEVEL: fn(usize, u32) -> f32 = |_, _| 0.5;
    const LOW: fn(usize, u32) -> f32 = |_, _| 0.25;
    const TONE: fn(usize, u32) -> f32 = |i, rate| (i as f64 / f64::from(rate) * 441.0 * std::f64::consts::TAU).sin() as f32 * 0.5;

    #[test]
    fn one_track_follows_another_without_a_gap() {
        let mut b = Bench::new();
        b.engine.load(fake(48_000, 6.0, LEVEL), 1.0).unwrap();
        b.line_up(fake(48_000, 6.0, LOW), 0.0);
        b.play(5.9);
        assert!(b.advanced().is_empty());
        b.play(0.3);
        assert_eq!(b.advanced().len(), 1);
        assert!((b.advanced()[0] - 6.0).abs() < 0.001, "it ended where it ends");
        assert!((b.status.position() - 0.2).abs() < 0.02, "the clock starts over: {}", b.status.position());
        b.play(7.0);
        assert!(matches!(b.events.borrow().last(), Some(Event::Ended)));
        assert_eq!(b.heard.len(), 12 * 48_000);
        assert!(b.heard[..288_000].iter().all(|s| *s == 0.5) && b.heard[288_000..].iter().all(|s| *s == 0.25));
    }

    #[test]
    fn a_tone_split_over_two_tracks_stays_whole_when_resampled() {
        let mut b = Bench::new();
        // 441 Hz makes whole turns in five seconds, so the second track carries the first one's tone on.
        b.engine.load(fake(44_100, 5.0, TONE), 1.0).unwrap();
        b.line_up(fake(44_100, 5.0, TONE), 0.0);
        b.play(11.0);
        assert_eq!(b.heard.len(), 480_000);
        let wrong = (2_000..478_000).map(|i| (b.heard[i] - TONE(i, 48_000)).abs());
        let most = wrong.fold(0f32, f32::max);
        assert!(most < 0.002, "off by {most}");
        assert!((b.advanced()[0] - 5.0).abs() < 0.001);
    }

    #[test]
    fn the_first_sound_comes_with_enough_after_it() {
        let mut b = Bench::new();
        b.engine.load(fake(44_100, 6.0, LEVEL), 1.0).unwrap();
        let engine = &mut b.engine;
        engine.current.as_mut().unwrap().decode(2).unwrap();
        assert!(engine.current.as_ref().unwrap().ready.len() < 12_000, "one packet is little");
        // The ring's other end sees nothing until there is a quarter of a second for it.
        engine.fill().unwrap();
        assert!(engine.sent >= 24_000);
    }

    #[test]
    fn a_crossfade_overlaps_them_evenly() {
        let mut b = Bench::new();
        b.engine.load(fake(48_000, 10.0, LEVEL), 1.0).unwrap();
        b.line_up(fake(44_100, 10.0, |_, _| 0.0), 4.0);
        b.play(5.0);
        assert_eq!(b.advanced().len(), 0);
        b.play(2.0);
        assert!((b.advanced()[0] - 6.0).abs() < 0.001);
        assert!((b.status.position() - 1.0).abs() < 0.02);
        b.play(10.0);
        assert_eq!(b.heard.len(), 16 * 48_000, "four seconds are shared");
        assert!(b.heard[..287_900].iter().all(|s| *s == 0.5));
        let middle = b.heard[8 * 48_000];
        assert!((middle - 0.5 * 0.7071).abs() < 0.01, "halfway at equal power: {middle}");
        assert!(b.heard[10 * 48_000 + 10..].iter().all(|s| s.abs() < 1e-6));
        assert!(b.heard.windows(2).all(|w| (w[1] - w[0]).abs() < 0.001), "it never jumps");
    }

    #[test]
    fn a_change_on_its_way_can_be_called_back() {
        let mut b = Bench::new();
        b.engine.load(fake(48_000, 6.0, LEVEL), 1.0).unwrap();
        b.line_up(fake(48_000, 6.0, LOW), 1.0);
        // The change is in the ring by now, and two seconds away.
        b.play(3.0);
        b.engine.seek(1.0, &|e| b.events.borrow_mut().push(e)).unwrap();
        assert!(b.events.borrow().iter().any(|e| matches!(e, Event::Forgotten)));
        assert!((b.status.position() - 1.0).abs() < 0.001);
        b.heard.clear();
        b.play(6.0);
        assert_eq!(b.heard.len(), 5 * 48_000);
        assert!(b.heard.iter().all(|s| *s == 0.5));
        assert!(b.advanced().is_empty());
        assert!(matches!(b.events.borrow().last(), Some(Event::Ended)));
    }

    #[test]
    fn short_tracks_in_a_row_all_play() {
        let mut b = Bench::new();
        b.engine.load(fake(48_000, 1.0, LEVEL), 1.0).unwrap();
        for i in 0..5 {
            b.line_up(fake(48_000, 1.0, LOW), 0.0);
            while b.advanced().len() == i {
                b.play(0.01);
            }
        }
        b.play(2.0);
        assert_eq!(b.heard.len(), 6 * 48_000);
        assert!(matches!(b.events.borrow().last(), Some(Event::Ended)));
    }

    #[test]
    fn a_device_with_another_rate_carries_on_at_the_same_place() {
        let mut b = Bench::new();
        b.engine.load(fake(48_000, 6.0, LEVEL), 1.0).unwrap();
        b.line_up(fake(48_000, 6.0, LOW), 0.0);
        b.play(3.0);
        let at = b.status.position();
        b.engine.reformat((96_000, 2), at, &|e| b.events.borrow_mut().push(e)).unwrap();
        assert!((b.status.position() - 3.0).abs() < 0.02);
        b.heard.clear();
        b.play(8.0);
        assert!(b.heard.len().abs_diff(3 * 96_000) < 200, "{}", b.heard.len());
    }
}
