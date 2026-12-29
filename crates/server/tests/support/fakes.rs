//! The server with a fake media server and fake recorders, on a real database.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use clowdermeet_protocol::*;
use clowdermeet_recorder::RecorderConfig;
use clowdermeet_server::limits::TrustedProxies;
use clowdermeet_server::mail::{Mail, MailSecurity, MailSettings, Mailer, SendFailure};
use clowdermeet_server::media::backends::*;
use clowdermeet_server::media::livekit::LiveKit;
use clowdermeet_server::transcripts::{Services, TextTiming};
use clowdermeet_server::{App, Config, Store, Timing, serve};
use futures_util::future::BoxFuture;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use tempfile::TempDir;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::database::new_database;
use super::mail::code_in;
pub use super::people::*;
use super::services::nowhere;
pub use super::texts::*;

pub const KEY: &str = "test-key";
pub const SECRET: &str = "test-secret-that-is-long-enough-to-sign";
pub const GRACE: Duration = Duration::from_millis(400);
pub const VIDEO_FINISH: Duration = Duration::from_secs(1);
pub const VIDEO_ABSENT: Duration = Duration::from_millis(200);
pub const VIDEO_SILENT: Duration = Duration::from_millis(300);
pub const LATE_VIDEO: Duration = Duration::from_secs(2);
pub const FILE_CHECK: Duration = Duration::from_millis(50);
pub const ROLES: Duration = Duration::from_millis(50);
pub const HOUR: Duration = Duration::from_secs(3600);
/// What Egress writes. Its pictures say that it begins 1438 ms after the audio files.
pub const VIDEO: &[u8] = include_bytes!("../../../recorder/tests/data/egress.mp4");
pub const VIDEO_STARTED_AT: u64 = 1_000 + 1_438;
/// A little more than the video.
const AUDIO_SECONDS: u64 = 7;

/// Who is connected to each room, and what everybody sees next to them.
pub type Connected = HashMap<RoomId, HashMap<ParticipantId, Option<Role>>>;

pub struct FakeMedia {
    /// The real one for what works offline: tokens and webhook signatures.
    pub offline: LiveKit,
    pub video: Arc<FakeVideo>,
    pub connected: Mutex<Connected>,
    pub down: AtomicBool,
    /// Questions about these rooms fail.
    pub broken: Mutex<HashSet<RoomId>>,
    /// Questions about these rooms are never answered.
    pub stuck: Mutex<HashSet<RoomId>>,
    pub told: Mutex<Vec<RoomMetadata>>,
    /// What each room has now. Like its people, it outlives the server.
    pub rooms: Mutex<HashMap<RoomId, RoomMetadata>>,
    /// How often a room was opened for somebody who comes in.
    pub opened: AtomicUsize,
    /// Every change of what is seen next to somebody.
    pub labelled: Mutex<Vec<(ParticipantId, Role)>>,
    /// Everybody whom the server did not want there any more, also if they were not connected.
    pub removed: Mutex<Vec<ParticipantId>>,
    /// Nobody can be taken out.
    pub fail_remove: AtomicBool,
}

impl FakeMedia {
    /// Somebody connects with their token, which has the role from when it was made.
    pub fn connect(&self, who: &JoinResponse) {
        self.connect_as(&who.room_id, &who.participant_id, Some(who.role));
    }

    pub fn connect_as(&self, room: &RoomId, person: &ParticipantId, shown: Option<Role>) {
        let mut connected = self.connected.lock().unwrap();
        let people = connected.entry(room.clone()).or_default();
        people.insert(person.clone(), shown);
        // The real one has a room as soon as somebody is there.
        self.rooms.lock().unwrap().entry(room.clone()).or_default();
    }

    pub fn leave(&self, who: &JoinResponse) {
        let mut connected = self.connected.lock().unwrap();
        let people = connected.entry(who.room_id.clone()).or_default();
        people.remove(&who.participant_id);
    }

    pub fn everybody_leaves(&self) {
        self.connected.lock().unwrap().clear();
    }

    /// None if they are not there.
    pub fn shown(&self, who: &JoinResponse) -> Option<Role> {
        let connected = self.connected.lock().unwrap();
        *connected.get(&who.room_id)?.get(&who.participant_id)?
    }

    pub fn is_there(&self, who: &JoinResponse) -> bool {
        let connected = self.connected.lock().unwrap();
        let people = connected.get(&who.room_id);
        people.is_some_and(|people| people.contains_key(&who.participant_id))
    }

    pub fn was_removed(&self, who: &JoinResponse) -> bool {
        self.removed.lock().unwrap().contains(&who.participant_id)
    }

    /// Everything that a stranger could make the media server do.
    pub fn calls(&self) -> usize {
        let told = self.told.lock().unwrap().len();
        told + self.opened.load(SeqCst) + self.removed.lock().unwrap().len()
    }

    async fn answer(&self, room: &RoomId) -> anyhow::Result<()> {
        if self.stuck.lock().unwrap().contains(room) {
            std::future::pending::<()>().await;
        }
        let is_broken = self.broken.lock().unwrap().contains(room);
        anyhow::ensure!(!is_broken && !self.down.load(SeqCst), "down");
        Ok(())
    }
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

    async fn open_room(&self, room: &RoomId) -> anyhow::Result<()> {
        self.answer(room).await?;
        self.opened.fetch_add(1, SeqCst);
        self.rooms.lock().unwrap().entry(room.clone()).or_default();
        Ok(())
    }

    async fn rooms(&self) -> anyhow::Result<Vec<(RoomId, RoomMetadata)>> {
        anyhow::ensure!(!self.down.load(SeqCst), "down");
        let rooms = self.rooms.lock().unwrap().clone();
        Ok(rooms.into_iter().collect())
    }

    async fn set_metadata(&self, room: &RoomId, metadata: &str) -> anyhow::Result<()> {
        self.answer(room).await?;
        let metadata = RoomMetadata::from_json(metadata)?;
        self.told.lock().unwrap().push(metadata.clone());
        self.rooms.lock().unwrap().insert(room.clone(), metadata);
        Ok(())
    }

    async fn occupants(&self, room: &RoomId) -> anyhow::Result<Occupants> {
        self.answer(room).await?;
        let dead = self.video.dead.lock().unwrap();
        let elsewhere = self.video.rooms.lock().unwrap();
        let is_here = |id: &String| elsewhere.get(id).is_none_or(|other| other == room);
        let jobs = self.video.jobs.lock().unwrap();
        let connected = self.connected.lock().unwrap();
        Ok(Occupants {
            people: connected.get(room).cloned().unwrap_or_default(),
            video_jobs: jobs
                .iter()
                .filter(|(id, (status, _))| !status.has_ended() && !dead.contains(*id))
                .filter(|(id, _)| is_here(id))
                .map(|(id, _)| id.clone())
                .collect(),
        })
    }

    async fn set_attributes(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<()> {
        self.answer(room).await?;
        let mut connected = self.connected.lock().unwrap();
        let people = connected.get_mut(room);
        if let Some(shown) = people.and_then(|people| people.get_mut(participant)) {
            *shown = Some(attributes.role);
            let change = (participant.clone(), attributes.role);
            self.labelled.lock().unwrap().push(change);
        }
        Ok(())
    }

    async fn remove(&self, room: &RoomId, participant: &ParticipantId) -> anyhow::Result<()> {
        self.answer(room).await?;
        anyhow::ensure!(!self.fail_remove.load(SeqCst), "not now");
        self.removed.lock().unwrap().push(participant.clone());
        if let Some(people) = self.connected.lock().unwrap().get_mut(room) {
            people.remove(participant);
        }
        Ok(())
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
    /// Whose voices are in the next recordings, each with a real file of its own. Without any there is one file of
    /// somebody whom the server does not know, and it is no WAV.
    pub voices: Mutex<Vec<Voice>>,
}

#[derive(Clone)]
pub struct Voice {
    pub participant_id: ParticipantId,
    pub display_name: String,
    /// At 48 kHz, from the beginning of the recording.
    pub samples: Vec<i16>,
}

impl Voice {
    /// Somebody who is loud for so many seconds.
    pub fn of(person: &InCall, seconds: usize) -> Self {
        Self {
            participant_id: person.participant_id.clone(),
            display_name: "Someone".to_owned(),
            samples: (0..seconds * 48_000)
                .map(|n| (n % 96) as i16 * 200)
                .collect(),
        }
    }

    fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut file = hound::WavWriter::create(path, spec)?;
        for sample in &self.samples {
            file.write_sample(*sample)?;
        }
        Ok(file.finalize()?)
    }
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
        // The recorder keeps its files playable while it runs.
        let dir = &config.output_dir;
        let track = |participant_id: &ParticipantId, display_name: &str, file: &str| AudioTrack {
            participant_id: participant_id.clone(),
            display_name: display_name.to_owned(),
            file: file.to_owned(),
            offset_samples: 0,
            gaps: vec![],
        };
        let voices = self.0.voices.lock().unwrap().clone();
        let mut participants = Vec::new();
        for (number, voice) in voices.iter().enumerate() {
            let file = format!("participant-{}.wav", number + 1);
            voice.save(&dir.join(&file))?;
            participants.push(track(&voice.participant_id, &voice.display_name, &file));
        }
        if voices.is_empty() {
            std::fs::write(dir.join("p1.wav"), b"RIFF-one")?;
            participants.push(track(&ParticipantId("p1".into()), "参加者A", "p1.wav"));
        }
        // Later than the ones before, also after a restart.
        let earlier = std::fs::read_dir(dir.parent().unwrap())?.count() as u64 - 1;
        let longest = voices.iter().map(|voice| voice.samples.len() as u64).max();
        let manifest = RecordingManifest {
            recording_id: config.recording_id,
            room_id: config.room_id,
            started_at: UnixMillis(1_000 + earlier),
            sample_rate: 48_000,
            duration_samples: longest.unwrap_or(AUDIO_SECONDS * 48_000),
            participants,
            mixed_file: "mixed.wav".into(),
            videos: vec![],
        };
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

/// Keeps every mail and sends none.
#[derive(Default)]
pub struct FakeMail {
    pub kept: Mutex<Vec<Mail>>,
    /// What it answers instead of taking a mail. For `check` too if it is `SendFailure::Server`.
    pub fails: Mutex<Option<SendFailure>>,
}

impl FakeMail {
    pub fn count(&self) -> usize {
        self.kept.lock().unwrap().len()
    }

    /// The mails to this address, the oldest first.
    pub fn to(&self, address: &str) -> Vec<Mail> {
        let kept = self.kept.lock().unwrap();
        let mails = kept.iter().filter(|mail| mail.to == address);
        mails.cloned().collect()
    }

    /// Waits until so many have gone to this address, and gives the last of them. No answer waits for its mail.
    pub async fn wait_for(&self, address: &str, number: usize) -> Mail {
        for _ in 0..500 {
            if let Some(mail) = self.to(address).into_iter().nth(number - 1) {
                return mail;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no such mail");
    }

    /// The same for the code in it.
    pub async fn code_for(&self, address: &str, number: usize) -> MailCode {
        let mail = self.wait_for(address, number).await;
        MailCode(code_in(&mail.text).expect("no code in it"))
    }
}

impl Mailer for FakeMail {
    fn send(&self, mail: &Mail) -> BoxFuture<'_, Result<String, SendFailure>> {
        let answer = match self.fails.lock().unwrap().clone() {
            Some(failure) => Err(failure),
            None => {
                self.kept.lock().unwrap().push(mail.clone());
                Ok("taken".to_owned())
            }
        };
        Box::pin(async { answer })
    }

    fn check(&self) -> BoxFuture<'_, Result<(), SendFailure>> {
        let answer = match self.fails.lock().unwrap().clone() {
            Some(failure @ SendFailure::Server(_)) => Err(failure),
            _ => Ok(()),
        };
        Box::pin(async { answer })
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
    /// Nothing comes here if `Config::mail` is None.
    pub mail: Arc<FakeMail>,
    /// The same with `Config::texts` and `Config::summaries`. They are the services that those name, and new ones after
    /// each start. What is set on a page has real clients, see `support::services`.
    pub speech: Arc<FakeSpeech>,
    pub summarizer: Arc<FakeSummarizer>,
    pub dir: Arc<TempDir>,
    pub web_dir: Arc<TempDir>,
    pub database: String,
    /// The same database, for what no route can do.
    pub store: Store,
    pub pool: PgPool,
    config: Config,
    accounts: AtomicUsize,
}

/// A meeting with one of each role in the call. Whoever has its link comes in.
pub struct Room {
    pub id: RoomId,
    pub invite: InviteToken,
    pub host: InCall,
    pub co_host: InCall,
    pub invited: InCall,
    pub guest: InCall,
}

impl Room {
    pub fn path(&self, rest: &str) -> String {
        format!("/api/rooms/{}/{rest}", self.id)
    }

    pub fn everybody(&self) -> [&InCall; 4] {
        [&self.host, &self.co_host, &self.invited, &self.guest]
    }
}

pub async fn server() -> Server {
    server_with(|_| {}).await
}

pub async fn server_with(change: impl FnOnce(&mut Config)) -> Server {
    start(change, new_database().await).await
}

pub async fn start(change: impl FnOnce(&mut Config), database: String) -> Server {
    let folder = || Arc::new(TempDir::new().unwrap());
    let (dir, web_dir) = (folder(), folder());
    let mut config = Config {
        web_origin: "http://web.test".into(),
        livekit_url: "ws://media.test".into(),
        recordings_dir: dir.path().to_owned(),
        web_dir: web_dir.path().to_owned(),
        login_ttl: HOUR,
        session_ttl: HOUR,
        // Only that it is there counts. `FakeMail` stands in for the mail server.
        mail: Some(MailSettings {
            host: "mail.test".into(),
            security: MailSecurity::StartTls,
            port: 587,
            login: None,
            from: "no-reply@example.com".into(),
            from_name: "clowdermeet".into(),
        }),
        texts: None,
        summaries: None,
        keys_secret: dir.path().join("keys.secret"),
        addresses: nowhere(),
        trusted_proxies: TrustedProxies::default(),
        contact: None,
        timing: Timing {
            poll: Duration::from_millis(20),
            empty_grace: GRACE,
            video_finish: VIDEO_FINISH,
            video_absent: VIDEO_ABSENT,
            video_silent: VIDEO_SILENT,
            late_video: LATE_VIDEO,
            file_check: FILE_CHECK,
            roles: ROLES,
            media_patience: Duration::from_millis(500),
            texts: TextTiming {
                again: [Duration::from_millis(10); 4],
                patience: Some(Duration::from_secs(5)),
            },
            ..Timing::default()
        },
    };
    change(&mut config);
    let before = Before::default();
    start_with(config, dir, web_dir, database, before).await
}

/// What outlives a server.
#[derive(Default)]
struct Before {
    video: FakeVideo,
    rooms: HashMap<RoomId, RoomMetadata>,
    connected: Connected,
    accounts: usize,
}

async fn start_with(
    config: Config,
    dir: Arc<TempDir>,
    web_dir: Arc<TempDir>,
    database: String,
    before: Before,
) -> Server {
    let audio = Arc::new(AudioLog::default());
    let video = Arc::new(FakeVideo {
        dir: dir.path().to_owned(),
        ..before.video
    });
    let media = Arc::new(FakeMedia {
        offline: LiveKit::new("ws://127.0.0.1:1", KEY, SECRET),
        video: video.clone(),
        connected: Mutex::new(before.connected),
        down: AtomicBool::new(false),
        broken: Mutex::default(),
        stuck: Mutex::default(),
        told: Mutex::default(),
        rooms: Mutex::new(before.rooms),
        opened: AtomicUsize::new(0),
        labelled: Mutex::default(),
        removed: Mutex::default(),
        fail_remove: AtomicBool::new(false),
    });
    let store = Store::open(&database).await.unwrap();
    let mail = Arc::new(FakeMail::default());
    let has_mail = config.mail.is_some();
    let speech = Arc::new(FakeSpeech::instead_of(config.texts.as_ref()));
    let summary = config
        .texts
        .as_ref()
        .and_then(|texts| texts.summary.as_ref());
    let summary = summary.or(config.summaries.as_ref());
    let summarizer = Arc::new(FakeSummarizer::instead_of(summary));
    let services = Services {
        speech: (config.texts.as_ref()).map(|_| speech.clone() as _),
        summarizer: summary.map(|_| summarizer.clone() as _),
    };
    let app = App::new(
        config.clone(),
        store.clone(),
        media.clone(),
        Arc::new(FakeAudio(audio.clone())),
        video.clone(),
        has_mail.then(|| mail.clone() as Arc<dyn Mailer>),
        services,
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
        mail,
        speech,
        summarizer,
        dir,
        web_dir,
        pool: PgPool::connect(&database).await.unwrap(),
        database,
        store,
        config,
        accounts: AtomicUsize::new(before.accounts),
    }
}

impl Server {
    /// Ends it and starts another one with the same database and folders.
    pub async fn restart(self) -> Self {
        self.restart_with(|_| {}).await
    }

    /// The same after the operator has changed something.
    pub async fn restart_with(mut self, change: impl FnOnce(&mut Config)) -> Self {
        self.shutdown.notify_one();
        (&mut self.ended).await.unwrap();
        change(&mut self.config);
        self.next().await
    }

    /// The same without giving it time to end anything. Its video jobs go on.
    pub async fn crash(self) -> Self {
        self.ended.abort();
        self.next().await
    }

    async fn next(self) -> Self {
        let before = Before {
            video: FakeVideo {
                jobs: Mutex::new(self.video.jobs.lock().unwrap().clone()),
                rooms: Mutex::new(self.video.rooms.lock().unwrap().clone()),
                starts: AtomicUsize::new(self.video.starts.load(SeqCst)),
                ..Default::default()
            },
            rooms: self.media.rooms.lock().unwrap().clone(),
            connected: self.media.connected.lock().unwrap().clone(),
            accounts: self.accounts.load(SeqCst),
        };
        let (dir, web_dir, database) = (self.dir, self.web_dir, self.database);
        start_with(self.config, dir, web_dir, database, before).await
    }

    pub fn request(
        &self,
        method: Method,
        path: &str,
        who: impl Into<Caller>,
    ) -> reqwest::RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.base));
        sent_by(request, &who.into())
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        who: impl Into<Caller>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self.request(method, path, who);
        if let Some(body) = body {
            request = request.json(&body);
        }
        answer_of(request.send().await.unwrap()).await
    }

    /// The answer to a call that has to work.
    pub async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        who: impl Into<Caller>,
        body: Option<Value>,
    ) -> T {
        let (status, value) = self.call(method, path, who, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        serde_json::from_value(value).unwrap()
    }

    /// Changes the database behind the server's back, for instance to make something older.
    pub async fn sql(&self, change: &str) -> u64 {
        let change = sqlx::query(sqlx::AssertSqlSafe(change.to_owned()));
        change.execute(&self.pool).await.unwrap().rows_affected()
    }

    pub async fn count(&self, query: &str) -> i64 {
        let query = sqlx::query_scalar(sqlx::AssertSqlSafe(query.to_owned()));
        query.fetch_one(&self.pool).await.unwrap()
    }

    /// Makes a change at the moment at which `asking` waits for the row of `table` with this id, so after it has
    /// looked at everything for the first time.
    pub async fn overtake<T>(
        &self,
        (table, id): (&str, &str),
        change: &str,
        asking: impl Future<Output = T>,
    ) -> T {
        let mut first = self.pool.begin().await.unwrap();
        let lock = format!("select from {table} where id = '{id}' for no key update");
        let lock = sqlx::query(sqlx::AssertSqlSafe(lock));
        lock.execute(&mut *first).await.unwrap();
        let change = async {
            let waits = "select count(*) from pg_stat_activity
                where datname = current_database() and wait_event_type = 'Lock'";
            self.until("somebody waits", async || self.count(waits).await > 0)
                .await;
            let change = sqlx::query(sqlx::AssertSqlSafe(change.to_owned()));
            change.execute(&mut *first).await.unwrap();
            first.commit().await.unwrap();
        };
        tokio::join!(asking, change).0
    }

    /// A new account, logged in, with an address and a name that nobody else has.
    pub async fn account(&self) -> Somebody {
        let number = self.accounts.fetch_add(1, SeqCst) + 1;
        let (email, name) = (
            format!("sanka{number}@example.com"),
            format!("参加者{number}"),
        );
        let ttl = self.config.login_ttl;
        new_account(&self.pool, &self.store, &email, &name, ttl).await
    }

    /// Another login of an account that has logged in before.
    pub async fn log_in(&self, account: &AccountId) -> Somebody {
        let query = sqlx::query_scalar("select password_hash from accounts where id = $1");
        let hash: String = query.bind(&account.0).fetch_one(&self.pool).await.unwrap();
        let device = device();
        let entered = self
            .store
            .log_in(account, &hash, &device, self.config.login_ttl);
        entered.await.unwrap().unwrap().into()
    }

    /// The same login as if it had been made in a browser, which has it as its cookie.
    pub async fn in_browser(&self, who: Caller) -> Caller {
        if let Some(LoginToken(login)) = &who.login {
            let change = "update logins set kind = 'browser' where token_hash = sha256($1::bytea)";
            let change = sqlx::query(change).bind(login.as_bytes());
            change.execute(&self.pool).await.unwrap();
        }
        who.by_cookie()
    }

    /// A meeting of this account.
    pub async fn create(&self, host: &Somebody, settings: Value) -> Meeting {
        let mut body = json!({
            "title": "Radio", "invited": [], "guest_entry": "open", "recording_access": "hosts",
        });
        for (name, value) in settings.as_object().unwrap() {
            body[name] = value.clone();
        }
        self.ask(Method::POST, "/api/rooms", host, Some(body)).await
    }

    /// Puts an address on the list of invited people. One that is there keeps its mark.
    pub async fn invite(
        &self,
        host: impl Into<Caller>,
        room: &RoomId,
        email: &str,
        co_host: bool,
    ) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{room}/invited");
        let body = json!({"email": email, "co_host": co_host});
        self.call(Method::POST, &path, host, Some(body)).await
    }

    pub async fn try_to_join(
        &self,
        invite: &InviteToken,
        who: impl Into<Caller>,
        request: Option<&RequestToken>,
    ) -> (StatusCode, Value) {
        let path = format!("/api/invites/{}/join", invite.0);
        let body = json!({"display_name": "Someone", "request": request, "names_services": true});
        self.call(Method::POST, &path, who, Some(body)).await
    }

    /// Without connecting to the media room.
    pub async fn join(&self, invite: &InviteToken, who: impl Into<Caller>) -> JoinResponse {
        let (status, value) = self.try_to_join(invite, who, None).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        serde_json::from_value(value).unwrap()
    }

    /// Comes in with the login of this account, or as a guest, and connects.
    pub async fn come_in(&self, invite: &InviteToken, account: Option<&Somebody>) -> InCall {
        let who = account.map(Caller::from).unwrap_or_default();
        let joined = self.join(invite, who).await;
        self.media.connect(&joined);
        InCall {
            account: account.cloned(),
            joined,
        }
    }

    pub async fn rejoin(&self, who: impl Into<Caller>, room: &RoomId) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{room}/rejoin");
        let body = json!({"names_services": true});
        self.call(Method::POST, &path, who, Some(body)).await
    }

    pub async fn room(&self) -> Room {
        let (host, co_host, invited) = tokio::join!(self.account(), self.account(), self.account());
        let list = json!({"invited": [
            {"email": co_host.account.email, "co_host": true},
            {"email": invited.account.email, "co_host": false},
        ]});
        let meeting = self.create(&host, list).await;
        let invite = InviteToken::from_link(&meeting.url).unwrap();
        let come_in = |account| self.come_in(&invite, account);
        Room {
            id: meeting.room_id,
            host: come_in(Some(&host)).await,
            co_host: come_in(Some(&co_host)).await,
            invited: come_in(Some(&invited)).await,
            guest: come_in(None).await,
            invite,
        }
    }

    pub async fn meeting(&self, who: impl Into<Caller>, room: &RoomId) -> Meeting {
        self.ask(Method::GET, &format!("/api/rooms/{room}"), who, None)
            .await
    }

    pub async fn set_guest_entry(&self, room: &Room, guest_entry: &str) {
        let body = json!({ "guest_entry": guest_entry });
        let path = room.path("guest-entry");
        let _: Meeting = self.ask(Method::PUT, &path, &room.host, Some(body)).await;
    }

    /// Asks again and again until it is true.
    pub async fn until(&self, what: &str, is_true: impl AsyncFn() -> bool) {
        for _ in 0..500 {
            if is_true().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never: {what}");
    }

    pub async fn until_shown(&self, who: &JoinResponse, role: Role) {
        let is_shown = async || self.media.shown(who) == Some(role);
        self.until(&format!("shown as {role:?}"), is_shown).await;
    }

    pub async fn until_gone(&self, who: &JoinResponse) {
        self.until("taken out", async || !self.media.is_there(who))
            .await;
    }

    /// Enough rounds that everything has been corrected that would be.
    pub async fn some_rounds(&self) {
        tokio::time::sleep(ROLES * 5).await;
    }

    pub async fn put(&self, who: &InCall, mode: &str) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        let body = json!({ "mode": mode });
        self.call(Method::PUT, &path, who, Some(body)).await
    }

    pub async fn delete(&self, who: &InCall) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recording", who.room_id);
        self.call(Method::DELETE, &path, who, None).await
    }

    pub async fn allow(&self, who: &InCall, access: RecordingAccess) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recording-access", who.room_id);
        let body = json!({ "recording_access": access });
        self.call(Method::PUT, &path, who, Some(body)).await
    }

    pub async fn list(&self, who: &InCall) -> (StatusCode, Value) {
        let path = format!("/api/rooms/{}/recordings", who.room_id);
        self.call(Method::GET, &path, who, None).await
    }

    pub async fn recordings(&self, who: &InCall) -> Vec<RecordingSummary> {
        let (status, value) = self.list(who).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        serde_json::from_value::<RecordingList>(value)
            .unwrap()
            .recordings
    }

    /// The same once no video is being finished any more.
    pub async fn finished_recordings(&self, who: &InCall) -> Vec<RecordingSummary> {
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

    /// Records these people, one after the other in the list, and returns the recording once it is over.
    pub async fn record_voices(&self, room: &Room, voices: &[&InCall]) -> RecordingId {
        let voices = voices.iter().map(|person| Voice::of(person, 2));
        *self.audio.voices.lock().unwrap() = voices.collect();
        assert_eq!(self.put(&room.host, "audio").await.0, StatusCode::OK);
        assert_eq!(self.delete(&room.host).await.0, StatusCode::OK);
        self.recordings(&room.host).await.pop().unwrap().id
    }

    /// The state as somebody who joins now gets it.
    pub async fn state(&self, room: &Room) -> RecordingState {
        self.join(&room.invite, ()).await.recording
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

/// Both together, in 40 rounds. In the earlier ones the first begins later and in the later ones the second, so
/// that each of them wins now and then, however busy the computer is.
pub async fn at_the_same_moment<A, B>(
    round: u64,
    first: impl Future<Output = A>,
    second: impl Future<Output = B>,
) -> (A, B) {
    let after = |steps| tokio::time::sleep(Duration::from_micros(500 * steps));
    tokio::join!(
        async {
            after(20_u64.saturating_sub(round)).await;
            first.await
        },
        async {
            after(round.saturating_sub(20)).await;
            second.await
        },
    )
}

pub async fn answer_of(response: reqwest::Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = response.bytes().await.unwrap();
    let value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, value)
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
