//! Synthetic participants for trying the recorder against a real media stack.
#![allow(dead_code)] // Each user of this module needs a different part.

use std::f64::consts::TAU;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use clowdermeet_protocol::LivekitToken;
use livekit::prelude::*;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::{AudioSourceOptions, native::NativeAudioSource};
use livekit_api::access_token::{AccessToken, VideoGrants};
use livekit_api::services::room::RoomClient;
use tokio::runtime::Handle;

pub const SAMPLE_RATE: u32 = 48_000;
const FRAME: u64 = 480;

/// The LiveKit server that scripts/with-stack.sh has started, and one room on it.
pub struct Stage {
    pub url: String,
    pub room: String,
    key: String,
    secret: String,
}

impl Stage {
    pub fn new(name: &str) -> Self {
        let read = |name| std::env::var(name).expect("run this with scripts/with-stack.sh");
        Self {
            url: read("LIVEKIT_URL"),
            room: format!("recorder-{name}-{}", std::process::id()),
            key: read("LIVEKIT_API_KEY"),
            secret: read("LIVEKIT_API_SECRET"),
        }
    }

    fn token(&self, identity: &str, hidden: bool) -> String {
        let grants = VideoGrants {
            room_join: true,
            room: self.room.clone(),
            hidden,
            can_publish: Some(!hidden),
            ..Default::default()
        };
        AccessToken::with_api_key(&self.key, &self.secret)
            .with_identity(identity)
            .with_name(identity)
            .with_grants(grants)
            .to_jwt()
            .unwrap()
    }

    pub fn recorder_token(&self) -> LivekitToken {
        LivekitToken(self.token("recorder", true))
    }

    /// Like the server does when a meeting is ended for everybody.
    pub async fn close_room(&self) {
        let url = self.url.replacen("ws", "http", 1);
        let rooms = RoomClient::with_api_key(&url, &self.key, &self.secret);
        rooms.delete_room(&self.room).await.unwrap();
    }

    pub async fn join(&self, identity: &str) -> Room {
        let mut options = RoomOptions::default();
        options.auto_subscribe = false;
        let token = self.token(identity, false);
        let (room, mut events) = Room::connect(&self.url, &token, options).await.unwrap();
        tokio::spawn(async move { while events.recv().await.is_some() {} });
        room
    }
}

/// What is wrong with a participant's microphone and network.
#[derive(Clone, Copy, Default)]
pub struct Flaws {
    /// How much faster than real time the sample clock runs, in parts per million.
    pub clock_ppm: f64,
    /// Every frame is held back for a random time up to this, without changing the order.
    pub jitter: Duration,
}

/// A microphone that hears `sound`, a function of the seconds since `zero`.
pub struct Microphone {
    pub track: LocalAudioTrack,
    on: Arc<AtomicBool>,
}

impl Microphone {
    pub fn new(zero: Instant, flaws: Flaws, sound: impl Fn(f64) -> f64 + Send + 'static) -> Self {
        let raw = AudioSourceOptions {
            echo_cancellation: false,
            noise_suppression: false,
            auto_gain_control: false,
        };
        let source = NativeAudioSource::new(raw, SAMPLE_RATE, 1, 0);
        let track =
            LocalAudioTrack::create_audio_track("mic", RtcAudioSource::Native(source.clone()));
        let on = Arc::new(AtomicBool::new(true));

        let (runtime, still_on) = (Handle::current(), on.clone());
        thread::spawn(move || {
            let rate = f64::from(SAMPLE_RATE) * (1.0 + flaws.clock_ppm / 1e6);
            let mut n = (zero.elapsed().as_secs_f64() * rate) as u64;
            let mut deliver = zero;
            while still_on.load(Ordering::Relaxed) {
                let frame = (n..n + FRAME).map(|n| {
                    let room_noise = (random(n) - 0.5) * 0.006;
                    ((sound(n as f64 / rate) + room_noise) * f64::from(i16::MAX)) as i16
                });
                let frame = AudioFrame {
                    data: frame.collect::<Vec<_>>().into(),
                    sample_rate: SAMPLE_RATE,
                    num_channels: 1,
                    samples_per_channel: FRAME as u32,
                };
                n += FRAME;
                let complete = zero + Duration::from_secs_f64(n as f64 / rate);
                deliver = deliver.max(complete + flaws.jitter.mul_f64(random(!n)));
                thread::sleep(deliver.saturating_duration_since(Instant::now()));
                runtime.block_on(source.capture_frame(&frame)).unwrap();
            }
        });
        Self { track, on }
    }

    pub async fn publish(&self, room: &Room, source: TrackSource) {
        let options = TrackPublishOptions {
            source,
            ..Default::default()
        };
        room.local_participant()
            .publish_track(LocalTrack::Audio(self.track.clone()), options)
            .await
            .unwrap();
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.on.store(false, Ordering::Relaxed);
    }
}

/// 0 to 1, always the same for the same `n`.
pub fn random(n: u64) -> f64 {
    let mut x = n.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (x ^ (x >> 31)) as f64 / u64::MAX as f64
}

pub fn tone(frequency: f64) -> impl Fn(f64) -> f64 {
    move |t| 0.25 * (TAU * frequency * t).sin()
}

/// The amplitude of one frequency (Goertzel's algorithm).
pub fn level(samples: &[i16], frequency: f64) -> f64 {
    let step = 2.0 * (TAU * frequency / f64::from(SAMPLE_RATE)).cos();
    let (mut last, mut before) = (0.0, 0.0);
    for sample in samples {
        (last, before) = (f64::from(*sample) + step * last - before, last);
    }
    let power = last * last + before * before - step * last * before;
    2.0 * power.max(0.0).sqrt() / samples.len() as f64
}

/// Whether a tone fills this part, given in seconds, or is missing from all of it.
pub fn hears(samples: &[i16], frequency: f64, seconds: Range<f64>) -> bool {
    let at = |s: f64| (s * f64::from(SAMPLE_RATE)) as usize;
    let part = &samples[at(seconds.start)..at(seconds.end)];
    let levels: Vec<f64> = part
        .as_chunks::<4800>()
        .0
        .iter()
        .map(|part| level(part, frequency))
        .collect();
    let loud = levels.iter().filter(|level| **level > 4000.0).count();
    assert!(
        loud == 0 || loud == levels.len(),
        "{frequency} Hz comes and goes in {seconds:?}: {levels:.0?}"
    );
    loud > 0
}

pub fn read_wav(path: &Path) -> Vec<i16> {
    let mut wav = hound::WavReader::open(path).unwrap();
    wav.samples().map(Result::unwrap).collect()
}
