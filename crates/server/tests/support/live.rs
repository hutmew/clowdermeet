//! The server on a real media stack, and synthetic people who use it.

use std::collections::HashMap;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

use clowdermeet_protocol::*;
use clowdermeet_server::limits::TrustedProxies;
use clowdermeet_server::media::backends::{MediaServer, Recorder};
use clowdermeet_server::media::egress::Egress;
use clowdermeet_server::media::livekit::LiveKit;
use clowdermeet_server::transcripts::Services;
use clowdermeet_server::{App, Config, Store, Timing, serve};
use livekit::options::TrackPublishOptions;
use livekit::prelude::*;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};
use livekit_api::services::egress::{EgressClient, EgressListFilter, EgressListOptions};
use livekit_api::services::room::RoomClient;
use livekit_protocol::TrackType;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::{Semaphore, SemaphorePermit};

use super::database::new_database;
pub use super::people::*;
use super::services::nowhere;

#[path = "../../../recorder/tests/support/mod.rs"]
pub mod sound;
use sound::{Flaws, Microphone};

/// What scripts/with-stack.sh has set up.
pub struct Stack {
    pub recordings_dir: PathBuf,
    pub livekit: Arc<LiveKit>,
    _turn: SemaphorePermit<'static>,
}

/// So many tests use the stack at once. The people in them all make sound and pictures, on one computer.
static TURNS: Semaphore = Semaphore::const_new(4);

pub fn var(name: &str) -> String {
    std::env::var(name).expect("run this with scripts/with-stack.sh")
}

impl Stack {
    /// Waits until fewer other tests use it.
    pub async fn new() -> Self {
        Self {
            _turn: TURNS.acquire().await.expect("nobody closes it"),
            recordings_dir: var("RECORDINGS_DIR").into(),
            livekit: Arc::new(LiveKit::new(
                &var("LIVEKIT_URL"),
                &var("LIVEKIT_API_KEY"),
                &var("LIVEKIT_API_SECRET"),
            )),
        }
    }

    /// Runs the server with the real recorders.
    pub async fn serve(&self, address: &str, media: Arc<dyn MediaServer>) -> Server {
        let config = Config {
            web_origin: var("WEB_ORIGIN"),
            livekit_url: var("LIVEKIT_URL"),
            recordings_dir: self.recordings_dir.clone(),
            web_dir: var("WEB_DIR").into(),
            login_ttl: Duration::from_secs(600),
            session_ttl: Duration::from_secs(600),
            mail: None,
            texts: None,
            summaries: None,
            keys_secret: self.recordings_dir.join("keys.secret"),
            addresses: nowhere(),
            trusted_proxies: TrustedProxies::default(),
            contact: None,
            timing: Timing::default(),
        };
        let egress = Egress::new(
            &var("LIVEKIT_URL"),
            &var("LIVEKIT_API_KEY"),
            &var("LIVEKIT_API_SECRET"),
            &var("EGRESS_RECORDINGS_DIR"),
            &var("EGRESS_PAGE_URL"),
        );
        // Not that of the stack, because each of several servers needs its own.
        let database = new_database().await;
        let store = Store::open(&database).await.unwrap();
        let (audio, video) = (Arc::new(Recorder), Arc::new(egress));
        let app = App::new(
            config,
            store,
            media,
            audio,
            video,
            None,
            Services::default(),
        );
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .unwrap_or_else(|error| panic!("{address}: {error}"));
        let api = Api::new(format!("http://{}", listener.local_addr().unwrap()));
        tokio::spawn(serve(app.clone(), listener, std::future::pending()));
        Server { app, api, database }
    }
}

/// The media server lists a track once something of it has arrived.
async fn arrives(person: &JoinResponse) {
    let (key, secret) = (var("LIVEKIT_API_KEY"), var("LIVEKIT_API_SECRET"));
    let rooms = RoomClient::with_api_key(&var("LIVEKIT_URL"), &key, &secret);
    let asked = Instant::now();
    loop {
        let found = rooms
            .get_participant(&person.room_id.0, &person.participant_id.0)
            .await;
        if found.is_ok_and(|p| p.tracks.iter().any(|t| t.r#type() == TrackType::Audio)) {
            return;
        }
        assert!(
            asked.elapsed() < Duration::from_secs(20),
            "the media server gets no sound from {}",
            person.participant_id
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn shown(attributes: &HashMap<String, String>) -> Option<Role> {
    let attributes = serde_json::to_value(attributes).unwrap();
    let attributes: ParticipantAttributes = serde_json::from_value(attributes).ok()?;
    Some(attributes.role)
}

/// Longer than it takes the server to look again.
pub async fn until(what: &str, is_true: impl Fn() -> bool) {
    let asked = Instant::now();
    while !is_true() {
        assert!(asked.elapsed() < Duration::from_secs(12), "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A participant that publishes a sound and a plain picture.
pub struct Client {
    pub room: Room,
    events: UnboundedReceiver<RoomEvent>,
    pub microphone: Microphone,
    camera: tokio::task::JoinHandle<()>,
}

impl Client {
    /// Returns when the media server receives the sound, so that a recording from then on has to have it.
    /// `sound` is a function of the seconds since `zero`.
    pub async fn connect(
        joined: &JoinResponse,
        zero: Instant,
        sound: impl Fn(f64) -> f64 + Send + 'static,
        brightness: u8,
    ) -> Self {
        let (room, events) = Room::connect(
            &joined.livekit_url,
            &joined.livekit_token.0,
            RoomOptions::default(),
        )
        .await
        .expect("cannot connect to LiveKit");
        let microphone = Microphone::new(zero, Flaws::default(), sound);
        microphone.publish(&room, TrackSource::Microphone).await;

        let resolution = VideoResolution {
            width: 640,
            height: 360,
        };
        let video = NativeVideoSource::new(resolution, false);
        let track =
            LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(video.clone()));
        let options = TrackPublishOptions {
            source: TrackSource::Camera,
            ..Default::default()
        };
        room.local_participant()
            .publish_track(LocalTrack::Video(track), options)
            .await
            .expect("cannot publish");
        let camera = tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(33));
            loop {
                tick.tick().await;
                let mut buffer = I420Buffer::new(640, 360);
                let (y, u, v) = buffer.data_mut();
                y.fill(brightness);
                u.fill(128);
                v.fill(128);
                video.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
            }
        });
        arrives(joined).await;
        Self {
            room,
            events,
            microphone,
            camera,
        }
    }

    pub async fn leave(self) {
        self.camera.abort();
        self.room.close().await.expect("cannot leave");
    }

    /// Waits until the media server ends this connection for good, and returns why.
    pub async fn wait_until_disconnected(&mut self) -> DisconnectReason {
        let wait = async {
            loop {
                match self.events.recv().await {
                    Some(RoomEvent::Disconnected { reason }) => return reason,
                    Some(_) => {}
                    None => panic!("the events ended"),
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .expect("still connected")
            .into()
    }

    pub async fn wait_until_reconnected(&mut self) {
        let wait =
            async { while !matches!(self.events.recv().await, Some(RoomEvent::Reconnected)) {} };
        tokio::time::timeout(Duration::from_secs(20), wait)
            .await
            .expect("not connected again");
    }

    /// Whether the connection was lost at any time since this was asked last.
    pub fn was_disturbed(&mut self) -> bool {
        let events = std::iter::from_fn(|| self.events.try_recv().ok());
        let disturbances = events.filter(|event| {
            matches!(
                event,
                RoomEvent::Reconnecting | RoomEvent::Disconnected { .. }
            )
        });
        disturbances.count() > 0
    }

    pub fn metadata(&self) -> RoomMetadata {
        RoomMetadata::from_json(&self.room.metadata()).unwrap()
    }

    /// The role that this client sees next to its own name.
    pub fn own_role(&self) -> Option<Role> {
        shown(&self.room.local_participant().attributes())
    }

    /// The role that it sees next to somebody else. None if they are not there.
    pub fn role_of(&self, person: &ParticipantId) -> Option<Role> {
        let others = self.room.remote_participants();
        shown(&others.get(&person.0.clone().into())?.attributes())
    }

    /// Waits until this client sees so many others.
    pub async fn until_people(&self, count: usize) {
        let what = format!("{count} others");
        until(&what, || self.room.remote_participants().len() == count).await;
    }

    /// Waits until the room metadata says what is wanted.
    pub async fn told(&mut self, wanted: impl Fn(&RecordingState) -> bool) -> RecordingState {
        let wait = async {
            loop {
                let state = RoomMetadata::from_json(&self.room.metadata()).unwrap();
                if wanted(&state.recording) {
                    return state.recording;
                }
                while self.events.try_recv().is_ok() {}
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(30), wait)
            .await
            .unwrap_or_else(|_| panic!("the room says {}", self.room.metadata()))
    }
}

pub struct Server {
    pub app: Arc<App>,
    api: Api,
    database: String,
}

impl Server {
    /// Somebody with a new account, logged in.
    pub async fn account(&self, name: &str) -> Somebody {
        account(&self.database, name).await
    }
}

/// The same for the server with this database, with an address that nobody else has.
pub async fn account(database: &str, name: &str) -> Somebody {
    static ACCOUNTS: AtomicUsize = AtomicUsize::new(1);
    let number = ACCOUNTS.fetch_add(1, SeqCst);
    let email = format!("sanka{number}.{}@example.com", std::process::id());
    let store = Store::open(database).await.unwrap();
    let pool = PgPool::connect(database).await.unwrap();
    let account = new_account(&pool, &store, &email, name, Duration::from_secs(3600)).await;
    pool.close().await;
    account
}

impl Deref for Server {
    type Target = Api;

    fn deref(&self) -> &Api {
        &self.api
    }
}

/// What the clients ask the server.
pub struct Api {
    base: String,
    http: reqwest::Client,
}

impl Api {
    pub fn new(base: String) -> Self {
        let http = reqwest::Client::new();
        Self { base, http }
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        who: impl Into<Caller>,
        body: Option<Value>,
    ) -> (StatusCode, Vec<u8>) {
        let request = self.http.request(method, format!("{}{path}", self.base));
        let mut request = sent_by(request, &who.into());
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        (status, response.bytes().await.unwrap().to_vec())
    }

    pub async fn json<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        who: impl Into<Caller>,
        body: Option<Value>,
    ) -> T {
        let (status, bytes) = self.call(method, path, who, body).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes).unwrap()
    }

    /// A meeting that everybody with its link comes into. Returns the link too.
    pub async fn create(
        &self,
        host: &Somebody,
        access: RecordingAccess,
        invited: &[InvitedAddress],
    ) -> (Meeting, InviteToken) {
        let body = json!({
            "title": "Live test", "invited": invited, "guest_entry": "open",
            "recording_access": access,
        });
        let path = "/api/rooms";
        let meeting: Meeting = self.json(Method::POST, path, host, Some(body)).await;
        let invite = InviteToken::from_link(&meeting.url).unwrap();
        (meeting, invite)
    }

    /// With the login of an account, or as a guest.
    pub async fn join(
        &self,
        invite: &InviteToken,
        name: &str,
        account: Option<&Somebody>,
    ) -> InCall {
        let path = format!("/api/invites/{}/join", invite.0);
        let body = json!({ "display_name": name });
        let who = account.map(Caller::from).unwrap_or_default();
        InCall {
            account: account.cloned(),
            joined: self.json(Method::POST, &path, who, Some(body)).await,
        }
    }

    pub async fn rejoin(&self, who: &InCall) -> JoinResponse {
        let path = format!("/api/rooms/{}/rejoin", who.room_id);
        self.json(Method::POST, &path, who, None).await
    }

    pub async fn record(&self, who: &InCall, mode: &str) -> RecordingState {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        let body = json!({ "mode": mode });
        self.json(Method::PUT, &path, who, Some(body)).await
    }

    pub async fn stop(&self, who: &InCall) -> RecordingState {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        self.json(Method::DELETE, &path, who, None).await
    }

    pub async fn recordings(&self, who: &InCall) -> Vec<RecordingSummary> {
        let path = format!("/api/rooms/{}/recordings", who.room_id);
        let list: RecordingList = self.json(Method::GET, &path, who, None).await;
        list.recordings
    }

    /// The same once no video is being finished any more.
    pub async fn finished_recordings(&self, who: &InCall) -> Vec<RecordingSummary> {
        for _ in 0..300 {
            let recordings = self.recordings(who).await;
            let is_open =
                |recording: &RecordingSummary| recording.video == RecordedVideo::Finishing;
            if !recordings.iter().any(is_open) {
                return recordings;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the video is still being finished");
    }
}

/// Jobs of this room that the media server still works on.
pub async fn running_egress(room: &RoomId) -> Vec<String> {
    let egress = EgressClient::with_api_key(
        &var("LIVEKIT_URL"),
        &var("LIVEKIT_API_KEY"),
        &var("LIVEKIT_API_SECRET"),
    );
    let options = EgressListOptions {
        filter: EgressListFilter::Room(room.0.clone()),
        active: true,
        ..Default::default()
    };
    let jobs = egress.list_egress(options).await.unwrap();
    jobs.into_iter()
        .map(|job| format!("{} {}", job.egress_id, job.status().as_str_name()))
        .collect()
}

pub fn video_running(state: &RecordingState) -> bool {
    matches!(
        state,
        RecordingState::Recording {
            video_started_at: Some(_),
            ..
        }
    )
}
