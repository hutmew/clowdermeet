//! A test tone and a way to recognise it on the other side, so that a call can be tried without any
//! audio device.

pub const SAMPLE_RATE: u32 = 48_000;
/// WebRTC works in steps of 10 ms.
pub const STEP: usize = SAMPLE_RATE as usize / 100;

pub struct Tone {
    hertz: u32,
    position: u32,
}

impl Tone {
    pub const AMPLITUDE: f64 = 8000.0;

    pub fn new(hertz: u32) -> Self {
        Self { hertz, position: 0 }
    }

    pub fn next_step(&mut self) -> [i16; STEP] {
        std::array::from_fn(|_| {
            let turns = f64::from(self.hertz) * f64::from(self.position) / f64::from(SAMPLE_RATE);
            // A whole number of waves fits in a second, so starting over is not audible.
            self.position = (self.position + 1) % SAMPLE_RATE;
            ((turns * std::f64::consts::TAU).sin() * Self::AMPLITUDE) as i16
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub hertz: u32,
    pub amplitude: u32,
}

/// The strongest tone between 200 and 1200 Hz, looked for in steps of 20 Hz.
pub fn strongest_tone(samples: &[i16]) -> Heard {
    (200..=1200)
        .step_by(20)
        .map(|hertz| Heard {
            hertz,
            amplitude: amplitude_at(hertz, samples) as u32,
        })
        .max_by_key(|heard| heard.amplitude)
        .expect("the range is not empty")
}

/// Goertzel's algorithm: how strong one frequency is.
pub fn amplitude_at(hertz: u32, samples: &[i16]) -> f64 {
    let turn = std::f64::consts::TAU * f64::from(hertz) / f64::from(SAMPLE_RATE);
    let factor = 2.0 * turn.cos();
    let (mut last, mut before) = (0.0, 0.0);
    for sample in samples {
        (last, before) = (f64::from(*sample) + factor * last - before, last);
    }
    let power = last * last + before * before - factor * last * before;
    2.0 * power.max(0.0).sqrt() / samples.len().max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_recognised_by_pitch_and_strength() {
        let mut tone = Tone::new(440);
        let second: Vec<i16> = (0..100).flat_map(|_| tone.next_step()).collect();
        let heard = strongest_tone(&second);
        assert_eq!(heard.hertz, 440);
        assert!(heard.amplitude.abs_diff(Tone::AMPLITUDE as u32) < 50);
        assert!(amplitude_at(1000, &second) < 50.0);
    }

    #[test]
    fn silence_has_no_strength() {
        assert_eq!(strongest_tone(&[0; 4800]).amplitude, 0);
        assert_eq!(strongest_tone(&[]).amplitude, 0);
    }
}
