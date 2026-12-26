//! The call over LiveKit. Everything runs on tokio's threads.

use std::collections::HashMap;
use std::time::Duration;

use clowdermeet_protocol::{
    GuestEntry, JoinResponse, ParticipantAttributes, ParticipantId, RecordingState, Role,
    RoomMetadata,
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
use tokio::task::{JoinError, JoinSet};

use super::pixels::{Copier, PixelBuffer, Plane, Planes};
use super::synthetic::{SAMPLE_RATE, STEP, Tone, strongest_tone};
use super::{
    AudioMode, Call, CallControl, CallError, CallState, Command, Connection, EndReason, Member,
    Microphone, Picture, PictureMeter, VideoFeed, Voice,
};
use crate::permission::Permission;

const SYNTHETIC_HERTZ: u32 = 440;
const REPORT_EVERY: Duration = Duration::from_secs(5);
/// How often to check that what is decoded also arrives.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// Without a pause the media server would not notice that a subscription has ended.
const UNSUBSCRIBED_FOR: Duration = Duration::from_millis(500);
/// How long to wait before the microphone is sent again, if the media server did not take it.
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(3);
/// How long the room waits for the microphone before it opens. Normally that takes a tenth of a second, and a
/// warning that goes away at once would only confuse.
const OPEN_WITHOUT_VOICE_AFTER: Duration = Duration::from_secs(2);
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
    let (session, events) = Session::enter(joined, audio, muted, permission).await?;
    let (control, commands) = CallControl::new();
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
    /// The one that is sent, or that we are trying to send. None if we may not use the microphone. The
    /// speakers work without it. Its publication is another one after livekit had to connect anew, and
    /// muting the old one would do nothing.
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
}

/// Only this opens the microphone: WebRTC records when there is a track to send.
async fn publish(us: LocalParticipant, track: LocalAudioTrack) -> RoomResult<()> {
    let options = TrackPublishOptions {
        source: TrackSource::Microphone,
        ..Default::default()
    };
    us.publish_track(LocalTrack::Audio(track), options).await?;
    Ok(())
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
    role: OwnRole,
    audio: AudioMode,
    starts_muted: bool,
    permission: watch::Receiver<Permission>,
    /// None if no audio device could be opened.
    voice: Option<OwnVoice>,
    /// The attempt to send our track that is under way. A task of its own, because the call has to go on
    /// meanwhile: without an answer from the media server it takes 10 s, and opening the microphone could
    /// even get stuck.
    sending: JoinSet<RoomResult<()>>,
    feeds: HashMap<TrackSid, (RemoteVideoTrack, VideoFeed)>,
    listeners: HashMap<TrackSid, Background>,
    connection: Connection,
    recording: Option<RecordingState>,
    guest_entry: GuestEntry,
}

/// Our role as everybody sees it.
struct OwnRole {
    now: Role,
    /// Until our own attribute is there, what the server said when it let us in counts.
    has_attribute: bool,
}

impl OwnRole {
    fn read(&mut self, attributes: HashMap<String, String>) {
        self.has_attribute |= attributes.contains_key("role");
        if self.has_attribute {
            self.now = role(attributes);
        }
    }
}

impl Session {
    async fn enter(
        joined: &JoinResponse,
        audio: AudioMode,
        muted: bool,
        permission: watch::Receiver<Permission>,
    ) -> Result<(Self, mpsc::UnboundedReceiver<RoomEvent>), CallError> {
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
        let mut session = Self {
            room,
            role: OwnRole {
                now: joined.role,
                has_attribute: false,
            },
            audio,
            starts_muted: muted,
            permission,
            voice: None,
            sending: JoinSet::new(),
            feeds: HashMap::new(),
            listeners: HashMap::new(),
            connection: Connection::Online,
            recording: Some(joined.recording.clone()),
            guest_entry: joined.guest_entry,
        };
        session.read_metadata();
        session.read_role();
        session.open_voice().await;
        Ok((session, events))
    }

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
                Ok(()) = self.permission.changed() => {}
                Some(result) = self.sending.join_next() => self.check_sent(result),
                _ = report.tick(), if tracing::enabled!(tracing::Level::DEBUG) => {
                    self.report().await;
                }
            }
            // Many events change nothing that is shown. Asking the room for everything after each
            // of them is cheap and cannot miss one.
            self.read_role();
            self.send_voice(Duration::ZERO);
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
        self.send_voice(Duration::ZERO);
        let first = tokio::time::timeout(OPEN_WITHOUT_VOICE_AFTER, self.sending.join_next()).await;
        if let Ok(Some(result)) = first {
            self.check_sent(result);
        }
    }

    /// Sends our voice after `pause`, unless that is not allowed, already done or under way.
    fn send_voice(&mut self, pause: Duration) {
        let allowed = *self.permission.borrow() == Permission::Granted;
        // Until the room is connected again, livekit itself is about to send our track anew.
        let connected = self.room.connection_state() == ConnectionState::Connected;
        if !allowed || !connected || !self.sending.is_empty() || self.is_sent() {
            return;
        }
        let muted = self.is_muted();
        let Some(voice) = &mut self.voice else { return };
        let track = LocalAudioTrack::create_audio_track("microphone", voice.source.clone());
        if muted {
            track.mute();
        }
        voice.track = Some(track.clone());
        let us = self.room.local_participant();
        self.sending.spawn(async move {
            tokio::time::sleep(pause).await;
            publish(us, track).await
        });
    }

    fn check_sent(&mut self, result: Result<RoomResult<()>, JoinError>) {
        let error = match result {
            Ok(Ok(())) => return,
            Ok(Err(error)) => error.to_string(),
            Err(error) => error.to_string(),
        };
        tracing::warn!(error, "the microphone is not sent, trying again");
        self.send_voice(TRY_AGAIN_AFTER);
    }

    /// Also false if livekit had to connect anew and the media server did not take our track again.
    fn is_sent(&self) -> bool {
        let publications = self.room.local_participant().track_publications();
        publications
            .values()
            .any(|own| own.kind() == TrackKind::Audio)
    }

    fn is_muted(&self) -> bool {
        self.own_track()
            .map_or(self.starts_muted, LocalAudioTrack::is_muted)
    }

    fn microphone(&self) -> Microphone {
        let muted = self.is_muted();
        match *self.permission.borrow() {
            _ if self.voice.is_none() => Microphone::Unavailable,
            Permission::Undecided => Microphone::Undecided,
            Permission::Refused => Microphone::Refused,
            // While there is no connection, people are told about that instead.
            Permission::Granted if self.connection == Connection::Online && !self.is_sent() => {
                Microphone::Unsent { muted }
            }
            Permission::Granted if muted => Microphone::Muted,
            Permission::Granted => Microphone::On,
        }
    }

    fn own_track(&self) -> Option<&LocalAudioTrack> {
        self.voice.as_ref()?.track.as_ref()
    }

    async fn leave(&mut self) {
        self.sending.abort_all();
        if let Some(track) = self.own_track().filter(|_| self.is_sent()) {
            // Sends silence. Muting would also tell the media server, which then drops what is still under way.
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
                track,
                publication,
                participant,
            } => match track {
                RemoteTrack::Video(track) => {
                    let feed = open_feed(&track, publication);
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
            RoomEvent::RoomMetadataChanged { .. } => self.read_metadata(),
            RoomEvent::Reconnecting => self.connection = Connection::Reconnecting,
            RoomEvent::Reconnected => {
                self.connection = Connection::Online;
                self.read_metadata();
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

    fn read_role(&mut self) {
        self.role.read(self.room.local_participant().attributes());
    }

    fn read_metadata(&mut self) {
        let metadata = self.room.metadata();
        if metadata.is_empty() {
            return;
        }
        // Who may see the recordings changes nothing here: this client has no list of them.
        match RoomMetadata::from_json(&metadata) {
            Ok(metadata) => {
                self.recording = Some(metadata.recording);
                self.guest_entry = metadata.guest_entry;
            }
            Err(error) => {
                tracing::warn!(%error, "unreadable state of the room");
                self.recording = None;
            }
        }
    }

    fn state(&self) -> CallState {
        CallState {
            connection: self.connection,
            microphone: self.microphone(),
            members: self.members(),
            recording: self.recording.clone(),
            guest_entry: self.guest_entry,
        }
    }

    fn members(&self) -> Vec<Member> {
        let online = self.connection == Connection::Online;
        let us = self.room.local_participant();
        let ourselves = Member {
            id: ParticipantId(us.identity().0),
            name: us.name(),
            role: self.role.now,
            is_self: true,
            voice: voice(&Participant::Local(us), online),
            video: None,
        };
        let mut others: Vec<_> = self.room.remote_participants().into_values().collect();
        // Egress is the video recorder. The recording notice tells people about it.
        others.retain(|other| other.kind() != ParticipantKind::Egress);
        others.sort_by_key(|other| (other.joined_at(), other.identity().0));
        let others = others.into_iter().map(|other| Member {
            id: ParticipantId(other.identity().0),
            name: other.name(),
            role: role(other.attributes()),
            is_self: false,
            // Whoever shows both wants the screen to be seen.
            video: other
                .track_publications()
                .values()
                .filter(|publication| !publication.is_muted())
                .filter_map(|publication| self.feeds.get(&publication.sid()))
                .map(|(_, feed)| feed)
                .max_by_key(|feed| feed.is_screen)
                .cloned(),
            voice: voice(&Participant::Remote(other), online),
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

/// Without a connection livekit keeps the marks of whoever spoke last, though nobody is heard.
fn voice(participant: &Participant, online: bool) -> Voice {
    let audio = participant
        .track_publications()
        .into_values()
        .find(|publication| publication.kind() == TrackKind::Audio);
    match audio {
        None => Voice::Absent,
        Some(audio) if audio.is_muted() => Voice::Muted,
        Some(_) if online && participant.is_speaking() => Voice::Speaking,
        Some(_) => Voice::Quiet,
    }
}

/// Only the server can write this, so nobody can make themselves look like the host.
/// Without an attribute that we know somebody has no rights, so they count as a guest.
fn role(attributes: HashMap<String, String>) -> Role {
    let attributes = serde_json::to_value(attributes).and_then(serde_json::from_value);
    attributes.map_or(Role::Guest, |ParticipantAttributes { role }| role)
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

fn open_feed(track: &RemoteVideoTrack, publication: RemoteTrackPublication) -> VideoFeed {
    let (sender, pictures) = watch::channel(None);
    let feed = VideoFeed {
        track: track.sid().to_string(),
        is_screen: publication.source() == TrackSource::Screenshare,
        pictures,
        meter: Default::default(),
    };
    let meter = feed.meter.clone();
    tokio::spawn(prepare_pictures(track.clone(), publication, sender, meter));
    feed
}

/// How many pictures the decoder has made and how many of them we got.
#[derive(Clone, Copy, Default)]
struct Flow {
    decoded: u32,
    arrived: u64,
}

impl Flow {
    fn is_blocked_since(self, before: Flow) -> bool {
        self.arrived == before.arrived && self.decoded >= before.decoded + 10
    }
}

async fn frames_decoded(track: &RemoteVideoTrack) -> u32 {
    let stats = track.get_stats().await.unwrap_or_default();
    let decoded = stats.iter().find_map(|stat| match stat {
        RtcStats::InboundRtp(stat) => Some(stat.inbound.frames_decoded),
        _ => None,
    });
    decoded.unwrap_or(0)
}

/// Turns decoded frames into drawable pictures until nobody looks at them any more.
async fn prepare_pictures(
    track: RemoteVideoTrack,
    publication: RemoteTrackPublication,
    pictures: watch::Sender<Option<Picture>>,
    meter: std::sync::Arc<PictureMeter>,
) {
    let mut frames = NativeVideoStream::new(track.rtc_track());
    let mut copier = Copier::default();
    let mut check = tokio::time::interval(CHECK_EVERY);
    let mut before = Flow::default();
    let mut number = 0;
    loop {
        let frame = tokio::select! {
            frame = frames.next() => frame,
            _ = pictures.closed() => None,
            _ = check.tick() => {
                let now = Flow { decoded: frames_decoded(&track).await, arrived: number };
                if now.is_blocked_since(before) {
                    // The media server (1.14.1) sometimes begins with two pictures of the same time, one after the
                    // other. WebRTC concludes that the clock of the camera hardly moves, and keeps back all later
                    // pictures because they seem to be far too early. A new subscription learns the clock anew.
                    tracing::warn!(track = %track.sid(), "pictures are decoded but do not arrive");
                    publication.set_subscribed(false);
                    tokio::time::sleep(UNSUBSCRIBED_FOR).await;
                    publication.set_subscribed(true);
                    return;
                }
                before = now;
                continue;
            }
        };
        let Some(frame) = frame else { return };
        number += 1;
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

#[cfg(test)]
#[path = "../../tests/support/stack.rs"]
#[allow(dead_code)] // tests/live.rs needs more of it.
mod stack;

#[cfg(test)]
mod tests {
    use clowdermeet_protocol::InviteToken;
    use tokio::time::timeout;

    use super::*;
    use crate::api::Api;

    #[test]
    fn our_role_is_the_attribute_as_soon_as_there_is_one() {
        let attributes = |role: &str| HashMap::from([("role".into(), role.into())]);
        let mut own = OwnRole {
            now: Role::Guest,
            has_attribute: false,
        };
        let mut read = |attributes| {
            own.read(attributes);
            own.now
        };
        assert_eq!(read(HashMap::new()), Role::Guest);
        assert_eq!(read(attributes("co_host")), Role::CoHost);
        assert_eq!(read(attributes("host")), Role::Host);
        // Whatever we cannot read gives no rights. Neither does an attribute that has gone.
        assert_eq!(read(attributes("owner")), Role::Guest);
        assert_eq!(read(attributes("invited")), Role::Invited);
        assert_eq!(read(HashMap::new()), Role::Guest);
    }

    #[test]
    fn until_there_is_an_attribute_we_are_what_the_server_said_at_the_door() {
        let mut own = OwnRole {
            now: Role::Host,
            has_attribute: false,
        };
        own.read(HashMap::from([("something".into(), "else".into())]));
        assert_eq!(own.now, Role::Host);
    }

    /// After livekit had to connect anew, the media server may not take the track again. Here and not in
    /// tests/live.rs, because only we can take it away as livekit does.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/with-stack.sh --server"]
    async fn a_track_that_livekit_has_lost_is_sent_again() {
        let host = stack::log_in().await.login_token;
        let meeting = stack::create_meeting(&host, Vec::new()).await;
        let invite = InviteToken::from_link(&meeting.url).unwrap();
        let api = Api::new(stack::server().parse().unwrap()).unwrap();
        let (joined, _) = api.join(&invite, "参加者A".into(), None).await.unwrap();

        let granted = watch::Sender::new(Permission::Granted).subscribe();
        let entered = Session::enter(&joined, AudioMode::Synthetic, true, granted).await;
        let (session, events) = entered.map_err(|error| error.to_string()).unwrap();
        let us = session.room.local_participant();
        let (control, commands) = CallControl::new();
        let leave = watch::Sender::new(());
        let (state, mut shown) = watch::channel(session.state());
        let call = tokio::spawn(session.run(events, commands, leave.subscribe(), state));
        assert_eq!(shown.borrow_and_update().microphone, Microphone::Muted);

        let sids: Vec<_> = us.track_publications().into_keys().collect();
        let [lost] = &sids[..] else {
            panic!("{sids:?}")
        };
        us.unpublish_track(lost).await.unwrap();
        let again = async {
            while us.track_publications().is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(5), again).await.unwrap();
        let muted = shown.wait_for(|state| state.microphone == Microphone::Muted);
        timeout(Duration::from_secs(5), muted)
            .await
            .unwrap()
            .unwrap();
        let publications = us.track_publications();
        assert_eq!(publications.len(), 1);
        assert!(!publications.contains_key(lost));

        control.send(Command::Leave);
        call.await.unwrap();
    }

    #[test]
    fn only_pictures_that_are_decoded_and_do_not_arrive_are_blocked() {
        let flow = |decoded, arrived| Flow { decoded, arrived };
        assert!(flow(30, 2).is_blocked_since(flow(3, 2)));
        // A slow start, a camera that is off, and a normal second.
        assert!(!flow(9, 0).is_blocked_since(flow(0, 0)));
        assert!(!flow(30, 28).is_blocked_since(flow(30, 28)));
        assert!(!flow(60, 58).is_blocked_since(flow(30, 28)));
    }
}
