//! A call inside this process. The other side is a second WebRTC client that plays the far voice and
//! records what it gets. Our side is the way to be tested. No server is involved.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use futures_util::StreamExt as _;
use livekit::prelude::*;
use livekit::rtc_engine::lk_runtime::LkRuntime;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::{NativeAudioStream, NativeAudioStreamOptions};
use livekit::webrtc::peer_connection_factory::native::PeerConnectionFactoryExt as _;
use livekit::webrtc::prelude::*;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::devices::Unit;
use crate::measure::{Parts, RATE, Take};
use crate::script::Stage;
use crate::simulation::{Canceller, Room, STEP};
use crate::voice::{from_i16, to_i16};

/// Sound on its way to the other side, in pieces of any length.
pub type Outgoing = mpsc::UnboundedSender<Vec<f32>>;

/// How the far voice reaches the person and the voice of the person reaches the call.
pub enum Way {
    /// Like the desktop app: WebRTC opens the devices and processes the sound.
    WebRtc,
    /// macOS opens the devices and processes the sound. WebRTC only transports it.
    MacOs,
    Simulated(Room, Canceller),
}

/// A sound as it went by.
pub struct Tape {
    zero: Instant,
    pub sound: Vec<f32>,
    /// Where the sound would start according to each piece, in seconds, added up.
    starts: f64,
    pieces: u32,
}

impl Tape {
    pub fn new(zero: Instant) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            zero,
            sound: Vec::new(),
            starts: 0.0,
            pieces: 0,
        }))
    }

    pub fn push(&mut self, time: Instant, sound: &[f32]) {
        self.starts += time.saturating_duration_since(self.zero).as_secs_f64()
            - self.sound.len() as f64 / RATE as f64;
        self.pieces += 1;
        self.sound.extend_from_slice(sound);
    }

    /// The sound from `zero` on. The pieces arrive a little early or late, so their average counts.
    fn develop(&self) -> Vec<f32> {
        let start = self.starts / f64::from(self.pieces.max(1)) * RATE as f64;
        let mut sound = vec![0.0; start.max(0.0) as usize];
        sound.extend_from_slice(&self.sound[(-start).max(0.0) as usize..]);
        sound
    }
}

/// The far voice on its way to a device that asks for it in its own rhythm.
pub struct Speaker {
    waiting: VecDeque<f32>,
    playing: bool,
    tape: Arc<Mutex<Tape>>,
}

impl Speaker {
    pub fn new(tape: Arc<Mutex<Tape>>) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            waiting: VecDeque::new(),
            playing: false,
            tape,
        }))
    }

    pub fn add(&mut self, sound: &[f32]) {
        self.waiting.extend(sound);
    }

    /// Fills `sound` and writes down what is really played.
    pub fn play(&mut self, time: Instant, sound: &mut [f32]) {
        // The network delivers 10 ms at a time, devices ask for about as much. Two more in reserve
        // are enough on one computer.
        self.playing = match self.playing {
            true => self.waiting.len() >= sound.len(),
            false => self.waiting.len() >= sound.len() + 2 * STEP,
        };
        match self.playing {
            true => sound.fill_with(|| self.waiting.pop_front().unwrap_or_default()),
            false => sound.fill(0.0),
        }
        self.tape.lock().unwrap().push(time, sound);
    }
}

/// Work that stops when this is dropped.
struct Background(JoinHandle<()>);

impl Background {
    fn spawn(work: impl Future<Output = ()> + Send + 'static) -> Self {
        Self(tokio::spawn(work))
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Missing {
    #[error("Mac の中の通話がつながりません")]
    Connection,
    #[error("スピーカーが動きません")]
    Speakers,
    /// macOS delivers pure silence until the person allows the use of the microphone. It asks only
    /// once: after a refusal the silence stays.
    #[error(
        "マイクから何も聞こえません。使用を許可するか聞かれたら「許可」を押してください。\
聞かれないときは、システム設定の「プライバシーとセキュリティ」→「マイク」でこのターミナルを許可し、\
「サウンド」→「入力」でマイクが消音になっていないことを確かめてから、もう一度実行してください"
    )]
    Microphone,
}

pub struct Call {
    pub zero: Instant,
    far: Arc<Mutex<Tape>>,
    microphone: Arc<Mutex<Tape>>,
    sent: Arc<Mutex<Tape>>,
    // Dropped from top to bottom.
    _work: Vec<Background>,
    /// The second recording of the microphone, untouched by the way under test.
    untouched: Untouched,
    _device: Device,
    _peers: [Peer; 2],
    _clients: (Arc<LkRuntime>, PeerConnectionFactory),
}

enum Device {
    WebRtc { _open: PlatformAudio },
    MacOs { _open: Unit },
    Simulated { _room: Background },
}

enum Untouched {
    Open {
        _unit: Unit,
    },
    /// The way under test still works, only less can be measured.
    Failed(anyhow::Error),
    Simulated,
}

struct Peer(PeerConnection);

impl Drop for Peer {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Call {
    pub async fn start(
        way: Way,
        far_voice: Vec<f32>,
        stage: watch::Receiver<Stage>,
    ) -> Result<Self> {
        let zero = Instant::now();
        let [far, microphone, sent] = std::array::from_fn(|_| Tape::new(zero));
        let speaker = Speaker::new(far.clone());
        let (outgoing, pieces) = mpsc::unbounded_channel();
        // Hands on every 10 ms at once instead of queueing them.
        let processed = NativeAudioSource::new(Default::default(), RATE as u32, 1, 0);
        let mut work = vec![Background::spawn(transmit(pieces, processed.clone()))];

        let (device, untouched, source) = match way {
            Way::WebRtc => {
                // The same calls as in the desktop app. Livekit creates the track with echo
                // canceller, gain control and noise suppression switched on.
                let open = tokio::task::spawn_blocking(PlatformAudio::new).await??;
                let source = open.rtc_source();
                (
                    Device::WebRtc { _open: open },
                    open_untouched(&microphone),
                    source,
                )
            }
            Way::MacOs => {
                let open = Unit::voice_processing(speaker.clone(), outgoing)?;
                let source = RtcAudioSource::Native(processed);
                (
                    Device::MacOs { _open: open },
                    open_untouched(&microphone),
                    source,
                )
            }
            Way::Simulated(room, canceller) => {
                let (speaker, tape) = (speaker.clone(), microphone.clone());
                let room = simulate(room, canceller, stage.clone(), speaker, tape, outgoing);
                let device = Device::Simulated {
                    _room: Background::spawn(room),
                };
                (
                    device,
                    Untouched::Simulated,
                    RtcAudioSource::Native(processed),
                )
            }
        };

        let ours = LkRuntime::instance();
        let our_track = LocalAudioTrack::create_audio_track("microphone", source).rtc_track();
        // A client of its own, which never touches the devices.
        let theirs = PeerConnectionFactory::with_options(false, true);
        let far_source = NativeAudioSource::new(Default::default(), RATE as u32, 1, 100);
        let their_track = theirs.create_audio_track("far", far_source.clone());
        let (peers, [at_us, at_them], candidates) =
            connect([(ours.pc_factory(), our_track), (&theirs, their_track)]).await?;
        work.extend(candidates);
        work.push(Background::spawn(read_aloud(far_voice, stage, far_source)));

        let tape = sent.clone();
        work.push(Background::spawn(hear(at_them, move |sound| {
            tape.lock().unwrap().push(Instant::now(), sound);
        })));
        let webrtc_plays = matches!(device, Device::WebRtc { .. });
        let tape = far.clone();
        work.push(Background::spawn(hear(at_us, move |sound| {
            if webrtc_plays {
                tape.lock().unwrap().push(Instant::now(), sound);
            } else {
                speaker.lock().unwrap().add(sound);
            }
        })));
        Ok(Self {
            zero,
            far,
            microphone,
            sent,
            _work: work,
            untouched,
            _device: device,
            _peers: peers,
            _clients: (ours, theirs),
        })
    }

    /// What the test still waits for.
    pub fn missing(&self) -> Option<Missing> {
        let runs = |tape: &Mutex<Tape>| tape.lock().unwrap().pieces > 0;
        let hears = |tape: &Mutex<Tape>| tape.lock().unwrap().sound.iter().any(|s| *s != 0.0);
        if !runs(&self.sent) {
            Some(Missing::Connection)
        } else if !runs(&self.far) {
            Some(Missing::Speakers)
        } else if !hears(&self.microphone) && self.no_microphone().is_none() {
            Some(Missing::Microphone)
        } else {
            None
        }
    }

    pub fn no_microphone(&self) -> Option<&anyhow::Error> {
        match &self.untouched {
            Untouched::Failed(error) => Some(error),
            Untouched::Open { .. } | Untouched::Simulated => None,
        }
    }

    pub fn finish(self, parts: Parts) -> Take {
        let develop = |tape: &Mutex<Tape>| tape.lock().unwrap().develop();
        Take {
            far: develop(&self.far),
            microphone: develop(&self.microphone),
            sent: develop(&self.sent),
            parts,
        }
    }
}

fn open_untouched(tape: &Arc<Mutex<Tape>>) -> Untouched {
    match Unit::microphone(tape.clone()) {
        Ok(unit) => Untouched::Open { _unit: unit },
        Err(error) => Untouched::Failed(error),
    }
}

type Client<'a> = (&'a PeerConnectionFactory, RtcAudioTrack);

/// Connects two clients that send one track each. Returns what each of them receives.
async fn connect(
    clients: [Client<'_>; 2],
) -> Result<([Peer; 2], [RtcAudioTrack; 2], [Background; 2])> {
    let mut peers = Vec::new();
    let mut tracks = Vec::new();
    let mut candidates = Vec::new();
    for (client, _) in &clients {
        // No servers in the configuration, so nobody outside learns about this call.
        let peer = client.create_peer_connection(RtcConfiguration::default())?;
        let (sender, receiver) = mpsc::unbounded_channel();
        peer.on_ice_candidate(Some(Box::new(move |candidate| {
            let _ = sender.send(candidate);
        })));
        candidates.push(receiver);
        let (sender, receiver) = mpsc::unbounded_channel();
        peer.on_track(Some(Box::new(move |event| {
            if let MediaStreamTrack::Audio(track) = event.track {
                let _ = sender.send(track);
            }
        })));
        tracks.push(receiver);
        peers.push(Peer(peer));
    }
    let [us, them]: [Peer; 2] = peers.try_into().ok().context("two peers")?;
    let [our_track, their_track] = clients.map(|(_, track)| track);
    us.0.add_transceiver(our_track.into(), like_livekit())?;
    // By default an offer refuses to receive, whatever the direction of the track.
    let options = OfferOptions {
        offer_to_receive_audio: None,
        ..Default::default()
    };
    let offer = us.0.create_offer(options).await?;
    us.0.set_local_description(offer.clone()).await?;
    them.0.add_track(their_track.into(), &["far"])?;
    them.0.set_remote_description(offer).await?;
    let answer = them.0.create_answer(AnswerOptions::default()).await?;
    them.0.set_local_description(answer.clone()).await?;
    us.0.set_remote_description(answer).await?;

    let [ours, theirs]: [_; 2] = candidates.try_into().ok().context("two lists")?;
    let exchange = [(ours, them.0.clone()), (theirs, us.0.clone())].map(|(mut from, to)| {
        Background::spawn(async move {
            while let Some(candidate) = from.recv().await {
                let _ = to.add_ice_candidate(candidate).await;
            }
        })
    });
    let mut received = Vec::new();
    for track in &mut tracks {
        received.push(track.recv().await.context("no track")?);
    }
    let received = received.try_into().ok().context("two tracks")?;
    Ok(([us, them], received, exchange))
}

/// What livekit asks for when it publishes a microphone without further options.
fn like_livekit() -> RtpTransceiverInit {
    RtpTransceiverInit {
        direction: RtpTransceiverDirection::SendRecv,
        stream_ids: vec!["us".into()],
        send_encodings: vec![RtpEncodingParameters {
            max_bitrate: Some(livekit::options::audio::MUSIC.encoding.max_bitrate),
            ..Default::default()
        }],
    }
}

/// The far voice, whenever it is its turn. Silence keeps the connection going in between.
async fn read_aloud(voice: Vec<f32>, stage: watch::Receiver<Stage>, source: NativeAudioSource) {
    let mut voice = voice.iter().cycle();
    loop {
        let step: Vec<f32> = match stage.borrow().far_speaks() {
            true => voice.by_ref().take(STEP).copied().collect(),
            false => vec![0.0; STEP],
        };
        // Waits while the queue is full, so this keeps the pace of the clock.
        if source.capture_frame(&frame(&step)).await.is_err() {
            return;
        }
    }
}

async fn transmit(mut pieces: mpsc::UnboundedReceiver<Vec<f32>>, source: NativeAudioSource) {
    let mut waiting = Vec::new();
    while let Some(piece) = pieces.recv().await {
        waiting.extend(piece);
        let whole = waiting.len() / STEP * STEP;
        for step in waiting.drain(..whole).as_slice().chunks(STEP) {
            if source.capture_frame(&frame(step)).await.is_err() {
                return;
            }
        }
    }
}

fn frame(step: &[f32]) -> AudioFrame<'static> {
    AudioFrame {
        data: step.iter().copied().map(to_i16).collect::<Vec<_>>().into(),
        sample_rate: RATE as u32,
        num_channels: 1,
        samples_per_channel: STEP as u32,
    }
}

async fn hear(track: RtcAudioTrack, mut take: impl FnMut(&[f32])) {
    // 0 means that the queue never drops anything.
    let options = NativeAudioStreamOptions {
        queue_size_frames: Some(0),
    };
    let mut frames = NativeAudioStream::with_options(track, RATE as i32, 1, options);
    while let Some(frame) = frames.next().await {
        let sound: Vec<f32> = frame.data.iter().copied().map(from_i16).collect();
        take(&sound);
    }
}

async fn simulate(
    mut room: Room,
    mut canceller: Canceller,
    stage: watch::Receiver<Stage>,
    speaker: Arc<Mutex<Speaker>>,
    microphone: Arc<Mutex<Tape>>,
    outgoing: Outgoing,
) {
    let mut clock = tokio::time::interval(Duration::from_millis(10));
    loop {
        let now = clock.tick().await.into_std();
        let stage = *stage.borrow();
        let mut played = [0.0; STEP];
        speaker.lock().unwrap().play(now, &mut played);
        let picked_up = room.step(&played, stage);
        microphone.lock().unwrap().push(now, &picked_up.all());
        let Ok(sent) = canceller.step(&played, &picked_up, stage) else {
            return;
        };
        if outgoing.send(sent).is_err() {
            return;
        }
    }
}
