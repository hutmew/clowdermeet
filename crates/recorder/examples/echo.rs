//! Measures the echo canceller that ships with the livekit crate, without any audio hardware.
//!
//!     cargo run -p clowdermeet-recorder --example echo -- [folder to write WAV files to]
//!
//! A synthetic far voice is played into a synthetic room. The microphone picks up its echo and a
//! synthetic near voice. For each room: only the far voice for 20 s, both for 20 s, only the near
//! voice for 10 s, and the far voice again for 10 s after the echo path has changed.

use std::f32::consts::TAU;
use std::ops::Range;
use std::path::Path;

use anyhow::Result;
use livekit::webrtc::native::apm::AudioProcessingModule;

#[path = "../tests/support/mod.rs"]
mod support;
use support::random;

const RATE: usize = 48_000;
/// The canceller works on 10 ms at a time.
const FRAME: usize = RATE / 100;
const FAR_ONLY: Range<usize> = 0..20 * RATE;
const BOTH: Range<usize> = 20 * RATE..40 * RATE;
const NEAR_ONLY: Range<usize> = 40 * RATE..50 * RATE;
const FAR_AFTER_CHANGE: Range<usize> = 50 * RATE..60 * RATE;

struct Setup {
    name: &'static str,
    /// From handing sound to the speaker until its echo is in the microphone signal.
    delay_ms: usize,
    /// Told to the canceller. An app knows its buffers only roughly.
    delay_hint_ms: i32,
    /// Loudness of the echo against the near voice in the microphone.
    echo_db: f32,
    /// Whether the speaker is driven so hard that it distorts.
    distortion: bool,
    noise_suppression: bool,
}

const NORMAL: Setup = Setup {
    name: "normal: 60 ms, echo 6 dB below voice",
    delay_ms: 60,
    delay_hint_ms: 60,
    echo_db: -6.0,
    distortion: false,
    noise_suppression: false,
};

const SETUPS: [Setup; 10] = [
    NORMAL,
    Setup {
        name: "headphones, echo 60 dB below voice",
        echo_db: -60.0,
        ..NORMAL
    },
    Setup {
        name: "quiet echo, 20 dB below voice",
        echo_db: -20.0,
        ..NORMAL
    },
    Setup {
        name: "loud echo, 10 dB above voice",
        echo_db: 10.0,
        ..NORMAL
    },
    Setup {
        name: "loud echo, distorting speaker",
        echo_db: 10.0,
        distortion: true,
        ..NORMAL
    },
    Setup {
        name: "delay not told to the canceller",
        delay_hint_ms: 0,
        ..NORMAL
    },
    Setup {
        name: "delay 200 ms, not told",
        delay_ms: 200,
        delay_hint_ms: 0,
        ..NORMAL
    },
    Setup {
        name: "delay 450 ms, not told",
        delay_ms: 450,
        delay_hint_ms: 0,
        ..NORMAL
    },
    Setup {
        name: "delay 700 ms, not told",
        delay_ms: 700,
        delay_hint_ms: 0,
        ..NORMAL
    },
    Setup {
        name: "normal, with noise suppression",
        noise_suppression: true,
        ..NORMAL
    },
];

fn main() -> Result<()> {
    let dir = std::env::args().nth(1);
    let mut far = voice(1, 115.0, FAR_AFTER_CHANGE.end);
    far[NEAR_ONLY].fill(0.0);
    let mut near = voice(2, 205.0, FAR_AFTER_CHANGE.end);
    near[FAR_ONLY].fill(0.0);
    near[FAR_AFTER_CHANGE].fill(0.0);

    let peak = far
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let distorted: Vec<f32> = far.iter().map(|x| (x / peak * 3.0).tanh() * peak).collect();
    let (clean, distorted) = (reflect(&far), reflect(&distorted));

    println!(
        "All in dB unless marked. Echo removed:
A  while only the far voice speaks, last 10 s
B  time until that stays above 20 dB
C  last 5 s after the echo path has changed
D  in the pauses of the near voice while both speak
Near voice:
E  change while both speak, median of the loud 20 ms frames
F  the same for the worst tenth of them
G  part of them that is more than 10 dB too quiet
H  change while only the near voice speaks
"
    );
    println!(
        "{:38} {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} {:>6}",
        "", "A", "B", "C", "D", "E", "F", "G", "H"
    );
    for setup in &SETUPS {
        let echo = echo(
            if setup.distortion { &distorted } else { &clean },
            &far,
            setup,
        );
        let noise = (0..near.len() as u64).map(|n| (random(n) as f32 - 0.5) * 0.0006);
        let microphone: Vec<f32> = near
            .iter()
            .zip(&echo)
            .zip(noise)
            .map(|((a, b), c)| a + b + c)
            .collect();
        let output = cancel(&far, &microphone, setup)?;
        // The filters around the canceller shift the phase, so the output can only be compared with
        // the near voice after it went through the same filters.
        let undisturbed = cancel(&vec![0.0; far.len()], &near, setup)?;

        let removed = |part: Range<usize>| level(&microphone[part.clone()]) - level(&output[part]);
        let half_seconds = || FAR_ONLY.step_by(RATE / 2).map(|n| n..n + RATE / 2);
        let echo_left = |part: &Range<usize>| {
            level(&echo[part.clone()]) > level(&echo) - 10.0 && removed(part.clone()) < 20.0
        };
        let converged = half_seconds().rfind(echo_left).map_or(0, |part| part.end);
        // The pauses between the near voice's words show how the canceller copes in between.
        let (before, after): (Vec<_>, Vec<_>) = BOTH
            .step_by(2 * FRAME)
            .map(|n| n..n + 2 * FRAME)
            .filter(|part| level(&near[part.clone()]) < -70.0)
            .map(|part| (level(&microphone[part.clone()]), level(&output[part])))
            .filter(|(before, _)| *before > level(&echo) - 10.0)
            .unzip();
        let in_pauses = quantile(&before, 0.5) - quantile(&after, 0.5);
        let alone = kept(&undisturbed, &output, NEAR_ONLY);
        let both = kept(&undisturbed, &output, BOTH);
        let settled = if converged == FAR_ONLY.end {
            "never".into()
        } else {
            format!("{:.1} s", converged as f32 / RATE as f32)
        };
        let lost = both.iter().filter(|db| **db < -10.0).count() as f32 / both.len() as f32;
        println!(
            "{:38} {:6.1} {settled:>6} {:6.1} {in_pauses:6.1} | {:6.1} {:6.1} {:4.0} % {:6.1}",
            setup.name,
            removed(10 * RATE..FAR_ONLY.end),
            removed(55 * RATE..FAR_AFTER_CHANGE.end),
            quantile(&both, 0.5),
            quantile(&both, 0.1),
            100.0 * lost,
            quantile(&alone, 0.5),
        );
        if let Some(dir) = &dir {
            let name = setup.name.replace(|c: char| !c.is_alphanumeric(), "-");
            write_wav(
                &Path::new(dir).join(format!("{name}-microphone.wav")),
                &microphone,
            )?;
            write_wav(&Path::new(dir).join(format!("{name}-output.wav")), &output)?;
        }
    }
    Ok(())
}

fn cancel(far: &[f32], microphone: &[f32], setup: &Setup) -> Result<Vec<f32>> {
    let mut processing = AudioProcessingModule::new(true, false, true, setup.noise_suppression);
    let mut output = Vec::with_capacity(microphone.len());
    let frames = |sound| <[f32]>::as_chunks::<FRAME>(sound).0;
    for (far, microphone) in frames(far).iter().zip(frames(microphone)) {
        processing.process_reverse_stream(&mut to_i16(far), RATE as i32, 1)?;
        processing.set_stream_delay_ms(setup.delay_hint_ms)?;
        let mut frame = to_i16(microphone);
        processing.process_stream(&mut frame, RATE as i32, 1)?;
        output.extend(frame.iter().map(|sample| f32::from(*sample) / 32768.0));
    }
    Ok(output)
}

/// For every 20 ms in which the near voice is loud: how much of it is in the output, in dB. Only what
/// is proportional to the near voice counts, so echo that is left over does not.
fn kept(near: &[f32], output: &[f32], part: Range<usize>) -> Vec<f32> {
    let loud = level(&near[part.clone()]) - 10.0;
    let frames = |sound| <[f32]>::as_chunks::<{ 2 * FRAME }>(sound).0;
    frames(&near[part.clone()])
        .iter()
        .zip(frames(&output[part]))
        .filter(|(near, _)| level(*near) > loud)
        .map(|(near, output)| {
            20.0 * (product(near, output) / product(near, near))
                .max(0.001)
                .log10()
        })
        .collect()
}

/// What the room makes of a sound. The room changes when the last part begins.
fn reflect(sound: &[f32]) -> Vec<f32> {
    let mut reflected = vec![0.0; sound.len()];
    for (seed, part) in [(1, 0..FAR_AFTER_CHANGE.start), (2, FAR_AFTER_CHANGE)] {
        for (tap, gain) in room(seed) {
            let part = part.start.max(tap)..part.end;
            let source = &sound[part.start - tap..part.end - tap];
            for (sum, sample) in reflected[part].iter_mut().zip(source) {
                *sum += gain * sample;
            }
        }
    }
    reflected
}

fn echo(reflected: &[f32], far: &[f32], setup: &Setup) -> Vec<f32> {
    let gain = decibel(level(&far[FAR_ONLY]) + setup.echo_db - level(&reflected[FAR_ONLY]));
    let silence = std::iter::repeat_n(0.0, setup.delay_ms * RATE / 1000);
    silence
        .chain(reflected.iter().map(|sample| sample * gain))
        .take(far.len())
        .collect()
}

/// An impulse response as (samples, gain): the direct way and 150 reflections that fade by 60 dB in
/// 0.3 s, a furnished room.
fn room(seed: u64) -> Vec<(usize, f32)> {
    let reflection = |n: u64| {
        let place = random(seed * 1000 + n) as f32;
        let fade = decibel(-60.0 * place) * (random(seed * 1000 + 500 + n) as f32 - 0.5);
        ((place * 0.3 * RATE as f32) as usize, fade)
    };
    std::iter::once((0, 1.0))
        .chain((0..150).map(reflection))
        .collect()
}

/// Sound with the time and frequency structure of speech: syllables with a gliding pitch and moving
/// formants, hissing consonants, and pauses. The voiced parts are about 20 dB below full scale.
fn voice(seed: u64, pitch: f32, length: usize) -> Vec<f32> {
    const VOWELS: [[f32; 3]; 5] = [
        [730.0, 1090.0, 2440.0],
        [270.0, 2290.0, 3010.0],
        [300.0, 870.0, 2240.0],
        [530.0, 1840.0, 2480.0],
        [570.0, 840.0, 2410.0],
    ];
    let mut dice = (0..).map(|n| random(seed * 1_000_000 + n) as f32);
    let mut dice = move || dice.next().unwrap();
    let mut voice = Vec::with_capacity(length + RATE);
    let mut phase = 0.0;
    while voice.len() < length {
        let kind = dice();
        let samples = ((0.1 + 0.2 * dice()) * RATE as f32) as usize;
        if kind < 0.2 {
            voice.resize(voice.len() + 2 * samples, 0.0);
            continue;
        }
        let hiss = kind < 0.35;
        let vowel = VOWELS[(dice() * 4.99) as usize];
        let glide = 0.85 + 0.3 * dice();
        let mut formants = [[0.0; 2]; 3];
        let start = voice.len();
        for n in 0..samples {
            let part = n as f32 / samples as f32;
            phase += pitch * (glide + 0.15 * (0.5 - part)) / RATE as f32;
            let pulse = if phase >= 1.0 { 1.0 } else { 0.0 };
            phase = phase.fract();
            let source = if hiss {
                dice() - 0.5
            } else {
                pulse + 0.01 * (dice() - 0.5)
            };
            let mut sum = 0.0;
            for (state, frequency) in formants.iter_mut().zip(vowel) {
                let frequency = if hiss { frequency + 4000.0 } else { frequency };
                let width = if hiss { 0.90 } else { 0.99 };
                let next = source + 2.0 * width * (TAU * frequency / RATE as f32).cos() * state[0]
                    - width * width * state[1];
                *state = [next, state[0]];
                sum += next;
            }
            voice.push(sum * (std::f32::consts::PI * part).sin());
        }
        let loudness = if hiss { -32.0 } else { -20.0 };
        let gain = decibel(loudness - level(&voice[start..]));
        voice[start..].iter_mut().for_each(|sample| *sample *= gain);
    }
    voice.truncate(length);
    high_pass(high_pass(voice))
}

/// Speech has nothing below about 80 Hz, but the pulses above do.
fn high_pass(mut sound: Vec<f32>) -> Vec<f32> {
    let (mut input, mut output) = (0.0, 0.0);
    for sample in &mut sound {
        output = *sample - input + 0.99 * output;
        input = std::mem::replace(sample, output);
    }
    sound
}

fn product(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn level(samples: &[f32]) -> f32 {
    10.0 * (product(samples, samples) / samples.len() as f32)
        .max(1e-12)
        .log10()
}

fn decibel(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn quantile(values: &[f32], part: f32) -> f32 {
    let mut values = values.to_vec();
    values.sort_by(f32::total_cmp);
    values[((values.len() - 1) as f32 * part) as usize]
}

fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|sample| (sample * 32767.0) as i16)
        .collect()
}

fn write_wav(path: &Path, samples: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(path, spec)?;
    for sample in to_i16(samples) {
        wav.write_sample(sample)?;
    }
    Ok(wav.finalize()?)
}
