//! What the visualizer sees of the music: a tap the audio thread writes into without ever waiting,
//! and the analysis that turns it into bars, a waveform and needle levels. Standard library only.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

/// Frames the tap holds: over a third of a second at 192 kHz.
const FRAMES: usize = 1 << 16;
/// The lowest and highest pitch the bars cover.
const LOW: f32 = 32.0;
const HIGH: f32 = 17_000.0;
/// The quietest band level that shows, in dB below a full-scale tone.
const FLOOR: f32 = -72.0;
/// How many past moments the skyline keeps, how wide each is, and how many pass a second.
pub const ROWS: usize = 16;
const ROW_BARS: usize = 36;
const ROWS_PER_SECOND: f32 = 9.0;
/// How far the waveform reaches back, in seconds.
const SCOPE_SECONDS: f32 = 0.03;

/// The last moments sent to the output, as stereo frames before the volume is applied.
pub struct Tap {
    left: Box<[AtomicU32]>,
    right: Box<[AtomicU32]>,
    /// Frames written since the start.
    written: AtomicU64,
    rate: AtomicU32,
}

impl Default for Tap {
    fn default() -> Self {
        let empty = || (0..FRAMES).map(|_| AtomicU32::new(0)).collect();
        Self { left: empty(), right: empty(), written: AtomicU64::new(0), rate: AtomicU32::new(48_000) }
    }
}

impl Tap {
    /// The loudest sample there is in it.
    #[cfg(all(test, windows))]
    pub fn loudest(&self) -> f32 {
        self.left.iter().map(|s| f32::from_bits(s.load(Relaxed)).abs()).fold(0.0, f32::max)
    }

    pub fn set_rate(&self, rate: u32) {
        self.rate.store(rate.max(1), Relaxed);
    }

    /// Adds interleaved samples. Called on the audio thread: no locks, no allocation.
    pub fn push(&self, samples: impl Iterator<Item = f32>, channels: usize, gain: f32) {
        let channels = channels.max(1);
        let mut at = self.written.load(Relaxed);
        for (i, s) in samples.enumerate() {
            let (slot, bits) = (at as usize % FRAMES, (s * gain).to_bits());
            let channel = i % channels;
            if channel == 0 {
                self.left[slot].store(bits, Relaxed);
            }
            if channel == 1 || channels == 1 {
                self.right[slot].store(bits, Relaxed);
            }
            if channel == channels - 1 {
                at += 1;
            }
        }
        self.written.store(at, Release);
    }

    fn frame(&self, at: u64) -> (f32, f32) {
        let slot = at as usize % FRAMES;
        (f32::from_bits(self.left[slot].load(Relaxed)), f32::from_bits(self.right[slot].load(Relaxed)))
    }
}

/// One bar: how high it stands and where its falling cap is, both 0 to 1.
#[derive(Clone, Copy, Default, Debug)]
pub struct Bar {
    pub level: f32,
    pub cap: f32,
    /// Seconds the cap still waits before it falls.
    hold: f32,
    /// How fast the cap is falling.
    speed: f32,
}

pub struct Analyzer {
    pub bars: Vec<Bar>,
    /// The waveform, oldest first, -1 to 1.
    pub scope: Vec<f32>,
    /// The two needles, 0 to 1.
    pub needles: [f32; 2],
    /// The bars' recent past, newest first, and how far the next row has come, 0 to 1.
    pub history: VecDeque<Vec<f32>>,
    pub roll: f32,
    /// Seconds of movement so far, which turns the 3D scenes.
    pub spin: f32,
    /// The frame being shown. It runs on the clock, since the output takes sound in lumps.
    head: f64,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self {
            bars: Vec::new(),
            scope: vec![0.0; 256],
            needles: [0.0; 2],
            history: VecDeque::new(),
            roll: 0.0,
            spin: 0.0,
            head: 0.0,
            re: Vec::new(),
            im: Vec::new(),
        }
    }
}

impl Analyzer {
    /// Moves on `dt` seconds, showing what was sent to the output `delay` seconds ago, which is about
    /// what is being heard. Returns whether anything is still moving.
    pub fn step(&mut self, tap: &Tap, playing: bool, bands: usize, dt: f32, delay: f32) -> bool {
        self.bars.resize(bands.max(1), Bar::default());
        let rate = tap.rate.load(Relaxed) as f32;
        // Long enough to tell bass notes apart, whatever the rate.
        let size = ((rate * 0.085) as usize).next_power_of_two().min(FRAMES / 4);
        let written = tap.written.load(Acquire);
        let target = written as f64 - f64::from(delay * rate);
        self.head += f64::from(dt * rate);
        let off = target - self.head;
        self.head += if off.abs() > f64::from(rate) * 0.15 { off } else { off * 0.05 };
        // Never past what was written, nor into what is about to be written over.
        let head = self.head.clamp(0.0, written as f64) as u64;
        let live = playing && head > size as u64 && written - head + (size as u64) < (FRAMES - FRAMES / 8) as u64;

        if live {
            self.transform(tap, head, size);
        }
        self.measure_bars(live, size, rate, dt);
        self.measure_scope(tap, live, head, rate, dt);
        self.measure_needles(tap, live, head, rate, dt);
        let moving = playing || self.history.iter().flatten().any(|l| *l > 0.004);
        if moving {
            self.remember(dt);
        }
        moving || self.bars.iter().any(|b| b.cap > 0.002) || self.needles.iter().any(|n| *n > 0.002)
    }

    /// Rolls the skyline on: a new row of the bars as they stand, whenever one is due.
    fn remember(&mut self, dt: f32) {
        // Kept small enough that turning stays smooth however long the music plays.
        self.spin = (self.spin + dt) % (std::f32::consts::TAU * 20.0);
        self.roll += dt * ROWS_PER_SECOND;
        if self.roll >= 1.0 {
            self.roll %= 1.0;
            let mut row = if self.history.len() >= ROWS { self.history.pop_back().unwrap_or_default() } else { Vec::new() };
            let run = self.bars.len().div_ceil(ROW_BARS).max(1);
            row.clear();
            row.extend(self.bars.chunks(run).map(|bars| bars.iter().map(|b| b.level).fold(0.0, f32::max)));
            self.history.push_front(row);
        }
    }

    fn transform(&mut self, tap: &Tap, head: u64, size: usize) {
        self.re.clear();
        self.im.clear();
        self.im.resize(size, 0.0);
        let start = head - size as u64;
        let turn = std::f32::consts::TAU / size as f32;
        self.re.extend((0..size).map(|i| {
            let (l, r) = tap.frame(start + i as u64);
            // A Hann window, so a pure tone stays in its own bar.
            (l + r) * 0.5 * (0.5 - 0.5 * (turn * i as f32).cos())
        }));
        fft(&mut self.re, &mut self.im);
    }

    fn measure_bars(&mut self, live: bool, size: usize, rate: f32, dt: f32) {
        let count = self.bars.len();
        let edge = |i: usize| LOW * (HIGH / LOW).powf(i as f32 / count as f32) * size as f32 / rate;
        let half = size / 2;
        for i in 0..count {
            let target = if live {
                let (from, to) = (edge(i), edge(i + 1));
                let (first, last) = ((from.ceil() as usize).min(half - 1), (to.floor() as usize).min(half - 1));
                let magnitude = |k: usize| self.re[k].hypot(self.im[k]);
                // A bass bar can be narrower than one FFT bin: it takes its place between two.
                let peak = if last >= first {
                    (first..=last).map(magnitude).fold(0.0, f32::max)
                } else {
                    let mid = (from + to) * 0.5;
                    let k = (mid as usize).min(half - 2);
                    let part = mid - k as f32;
                    magnitude(k) * (1.0 - part) + magnitude(k + 1) * part
                };
                // A full-scale tone comes to a quarter of the size through the window.
                let db = 20.0 * (peak * 4.0 / size as f32).max(1e-7).log10();
                // Music falls off toward the treble; the tilt evens the picture out.
                let tilt = 18.0 * i as f32 / count as f32;
                ((db + tilt - FLOOR) / -FLOOR).clamp(0.0, 1.0).powf(1.4)
            } else {
                0.0
            };
            let bar = &mut self.bars[i];
            let speed = if target > bar.level { 35.0 } else { 9.0 };
            bar.level += (target - bar.level) * (1.0 - (-speed * dt).exp());
            if bar.level >= bar.cap {
                (bar.cap, bar.hold, bar.speed) = (bar.level, 0.35, 0.0);
            } else if bar.hold > 0.0 {
                bar.hold -= dt;
            } else {
                bar.speed += 2.2 * dt;
                bar.cap = (bar.cap - bar.speed * dt).max(bar.level);
            }
        }
    }

    fn measure_scope(&mut self, tap: &Tap, live: bool, head: u64, rate: f32, dt: f32) {
        let points = self.scope.len();
        if !live {
            let fade = (-10.0 * dt).exp();
            return self.scope.iter_mut().for_each(|s| *s *= fade);
        }
        let mono = |at: u64| {
            let (l, r) = tap.frame(at);
            (l + r) * 0.5
        };
        let span = (rate * SCOPE_SECONDS) as u64;
        // It starts where the wave crosses upward, so a steady note stands still.
        let back = span.min(head.saturating_sub(span + 1));
        let earliest = head - span - back;
        let start = (earliest + 1..=head - span).find(|at| mono(at - 1) <= 0.0 && mono(*at) > 0.0).unwrap_or(head - span);
        for (i, s) in self.scope.iter_mut().enumerate() {
            *s = mono(start + span * i as u64 / points as u64).clamp(-1.0, 1.0);
        }
    }

    fn measure_needles(&mut self, tap: &Tap, live: bool, head: u64, rate: f32, dt: f32) {
        let mut target = [0.0; 2];
        if live {
            let span = ((rate * 0.05) as u64).clamp(1, head);
            let (mut left, mut right) = (0.0f32, 0.0f32);
            for at in head - span..head {
                let (l, r) = tap.frame(at);
                left += l * l;
                right += r * r;
            }
            target = [left, right].map(|sum| {
                let db = 10.0 * (sum / span as f32).max(1e-9).log10();
                ((db + 40.0) / 40.0).clamp(0.0, 1.0)
            });
        }
        // A real needle is heavy: about a third of a second to arrive.
        for (needle, target) in self.needles.iter_mut().zip(target) {
            *needle += (target - *needle) * (1.0 - (-9.0 * dt).exp());
        }
    }
}

/// An in-place radix-2 FFT; the length is a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    if n < 2 {
        return;
    }
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let angle = -std::f64::consts::PI / half as f64;
        for k in 0..half {
            let (sin, cos) = (angle * k as f64).sin_cos();
            let (sin, cos) = (sin as f32, cos as f32);
            for a in (k..n).step_by(half * 2) {
                let b = a + half;
                let (x, y) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                re[a] += x;
                im[a] += y;
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays `sound` into a tap in lumps, stepping an analyzer at 60 fps.
    fn play(rate: u32, channels: usize, lump: f32, seconds: f32, bands: usize, sound: impl Fn(f32, usize) -> f32) -> (Tap, Analyzer) {
        let (tap, mut a) = (Tap::default(), Analyzer::default());
        tap.set_rate(rate);
        let per_lump = (rate as f32 * lump) as usize;
        let (mut sent, mut time) = (0usize, 0.0f32);
        while time < seconds {
            while (sent as f32) < time * rate as f32 + per_lump as f32 {
                let from = sent;
                tap.push((0..per_lump * channels).map(|i| sound((from + i / channels) as f32 / rate as f32, i % channels)), channels, 1.0);
                sent += per_lump;
            }
            a.step(&tap, true, bands, 1.0 / 60.0, 0.08);
            time += 1.0 / 60.0;
        }
        (tap, a)
    }

    fn tone(hz: f32) -> impl Fn(f32, usize) -> f32 {
        move |t, _| (f64::from(t) * f64::from(hz) * std::f64::consts::TAU).sin() as f32 * 0.5
    }

    fn loudest(a: &Analyzer) -> usize {
        (0..a.bars.len()).max_by(|x, y| a.bars[*x].level.total_cmp(&a.bars[*y].level)).unwrap()
    }

    #[test]
    fn a_tone_lands_in_its_own_bar_at_every_rate() {
        for rate in [44_100, 48_000, 96_000, 192_000] {
            for hz in [60.0, 440.0, 1000.0, 8000.0] {
                let (_, a) = play(rate, 2, 0.01, 1.0, 64, tone(hz));
                let expected = (64.0 * (hz / LOW).ln() / (HIGH / LOW).ln()) as i32;
                let got = loudest(&a) as i32;
                assert!((got - expected).abs() <= 1, "{hz} Hz at {rate}: bar {got}, expected {expected}");
                assert!(a.bars[got as usize].level > 0.6, "{hz} Hz at {rate} is only {}", a.bars[got as usize].level);
            }
        }
    }

    #[test]
    fn lumpy_output_still_shows_music() {
        let (_, a) = play(192_000, 2, 0.1, 2.0, 48, tone(1000.0));
        assert!(a.bars[loudest(&a)].level > 0.6);
    }

    #[test]
    fn channels_drive_their_own_needles() {
        let (_, a) = play(48_000, 2, 0.01, 1.0, 32, |t, c| if c == 0 { tone(300.0)(t, c) } else { 0.0 });
        assert!(a.needles[0] > 0.6 && a.needles[1] < 0.01, "{:?}", a.needles);
        let (_, a) = play(48_000, 1, 0.01, 1.0, 32, tone(300.0));
        assert!((a.needles[0] - a.needles[1]).abs() < 0.01);
        let (_, a) = play(48_000, 6, 0.01, 1.0, 32, |t, c| if c > 1 { tone(300.0)(t, c) } else { 0.0 });
        assert!(a.needles[0] < 0.01);
    }

    #[test]
    fn everything_settles_after_a_pause_and_silence_is_flat() {
        let (tap, mut a) = play(48_000, 2, 0.01, 1.0, 32, tone(500.0));
        let frames = (0..600).take_while(|_| a.step(&tap, false, 32, 1.0 / 60.0, 0.08)).count();
        assert!(frames < 300, "still moving after {frames} frames");
        let (_, a) = play(48_000, 2, 0.01, 1.0, 32, |_, _| 0.0);
        assert!(a.bars.iter().all(|b| b.level == 0.0));
    }

    #[test]
    fn odd_settings_do_not_panic() {
        let (tap, mut a) = (Tap::default(), Analyzer::default());
        for (rate, bands, dt) in [(8_000, 1, 0.0), (384_000, 256, 0.1), (44_100, 0, 5.0), (192_000, 24, 0.016)] {
            tap.set_rate(rate);
            tap.push((0..30_000).map(|i| (i as f32).sin()), 2, 1.0);
            for _ in 0..5 {
                a.step(&tap, true, bands, dt, 0.08);
            }
            assert!(a.bars.iter().all(|b| b.level.is_finite() && b.cap.is_finite()));
        }
    }

    #[test]
    fn a_frame_is_cheap() {
        let (tap, mut a) = play(192_000, 2, 0.01, 0.5, 96, tone(1000.0));
        let start = std::time::Instant::now();
        for _ in 0..200 {
            a.step(&tap, true, 96, 0.0, 0.08);
        }
        println!("one frame at 192 kHz: {:.3} ms", start.elapsed().as_secs_f64() * 5.0);
    }
}
