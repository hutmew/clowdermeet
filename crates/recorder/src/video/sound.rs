//! A part of a WAV file as AAC.

use std::fs::File;

use chelys_aac::{Config, Encoder, Framing, Rate};

use super::{Result, unfit};
use crate::timeline::SAMPLE_RATE;
use crate::wav;

/// So many samples are in one frame of AAC.
pub const FRAME_SAMPLES: usize = 1024;
/// For one channel. Music is hard to tell from the original at this rate.
pub const BITS_PER_SECOND: u32 = 128_000;

pub struct Sound {
    encoder: Encoder,
    mixed: File,
    next: u64,
    end: u64,
    length: u64,
    frame: Vec<u8>,
}

impl Sound {
    /// The samples from `begin` to `end`, which are in the file.
    pub fn new(mixed: File, begin: u64, end: u64) -> Result<Self> {
        let rate = Rate::Constant {
            bits_per_second: BITS_PER_SECOND,
        };
        let config = Config::new(SAMPLE_RATE, 1, rate).framing(Framing::Raw);
        Ok(Self {
            encoder: Encoder::new(config).map_err(unfit)?,
            mixed,
            next: begin,
            end,
            length: end - begin,
            frame: Vec::new(),
        })
    }

    /// So many samples come out of a decoder before the first one that was put in.
    pub fn delay(&self) -> usize {
        self.encoder.delay()
    }

    /// In samples.
    pub fn length(&self) -> u64 {
        self.length
    }

    pub fn frames(&self) -> usize {
        (self.delay() + self.length as usize).div_ceil(FRAME_SAMPLES)
    }

    /// The first `frames()` calls give all of the sound.
    pub fn next_frame(&mut self) -> Result<&[u8]> {
        self.frame.clear();
        // The first call only fills the encoder.
        while self.frame.is_empty() {
            let count = (self.end - self.next).min(FRAME_SAMPLES as u64) as usize;
            let mut samples = wav::read(&self.mixed, self.next, count)?;
            self.next += count as u64;
            samples.resize(FRAME_SAMPLES, 0);
            let encoded = self.encoder.encode_interleaved(&samples, &mut self.frame);
            encoded.map_err(unfit)?;
        }
        Ok(&self.frame)
    }
}
