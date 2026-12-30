use std::collections::VecDeque;
use std::io;

use anyhow::{Context, Result};
use rubato::{FftFixedIn, Resampler as _};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use crate::cache::Reader;

pub struct Info {
    pub sample_rate: u32,
    pub channels: usize,
    pub bits: Option<u32>,
    pub codec: &'static str,
}

pub struct Decoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track: u32,
    download: crate::cache::Download,
    /// Reused for every packet's interleaved samples.
    samples: Option<SampleBuffer<f32>>,
    pub info: Info,
}

impl Decoder {
    pub fn open(reader: Reader) -> Result<Self> {
        let download = reader.download();
        let mss = MediaSourceStream::new(Box::new(reader), Default::default());
        let format = symphonia::default::get_probe().format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default())?.format;
        let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).context("no audio track")?;
        let p = &track.codec_params;
        let info = Info {
            sample_rate: p.sample_rate.context("unknown sample rate")?,
            channels: p.channels.map_or(2, |c| c.count()),
            bits: p.bits_per_sample,
            codec: symphonia::default::get_codecs().get_codec(p.codec).map_or("?", |c| c.short_name),
        };
        let decoder = symphonia::default::get_codecs().make(p, &DecoderOptions::default())?;
        Ok(Self { track: track.id, format, decoder, download, samples: None, info })
    }

    /// Seeking needs the stream's full length, which is known once the download is done.
    pub fn can_seek(&self) -> bool {
        self.download.done()
    }

    pub fn seek(&mut self, seconds: f64) -> Result<()> {
        let to = SeekTo::Time { time: Time::from(seconds), track_id: Some(self.track) };
        self.format.seek(SeekMode::Coarse, to)?;
        self.decoder.reset();
        Ok(())
    }

    /// The next packet's samples, interleaved; None at the end.
    pub fn next(&mut self) -> Result<Option<&[f32]>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(audio) => {
                    let (capacity, spec) = (audio.capacity() as u64, *audio.spec());
                    let needed = capacity as usize * spec.channels.count();
                    if self.samples.as_ref().is_none_or(|buf| buf.capacity() < needed) {
                        self.samples = Some(SampleBuffer::new(capacity, spec));
                    }
                    let buf = self.samples.as_mut().expect("just made");
                    buf.copy_interleaved_ref(audio);
                    return Ok(Some(buf.samples()));
                }
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
}

pub fn map_channels(input: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    for frame in input.chunks(from) {
        out.extend((0..to).map(|c| frame[c.min(from - 1)]));
    }
}

/// Where a track's sound comes from: a decoder, or in the tests something made up.
pub trait Sound: Send {
    fn info(&self) -> &Info;
    fn can_seek(&self) -> bool;
    fn seek(&mut self, seconds: f64) -> Result<()>;
    fn next(&mut self) -> Result<Option<&[f32]>>;
}

impl Sound for Decoder {
    fn info(&self) -> &Info {
        &self.info
    }
    fn can_seek(&self) -> bool {
        self.can_seek()
    }
    fn seek(&mut self, seconds: f64) -> Result<()> {
        self.seek(seconds)
    }
    fn next(&mut self) -> Result<Option<&[f32]>> {
        self.next()
    }
}

/// Converts interleaved samples to the device's rate, reusing its buffers (none when the rates
/// match). What comes out is exactly as long as what went in, without the resampler's own delay
/// before it or the silence it pads with after it: tracks that belong together stay together.
pub struct Resampler {
    inner: Option<FftFixedIn<f32>>,
    pending: Vec<Vec<f32>>,
    output: Vec<Vec<f32>>,
    /// Frames of delay still to leave out, frames taken in, and frames given out.
    skip: usize,
    taken: u64,
    given: u64,
    ratio: f64,
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Result<Self> {
        let inner = (from != to).then(|| FftFixedIn::new(from as usize, to as usize, 1024, 2, channels)).transpose()?;
        let output = inner.as_ref().map_or_else(Vec::new, |r| r.output_buffer_allocate(true));
        let skip = inner.as_ref().map_or(0, |r| r.output_delay());
        Ok(Self { inner, pending: vec![Vec::new(); channels], output, skip, taken: 0, given: 0, ratio: f64::from(to) / f64::from(from) })
    }

    pub fn push(&mut self, input: &[f32], out: &mut VecDeque<f32>) -> Result<()> {
        if self.inner.is_none() {
            out.extend(input);
            return Ok(());
        }
        let channels = self.pending.len();
        for frame in input.chunks_exact(channels) {
            for (c, s) in frame.iter().enumerate() {
                self.pending[c].push(*s);
            }
            self.taken += 1;
        }
        while let Some(r) = &mut self.inner
            && self.pending[0].len() >= r.input_frames_next()
        {
            let n = r.input_frames_next();
            let chunk: Vec<&[f32]> = self.pending.iter().map(|p| &p[..n]).collect();
            let (_, frames) = r.process_into_buffer(&chunk, &mut self.output, None)?;
            self.pending.iter_mut().for_each(|p| drop(p.drain(..n)));
            self.give(frames, u64::MAX, out);
        }
        Ok(())
    }

    /// Hands out what was resampled, up to `end` frames in all.
    fn give(&mut self, frames: usize, end: u64, out: &mut VecDeque<f32>) {
        let from = self.skip.min(frames);
        self.skip -= from;
        let to = from + end.saturating_sub(self.given).min((frames - from) as u64) as usize;
        interleave(&self.output, from..to, out);
        self.given += (to - from) as u64;
    }

    /// Frames still to come out for what went in.
    pub fn owed(&self) -> u64 {
        if self.inner.is_none() { 0 } else { ((self.taken as f64 * self.ratio).round() as u64).saturating_sub(self.given) }
    }

    pub fn flush(&mut self, out: &mut VecDeque<f32>) -> Result<()> {
        let end = (self.taken as f64 * self.ratio).round() as u64;
        // The last of it comes out once enough silence has followed it in.
        for _ in 0..16 {
            let Some(r) = self.inner.as_mut().filter(|_| self.given < end) else { break };
            let chunk: Vec<&[f32]> = self.pending.iter().map(Vec::as_slice).collect();
            let some = (!chunk[0].is_empty()).then_some(chunk.as_slice());
            let (_, frames) = r.process_partial_into_buffer(some, &mut self.output, None)?;
            self.pending.iter_mut().for_each(Vec::clear);
            self.give(frames, end, out);
        }
        Ok(())
    }
}

fn interleave(channels: &[Vec<f32>], frames: std::ops::Range<usize>, out: &mut VecDeque<f32>) {
    for i in frames {
        out.extend(channels.iter().map(|c| c[i]));
    }
}
