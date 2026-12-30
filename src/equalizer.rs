//! The equalizer: ten bands, an octave apart, over what is about to be heard. Off, or with every band
//! level, it doesn't touch the sound at all.

use std::f64::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use serde::{Deserialize, Serialize};

pub const BANDS: usize = 10;
pub const PITCHES: [f32; BANDS] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// The most a band is turned up or down, in dB.
pub const MOST: f32 = 12.0;
/// How wide a band is: about an octave.
const WIDTH: f64 = 1.41;

/// How the bands are set, as the settings keep it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curve {
    pub on: bool,
    pub gains: [f32; BANDS],
}

/// Curves to start from.
pub const PRESETS: [(&str, [f32; BANDS]); 9] = [
    ("Flat", [0.0; BANDS]),
    ("Bass boost", [6.0, 5.5, 4.5, 2.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Deep bass", [8.0, 6.5, 3.0, 0.0, -1.0, -1.0, 0.0, 0.0, 0.5, 1.0]),
    ("Rock", [4.5, 3.5, 2.0, 0.0, -1.0, -0.5, 1.5, 3.0, 3.5, 3.5]),
    ("Hip-hop", [5.5, 5.0, 2.5, 1.5, -1.0, -0.5, 1.0, 0.5, 2.0, 2.5]),
    ("Electronic", [5.0, 4.5, 1.5, 0.0, -1.5, 1.0, 0.5, 1.5, 4.0, 4.5]),
    ("Vocals", [-2.5, -2.0, -1.0, 1.0, 3.0, 3.5, 3.0, 1.5, 0.0, -1.0]),
    ("Acoustic", [3.0, 2.5, 1.5, 0.5, 1.0, 1.0, 2.0, 2.5, 2.0, 1.5]),
    ("Treble boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.5, 4.0, 5.0, 5.5]),
];

/// The preset a curve is, if it is one.
pub fn preset(gains: &[f32; BANDS]) -> Option<&'static str> {
    PRESETS.iter().find(|(_, g)| g.iter().zip(gains).all(|(a, b)| (a - b).abs() < 0.05)).map(|(name, _)| *name)
}

/// The curve where the audio thread can read it without waiting.
#[derive(Default)]
pub struct Shared([AtomicU32; BANDS]);

impl Shared {
    pub fn set(&self, curve: &Curve) {
        for (slot, gain) in self.0.iter().zip(curve.gains) {
            slot.store(if curve.on { gain.clamp(-MOST, MOST) } else { 0.0 }.to_bits(), Relaxed);
        }
    }

    fn get(&self) -> [f32; BANDS] {
        std::array::from_fn(|i| f32::from_bits(self.0[i].load(Relaxed)))
    }
}

/// One band's filter: a bell around its pitch.
#[derive(Clone, Copy, Default)]
struct Bell([f64; 5]);

impl Bell {
    fn new(pitch: f64, gain: f64, rate: f64) -> Self {
        let a = 10f64.powf(gain / 40.0);
        let (sin, cos) = (TAU * pitch / rate).sin_cos();
        let alpha = sin / (2.0 * WIDTH);
        let over = 1.0 + alpha / a;
        Self([(1.0 + alpha * a) / over, -2.0 * cos / over, (1.0 - alpha * a) / over, -2.0 * cos / over, (1.0 - alpha / a) / over])
    }

    /// How much louder it makes `pitch`, in dB.
    fn at(&self, pitch: f64, rate: f64) -> f64 {
        let [b0, b1, b2, a1, a2] = self.0;
        let (s1, c1) = (TAU * pitch / rate).sin_cos();
        let (s2, c2) = (2.0 * TAU * pitch / rate).sin_cos();
        let size = |x: f64, y: f64, z: f64| (x + y * c1 + z * c2).powi(2) + (y * s1 + z * s2).powi(2);
        10.0 * (size(b0, b1, b2) / size(1.0, a1, a2)).log10()
    }
}

fn bells(gains: &[f32; BANDS], rate: f32) -> impl Iterator<Item = (usize, Bell)> {
    let bands = PITCHES.iter().zip(*gains).enumerate();
    // A band above what the output can carry has nothing to do.
    bands
        .filter(move |(_, (pitch, gain))| *gain != 0.0 && **pitch < rate * 0.45)
        .map(move |(i, (pitch, gain))| (i, Bell::new(f64::from(*pitch), f64::from(gain), f64::from(rate))))
}

/// How much louder the whole curve makes `pitch`, in dB: neighbouring bands add up.
pub fn response(gains: &[f32; BANDS], pitch: f32) -> f32 {
    bells(gains, 96_000.0).map(|(_, b)| b.at(f64::from(pitch), 96_000.0)).sum::<f64>() as f32
}

/// How far everything is turned down so that what is turned up never distorts, in dB.
pub fn headroom(gains: &[f32; BANDS]) -> f32 {
    (0..=60).map(|i| response(gains, 25.0 * 2f32.powf(i as f32 / 6.3))).fold(0.0, f32::max)
}

const CHANNELS: usize = 8;

/// The equalizer at work, on the audio thread.
pub struct Equalizer {
    rate: f32,
    /// Where the bands are, on their way to where they are wanted: a jump would click.
    now: [f32; BANDS],
    wanted: [f32; BANDS],
    filters: [Option<Bell>; BANDS],
    memory: [[[f64; 2]; CHANNELS]; BANDS],
    /// How much quieter everything is, now and wanted.
    level: f32,
    quiet: f32,
}

impl Default for Equalizer {
    fn default() -> Self {
        Self { rate: 48_000.0, now: [0.0; BANDS], wanted: [0.0; BANDS], filters: [None; BANDS], memory: [[[0.0; 2]; CHANNELS]; BANDS], level: 1.0, quiet: 1.0 }
    }
}

impl Equalizer {
    pub fn configure(&mut self, rate: u32) {
        *self = Self { rate: rate as f32, ..Default::default() };
    }

    /// Shapes interleaved `samples` in place.
    pub fn run(&mut self, shared: &Shared, samples: &mut [f32], channels: usize) {
        let wanted = shared.get();
        if wanted != self.wanted {
            self.wanted = wanted;
            self.quiet = 10f32.powf(-headroom(&wanted) / 20.0);
        }
        if channels == 0 || channels > CHANNELS {
            return;
        }
        for part in samples.chunks_mut(256 * channels) {
            self.step();
            if self.level == 1.0 && self.filters.iter().all(Option::is_none) {
                continue;
            }
            for frame in part.chunks_exact_mut(channels) {
                for (c, s) in frame.iter_mut().enumerate() {
                    let mut x = f64::from(*s * self.level);
                    for (band, filter) in self.filters.iter().enumerate() {
                        let Some(Bell([b0, b1, b2, a1, a2])) = filter else { continue };
                        let m = &mut self.memory[band][c];
                        let y = b0 * x + m[0];
                        m[0] = b1 * x - a1 * y + m[1];
                        m[1] = b2 * x - a2 * y;
                        x = y;
                    }
                    *s = x as f32;
                }
            }
        }
    }

    /// A little closer to what is wanted.
    fn step(&mut self) {
        let near = |now: f32, wanted: f32, close: f32| if (wanted - now).abs() < close { wanted } else { now + (wanted - now) * 0.12 };
        self.level = near(self.level, self.quiet, 0.0005);
        if self.now == self.wanted {
            return;
        }
        for (now, wanted) in self.now.iter_mut().zip(self.wanted) {
            *now = near(*now, wanted, 0.02);
        }
        self.filters = [None; BANDS];
        for (i, bell) in bells(&self.now, self.rate) {
            self.filters[i] = Some(bell);
        }
        for (memory, filter) in self.memory.iter_mut().zip(&self.filters) {
            if filter.is_none() {
                *memory = [[0.0; 2]; CHANNELS];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a tone comes out compared with how it went in, in dB.
    fn tone(curve: Curve, hz: f32) -> f32 {
        let (shared, mut eq) = (Shared::default(), Equalizer::default());
        shared.set(&curve);
        let mut x: Vec<f32> = (0..96_000).flat_map(|i| [(i as f32 / 48_000.0 * hz * TAU as f32).sin() * 0.5; 2]).collect();
        for part in x.chunks_mut(960) {
            eq.run(&shared, part, 2);
        }
        let loud = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        20.0 * (loud(&x[96_000..]) / (0.5 / 2f32.sqrt())).log10()
    }

    #[test]
    fn off_or_flat_leaves_every_sample_alone() {
        for curve in [Curve { on: false, gains: [6.0; BANDS] }, Curve { on: true, gains: [0.0; BANDS] }] {
            let (shared, mut eq) = (Shared::default(), Equalizer::default());
            shared.set(&curve);
            let before: Vec<f32> = (0..9600).map(|i| (i as f32 * 0.37).sin()).collect();
            let mut after = before.clone();
            eq.run(&shared, &mut after, 2);
            assert_eq!(before, after);
        }
    }

    #[test]
    fn a_band_turns_up_its_own_pitch_and_nothing_gets_too_loud() {
        let mut gains = [0.0; BANDS];
        gains[1] = 6.0;
        let curve = Curve { on: true, gains };
        // Against a pitch far away it is six dB louder, and by itself no louder than it was.
        assert!((tone(curve, 62.0) - tone(curve, 4000.0) - 6.0).abs() < 0.3);
        assert!(tone(curve, 62.0) <= 0.05);
        for (name, gains) in PRESETS {
            for hz in [31.0, 62.0, 90.0, 125.0, 500.0, 3000.0, 12_000.0, 16_000.0] {
                assert!(tone(Curve { on: true, gains }, hz) < 0.1, "{name} at {hz} Hz");
            }
        }
    }

    #[test]
    fn turning_it_off_gives_the_sound_back() {
        let (shared, mut eq) = (Shared::default(), Equalizer::default());
        shared.set(&Curve { on: true, gains: PRESETS[2].1 });
        let mut some = vec![0.1; 96_000];
        eq.run(&shared, &mut some, 2);
        assert!(some.iter().all(|s| s.is_finite()) && some[95_000] != 0.1);
        shared.set(&Curve { on: false, gains: PRESETS[2].1 });
        eq.run(&shared, &mut vec![0.1; 192_000], 2);
        let mut last = vec![0.1; 960];
        eq.run(&shared, &mut last, 2);
        assert_eq!(last, vec![0.1; 960]);
    }
}
