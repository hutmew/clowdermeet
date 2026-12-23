//! The echo canceller that WebRTC runs between the speakers and the microphone, fed with a
//! simulated room instead of real devices.

use livekit::webrtc::native::apm::AudioProcessingModule;

const SAMPLE_RATE: usize = 48_000;
const STEP: usize = SAMPLE_RATE / 100;
const SECONDS: usize = 12;

/// Syllables of coloured noise. A steady tone would not do: the canceller learns from speech.
struct Speech {
    state: u32,
    smooth: f64,
    syllables_per_second: f64,
    position: usize,
}

impl Speech {
    fn new(seed: u32, syllables_per_second: f64) -> Self {
        Self {
            state: seed,
            smooth: 0.0,
            syllables_per_second,
            position: 0,
        }
    }

    fn next(&mut self) -> f64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        let noise = f64::from(self.state) / f64::from(u32::MAX) * 2.0 - 1.0;
        self.smooth += 0.25 * (noise - self.smooth);
        let time = self.position as f64 / SAMPLE_RATE as f64;
        self.position += 1;
        let syllable = (time * self.syllables_per_second * std::f64::consts::TAU).sin();
        self.smooth * syllable.max(0.0) * 16_000.0
    }
}

/// How the speakers reach the microphone: 40 ms late, quieter, and with reflections.
fn echo_at(far: &[f64], now: usize) -> f64 {
    [(1920, 0.35), (2500, 0.15), (3700, 0.08), (5900, 0.04)]
        .iter()
        .filter_map(|(delay, strength)| Some(far[now.checked_sub(*delay)?] * strength))
        .sum()
}

fn loudness(samples: &[f64]) -> f64 {
    let power = samples.iter().map(|s| s * s).sum::<f64>() / samples.len() as f64;
    10.0 * power.max(1e-9).log10()
}

/// Returns what the microphone picked up and what is left of it, both for the last 4 seconds.
fn run(echo_cancellation: bool, near: impl Fn(usize) -> bool) -> (Vec<f64>, Vec<f64>) {
    let mut processing = AudioProcessingModule::new(echo_cancellation, false, false, false);
    let (mut far_voice, mut near_voice) = (Speech::new(1, 3.0), Speech::new(77, 2.0));
    let (mut far, mut picked_up, mut sent) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..SECONDS * 100 {
        let start = far.len();
        far.extend((0..STEP).map(|_| far_voice.next()));
        let mut speakers: Vec<i16> = far[start..].iter().map(|s| *s as i16).collect();
        processing
            .process_reverse_stream(&mut speakers, SAMPLE_RATE as i32, 1)
            .unwrap();
        let heard: Vec<f64> = (start..start + STEP)
            .map(|now| {
                let voice = near_voice.next();
                echo_at(&far, now) + if near(now / SAMPLE_RATE) { voice } else { 0.0 }
            })
            .collect();
        let mut microphone: Vec<i16> = heard.iter().map(|s| *s as i16).collect();
        processing.set_stream_delay_ms(40).unwrap();
        processing
            .process_stream(&mut microphone, SAMPLE_RATE as i32, 1)
            .unwrap();
        picked_up.extend(heard);
        sent.extend(microphone.iter().map(|s| f64::from(*s)));
    }
    let settled = (SECONDS - 4) * SAMPLE_RATE;
    (picked_up.split_off(settled), sent.split_off(settled))
}

#[test]
fn the_far_side_does_not_hear_itself() {
    let (picked_up, sent) = run(true, |_| false);
    let removed = loudness(&picked_up) - loudness(&sent);
    println!("echo reduced by {removed:.1} dB");
    assert!(removed > 25.0, "only {removed:.1} dB");
}

#[test]
fn without_the_canceller_the_echo_stays() {
    let (picked_up, sent) = run(false, |_| false);
    let removed = loudness(&picked_up) - loudness(&sent);
    assert!(removed.abs() < 3.0, "{removed:.1} dB");
}

#[test]
fn our_own_voice_gets_through_while_the_far_side_talks() {
    let (picked_up, sent) = run(true, |second| second >= SECONDS - 4);
    let lost = loudness(&picked_up) - loudness(&sent);
    println!("both talking: level changed by {:.1} dB", -lost);
    assert!(lost < 6.0, "lost {lost:.1} dB");
}
