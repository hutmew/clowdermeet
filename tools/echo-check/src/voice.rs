//! Voices as files. macOS speaks the text into a file, which plays nothing.

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, ensure};

use crate::measure::{RATE, decibel, power};

pub enum Pitch {
    /// About 235 Hz.
    Normal,
    /// About 120 Hz, so that the two voices of a simulated call differ.
    Low,
}

/// As loud as a voice in a call: 20 dB below full scale.
pub fn speak(text: &str, pitch: Pitch) -> Result<Vec<f32>> {
    let file = tempfile::Builder::new().suffix(".wav").tempfile()?;
    let pitch = match pitch {
        Pitch::Normal => "",
        Pitch::Low => "[[pbas 30]]",
    };
    let status = Command::new("/usr/bin/say")
        .args(["-v", "Kyoko", "--file-format=WAVE"])
        .arg(format!("--data-format=LEI16@{RATE}"))
        .arg("-o")
        .arg(file.path())
        .arg(format!("{pitch}{text}"))
        .status()
        .context("say")?;
    ensure!(status.success(), "say: {status}");
    let mut voice = read(file.path())?;
    ensure!(power(&voice) > 0.0, "say が音声を作れませんでした");
    let gain = gain(-20.0 - decibel(power(&voice)));
    voice
        .iter_mut()
        .for_each(|sample| *sample = (*sample * gain).clamp(-0.95, 0.95));
    Ok(voice)
}

pub fn gain(decibel: f32) -> f32 {
    10f32.powf(decibel / 20.0)
}

fn read(path: &Path) -> Result<Vec<f32>> {
    hound::WavReader::open(path)?
        .samples::<i16>()
        .map(|sample| Ok(from_i16(sample?)))
        .collect()
}

pub fn write(path: &Path, sound: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut file = hound::WavWriter::create(path, spec)?;
    for sample in sound {
        file.write_sample(to_i16(*sample))?;
    }
    Ok(file.finalize()?)
}

pub fn from_i16(sample: i16) -> f32 {
    f32::from(sample) / 32768.0
}

pub fn to_i16(sample: f32) -> i16 {
    (sample * 32767.0) as i16
}
