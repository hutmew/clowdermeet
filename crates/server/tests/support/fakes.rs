//! The server with a fake media server and fake recorders, on a real database.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use clowdermeet_protocol::*;
use clowdermeet_recorder::RecorderConfig;
use clowdermeet_server::media::backends::*;
use clowdermeet_server::media::livekit::LiveKit;
use clowdermeet_server::{App, Config, Store, Timing, serve};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::database::new_database;

pub const KEY: &str = "test-key";
pub const SECRET: &str = "test-secret-that-is-long-enough-to-sign";
pub const GRACE: Duration = Duration::from_millis(400);
pub const VIDEO_FINISH: Duration = Duration::from_secs(1);
pub const VIDEO_ABSENT: Duration = Duration::from_millis(200);
pub const VIDEO_SILENT: Duration = Duration::from_millis(300);
pub const LATE_VIDEO: Duration = Duration::from_secs(2);
pub const FILE_CHECK: Duration = Duration::from_millis(50);
/// What Egress writes. Its pictures say that it begins 1438 ms after the audio files.
pub const VIDEO: &[u8] = include_bytes!("../../../recorder/tests/data/egress.mp4");
pub const VIDEO_STARTED_AT: u64 = 1_000 + 1_438;
/// A little more than the video.
const AUDIO_SECONDS: u64 = 7;

pub struct FakeMedia {
    /// The real one for what works offline: tokens and webhook signatures.
    pub offline: LiveKit,
    pub video: Arc<FakeVideo>,
    pub people: AtomicUsize,
    pub down: AtomicBool,
    pub told: Mutex<Vec<RoomMetadata>>,
    /// What each room has now. Like its people, it outlives the server.
    pub rooms: Mutex<HashMap<RoomId, RoomMetadata>>,
}

#[async_trait]
impl MediaServer for FakeMedia {
    fn join_token(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        name: &str,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<LivekitToken> {
        self.offline.join_token(room, participant, name, attributes)
    }

    fn recorder_token(&self, room: &RoomId, identity: &str) -> anyhow::Result<LivekitToken> {
        self.offline.recorder_token(room, identity)
    }

    async fn open_room(&self, _: &RoomId) -> anyhow::Result<()> {
        anyhow::ensure!(!self.down.load(SeqCst), "down");
        Ok(())
    }

    async fn rooms(&self) -> anyhow::Result<Vec<(RoomId, RoomMetadata)>> {
        anyhow::ensure!(!self.down.load(SeqCst), "down");
        let rooms = self.rooms.lock().unwrap().clone();
        Ok(rooms.into_iter().collect())
    }

    async fn set_metadata(&self, room: &RoomId, metadata: &str) -> anyhow::Result<()> {
        anyhow::ensure!(!self.down.load(SeqCst), "down");
        let metadata = RoomMetadata::from_json(metadata)?;
        self.told.lock().unwrap().push(metadata.clone());
        self.rooms.lock().unwrap().insert(room.clone(), metadata);
        Ok(())
    }

    async fn occupants(&self, room: &RoomId) -> anyhow::Result<Occupants> {
        anyhow::ensure!(!self.down.load(SeqCst), "down");
        let dead = self.video.dead.lock().unwrap();
        let elsewhere = self.video.rooms.lock().unwrap();
        let is_here = |id: &String| elsewhere.get(id).is_none_or(|other| other == room);
        let jobs = self.video.jobs.lock().unwrap();
        Ok(Occupants {
            people: self.people.load(SeqCst),
            video_jobs: jobs
                .iter()
                .filter(|(id, (status, _))| !status.has_ended() && !dead.contains(*id))
                .filter(|(id, _)| is_here(id))
                .map(|(id, _)| id.clone())
                .collect(),
        })
    }

    fn video_job(&self, token: &LivekitToken) -> Option<(RoomId, String)> {
        self.offline.video_job(token)
    }

    fn read_webhook(
        &self,
        body: &str,
        authorization: &str,
    ) -> Result<Option<RoomEvent>, BadWebhook> {
        self.offline.read_webhook(body, authorization)
    }
}

#[derive(Default)]
pub struct AudioLog {
    pub starts: AtomicUsize,
    pub stops: AtomicUsize,
    pub fail_start: AtomicBool,
    pub fail_stop: AtomicBool,
    pub ended: AtomicBool,
    pub start_delay_ms: AtomicUsize,
    pub stop_delay_ms: AtomicUsize,
}

pub struct FakeAudio(pub Arc<AudioLog>);

pub struct FakeRecording {
    pub manifest: RecordingManifest,
    pub zero: Instant,
    pub log: Arc<AudioLog>,
}

#[async_trait]
impl AudioRecorder for FakeAudio {
    async fn start(&self, config: RecorderConfig) -> anyhow::Result<Box<dyn AudioRecording>> {
        let delay = self.0.start_delay_ms.load(SeqCst) as u64;
        tokio::time::sleep(Duration::from_millis(delay)).await;
        if self.0.fail_start.load(SeqCst) {
            // The real one opens its files first.
            std::fs::write(config.output_dir.join("mixed.wav"), b"RIFF")?;
            anyhow::bail!("no recorder");
        }
        self.0.starts.fetch_add(1, SeqCst);
        let manifest = RecordingManifest {
            recording_id: config.recording_id,
            room_id: config.room_id,
            started_at: UnixMillis(1_000),
            sample_rate: 48_000,
            duration_samples: AUDIO_SECONDS * 48_000,
            participants: vec![AudioTrack {
                participant_id: ParticipantId("p1".into()),
                display_name: "Ann".into(),
                file: "p1.wav".into(),
                offset_samples: 0,
                gaps: vec![],
            }],
            mixed_file: "mixed.wav".into(),
            videos: vec![],
        };
        // The recorder keeps its files playable while it runs.
        let dir = &config.output_dir;
        std::fs::write(dir.join("p1.wav"), b"RIFF-one")?;
        // Silence behind an empty header.
        std::fs::File::create(dir.join("mixed.wav"))?.set_len(44 + AUDIO_SECONDS * 96_000)?;
        std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest)?)?;
        std::fs::write(dir.join("notes.txt"), b"not part of the recording")?;
        Ok(Box::new(FakeRecording {
            manifest,
            zero: Instant::now(),
            log: self.0.clone(),
        }))
    }
}

#[async_trait]
impl AudioRecording for FakeRecording {
    fn started_at(&self) -> UnixMillis {
        self.manifest.started_at
    }

    fn zero(&self) -> Instant {
        self.zero
    }

    async fn has_ended(&mut self) -> bool {
        self.log.ended.load(SeqCst)
    }

    async fn stop(self: Box<Self>) -> anyhow::Result<RecordingManifest> {
        let delay = self.log.stop_delay_ms.load(SeqCst) as u64;
        tokio::time::sleep(Duration::from_millis(delay)).await;
        self.log.stops.fetch_add(1, SeqCst);
        anyhow::ensure!(!self.log.fail_stop.load(SeqCst), "disk full");
        Ok(self.manifest)
    }
}

#[derive(Default)]
pub struct FakeVideo {
    pub dir: PathBuf,
    pub starts: AtomicUsize,
    pub fail_start: AtomicBool,
    /// The video starts, but nobody hears of it.
    pub lose_answer: AtomicBool,
    pub fail_stop: AtomicBool,
    pub ignored_stops: AtomicUsize,
    pub abort_next_stop: AtomicBool,
    /// No job answers a question.
    pub silent: AtomicBool,
    pub jobs: Mutex<HashMap<String, (VideoStatus, PathBuf)>>,
    /// Which room each job records.
    pub rooms: Mutex<HashMap<String, RoomId>>,
    /// Jobs whose process is gone: they left the room, answer no stop and keep their status.
    pub dead: Mutex<HashSet<String>>,
}

impl FakeVideo {
    pub fn set(&self, job: &str, status: VideoStatus) {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.get_mut(job).expect("unknown job").0 = status;
    }
}

#[async_trait]
impl VideoRecorder for FakeVideo {
    async fn start(
        &self,
        room: &RoomId,
        recording: &RecordingId,
        file: &str,
    ) -> anyhow::Result<String> {
        anyhow::ensure!(!self.fail_start.load(SeqCst), "no egress");
        let job = format!("job-{}", self.starts.fetch_add(1, SeqCst) + 1);
        let mut rooms = self.rooms.lock().unwrap();
        rooms.insert(job.clone(), room.clone());
        let path = self.dir.join(&recording.0).join(file);
        let pieces = path.with_file_name(pieces_of(file));
        std::fs::create_dir(&pieces)?;
        std::fs::write(pieces.join("piece_00000.ts"), b"")?;
        let mut jobs = self.jobs.lock().unwrap();
        jobs.insert(job.clone(), (VideoStatus::Starting, path));
        anyhow::ensure!(!self.lose_answer.load(SeqCst), "timed out");
        Ok(job)
    }

    async fn status(&self, job: &str) -> anyhow::Result<VideoStatus> {
        let jobs = self.jobs.lock().unwrap();
        Ok(jobs
            .get(job)
            .map_or(VideoStatus::Forgotten, |(status, _)| status.clone()))
    }

    async fn answers(&self, job: &str) -> bool {
        !self.silent.load(SeqCst) && !self.dead.lock().unwrap().contains(job)
    }

    async fn stop(&self, job: &str) -> anyhow::Result<()> {
        anyhow::ensure!(!self.dead.lock().unwrap().contains(job), "no answer");
        let mut jobs = self.jobs.lock().unwrap();
        let (status, path) = jobs.get_mut(job).expect("unknown job");
        if self.ignored_stops.load(SeqCst) > 0 {
            self.ignored_stops.fetch_sub(1, SeqCst);
            anyhow::bail!("request lost");
        }
        if self.abort_next_stop.swap(false, SeqCst) {
            *status = VideoStatus::Aborted;
            return Ok(());
        }
        *status = if self.fail_stop.load(SeqCst) {
            VideoStatus::Failed {
                reason: "encoder died".into(),
            }
        } else {
            std::fs::write(path, VIDEO)?;
            VideoStatus::Complete
        };
        Ok(())
    }
}

pub struct Server {
    /// Shuts it down. `ended` resolves when that is done.
    pub shutdown: Arc<Notify>,
    pub ended: JoinHandle<()>,
    pub base: String,
    pub app: Arc<App>,
    pub http: reqwest::Client,
    pub media: Arc<FakeMedia>,
    pub audio: Arc<AudioLog>,
    pub video: Arc<FakeVideo>,
    pub dir: Arc<TempDir>,
    pub web_dir: Arc<TempDir>,
    pub database: String,
}

pub struct Room {
    pub id: RoomId,
    pub invites: RoomInvites,
    pub host: JoinResponse,
    pub co_host: JoinResponse,
    pub guest: JoinResponse,
}

pub async fn server() -> Server {
    server_with(Duration::from_secs(3600), Duration::from_secs(3600)).await
}

pub async fn server_with(invite_ttl: Duration, session_ttl: Duration) -> Server {
    let folder = || Arc::new(TempDir::new().unwrap());
    let database = new_database().await;
    start(invite_ttl, session_ttl, folder(), folder(), database).await
}

pub async fn start(
    invite_ttl: Duration,
    session_ttl: Duration,
    dir: Arc<TempDir>,
    web_dir: Arc<TempDir>,
    database: String,
) -> Server {
    let (video, rooms) = Default::default();
    start_with(
        invite_ttl,
        session_ttl,
        dir,
        web_dir,
        database,
        video,
        rooms,
    )
    .await
}

async fn start_with(
    invite_ttl: Duration,
    session_ttl: Duration,
    dir: Arc<TempDir>,
    web_dir: Arc<TempDir>,
    database: String,
    video: FakeVideo,
    rooms: HashMap<RoomId, RoomMetadata>,
) -> Server {
    let audio = Arc::new(AudioLog::default());
    let video = Arc::new(FakeVideo {
        dir: dir.path().to_owned(),
        ..video
    });
    let media = Arc::new(FakeMedia {
        offline: LiveKit::new("ws://127.0.0.1:1", KEY, SECRET),
        video: video.clone(),
        people: AtomicUsize::new(3),
        down: AtomicBool::new(false),
        told: Mutex::default(),
        rooms: Mutex::new(rooms),
    });
    let config = Config {
        web_origin: "http://web.test".into(),
        livekit_url: "ws://media.test".into(),
        recordings_dir: dir.path().to_owned(),
        web_dir: web_dir.path().to_owned(),
        invite_ttl,
        session_ttl,
        timing: Timing {
            poll: Duration::from_millis(20),
            empty_grace: GRACE,
            video_finish: VIDEO_FINISH,
            video_absent: VIDEO_ABSENT,
            video_silent: VIDEO_SILENT,
            late_video: LATE_VIDEO,
            file_check: FILE_CHECK,
            ..Timing::default()
        },
    };
    let app = App::new(
        config,
        Store::open(&database).await.unwrap(),
        media.clone(),
        Arc::new(FakeAudio(audio.clone())),
        video.clone(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let shutdown = Arc::new(Notify::new());
    let (served, asked) = (app.clone(), shutdown.clone());
    let ended = tokio::spawn(async move {
        let served = serve(served, listener, asked.notified()).await;
        served.unwrap();
    });
    Server {
        shutdown,
        ended,
        base,
        app,
        http: reqwest::Client::new(),
        media,
        audio,
        video,
        dir,
        web_dir,
        database,
    }
}

impl Server {
    /// Ends it and starts another one with the same database and folders.
    pub async fn restart(mut self) -> Self {
        self.shutdown.notify_one();
        (&mut self.ended).await.unwrap();
        self.next().await
    }

    /// The same without giving it time to end anything. Its video jobs go on.
    pub async fn crash(self) -> Self {
        self.ended.abort();
        self.next().await
    }

    async fn next(self) -> Self {
        let hour = Duration::from_secs(3600);
        let video = FakeVideo {
            jobs: Mutex::new(self.video.jobs.lock().unwrap().clone()),
            rooms: Mutex::new(self.video.rooms.lock().unwrap().clone()),
            starts: AtomicUsize::new(self.video.starts.load(SeqCst)),
            ..Default::default()
        };
        let rooms = self.media.rooms.lock().unwrap().clone();
        let (dir, web_dir, database) = (self.dir, self.web_dir, self.database);
        start_with(hour, hour, dir, web_dir, database, video, rooms).await
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        session: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self.http.request(method, format!("{}{path}", self.base));
        if let Some(session) = session {
            request = request.header("authorization", format!("Bearer {session}"));
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let bytes = response.bytes().await.unwrap();
        let value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
        (status, value)
    }

    pub async fn create(&self) -> CreateRoomResponse {
        self.create_for(RecordingAccess::Hosts).await
    }

    pub async fn create_for(&self, access: RecordingAccess) -> CreateRoomResponse {
        let body = json!({
            "title": "Radio",
            "host_name": "Hana",
            "co_host_names": ["Ken"],
            "recording_access": access,
        });
        let (status, value) = self
            .call(Method::POST, "/api/rooms", None, Some(body))
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
        serde_json::from_value(value).unwrap()
    }

    pub async fn join(&self, invite: &InviteToken) -> JoinResponse {
        let path = format!("/api/invites/{}/join", invite.0);
        let body = json!({"display_name": "Someone"});
        let (status, value) = self.call(Method::POST, &path, None, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        serde_json::from_value(value).unwrap()
    }

    pub async fn room(&self) -> Room {
        let CreateRoomResponse { room_id, invites } = self.create().await;
        Room {
            id: room_id,
            host: self.join(&invites.host.token).await,
            co_host: self.join(&invites.co_hosts[0].token).await,
            guest: self.join(&invites.guest.token).await,
            invites,
        }
    }

    pub async fn put(&self, who: &JoinResponse, mode: &str) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        let body = json!({ "mode": mode });
        self.call(Method::PUT, &path, Some(&who.session_token.0), Some(body))
            .await
    }

    pub async fn delete(&self, who: &JoinResponse) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        self.call(Method::DELETE, &path, Some(&who.session_token.0), None)
            .await
    }

    pub async fn allow(&self, who: &JoinResponse, access: RecordingAccess) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recording-access", who.room_id);
        let body = json!({ "recording_access": access });
        self.call(Method::PUT, &path, Some(&who.session_token.0), Some(body))
            .await
    }

    pub async fn list(&self, who: &JoinResponse) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recordings", who.room_id);
        self.call(Method::GET, &path, Some(&who.session_token.0), None)
            .await
    }

    pub async fn recordings(&self, who: &JoinResponse) -> Vec<RecordingSummary> {
        let (status, value) = self.list(who).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        serde_json::from_value::<RecordingList>(value)
            .unwrap()
            .recordings
    }

    /// The same once no video is being finished any more.
    pub async fn finished_recordings(&self, who: &JoinResponse) -> Vec<RecordingSummary> {
        for _ in 0..500 {
            let recordings = self.recordings(who).await;
            let is_open =
                |recording: &RecordingSummary| recording.video == RecordedVideo::Finishing;
            if !recordings.iter().any(is_open) {
                return recordings;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the video is still being finished");
    }

    /// Starts a video recording and waits until the server knows that the picture runs.
    pub async fn record_video(&self, room: &Room) {
        self.put(&room.host, "video").await;
        let job = format!("job-{}", self.video.starts.load(SeqCst));
        let started_at = UnixMillis(2_000);
        self.video.set(&job, VideoStatus::Active { started_at });
        self.wait_for(room, |state| {
            matches!(
                state,
                RecordingState::Recording {
                    video_started_at: Some(_),
                    ..
                }
            )
        })
        .await;
    }

    /// The state as somebody who joins now gets it.
    pub async fn state(&self, room: &Room) -> RecordingState {
        self.join(&room.invites.guest.token).await.recording
    }

    pub async fn wait_for(&self, room: &Room, wanted: impl Fn(&RecordingState) -> bool) {
        let mut last = RecordingState::Idle;
        for _ in 0..200 {
            last = self.state(room).await;
            if wanted(&last) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("still {last:?}");
    }

    /// Waits until a room has been told something more than those `told` times.
    pub async fn wait_until_told_after(&self, told: usize) {
        for _ in 0..1000 {
            if self.media.told.lock().unwrap().len() > told {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the room was not told");
    }

    /// The metadata that everybody in the room has now.
    pub fn metadata(&self) -> RoomMetadata {
        self.media.told.lock().unwrap().last().cloned().unwrap()
    }

    pub fn last_told(&self) -> RecordingState {
        self.metadata().recording
    }
}

pub fn recording(mode: &str, video_lost: bool) -> Value {
    json!({
        "status": "recording", "mode": mode, "started_at": 1000, "video_started_at": null,
        "video_lost": video_lost,
    })
}

pub fn audio_only() -> Value {
    recording("audio", false)
}

pub fn video_starting() -> Value {
    recording("video", false)
}

pub fn failed(reason: &str) -> Value {
    json!({"status": "failed", "reason": reason})
}
