//! What comes out of the speakers during a call besides the others: the sound of a recording that somebody plays. It has
//! to come out of the call's own output, because the echo canceller only takes off the microphone what that plays. So it
//! goes over a connection that begins and ends in this program, and WebRTC plays the far end with everybody else. Nobody
//! in the meeting gets it.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use futures_util::StreamExt as _;
use livekit::rtc_engine::lk_runtime::LkRuntime;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::ice_candidate::IceCandidate;
use livekit::webrtc::media_stream_track::MediaStreamTrack;
use livekit::webrtc::native::audio_resampler::AudioResampler;
use livekit::webrtc::peer_connection::{
    AnswerOptions, OfferOptions, PeerConnection, PeerConnectionState,
};
use livekit::webrtc::peer_connection_factory::RtcConfiguration;
use livekit::webrtc::peer_connection_factory::native::PeerConnectionFactoryExt as _;
use livekit::webrtc::prelude::RtcAudioTrack;
use livekit::webrtc::session_description::{SdpType, SessionDescription};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use super::Equipment;
use super::synthetic::{SAMPLE_RATE, strongest_tone};
use crate::playback::SoundSink;

const CHANNELS: u32 = 2;
/// The connection inside the program needs a tenth of this.
const GIVE_UP_CONNECTING_AFTER: Duration = Duration::from_secs(5);
/// A player gives its sound in pieces, and not quite evenly. This much silence before the first of them keeps the later
/// ones from coming too late.
const CUSHION: Duration = Duration::from_millis(40);
/// More than this only waits if something went wrong, and then the sound would stay behind the picture.
const LONGEST_QUEUE: Duration = Duration::from_secs(1);

/// The place for it in a call that has just begun, and the work behind it, which has to go on as long as the call. The
/// connection is made for the first sound: most calls never need it.
pub fn sink(equipment: Equipment) -> (Arc<dyn SoundSink>, impl Future<Output = ()> + Send) {
    let (sender, pieces) = mpsc::unbounded_channel();
    (Arc::new(Entrance(sender)), play(pieces, None, equipment))
}

/// What a player gives at once.
struct Piece {
    samples: Vec<i16>,
    rate: u32,
    channels: u32,
}

struct Entrance(mpsc::UnboundedSender<Piece>);

impl SoundSink for Entrance {
    fn push(&self, samples: &[i16], rate: u32, channels: u32) {
        let samples = samples.to_vec();
        // After the call nobody plays it any more.
        let _ = self.0.send(Piece {
            samples,
            rate,
            channels,
        });
    }
}

async fn play(
    mut pieces: mpsc::UnboundedReceiver<Piece>,
    mut way: Option<Way>,
    equipment: Equipment,
) {
    let mut steps = Steps::default();
    let mut queue = Queue::default();
    loop {
        let piece = tokio::select! {
            piece = pieces.recv() => match piece {
                Some(piece) => piece,
                None => return,
            },
            () = keep_open(&mut way) => continue,
        };
        // As after a change of the network, which the connection does not always survive.
        if way.as_ref().is_none_or(Way::is_broken) {
            way = Way::open(equipment)
                .await
                .inspect_err(|error| tracing::warn!(%error, "a recording is silent"))
                .ok();
            // What came meanwhile is late already.
            while pieces.try_recv().is_ok() {}
            continue;
        }
        let Some(way) = &way else { continue };
        for step in steps.cut(piece) {
            for data in queue.place(Instant::now(), step) {
                let frame = AudioFrame {
                    samples_per_channel: data.len() as u32 / CHANNELS,
                    data: data.into(),
                    sample_rate: SAMPLE_RATE,
                    num_channels: CHANNELS,
                };
                if let Err(error) = way.source.capture_frame(&frame).await {
                    tracing::warn!(%error, "lost a moment of a recording");
                }
            }
        }
    }
}

async fn keep_open(way: &mut Option<Way>) {
    match way {
        Some(way) => way.next_candidate().await,
        None => std::future::pending().await,
    }
}

/// Cuts pieces into steps of 10 ms in the one format of the connection.
#[derive(Default)]
struct Steps {
    resampler: Resampler,
    rate: u32,
    channels: u32,
    rest: Vec<i16>,
}

#[derive(Default)]
struct Resampler(AudioResampler);

// SAFETY: it is plain memory without ties to a thread, and one task uses it.
unsafe impl Send for Resampler {}

impl Steps {
    fn cut(&mut self, piece: Piece) -> Vec<Vec<i16>> {
        if (self.rate, self.channels) != (piece.rate, piece.channels) {
            (self.rate, self.channels) = (piece.rate, piece.channels);
            self.rest.clear();
        }
        let in_a_step = self.rate / 100;
        let length = (in_a_step * self.channels) as usize;
        if length == 0 {
            return Vec::new();
        }
        self.rest.extend(piece.samples);
        let whole = self.rest.len() / length * length;
        let rest = self.rest.split_off(whole);
        let samples = std::mem::replace(&mut self.rest, rest);
        let steps = samples.chunks(length).map(|step| {
            let resampler = &mut self.resampler.0;
            resampler
                .remix_and_resample(
                    step,
                    in_a_step,
                    self.channels,
                    in_a_step * 100,
                    CHANNELS,
                    SAMPLE_RATE,
                )
                .to_vec()
        });
        steps.collect()
    }
}

/// What has been given to the connection and not yet been played.
struct Queue {
    empty_at: Instant,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            empty_at: Instant::now(),
        }
    }
}

impl Queue {
    /// What has to be given to the connection for this step.
    fn place(&mut self, now: Instant, step: Vec<i16>) -> impl Iterator<Item = Vec<i16>> {
        let is_too_long = self.empty_at > now + LONGEST_QUEUE;
        let silence = (self.empty_at <= now).then(|| {
            self.empty_at = now + CUSHION;
            let steps = CUSHION.as_millis() as usize / 10;
            vec![0; (SAMPLE_RATE / 100 * CHANNELS) as usize * steps]
        });
        let step = (!is_too_long).then(|| {
            self.empty_at += Duration::from_millis(10);
            step
        });
        silence.into_iter().chain(step)
    }
}

#[derive(Clone, Copy)]
enum End {
    Near,
    Far,
}

/// The connection inside the program.
struct Way {
    near: PeerConnection,
    far: PeerConnection,
    source: NativeAudioSource,
    state: watch::Receiver<PeerConnectionState>,
    /// Ways through the network that one end has found, for the other.
    candidates: mpsc::UnboundedReceiver<(End, IceCandidate)>,
    _heard: Option<Background>,
    /// The same as that of the call, so that both have the same output.
    _runtime: Arc<LkRuntime>,
}

impl Way {
    async fn open(equipment: Equipment) -> anyhow::Result<Self> {
        let runtime = LkRuntime::instance();
        let factory = runtime.pc_factory();
        let near = factory.create_peer_connection(RtcConfiguration::default())?;
        let far = factory.create_peer_connection(RtcConfiguration::default())?;
        let (found, candidates) = mpsc::unbounded_channel();
        for (end, other) in [(&near, End::Far), (&far, End::Near)] {
            let found = found.clone();
            end.on_ice_candidate(Some(Box::new(move |candidate| {
                let _ = found.send((other, candidate));
            })));
        }
        let (changed, state) = watch::channel(PeerConnectionState::New);
        near.on_connection_state_change(Some(Box::new(move |state| {
            changed.send_replace(state);
        })));
        let (arrived, mut tracks) = mpsc::unbounded_channel();
        far.on_track(Some(Box::new(move |event| {
            let _ = arrived.send(event.track);
        })));

        let source = NativeAudioSource::new(
            Default::default(),
            SAMPLE_RATE,
            CHANNELS,
            // Our own queue is never as long, so that nobody waits here.
            LONGEST_QUEUE.as_millis() as u32 * 2,
        );
        let mut way = Self {
            near,
            far,
            source,
            state,
            candidates,
            _heard: None,
            _runtime: runtime.clone(),
        };
        let track = factory.create_audio_track("recording", way.source.clone());
        way.near.add_track(track.into(), &["recording"])?;
        way.agree().await?;
        tokio::time::timeout(GIVE_UP_CONNECTING_AFTER, way.connected())
            .await
            .context("no connection inside the program")??;
        // WebRTC plays the far end by itself. Without devices we tell what would be heard.
        if let (Equipment::Synthetic(_), Some(MediaStreamTrack::Audio(track))) =
            (equipment, tracks.recv().await)
        {
            way._heard = Some(Background::spawn(tell_what_is_heard(
                "recording".into(),
                track,
            )));
        }
        Ok(way)
    }

    async fn agree(&self) -> anyhow::Result<()> {
        let offer = self.near.create_offer(OfferOptions::default()).await?;
        self.near.set_local_description(offer.clone()).await?;
        self.far.set_remote_description(offer).await?;
        let answer = self.far.create_answer(AnswerOptions::default()).await?;
        // Otherwise WebRTC makes one channel of it, in the quality of a phone.
        let answer = answer.to_string().replace(
            "useinbandfec=1",
            "useinbandfec=1;stereo=1;maxaveragebitrate=128000",
        );
        let answer = SessionDescription::parse(&answer, SdpType::Answer)?;
        self.far.set_local_description(answer.clone()).await?;
        self.near.set_remote_description(answer).await?;
        Ok(())
    }

    async fn connected(&mut self) -> anyhow::Result<()> {
        let mut state = self.state.clone();
        let connected = state.wait_for(|state| *state == PeerConnectionState::Connected);
        tokio::pin!(connected);
        loop {
            tokio::select! {
                connected = &mut connected => {
                    connected?;
                    return Ok(());
                }
                () = self.next_candidate() => {}
            }
        }
    }

    /// Tells one end what the other has found.
    async fn next_candidate(&mut self) {
        let Some((end, candidate)) = self.candidates.recv().await else {
            return std::future::pending().await;
        };
        let end = match end {
            End::Near => &self.near,
            End::Far => &self.far,
        };
        if let Err(error) = end.add_ice_candidate(candidate).await {
            tracing::debug!(%error, "a way inside the program is of no use");
        }
    }

    fn is_broken(&self) -> bool {
        matches!(
            *self.state.borrow(),
            PeerConnectionState::Failed | PeerConnectionState::Closed
        )
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        self.near.close();
        self.far.close();
    }
}

/// Work that stops when this is dropped.
pub(super) struct Background(tokio::task::JoinHandle<()>);

impl Background {
    pub fn spawn(work: impl Future<Output = ()> + Send + 'static) -> Self {
        Self(tokio::spawn(work))
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Reports once a second what somebody sounds like. Never ends by itself: the stream goes on without
/// samples when the track is over, and keeps the track and all of WebRTC behind it alive.
pub(super) async fn tell_what_is_heard(from: String, track: RtcAudioTrack) {
    let mut frames = NativeAudioStream::new(track, SAMPLE_RATE as i32, 1);
    let mut second = Vec::with_capacity(SAMPLE_RATE as usize);
    while let Some(frame) = frames.next().await {
        second.extend_from_slice(&frame.data);
        if second.len() >= SAMPLE_RATE as usize {
            let heard = strongest_tone(&second);
            tracing::info!(from, heard.hertz, heard.amplitude, "heard");
            second.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::timeout;

    use super::*;
    use crate::call::Colour;
    use crate::call::synthetic::{Tone, amplitude_at};

    #[test]
    fn pieces_of_any_length_and_format_become_steps_of_one() {
        let mut steps = Steps::default();
        // 25 ms in one channel at 44.1 kHz.
        let piece = |length, rate, channels| Piece {
            samples: vec![1000; length],
            rate,
            channels,
        };
        let cut = steps.cut(piece(1102, 44_100, 1));
        assert_eq!(cut.iter().map(Vec::len).collect::<Vec<_>>(), [960, 960]);
        // The rest of it makes the next one whole.
        assert_eq!(steps.cut(piece(221, 44_100, 1)).len(), 1);
        // Of another recording nothing of the last one is left.
        assert_eq!(steps.cut(piece(959, 48_000, 2)).len(), 0);
        let cut = steps.cut(piece(1, 48_000, 2));
        assert_eq!(cut, [vec![1000; 960]]);
        assert!(steps.cut(piece(10, 0, 0)).is_empty());
    }

    #[test]
    fn silence_comes_first_and_again_after_every_pause() {
        let start = Instant::now();
        let mut queue = Queue { empty_at: start };
        let mut place = |ms, count: usize| -> usize {
            let now = start + Duration::from_millis(ms);
            let steps = (0..count).flat_map(|_| queue.place(now, vec![1; 960]).collect::<Vec<_>>());
            steps.map(|step| step.len() / 960).sum()
        };
        // Four steps of silence and the sound.
        assert_eq!(place(0, 5), 9);
        assert_eq!(place(50, 5), 5);
        assert_eq!(place(500, 1), 5);
        // Nobody gets ahead of the picture by more than a second.
        assert!((90..110).contains(&place(1000, 1000)));
    }

    /// The tone as a player of macOS gives it: 4096 samples at a time in one channel, and some of them `late`.
    async fn play_as_a_player(
        sink: &dyn SoundSink,
        tone: &mut Tone,
        length: Duration,
        late: Duration,
    ) {
        let start = Instant::now();
        let mut played = Duration::ZERO;
        let mut samples = Vec::new();
        for at in 0.. {
            if played >= length {
                break;
            }
            while samples.len() < 4096 {
                samples.extend(tone.next_step());
            }
            let piece: Vec<i16> = samples.drain(..4096).collect();
            let turn = start + played + if at % 3 == 1 { late } else { Duration::ZERO };
            tokio::time::sleep_until(turn).await;
            sink.push(&piece, SAMPLE_RATE, 1);
            played += Duration::from_secs(1) * 4096 / SAMPLE_RATE;
        }
    }

    /// How loud a tone is, on the left and on the right.
    fn sides(hertz: u32, heard: &[[i16; 2]]) -> [f64; 2] {
        [0, 1].map(|side| {
            let samples: Vec<_> = heard.iter().map(|sides| sides[side]).collect();
            amplitude_at(hertz, &samples)
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_a_player_gives_comes_out_at_the_far_end() {
        let equipment = Equipment::Synthetic(Colour::Red);
        let way = Way::open(equipment).await.unwrap();
        let Some(MediaStreamTrack::Audio(far)) = way.far.receivers()[0].track() else {
            panic!("only sound goes this way");
        };
        let mut frames = NativeAudioStream::new(far, SAMPLE_RATE as i32, 2);
        let (sender, pieces) = mpsc::unbounded_channel();
        let _playing = Background::spawn(play(pieces, Some(way), equipment));

        // Two seconds on the left only, and then another tone.
        let start = Instant::now();
        let pushing = Background::spawn(async move {
            let sink = Entrance(sender);
            let mut clock = tokio::time::interval(Duration::from_millis(10));
            for (hertz, steps) in [(600, 200), (900, 200)] {
                let mut tone = Tone::new(hertz);
                for _ in 0..steps {
                    clock.tick().await;
                    let step = tone.next_step().into_iter().flat_map(|sample| [sample, 0]);
                    sink.push(&step.collect::<Vec<_>>(), SAMPLE_RATE, 2);
                }
            }
        });
        let mut heard = Vec::new();
        let mut first = [None; 2];
        while start.elapsed() < Duration::from_millis(3800) {
            let frame = timeout(Duration::from_secs(5), frames.next()).await;
            let frame = frame.unwrap().unwrap();
            let now = frame.data.as_chunks::<2>().0;
            for (first, hertz) in first.iter_mut().zip([600, 900]) {
                if first.is_none() && sides(hertz, now)[0] > Tone::AMPLITUDE / 2. {
                    *first = Some(start.elapsed());
                }
            }
            heard.extend_from_slice(now);
        }
        drop(pushing);
        let [Some(one), Some(other)] = first else {
            panic!("heard at {first:?}")
        };
        // `THROUGH_THE_CALL` in `playback/sound.rs` has about what the second one says, and a little for the speakers.
        println!(
            "late by {one:?} at first and by {:?} later",
            other - Duration::from_secs(2)
        );
        assert!(one < Duration::from_millis(500));
        assert!(other < Duration::from_millis(2300));
        // Loud on the left and hardly anything on the right: it is still in two channels.
        let last = &heard[heard.len() - SAMPLE_RATE as usize / 2..];
        let [left, right] = sides(900, last);
        assert!(left > Tone::AMPLITUDE / 2., "{left}");
        assert!(right < Tone::AMPLITUDE / 10., "{right}");
    }

    /// They are twice as long as the silence before the first of them.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_long_pieces_of_a_player_leave_no_gaps() {
        let equipment = Equipment::Synthetic(Colour::Red);
        let way = Way::open(equipment).await.unwrap();
        let Some(MediaStreamTrack::Audio(far)) = way.far.receivers()[0].track() else {
            panic!("only sound goes this way");
        };
        let mut frames = NativeAudioStream::new(far, SAMPLE_RATE as i32, 1);
        let (sender, pieces) = mpsc::unbounded_channel();
        let _playing = Background::spawn(play(pieces, Some(way), equipment));
        let pushing = Background::spawn(async move {
            let (sink, mut tone) = (Entrance(sender), Tone::new(600));
            let late = Duration::from_millis(20);
            play_as_a_player(&sink, &mut tone, Duration::from_secs(4), late).await;
        });
        let mut heard: Vec<i16> = Vec::new();
        while heard.len() < SAMPLE_RATE as usize * 3 {
            let frame = timeout(Duration::from_secs(5), frames.next()).await;
            heard.extend_from_slice(&frame.unwrap().unwrap().data);
        }
        drop(pushing);
        // The first second has the beginning, and what WebRTC needs to get used to it.
        let (steps, _) = heard[SAMPLE_RATE as usize..].as_chunks::<{ SAMPLE_RATE as usize / 50 }>();
        let quiet = steps
            .iter()
            .filter(|step| amplitude_at(600, &step[..]) < Tone::AMPLITUDE / 2.);
        assert_eq!(quiet.count(), 0, "of {} steps", steps.len());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn after_the_call_the_sound_goes_nowhere() {
        let (sink, work) = sink(Equipment::Synthetic(Colour::Red));
        let playing = Background::spawn(work);
        let second = Duration::from_secs(1);
        play_as_a_player(&*sink, &mut Tone::new(600), second, Duration::ZERO).await;
        drop(playing);
        tokio::time::sleep(Duration::from_millis(50)).await;
        play_as_a_player(&*sink, &mut Tone::new(600), second, Duration::ZERO).await;
    }
}
