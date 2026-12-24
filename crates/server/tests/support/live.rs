//! The server on a real media stack, and synthetic people who use it.

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clowdermeet_protocol::*;
use clowdermeet_server::media::backends::{MediaServer, Recorder};
use clowdermeet_server::media::egress::Egress;
use clowdermeet_server::media::livekit::LiveKit;
use clowdermeet_server::{App, Config, Store, Timing, serve};
use livekit::options::TrackPublishOptions;
use livekit::prelude::*;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};
use livekit_api::services::egress::{EgressClient, EgressListFilter, EgressListOptions};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::database::new_database;

#[path = "../../../recorder/tests/support/mod.rs"]
pub mod sound;
use sound::{Flaws, Microphone};

/// What scripts/with-stack.sh has set up.
pub struct Stack {
    pub recordings_dir: PathBuf,
    pub livekit: Arc<LiveKit>,
}

pub fn var(name: &str) -> String {
    std::env::var(name).expect("run this with scripts/with-stack.sh")
}

impl Stack {
    pub fn new() -> Self {
        Self {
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
            invite_ttl: Duration::from_secs(600),
            session_ttl: Duration::from_secs(600),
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
        let store = Store::open(&new_database().await).await.unwrap();
        let app = App::new(config, store, media, Arc::new(Recorder), Arc::new(egress));
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .unwrap_or_else(|error| panic!("{address}: {error}"));
        let api = Api::new(format!("http://{}", listener.local_addr().unwrap()));
        tokio::spawn(serve(app.clone(), listener, std::future::pending()));
        Server { app, api }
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

    /// Waits until the media server ends this connection for good.
    pub async fn wait_until_disconnected(&mut self) {
        let wait = async {
            while !matches!(
                self.events.recv().await,
                Some(RoomEvent::Disconnected { .. })
            ) {}
        };
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .expect("still connected");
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
        session: Option<&JoinResponse>,
        body: Option<Value>,
    ) -> (StatusCode, Vec<u8>) {
        let mut request = self.http.request(method, format!("{}{path}", self.base));
        if let Some(session) = session {
            request = request.bearer_auth(&session.session_token.0);
        }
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
        session: Option<&JoinResponse>,
        body: Option<Value>,
    ) -> T {
        let (status, bytes) = self.call(method, path, session, body).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes).unwrap()
    }

    pub async fn join(&self, invite: &InviteToken, name: &str) -> JoinResponse {
        let path = format!("/api/invites/{}/join", invite.0);
        let body = json!({ "display_name": name });
        self.json(Method::POST, &path, None, Some(body)).await
    }

    pub async fn record(&self, who: &JoinResponse, mode: &str) -> RecordingState {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        let body = json!({ "mode": mode });
        self.json(Method::PUT, &path, Some(who), Some(body)).await
    }

    pub async fn stop(&self, who: &JoinResponse) -> RecordingState {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        self.json(Method::DELETE, &path, Some(who), None).await
    }

    pub async fn recordings(&self, who: &JoinResponse) -> Vec<RecordingSummary> {
        let path = format!("/api/rooms/{}/recordings", who.room_id);
        let list: RecordingList = self.json(Method::GET, &path, Some(who), None).await;
        list.recordings
    }

    /// The same once no video is being finished any more.
    pub async fn finished_recordings(&self, who: &JoinResponse) -> Vec<RecordingSummary> {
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
