//! A part of a WAV file as AAC.

use std::fs::File;

use fdk_aac::enc::{
    AudioObjectType, BitRate, ChannelMode, Encoder, EncoderError, EncoderParams, Transport,
};

use super::{Result, unfit};
use crate::timeline::SAMPLE_RATE;
use crate::wav;

/// So many samples are in one frame of AAC.
pub const FRAME_SAMPLES: usize = 1024;
/// For one channel. Music is hard to tell from the original at this rate.
pub const BITS_PER_SECOND: u32 = 128_000;

pub struct Sound {
    encoder: Encoder,
    delay: usize,
    mixed: File,
    next: u64,
    end: u64,
    length: u64,
    frame: Vec<u8>,
}

impl Sound {
    /// The samples from `begin` to `end`, which are in the file.
    pub fn new(mixed: File, begin: u64, end: u64) -> Result<Self> {
        let encoder = Encoder::new(EncoderParams {
            bit_rate: BitRate::Cbr(BITS_PER_SECOND),
            sample_rate: SAMPLE_RATE,
            transport: Transport::Raw,
            channels: ChannelMode::Mono,
            audio_object_type: AudioObjectType::Mpeg4LowComplexity,
        })
        .map_err(unfit)?;
        let info = encoder.info().map_err(unfit)?;
        Ok(Self {
            encoder,
            delay: info.nDelay as usize,
            mixed,
            next: begin,
            end,
            length: end - begin,
            frame: vec![0; info.maxOutBufBytes as usize],
        })
    }

    /// So many samples come out of a decoder before the first one that was put in.
    pub fn delay(&self) -> usize {
        self.delay
    }

    /// In samples.
    pub fn length(&self) -> u64 {
        self.length
    }

    pub fn frames(&self) -> usize {
        (self.delay + self.length as usize).div_ceil(FRAME_SAMPLES)
    }

    /// The first `frames()` calls give all of the sound.
    pub fn next_frame(&mut self) -> Result<&[u8]> {
        loop {
            let count = (self.end - self.next).min(FRAME_SAMPLES as u64) as usize;
            let mut samples = wav::read(&self.mixed, self.next, count)?;
            self.next += count as u64;
            samples.resize(FRAME_SAMPLES, 0);
            let info = self.encoder.encode(&samples, &mut self.frame);
            let info = info.map_err(|error: EncoderError| unfit(error))?;
            if info.input_consumed != FRAME_SAMPLES {
                return Err(unfit("the encoder left samples over"));
            }
            // The first calls only fill the encoder.
            if info.output_size > 0 {
                return Ok(&self.frame[..info.output_size]);
            }
        }
    }
}
