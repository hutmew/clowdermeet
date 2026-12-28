//! The call over LiveKit. Everything runs on tokio's threads.

mod feeds;
mod video;
mod voice;

use std::collections::HashMap;
use std::time::Duration;

use clowdermeet_protocol::{
    GuestEntry, JoinResponse, ParticipantAttributes, ParticipantId, RecordingAccess,
    RecordingState, Role, RoomMetadata, TextServices,
};
use livekit::participant::{ConnectionQuality, ParticipantKind};
use livekit::prelude::*;
use livekit::rtc_engine::EngineError;
use livekit::webrtc::stats::RtcStats;
use livekit_signaling::SignalError;
use tokio::sync::{mpsc, watch};

use super::playout::{Background, tell_what_is_heard};
use super::{
    Call, CallControl, CallError, CallState, Choices, Command, Connection, DeviceChoice,
    DeviceKind, EndReason, Equipment, Inbox, Member, Permissions, Refused, VideoFeed, Voice,
    playout,
};
use video::{OwnCamera, OwnScreen};
use voice::OwnVoice;

const REPORT_EVERY: Duration = Duration::from_secs(5);
/// How long to wait before a track is sent again, if the media server did not take it.
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(3);
/// How long the room waits for the microphone before it opens. Normally that takes a tenth of a second, and a
/// warning that goes away at once would only confuse.
const OPEN_WITHOUT_VOICE_AFTER: Duration = Duration::from_secs(2);
/// How long what was said right before leaving may take to the media server.
const LAST_WORDS: Duration = Duration::from_millis(300);

/// Enters the room and starts sending audio as soon as `permissions` allow it, silence if the microphone is off.
/// Leaves when `leave` changes, and holds on to it until the others can see that we are gone.
///
/// `choices` can change until their sender is gone. If that happens before the call stands, nobody waits for it any
/// more, so this leaves again. From then on it asks for no device, and opens none.
pub async fn connect(
    joined: &JoinResponse,
    equipment: Equipment,
    choices: watch::Receiver<Choices>,
    permissions: Permissions,
    leave: watch::Receiver<()>,
) -> Result<Call, CallError> {
    // Goes on when `leave` changes, and `run` leaves afterwards. Dropping a connection that is under way
    // would not always tell the server that we are gone.
    let (session, events) = Session::enter(joined, equipment, choices, &permissions).await?;
    let (sound, playing) = playout::sink(equipment);
    let (control, inbox) = CallControl::new(Some(sound));
    let (state, receiver) = watch::channel(session.state());
    tokio::spawn(async move {
        let _playing = Background::spawn(playing);
        session.run(events, inbox, leave, state).await;
    });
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

struct Session {
    room: Room,
    role: OwnRole,
    equipment: Equipment,
    /// What somebody has on and has chosen on the page before joining, for as long as that is there.
    choices: watch::Receiver<Choices>,
    /// Those that were followed last.
    followed: Choices,
    voice: OwnVoice,
    camera: OwnCamera,
    screen: OwnScreen,
    refused: Option<Refused>,
    feeds: HashMap<TrackSid, (RemoteVideoTrack, VideoFeed)>,
    listeners: HashMap<TrackSid, Background>,
    connection: Connection,
    /// Of our own connection, as the media server sees it.
    quality: ConnectionQuality,
    recording: Option<RecordingState>,
    guest_entry: GuestEntry,
    recording_access: RecordingAccess,
    text_services: Option<TextServices>,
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
        equipment: Equipment,
        mut choices: watch::Receiver<Choices>,
        permissions: &Permissions,
    ) -> Result<(Self, mpsc::UnboundedReceiver<RoomEvent>), CallError> {
        // The media server then tells us which sizes of our pictures nobody looks at, and we save them.
        let mut options = RoomOptions::default();
        options.dynacast = true;
        let (room, events) = Room::connect(&joined.livekit_url, &joined.livekit_token.0, options)
            .await
            .map_err(|error| {
                tracing::error!(%error, "could not enter the call");
                call_error(&error)
            })?;
        if choices.has_changed().is_err() {
            close(&room).await;
            return Err(CallError::Other);
        }
        let followed = choices.borrow_and_update().clone();
        let mut session = Self {
            room,
            role: OwnRole {
                now: joined.role,
                has_attribute: false,
            },
            equipment,
            voice: OwnVoice::new(equipment, permissions.microphone.clone(), &followed),
            camera: OwnCamera::new(
                equipment,
                permissions.camera.clone(),
                followed.devices.camera.clone(),
            ),
            choices,
            followed,
            screen: OwnScreen::new(equipment),
            refused: None,
            feeds: HashMap::new(),
            listeners: HashMap::new(),
            connection: Connection::Online,
            quality: ConnectionQuality::Excellent,
            recording: Some(joined.recording.clone()),
            guest_entry: joined.guest_entry,
            recording_access: joined.recording_access,
            text_services: None,
        };
        session.read_metadata();
        session.read_role();
        // Nobody waits for the camera, which takes a second or a question of macOS.
        session.camera.switch(session.followed.camera);
        // This opens no microphone yet. The first track does.
        session.voice.open().await;
        session.catch_up();
        if session.choices.has_changed().is_ok() {
            session.tend();
        }
        let in_time = tokio::time::sleep(OPEN_WITHOUT_VOICE_AFTER);
        tokio::pin!(in_time);
        loop {
            tokio::select! {
                biased;
                changed = session.choices.changed() => match changed {
                    Ok(()) => session.catch_up(),
                    Err(_) => {
                        session.leave().await;
                        return Err(CallError::Other);
                    }
                },
                first = session.voice.sending.join_next() => {
                    if let Some(result) = first {
                        session.voice.check_sent(result);
                    }
                    break;
                }
                () = &mut in_time => break,
            }
        }
        Ok((session, events))
    }

    /// Somebody may have muted themselves while it was connecting.
    fn catch_up(&mut self) {
        let now = self.choices.borrow_and_update().clone();
        let before = std::mem::replace(&mut self.followed, now.clone());
        if now.microphone != before.microphone {
            self.follow(Command::SetMuted(!now.microphone));
        }
        if now.camera != before.camera {
            self.follow(Command::SetCamera(now.camera));
        }
        for kind in [
            DeviceKind::Microphone,
            DeviceKind::Camera,
            DeviceKind::Speaker,
        ] {
            let id = now.devices.get(kind);
            if id != before.devices.get(kind) {
                self.follow(Command::Choose(kind, id.clone()));
            }
        }
    }

    async fn run(
        mut self,
        mut events: mpsc::UnboundedReceiver<RoomEvent>,
        Inbox {
            mut commands,
            level,
        }: Inbox,
        mut leave: watch::Receiver<()>,
        state: watch::Sender<CallState>,
    ) {
        let _meter = Background::spawn(self.voice.measure(level));
        let mut report = tokio::time::interval(REPORT_EVERY);
        while !matches!(self.connection, Connection::Ended(_)) {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => self.apply(event),
                    None => self.connection = Connection::Ended(EndReason::ConnectionLost),
                },
                command = commands.recv() => match command {
                    Some(Command::Leave) | None => self.leave().await,
                    Some(command) => self.follow(command),
                },
                _ = leave.changed() => self.leave().await,
                Ok(()) = self.choices.changed() => self.catch_up(),
                () = self.voice.step() => {}
                () = self.camera.step() => {}
                () = self.screen.step() => {}
                _ = report.tick(), if tracing::enabled!(tracing::Level::DEBUG) => {
                    report_pictures(&self.feeds).await;
                }
            }
            // Many events change nothing that is shown. Asking the room for everything after each
            // of them is cheap and cannot miss one.
            self.read_role();
            self.tend();
            let now = self.state();
            state.send_if_modified(|shown| {
                let changed = *shown != now;
                *shown = now;
                changed
            });
        }
    }

    fn follow(&mut self, command: Command) {
        match command {
            Command::SetMuted(muted) => self.voice.switch(!muted),
            Command::TryMicrophone => self.voice.switch(true),
            Command::OnlyListen => self.voice.switch(false),
            Command::SetCamera(on) => self.camera.switch(on),
            Command::Share => self.screen.share(),
            Command::StopSharing => self.screen.stop(),
            Command::Choose(DeviceKind::Camera, id) => self.camera.choose(id),
            Command::Choose(kind, id) => self.voice.choose(kind, id),
            Command::Leave => unreachable!("whoever leaves follows nothing any more"),
        }
    }

    /// Does what has become possible, and remembers what somebody wanted and did not get.
    fn tend(&mut self) {
        let us = self.room.local_participant();
        let is_connected = self.room.connection_state() == ConnectionState::Connected;
        self.voice.tend(&us, is_connected);
        if is_connected {
            self.camera.tend(&us);
            self.screen.tend(&us);
        }
        let refusals = [
            self.voice.refusal.take(),
            self.camera.refusal.take(),
            self.screen.refusal.take(),
        ];
        for what in refusals.into_iter().flatten() {
            let number = self.refused.map_or(1, |last| last.number + 1);
            self.refused = Some(Refused { number, what });
        }
    }

    async fn leave(&mut self) {
        self.camera.switch(false);
        self.screen.stop();
        if self.voice.fall_silent(&self.room.local_participant()) {
            tokio::time::sleep(LAST_WORDS).await;
        }
        close(&self.room).await;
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
                    let feed = feeds::open(&track, publication);
                    self.feeds.insert(track.sid(), (track, feed));
                }
                RemoteTrack::Audio(track) => match self.equipment {
                    // Taking the samples would not silence it: WebRTC plays every remote track
                    // on the speakers by itself.
                    Equipment::Real => {}
                    Equipment::Synthetic(_) => {
                        let sid = track.sid();
                        let heard = tell_what_is_heard(participant.name(), track.rtc_track());
                        let listener = Background::spawn(heard);
                        self.listeners.insert(sid, listener);
                    }
                },
            },
            RoomEvent::TrackUnsubscribed { track, .. } => {
                self.feeds.remove(&track.sid());
                self.listeners.remove(&track.sid());
            }
            RoomEvent::RoomMetadataChanged { .. } => self.read_metadata(),
            RoomEvent::ConnectionQualityChanged {
                quality,
                participant: Participant::Local(_),
            } => self.quality = quality,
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

    fn read_role(&mut self) {
        self.role.read(self.room.local_participant().attributes());
    }

    fn read_metadata(&mut self) {
        let metadata = self.room.metadata();
        if metadata.is_empty() {
            return;
        }
        match RoomMetadata::from_json(&metadata) {
            Ok(metadata) => {
                self.recording = Some(metadata.recording);
                self.guest_entry = metadata.guest_entry;
                self.recording_access = metadata.recording_access;
                self.text_services = metadata.text_services;
            }
            Err(error) => {
                tracing::warn!(%error, "unreadable state of the room");
                self.recording = None;
            }
        }
    }

    fn state(&self) -> CallState {
        let is_online = self.connection == Connection::Online;
        CallState {
            connection: self.connection,
            microphone: self.voice.state(&self.room.local_participant(), is_online),
            members: self.members(),
            recording: self.recording.clone(),
            guest_entry: self.guest_entry,
            recording_access: self.recording_access,
            text_services: self.text_services.clone(),
            camera: self.camera.state(),
            sharing: self.screen.is_sharing(),
            signal: if is_online { signal(self.quality) } else { 0 },
            devices: DeviceChoice {
                microphone: self.voice.microphone.clone(),
                camera: self.camera.chosen.clone(),
                speaker: self.voice.speaker.clone(),
            },
            microphone_failure: self.voice.failure(),
            refused: self.refused,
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
            camera: self.camera.feed(),
            screen: self.screen.feed(),
        };
        let mut others: Vec<_> = self.room.remote_participants().into_values().collect();
        // Egress is the video recorder. The recording notice tells people about it.
        others.retain(|other| other.kind() != ParticipantKind::Egress);
        others.sort_by_key(|other| (other.joined_at(), other.identity().0));
        let others = others.into_iter().map(|other| {
            let publications = other.track_publications();
            let feed = |is_screen| {
                publications
                    .values()
                    .filter(|publication| !publication.is_muted())
                    .filter_map(|publication| self.feeds.get(&publication.sid()))
                    .map(|(_, feed)| feed)
                    .find(|feed| feed.is_screen == is_screen)
                    .cloned()
            };
            Member {
                id: ParticipantId(other.identity().0),
                name: other.name(),
                role: role(other.attributes()),
                is_self: false,
                camera: feed(false),
                screen: feed(true),
                voice: voice(&Participant::Remote(other), online),
            }
        });
        std::iter::once(ourselves).chain(others).collect()
    }
}

async fn close(room: &Room) {
    if let Err(error) = room.close().await {
        tracing::warn!(%error, "did not leave cleanly");
    }
}

/// Of the others, for whoever looks for what makes them slow.
async fn report_pictures(feeds: &HashMap<TrackSid, (RemoteVideoTrack, VideoFeed)>) {
    for (sid, (track, feed)) in feeds {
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

/// The bars that people see.
fn signal(quality: ConnectionQuality) -> u8 {
    match quality {
        ConnectionQuality::Excellent => 4,
        ConnectionQuality::Good => 3,
        ConnectionQuality::Poor => 1,
        ConnectionQuality::Lost => 0,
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
    use crate::call::{Colour, Microphone};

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

    /// A meeting that everybody can enter, and a way to come into it.
    async fn door() -> impl AsyncFn(&str) -> JoinResponse {
        let host = stack::log_in().await.login_token;
        let meeting = stack::create_meeting(&host, Vec::new()).await;
        let invite = InviteToken::from_link(&meeting.url).unwrap();
        let api = Api::new(stack::server().parse().unwrap()).unwrap();
        async move |name| {
            let (joined, _) = api.join(&invite, name.into(), None).await.unwrap();
            joined
        }
    }

    const RED: Equipment = Equipment::Synthetic(Colour::Red);

    async fn enter(
        joined: &JoinResponse,
        choices: Choices,
    ) -> (Session, mpsc::UnboundedReceiver<RoomEvent>) {
        let (_page, choices) = watch::channel(choices);
        let entered = Session::enter(joined, RED, choices, &Permissions::granted()).await;
        entered.map_err(|error| error.to_string()).unwrap()
    }

    /// The media server tells us how good our connection is, and we show it.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/with-stack.sh --server"]
    async fn the_bars_follow_what_the_media_server_says_of_our_connection() {
        let joined = door().await("参加者A").await;
        let (mut session, mut events) = enter(&joined, Choices::default()).await;
        // A good connection until there is news.
        assert_eq!(session.state().signal, 4);
        let us = Participant::Local(session.room.local_participant());
        session.quality = ConnectionQuality::Lost;
        let news = async {
            while session.quality == ConnectionQuality::Lost {
                session.apply(events.recv().await.unwrap());
            }
        };
        timeout(Duration::from_secs(20), news).await.unwrap();
        assert!([3, 4].contains(&session.state().signal));
        for (quality, bars) in [
            (ConnectionQuality::Excellent, 4),
            (ConnectionQuality::Good, 3),
            (ConnectionQuality::Poor, 1),
            (ConnectionQuality::Lost, 0),
        ] {
            let participant = us.clone();
            session.apply(RoomEvent::ConnectionQualityChanged {
                quality,
                participant,
            });
            assert_eq!(session.state().signal, bars);
        }
        session.quality = ConnectionQuality::Excellent;
        session.apply(RoomEvent::Reconnecting);
        assert_eq!(session.state().signal, 0);
        session.leave().await;
    }

    /// Here and not in tests/live.rs, because nobody else can see which sizes we make.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/with-stack.sh --server"]
    async fn sizes_that_nobody_looks_at_are_not_made() {
        let join = door().await;
        let with_camera = Choices {
            camera: true,
            ..Choices::default()
        };
        let joined = join("参加者A").await;
        let (session, events) = enter(&joined, with_camera).await;
        let us = session.room.local_participant();
        let (control, inbox) = CallControl::new(None);
        let leave = watch::Sender::new(());
        let (state, _shown) = watch::channel(session.state());
        let call = tokio::spawn(session.run(events, inbox, leave.subscribe(), state));

        let joined = join("参加者B").await;
        let nothing = watch::Sender::new(());
        let (_page, choices) = watch::channel(Choices::default());
        let permissions = Permissions::granted();
        let other = connect(&joined, RED, choices, permissions, nothing.subscribe()).await;
        let mut other = other.map_err(|error| error.to_string()).unwrap();
        let sees = |state: &CallState| state.members.get(1)?.camera.clone();
        let seen = other.state.wait_for(|state| sees(state).is_some());
        let seen = timeout(Duration::from_secs(5), seen).await.unwrap();
        let feed = sees(&seen.unwrap()).unwrap();

        let made = || {
            let mut publications = us.track_publications().into_values();
            let camera = publications.find(|own| own.source() == TrackSource::Camera);
            let Some(LocalTrack::Video(track)) = camera.and_then(|camera| camera.track()) else {
                return Vec::new();
            };
            let layers = track.publishing_layers().into_iter();
            let mut made: Vec<_> = layers.filter(|layer| layer.active).collect();
            made.sort_by_key(|layer| layer.rid.clone());
            made.into_iter().map(|layer| layer.rid).collect()
        };
        for (place, sizes) in [
            ((1280, 720), &["f", "h", "q"][..]),
            ((320, 180), &["q"]),
            ((1280, 720), &["f", "h", "q"]),
        ] {
            let start = tokio::time::Instant::now();
            let wanted = async {
                while made() != sizes {
                    feed.meter.seen(place.0, place.1);
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            };
            let in_time = timeout(Duration::from_secs(20), wanted).await;
            assert!(in_time.is_ok(), "{:?} for {place:?}", made());
            println!("{sizes:?} for {place:?} after {:?}", start.elapsed());
        }
        control.send(Command::Leave);
        call.await.unwrap();
    }

    /// After livekit had to connect anew, the media server may not take the track again. Here and not in
    /// tests/live.rs, because only we can take it away as livekit does.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs scripts/with-stack.sh --server"]
    async fn a_track_that_livekit_has_lost_is_sent_again() {
        let joined = door().await("参加者A").await;
        let muted = Choices {
            microphone: false,
            ..Choices::default()
        };
        let (session, events) = enter(&joined, muted).await;
        let us = session.room.local_participant();
        let (control, inbox) = CallControl::new(None);
        let leave = watch::Sender::new(());
        let (state, mut shown) = watch::channel(session.state());
        let call = tokio::spawn(session.run(events, inbox, leave.subscribe(), state));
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
}
