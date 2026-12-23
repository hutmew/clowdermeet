//! The call over LiveKit. Everything runs on tokio's threads.

use std::collections::HashMap;
use std::time::Duration;

use ai_meet_protocol::{
    JoinResponse, ParticipantAttributes, ParticipantId, RecordingState, Role, RoomMetadata,
};
use futures_util::StreamExt as _;
use livekit::options::TrackPublishOptions;
use livekit::participant::ParticipantKind;
use livekit::prelude::*;
use livekit::rtc_engine::EngineError;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::stats::RtcStats;
use livekit::webrtc::video_frame::BoxVideoFrame;
use livekit::webrtc::video_stream::native::NativeVideoStream;
use livekit_signaling::SignalError;
use tokio::sync::{mpsc, watch};

use super::pixels::{Copier, PixelBuffer, Plane, Planes};
use super::synthetic::{SAMPLE_RATE, STEP, Tone, strongest_tone};
use super::{
    AudioMode, Call, CallControl, CallError, CallState, Command, Connection, EndReason, Member,
    Microphone, Picture, PictureMeter, VideoFeed, Voice,
};
use crate::permission::Permission;

const SYNTHETIC_HERTZ: u32 = 440;
const REPORT_EVERY: Duration = Duration::from_secs(5);
/// How long what was said right before leaving may take to the media server.
const LAST_WORDS: Duration = Duration::from_millis(300);

/// Enters the room and starts sending audio as soon as `permission` allows it, silence if `muted`. Leaves
/// when `leave` changes, and holds on to it until the others can see that we are gone.
pub async fn connect(
    joined: &JoinResponse,
    audio: AudioMode,
    muted: bool,
    permission: watch::Receiver<Permission>,
    leave: watch::Receiver<()>,
) -> Result<Call, CallError> {
    // Goes on when `leave` changes, and `run` leaves afterwards. Dropping a connection that is under way
    // would not always tell the server that we are gone.
    let (room, events) = Room::connect(
        &joined.livekit_url,
        &joined.livekit_token.0,
        RoomOptions::default(),
    )
    .await
    .map_err(|error| {
        tracing::error!(%error, "could not enter the call");
        call_error(&error)
    })?;
    let (control, commands) = CallControl::new();
    let mut session = Session {
        room,
        role: joined.role,
        audio,
        starts_muted: muted,
        permission,
        voice: None,
        feeds: HashMap::new(),
        listeners: HashMap::new(),
        connection: Connection::Online,
        recording: Some(joined.recording.clone()),
    };
    session.read_recording();
    session.open_voice().await;
    let (state, receiver) = watch::channel(session.state());
    tokio::spawn(session.run(events, commands, leave, state));
    Ok(Call {
        control,
        state: receiver,
    })
}

fn call_error(error: &RoomError) -> CallError {
    match error {
        RoomError::Engine(EngineError::Signal(SignalError::Client(status, _)))
            if matches!(status.as_u16(), 401 | 403) =>
        {
            CallError::Rejected
        }
        RoomError::Engine(EngineError::Signal(_) | EngineError::Connection(_)) => {
            CallError::Unreachable
        }
        _ => CallError::Other,
    }
}

struct OwnVoice {
    source: RtcAudioSource,
    /// None if we may not use the microphone or the server did not take our track. The speakers work
    /// without it. Its publication is another one after livekit had to connect anew, and muting the
    /// old one would do nothing.
    track: Option<LocalAudioTrack>,
    _input: Input,
}

enum Input {
    /// The microphone and the speakers stay open as long as this exists.
    Devices {
        _open: PlatformAudio,
    },
    Tone(#[expect(dead_code, reason = "dropping it stops the tone")] Background),
}

/// Work that stops when this is dropped.
struct Background(tokio::task::JoinHandle<()>);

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

impl OwnVoice {
    async fn open(audio: AudioMode) -> anyhow::Result<Self> {
        let (source, input) = match audio {
            AudioMode::Devices => {
                // Asks CoreAudio about every device, which takes a while.
                let devices = tokio::task::spawn_blocking(PlatformAudio::new).await??;
                // This is where echo cancellation comes from. WebRTC now plays the others and records
                // us through one device module, and livekit creates every track of a device source
                // with WebRTC's own echo canceller, noise suppression and gain control switched on.
                // PlatformAudio's settings only choose hardware versions, which macOS lacks.
                (devices.rtc_source(), Input::Devices { _open: devices })
            }
            AudioMode::Synthetic => {
                let source = NativeAudioSource::new(Default::default(), SAMPLE_RATE, 1, 100);
                let tone = Background::spawn(play_tone(source.clone()));
                (RtcAudioSource::Native(source), Input::Tone(tone))
            }
        };
        Ok(Self {
            source,
            track: None,
            _input: input,
        })
    }

    /// Only this opens the microphone: WebRTC records when there is a track to send.
    async fn publish(&mut self, room: &Room, muted: bool) {
        let track = LocalAudioTrack::create_audio_track("microphone", self.source.clone());
        if muted {
            track.mute();
        }
        let options = TrackPublishOptions {
            source: TrackSource::Microphone,
            ..Default::default()
        };
        self.track = room
            .local_participant()
            .publish_track(LocalTrack::Audio(track.clone()), options)
            .await
            .inspect_err(|error| tracing::warn!(%error, "the microphone is not sent"))
            .ok()
            .map(|_| track);
    }

    fn state(&self) -> Microphone {
        match &self.track {
            None => Microphone::Unavailable,
            Some(track) if track.is_muted() => Microphone::Muted,
            Some(_) => Microphone::On,
        }
    }
}

async fn play_tone(source: NativeAudioSource) {
    let mut tone = Tone::new(SYNTHETIC_HERTZ);
    loop {
        let frame = AudioFrame {
            data: tone.next_step().to_vec().into(),
            sample_rate: SAMPLE_RATE,
            num_channels: 1,
            samples_per_channel: STEP as u32,
        };
        // Waits while the queue is full, so this keeps the pace of the clock.
        if source.capture_frame(&frame).await.is_err() {
            return;
        }
    }
}

/// Reports once a second what somebody sounds like. Never ends by itself: the stream goes on without
/// samples when the track is over, and keeps the track and all of WebRTC behind it alive.
async fn listen(name: String, track: RemoteAudioTrack) {
    let mut frames = NativeAudioStream::new(track.rtc_track(), SAMPLE_RATE as i32, 1);
    let mut second = Vec::with_capacity(SAMPLE_RATE as usize);
    while let Some(frame) = frames.next().await {
        second.extend_from_slice(&frame.data);
        if second.len() >= SAMPLE_RATE as usize {
            let heard = strongest_tone(&second);
            tracing::info!(from = name, heard.hertz, heard.amplitude, "heard");
            second.clear();
        }
    }
}

struct Session {
    room: Room,
    role: Role,
    audio: AudioMode,
    starts_muted: bool,
    permission: watch::Receiver<Permission>,
    /// None if no audio device could be opened.
    voice: Option<OwnVoice>,
    feeds: HashMap<TrackSid, (RemoteVideoTrack, VideoFeed)>,
    listeners: HashMap<TrackSid, Background>,
    connection: Connection,
    recording: Option<RecordingState>,
}

impl Session {
    async fn run(
        mut self,
        mut events: mpsc::UnboundedReceiver<RoomEvent>,
        mut commands: mpsc::UnboundedReceiver<Command>,
        mut leave: watch::Receiver<()>,
        state: watch::Sender<CallState>,
    ) {
        let mut report = tokio::time::interval(REPORT_EVERY);
        while !matches!(self.connection, Connection::Ended(_)) {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => self.apply(event),
                    None => self.connection = Connection::Ended(EndReason::ConnectionLost),
                },
                command = commands.recv() => match command {
                    Some(Command::SetMuted(muted)) => self.set_muted(muted),
                    Some(Command::Leave) | None => self.leave().await,
                },
                _ = leave.changed() => self.leave().await,
                Ok(()) = self.permission.changed() => self.send_voice().await,
                _ = report.tick(), if tracing::enabled!(tracing::Level::DEBUG) => {
                    self.report().await;
                }
            }
            // Many events change nothing that is shown. Asking the room for everything after each
            // of them is cheap and cannot miss one.
            let now = self.state();
            state.send_if_modified(|shown| {
                let changed = *shown != now;
                *shown = now;
                changed
            });
        }
    }

    async fn open_voice(&mut self) {
        self.voice = OwnVoice::open(self.audio)
            .await
            .inspect_err(|error| tracing::warn!(%error, "joined without sound"))
            .ok();
        self.send_voice().await;
    }

    async fn send_voice(&mut self) {
        let allowed = *self.permission.borrow_and_update() == Permission::Granted;
        if let (Some(voice), true) = (&mut self.voice, allowed) {
            voice.publish(&self.room, self.starts_muted).await;
        }
    }

    fn own_track(&self) -> Option<&LocalAudioTrack> {
        self.voice.as_ref()?.track.as_ref()
    }

    async fn leave(&mut self) {
        if let Some(track) = self.own_track() {
            // Sends silence. Muting would also tell the media server, which might drop the last words.
            track.disable();
            tokio::time::sleep(LAST_WORDS).await;
        }
        if let Err(error) = self.room.close().await {
            tracing::warn!(%error, "did not leave cleanly");
        }
        self.connection = Connection::Ended(EndReason::WeLeft);
    }

    fn apply(&mut self, event: RoomEvent) {
        match event {
            RoomEvent::TrackSubscribed {
                track, participant, ..
            } => match track {
                RemoteTrack::Video(track) => {
                    let feed = open_feed(&track);
                    self.feeds.insert(track.sid(), (track, feed));
                }
                RemoteTrack::Audio(track) => match self.audio {
                    // Taking the samples would not silence it: WebRTC plays every remote track
                    // on the speakers by itself.
                    AudioMode::Devices => {}
                    AudioMode::Synthetic => {
                        let sid = track.sid();
                        let listener = Background::spawn(listen(participant.name(), track));
                        self.listeners.insert(sid, listener);
                    }
                },
            },
            RoomEvent::TrackUnsubscribed { track, .. } => {
                self.feeds.remove(&track.sid());
                self.listeners.remove(&track.sid());
            }
            RoomEvent::RoomMetadataChanged { .. } => self.read_recording(),
            RoomEvent::Reconnecting => self.connection = Connection::Reconnecting,
            RoomEvent::Reconnected => {
                self.connection = Connection::Online;
                self.read_recording();
            }
            RoomEvent::Disconnected { reason } => {
                tracing::info!(?reason, "the call ended");
                self.connection = Connection::Ended(end_reason(reason.into()));
            }
            _ => {}
        }
    }

    fn set_muted(&self, muted: bool) {
        match self.own_track() {
            Some(track) if muted => track.mute(),
            Some(track) => track.unmute(),
            None => {}
        }
    }

    fn read_recording(&mut self) {
        let metadata = self.room.metadata();
        if metadata.is_empty() {
            return;
        }
        self.recording = RoomMetadata::from_json(&metadata)
            .inspect_err(|error| tracing::warn!(%error, "unreadable recording state"))
            .ok()
            // Who may see the recordings changes nothing here: this client has no list of them.
            .map(|metadata| metadata.recording);
    }

    fn state(&self) -> CallState {
        CallState {
            connection: self.connection,
            microphone: match (&self.voice, *self.permission.borrow()) {
                (None, _) => Microphone::Unavailable,
                (_, Permission::Undecided) => Microphone::Undecided,
                (_, Permission::Refused) => Microphone::Refused,
                (Some(voice), Permission::Granted) => voice.state(),
            },
            members: self.members(),
            recording: self.recording.clone(),
        }
    }

    fn members(&self) -> Vec<Member> {
        let us = self.room.local_participant();
        let ourselves = Member {
            id: ParticipantId(us.identity().0),
            name: us.name(),
            role: Some(self.role),
            is_self: true,
            voice: voice(&Participant::Local(us)),
            video: None,
        };
        let mut others: Vec<_> = self.room.remote_participants().into_values().collect();
        // Egress is the video recorder. The recording notice tells people about it.
        others.retain(|other| other.kind() != ParticipantKind::Egress);
        others.sort_by_key(|other| (other.joined_at(), other.identity().0));
        let others = others.into_iter().map(|other| Member {
            id: ParticipantId(other.identity().0),
            name: other.name(),
            role: role(&other),
            is_self: false,
            video: other
                .track_publications()
                .values()
                .filter(|publication| !publication.is_muted())
                .find_map(|publication| self.feeds.get(&publication.sid()))
                .map(|(_, feed)| feed.clone()),
            voice: voice(&Participant::Remote(other)),
        });
        std::iter::once(ourselves).chain(others).collect()
    }

    async fn report(&self) {
        for (sid, (track, feed)) in &self.feeds {
            let counts = feed.meter.take();
            let stats = track.get_stats().await.unwrap_or_default();
            let decoder = stats.iter().find_map(|stat| match stat {
                RtcStats::InboundRtp(stat) => Some(&stat.inbound),
                _ => None,
            });
            tracing::debug!(
                track = %sid,
                seconds = REPORT_EVERY.as_secs(),
                ?counts,
                decoder = decoder.map(|d| d.decoder_implementation.as_str()),
                size = decoder.map(|d| format!("{}x{}", d.frame_width, d.frame_height)),
                received_in_total = decoder.map(|d| d.frames_received),
                decoded_in_total = decoder.map(|d| d.frames_decoded),
                dropped_in_total = decoder.map(|d| d.frames_dropped),
                "pictures"
            );
        }
    }
}

fn voice(participant: &Participant) -> Voice {
    let audio = participant
        .track_publications()
        .into_values()
        .find(|publication| publication.kind() == TrackKind::Audio);
    match audio {
        None => Voice::Absent,
        Some(audio) if audio.is_muted() => Voice::Muted,
        Some(_) if participant.is_speaking() => Voice::Speaking,
        Some(_) => Voice::Quiet,
    }
}

/// Only the server can write this, so nobody can make themselves look like the host.
fn role(participant: &RemoteParticipant) -> Option<Role> {
    let attributes = serde_json::to_value(participant.attributes()).ok()?;
    let ParticipantAttributes { role } = serde_json::from_value(attributes).ok()?;
    Some(role)
}

fn end_reason(reason: DisconnectReason) -> EndReason {
    match reason {
        DisconnectReason::ClientInitiated => EndReason::WeLeft,
        DisconnectReason::DuplicateIdentity => EndReason::JoinedElsewhere,
        DisconnectReason::ParticipantRemoved => EndReason::Removed,
        DisconnectReason::RoomDeleted | DisconnectReason::RoomClosed => EndReason::RoomClosed,
        _ => EndReason::ConnectionLost,
    }
}

fn open_feed(track: &RemoteVideoTrack) -> VideoFeed {
    let (sender, pictures) = watch::channel(None);
    let feed = VideoFeed {
        track: track.sid().to_string(),
        pictures,
        meter: Default::default(),
    };
    let frames = NativeVideoStream::new(track.rtc_track());
    tokio::spawn(prepare_pictures(frames, sender, feed.meter.clone()));
    feed
}

/// Turns decoded frames into drawable pictures until nobody looks at them any more.
async fn prepare_pictures(
    mut frames: NativeVideoStream,
    pictures: watch::Sender<Option<Picture>>,
    meter: std::sync::Arc<PictureMeter>,
) {
    let mut copier = Copier::default();
    for number in 1.. {
        let frame = tokio::select! {
            frame = frames.next() => frame,
            _ = pictures.closed() => None,
        };
        let Some(frame) = frame else { return };
        let direct = drawable(&frame);
        meter.decoded(direct.is_none());
        let pixels = match direct {
            Some(pixels) => pixels,
            None => match copy(&frame, &mut copier) {
                Ok(pixels) => pixels,
                Err(error) => {
                    tracing::warn!(%error, "skipped a picture");
                    continue;
                }
            },
        };
        pictures.send_replace(Some(Picture { pixels, number }));
    }
}

/// The hardware decoder already writes into GPU memory, so its buffer can be drawn as it is.
fn drawable(frame: &BoxVideoFrame) -> Option<PixelBuffer> {
    let native = frame.buffer.as_native()?;
    // SAFETY: the pointer is valid while `frame` lives, and the decoder is done with the buffer.
    unsafe { PixelBuffer::from_decoder(native.get_cv_pixel_buffer()) }
}

fn copy(frame: &BoxVideoFrame, copier: &mut Copier) -> anyhow::Result<PixelBuffer> {
    let buffer = frame.buffer.to_i420();
    let (y, u, v) = buffer.data();
    let (y_stride, u_stride, v_stride) = buffer.strides();
    let plane = |bytes, stride: u32| Plane {
        bytes,
        stride: stride as usize,
    };
    copier.copy(&Planes {
        width: frame.buffer.width() as usize,
        height: frame.buffer.height() as usize,
        y: plane(y, y_stride),
        u: plane(u, u_stride),
        v: plane(v, v_stride),
    })
}
