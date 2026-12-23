//! A room, a person and an echo canceller that exist only as numbers.

use std::collections::VecDeque;

use anyhow::Result;
use livekit::webrtc::native::apm::AudioProcessingModule;

use crate::measure::{RATE, Take, decibel, loud_level, power};
use crate::script::{Script, Stage};
use crate::voice::{from_i16, gain, to_i16};

/// 10 ms, the step in which WebRTC works.
pub const STEP: usize = RATE / 100;

const VOICE_LEVEL: f32 = -26.0;
/// A quiet room, 50 dB below the voice.
const NOISE_LEVEL: f32 = -76.0;

#[derive(Clone, Copy)]
pub struct Echo {
    /// Against the voice, both in the microphone.
    pub level: f32,
    pub trouble: Option<Trouble>,
}

/// What a real room may do to an echo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The speaker is driven hard. No linear filter removes that part of the echo.
    Distortion,
    /// The person moves when they start to read, which changes all reflections.
    Movement,
    /// Microphone and speakers are two devices with clocks of their own.
    Drift,
}

pub struct Room {
    /// The ways from the speaker to the microphone as (samples, gain).
    ways: Vec<(usize, f32)>,
    trouble: Option<Trouble>,
    played: Vec<f32>,
    person: Vec<f32>,
    spoken: usize,
    random: Random,
}

/// What reaches the microphone, still apart.
pub struct PickedUp {
    pub voice: Vec<f32>,
    pub echo: Vec<f32>,
    pub noise: Vec<f32>,
}

impl PickedUp {
    pub fn all(&self) -> Vec<f32> {
        let voice_and_echo = self.voice.iter().zip(&self.echo).map(|(a, b)| a + b);
        voice_and_echo
            .zip(&self.noise)
            .map(|(a, b)| a + b)
            .collect()
    }
}

impl Room {
    pub fn new(far: &[f32], person: &[f32], echo: Echo) -> Self {
        let level = gain(VOICE_LEVEL - loud_level(person));
        let mut room = Self {
            ways: Vec::new(),
            trouble: echo.trouble,
            played: Vec::new(),
            person: person.iter().map(|sample| sample * level).collect(),
            spoken: 0,
            random: Random(7),
        };
        // The direct way and 150 reflections that fade by 60 dB in 0.25 s: a furnished room.
        room.ways.push((RATE / 25, 1.0));
        for _ in 0..150 {
            let place = room.random.next();
            let fade = gain(-60.0 * place) * (room.random.next() - 0.5);
            let samples = RATE / 25 + (place * 0.25 * RATE as f32) as usize;
            room.ways.push((samples, fade));
        }
        let sample: Vec<f32> = far[..far.len().min(10 * RATE)]
            .chunks(STEP)
            .flat_map(|step| room.step(step, Stage::FarOnly).echo)
            .collect();
        let level = gain(VOICE_LEVEL + echo.level - decibel(power(&sample)));
        room.ways.iter_mut().for_each(|(_, gain)| *gain *= level);
        room.played.clear();
        room
    }

    pub fn step(&mut self, speaker: &[f32], stage: Stage) -> PickedUp {
        let speaks = matches!(stage, Stage::Both | Stage::NearOnly);
        if speaks && self.spoken == 0 && self.trouble == Some(Trouble::Movement) {
            for (samples, gain) in &mut self.ways[1..] {
                *samples += (self.random.next() * 48.0) as usize;
                *gain *= 0.5 + self.random.next();
            }
        }
        let start = self.played.len();
        let distorted = self.trouble == Some(Trouble::Distortion);
        self.played
            .extend(speaker.iter().map(|sample| match distorted {
                true => (sample * 3.0).tanh() / 3.0,
                false => *sample,
            }));
        let slow = match self.trouble {
            Some(Trouble::Drift) => 30e-6,
            _ => 0.0,
        };
        let echo = (start..self.played.len())
            .map(|now| {
                let late = now as f64 * slow;
                let (whole, part) = (late as usize, late.fract() as f32);
                let at = |delay: usize| {
                    now.checked_sub(delay + whole)
                        .map_or(0.0, |n| self.played[n])
                };
                let ways = self.ways.iter();
                ways.map(|(delay, gain)| gain * (at(*delay) * (1.0 - part) + at(delay + 1) * part))
                    .sum()
            })
            .collect();
        let voice = match speaks {
            true => {
                self.spoken += speaker.len();
                let voice = self.person.iter().cycle();
                let voice = voice.skip(self.spoken - speaker.len());
                voice.take(speaker.len()).copied().collect()
            }
            false => vec![0.0; speaker.len()],
        };
        let level = gain(NOISE_LEVEL) * 12f32.sqrt();
        let noise = (0..speaker.len())
            .map(|_| (self.random.next() - 0.5) * level)
            .collect();
        PickedUp { voice, echo, noise }
    }
}

/// What stands between the microphone and the other side.
pub enum Canceller {
    WebRtc(AudioProcessingModule),
    /// Does harm of a known size, to check the measuring with it.
    Known {
        damage: Damage,
        /// What is on its way, which makes the delay.
        late: VecDeque<f32>,
        steps: u64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Damage {
    /// How much quieter the echo gets, in dB.
    pub echo: f32,
    /// The same while both speak. A canceller that sees two voices may hold back.
    pub echo_while_both: f32,
    /// How often the voice is cut while the far voice plays, from 0 to 1.
    pub cut: f32,
    pub delay_ms: usize,
}

impl Canceller {
    /// The echo canceller and the noise suppression that livekit switches on for a microphone. The
    /// gain control is left out: this module only offers another kind of it, one that turns bits of
    /// left over echo up to full loudness.
    pub fn web_rtc() -> Self {
        Self::WebRtc(AudioProcessingModule::new(true, false, true, true))
    }

    pub fn known(damage: Damage) -> Self {
        Self::Known {
            damage,
            late: vec![0.0; damage.delay_ms * RATE / 1000].into(),
            steps: 0,
        }
    }

    pub fn step(
        &mut self,
        speaker: &[f32],
        picked_up: &PickedUp,
        stage: Stage,
    ) -> Result<Vec<f32>> {
        match self {
            Self::WebRtc(processing) => {
                let rate = RATE as i32;
                let mut speaker: Vec<i16> = speaker.iter().copied().map(to_i16).collect();
                processing.process_reverse_stream(&mut speaker, rate, 1)?;
                processing.set_stream_delay_ms(40)?;
                let mut sent: Vec<i16> = picked_up.all().into_iter().map(to_i16).collect();
                processing.process_stream(&mut sent, rate, 1)?;
                Ok(sent.into_iter().map(from_i16).collect())
            }
            Self::Known {
                damage,
                late,
                steps,
            } => {
                // Cuts last 100 ms, about a syllable. They are spread evenly over each second.
                let place = *steps / 10 * 7 % 10;
                *steps += 1;
                let cut = stage == Stage::Both && (place as f32) < damage.cut * 10.0;
                let voice = if cut { 0.01 } else { 1.0 };
                let echo = gain(match stage {
                    Stage::Both => damage.echo_while_both,
                    Stage::Silence | Stage::FarOnly | Stage::NearOnly => damage.echo,
                });
                let sounds = (picked_up.voice.iter().zip(&picked_up.echo)).zip(&picked_up.noise);
                late.extend(sounds.map(|((a, b), c)| a * voice + b * echo + c));
                Ok(late.drain(..speaker.len()).collect())
            }
        }
    }
}

/// A whole test without waiting for the clock and without a call.
pub fn rehearse(
    script: Script,
    far: &[f32],
    mut room: Room,
    mut canceller: Canceller,
) -> Result<Rehearsal> {
    let mut far = far.iter().cycle().copied();
    let mut take = Take {
        far: Vec::new(),
        microphone: Vec::new(),
        sent: Vec::new(),
        parts: script.parts(0.0),
    };
    let mut voice = Vec::new();
    for (stage, duration) in script.stages() {
        for _ in 0..duration.as_millis() / 10 {
            let speaker: Vec<f32> = match stage.far_speaks() {
                true => far.by_ref().take(STEP).collect(),
                false => vec![0.0; STEP],
            };
            let picked_up = room.step(&speaker, stage);
            take.sent
                .extend(canceller.step(&speaker, &picked_up, stage)?);
            take.microphone.extend(picked_up.all());
            take.far.extend(speaker);
            voice.extend(picked_up.voice);
        }
    }
    Ok(Rehearsal { take, voice })
}

pub struct Rehearsal {
    pub take: Take,
    /// The voice alone, as nobody could record it in a real room.
    pub voice: Vec<f32>,
}

/// The same numbers in every run.
struct Random(u64);

impl Random {
    /// From 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) >> 40) as f32 / (1 << 24) as f32
    }
}
