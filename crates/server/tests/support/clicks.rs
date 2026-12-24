//! Everybody makes clicks at known, irregular times. The same click is looked up in `mixed.wav` and in the
//! sound of the video, as the decoder of macOS plays it.

use std::path::Path;
use std::process::Command;

use clowdermeet_protocol::*;

use super::live::sound::{SAMPLE_RATE, random, read_wav};

const RATE: f64 = SAMPLE_RATE as f64;
const CLICK_SECONDS: f64 = 0.02;
/// How far around the expected place a click is looked for.
const SEARCH_SECONDS: f64 = 0.25;
pub const TARGET_MS: f64 = 40.0;

/// Click `n` is somewhere in the `n`th 0.7 s, so that no two distances are the same.
fn click_time(n: u64) -> f64 {
    0.7 * n as f64 + 0.35 * random(n)
}

/// A sweep from 500 to 4500 Hz.
fn click(t: f64) -> f64 {
    if !(0.0..CLICK_SECONDS).contains(&t) {
        return 0.0;
    }
    let part = t / CLICK_SECONDS;
    let phase = 500.0 * t + 4000.0 * t * part / 2.0;
    0.5 * (std::f64::consts::PI * part).sin().powi(2) * (std::f64::consts::TAU * phase).sin()
}

/// What person `who` of two hears `t` seconds after both have come in.
pub fn sound(music: bool, who: u64, t: f64) -> f64 {
    let n = (t / 0.7) as u64;
    let clicks = if n % 2 == who {
        click(t - click_time(n))
    } else {
        0.0
    };
    let wave = |hz: f64| (std::f64::consts::TAU * hz * t).sin();
    // Without a pause.
    let chord = 0.03 * (wave(220.0) + wave(277.2) + wave(329.6));
    clicks + if music && who == 0 { chord } else { 0.0 }
}

/// Prints how far each click of the video is from where the audio files and the manifest have it.
pub fn fits(folder: &Path, manifest: &RecordingManifest, video: &CompositeVideo) -> bool {
    let start = (video.started_at.0 - manifest.started_at.0) as f64 / 1000.0;
    let mixed = read_wav(&folder.join(&manifest.mixed_file));
    let sound = apple_decodes(&folder.join(&video.file));
    let offsets: Vec<f64> = clicks(&sound)
        .into_iter()
        .filter_map(|in_video| {
            let from = start + in_video - SEARCH_SECONDS;
            let nearby = part(&mixed, from, 2.0 * SEARCH_SECONDS)?;
            let in_audio = clicks(nearby)
                .into_iter()
                .map(|t| t - SEARCH_SECONDS)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))?;
            Some(in_audio * -1000.0)
        })
        .collect();
    let farthest = offsets
        .iter()
        .copied()
        .max_by(|a, b| a.abs().total_cmp(&b.abs()));
    let farthest = farthest.unwrap_or(0.0);
    println!(
        "  {} from {start:.3} s, {:.2} s long: {} clicks, up to {farthest:+.1} ms from the audio",
        video.file,
        sound.len() as f64 / RATE,
        offsets.len(),
    );
    let made = sound.len() as f64 / RATE / 0.7;
    assert!(offsets.len() as f64 > 0.8 * made - 2.0, "of {made:.0}");
    farthest.abs() <= TARGET_MS
}

fn part(samples: &[i16], from: f64, seconds: f64) -> Option<&[i16]> {
    let at = |t: f64| (t >= 0.0).then_some((t * RATE) as usize);
    samples.get(at(from)?..at(from + seconds)?)
}

fn apple_decodes(video: &Path) -> Vec<i16> {
    let wav = tempfile::NamedTempFile::with_suffix(".wav").unwrap();
    let done = Command::new("/usr/bin/afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@48000", "-c", "1"])
        .args([video, wav.path()])
        .status()
        .unwrap();
    assert!(done.success(), "Apple cannot read {}", video.display());
    read_wav(wav.path())
}

/// The seconds at which there are clicks.
fn clicks(samples: &[i16]) -> Vec<f64> {
    let template: Vec<f64> = (0..(CLICK_SECONDS * RATE) as usize)
        .map(|n| click(n as f64 / RATE) * f64::from(i16::MAX))
        .collect();
    let energy: f64 = template.iter().map(|v| v * v).sum();
    let likeness = |n: usize| {
        let part = samples.get(n..n + template.len())?;
        let pairs = part.iter().map(|v| f64::from(*v)).zip(&template);
        Some(pairs.map(|(a, b)| a * b).sum::<f64>() / energy)
    };
    let mut found = Vec::new();
    let mut n = 0;
    while n < samples.len() {
        // A click is far louder than everything else.
        if samples[n].unsigned_abs() < 6000 {
            n += 1;
            continue;
        }
        let nearby = n.saturating_sub(template.len())..n + template.len();
        let best = nearby
            .filter_map(|n| Some((likeness(n)?, n)))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((0.5.., at)) = best {
            found.push(at as f64 / RATE);
        }
        n += 2 * template.len();
    }
    found
}
