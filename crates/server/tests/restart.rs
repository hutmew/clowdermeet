//! The real program on a real media stack, killed and started again. Takes about eight minutes:
//! `scripts/with-stack.sh cargo test -p clowdermeet-server --test restart -- --ignored --nocapture`
//!
//! Transcripts need no media stack, because their recording is there already. They run with all other tests.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant, SystemTime};

use clowdermeet_protocol::*;
use livekit::prelude::ConnectionState;
use reqwest::{Method, StatusCode};
use serde_json::json;
use tempfile::TempDir;
use tokio::process::{Child, Command};

mod support;
use support::clicks::{fits, sound};
use support::live::sound::{random, read_wav};
use support::live::{Api, Client, InCall, account, running_egress, var, video_running};
use support::program::{InItsPlace, program_in};
use support::services::{Misbehaviour, PretendServices, VOICES, Wanted};
use support::{fakes, texts};

/// The stack has one address for the server.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const INTERRUPTED: RecordingState = RecordingState::Failed {
    reason: FailureReason::Interrupted,
};

async fn seconds(count: f64) {
    tokio::time::sleep(Duration::from_secs_f64(count)).await;
}

struct Program {
    child: Child,
    api: Api,
    /// Its .env is empty, so that it only has what the stack says.
    folder: TempDir,
}

/// Starts the program with some other variables, and writes what it says into `folder`.
fn spawn(folder: &Path, changes: &[(&str, &str)]) -> Child {
    let log = File::create(folder.join("log")).unwrap();
    program_in(folder)
        .envs(changes.iter().copied())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .env("RUST_LOG", "info,libwebrtc=error")
        .spawn()
        .unwrap()
}

impl Program {
    async fn start() -> Self {
        Self::try_start().await.unwrap()
    }

    /// Returns what it said if it ends at once.
    async fn try_start() -> Result<Self, String> {
        let folder = tempfile::tempdir().unwrap();
        let mut child = spawn(folder.path(), &[]);
        let base = format!("http://{}", var("SERVER_ADDR"));
        while child.try_wait().unwrap().is_none() {
            if reqwest::get(format!("{base}/api/invites/none"))
                .await
                .is_ok()
            {
                let api = Api::new(base);
                return Ok(Self { child, api, folder });
            }
            seconds(0.02).await;
        }
        Err(fs::read_to_string(folder.path().join("log")).unwrap())
    }

    /// kill -9.
    async fn kill(mut self) {
        self.child.kill().await.unwrap();
    }

    /// As every service manager does it.
    async fn end(mut self) -> ExitStatus {
        let id = self.child.id().unwrap().to_string();
        let asked = Command::new("/bin/kill").args(["-TERM", &id]).status();
        assert!(asked.await.unwrap().success());
        let ended = tokio::time::timeout(Duration::from_secs(60), self.child.wait());
        ended.await.expect("it does not end").unwrap()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let log = fs::read_to_string(self.folder.path().join("log"));
            println!("{}", log.unwrap_or_default());
        }
    }
}

struct Meeting {
    invite: InviteToken,
    host: InCall,
    guest: InCall,
    host_client: Client,
    guest_client: Client,
}

impl Meeting {
    async fn begin(api: &Api) -> Self {
        static MEETINGS: AtomicUsize = AtomicUsize::new(1);
        // The same database as the program's, where all meetings of these tests are.
        let name = format!("参加者A {}", MEETINGS.fetch_add(1, SeqCst));
        let host = account(&var("DATABASE_URL"), &name).await;
        let (_, invite) = api.create(&host, RecordingAccess::Everyone, &[]).await;
        let host = api.join(&invite, "参加者A", Some(&host)).await;
        let guest = api.join(&invite, "参加者B", None).await;
        let [host_client, guest_client] = come_in(&host, &guest).await;
        Self {
            invite,
            host,
            guest,
            host_client,
            guest_client,
        }
    }

    /// Everybody sees that there is a video, and it runs for some time.
    async fn record_video(&mut self, api: &Api, length: f64) {
        api.record(&self.host, "video").await;
        self.host_client.told(video_running).await;
        self.guest_client.told(video_running).await;
        seconds(length).await;
    }

    async fn both_are_told(&mut self, wanted: &RecordingState) {
        self.host_client.told(|state| state == wanted).await;
        self.guest_client.told(|state| state == wanted).await;
    }

    /// Records again, to the end.
    async fn can_record_again(&mut self, api: &Api, mode: &str) {
        let before = api.recordings(&self.host).await.len();
        match mode {
            "video" => self.record_video(api, 4.0).await,
            mode => {
                api.record(&self.host, mode).await;
                seconds(3.0).await;
            }
        }
        assert_eq!(api.stop(&self.host).await, RecordingState::Idle);
        self.both_are_told(&RecordingState::Idle).await;
        let listed = api.finished_recordings(&self.host).await;
        assert_eq!(listed.len(), before + 1);
        let last = listed.last().unwrap();
        assert!(!last.interrupted);
        check(last);
    }

    async fn leave(self) {
        self.host_client.leave().await;
        self.guest_client.leave().await;
    }
}

async fn come_in(host: &JoinResponse, guest: &JoinResponse) -> [Client; 2] {
    let zero = Instant::now();
    let host = Client::connect(host, zero, |t| sound(false, 0, t), 60).await;
    let guest = Client::connect(guest, zero, |t| sound(false, 1, t), 200).await;
    [host, guest]
}

fn folder_of(recording: &RecordingSummary) -> PathBuf {
    Path::new(&var("RECORDINGS_DIR")).join(&recording.id.0)
}

/// Everything in the list can be played, and all of it fits together. Returns how many seconds it has.
fn check(recording: &RecordingSummary) -> f64 {
    let folder = folder_of(recording);
    let manifest = fs::read(folder.join("manifest.json")).unwrap();
    let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
    let mut listed: Vec<&str> = Vec::new();
    for file in &recording.files {
        let size = fs::metadata(folder.join(&file.name)).unwrap().len();
        assert_eq!(size, file.size_bytes, "{}", file.name);
        listed.push(&file.name);
    }
    let tracks = manifest.participants.iter().map(|track| &*track.file);
    for file in tracks.chain([&*manifest.mixed_file]) {
        assert!(listed.contains(&file));
        let samples = read_wav(&folder.join(file)).len() as u64;
        assert_eq!(samples, manifest.duration_samples, "{file}");
    }
    for video in &manifest.videos {
        assert!(listed.contains(&&*video.file));
        assert!(fits(&folder, &manifest, video), "{}", video.file);
    }
    // Nothing is left behind that takes space or that nobody knows of.
    for entry in fs::read_dir(&folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(listed.contains(&&*name), "{name} is left");
    }
    let length = manifest.duration_samples as f64 / f64::from(manifest.sample_rate);
    let named = (recording.ended_at.0 - recording.started_at.0) as f64 / 1000.0;
    println!(
        "  {:?}, {length:.2} s, interrupted: {}, {listed:?}",
        recording.video, recording.interrupted
    );
    if recording.interrupted {
        assert!((length - named).abs() < 1.0, "{named} s");
    }
    length
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_normal_restart_disturbs_nobody() {
    let _alone = ALONE.lock().await;
    let server = Program::start().await;
    let mut meeting = Meeting::begin(&server.api).await;
    meeting.can_record_again(&server.api, "audio").await;
    let first = server.api.recordings(&meeting.host).await;

    // It ends in the middle of the next recording.
    meeting.record_video(&server.api, 8.0).await;
    let asked = Instant::now();
    assert!(server.end().await.success());
    println!("ended after {:?}", asked.elapsed());
    meeting.both_are_told(&INTERRUPTED).await;
    seconds(3.0).await;

    let server = Program::start().await;
    let api = &server.api;
    let listed = api.recordings(&meeting.guest).await;
    assert_eq!(listed[..1], first);
    let [_, second] = &listed[..] else {
        panic!("{listed:?}")
    };
    assert!(second.interrupted);
    assert_eq!(second.video, RecordedVideo::Complete);
    assert!(check(second) > 8.0);

    // Nobody had to do anything, and all that they had goes on working.
    for client in [&meeting.host_client, &meeting.guest_client] {
        assert_eq!(client.room.connection_state(), ConnectionState::Connected);
        assert_eq!(client.room.remote_participants().len(), 1);
    }
    let back = api.rejoin(&meeting.guest).await;
    assert_eq!(back.participant_id, meeting.guest.participant_id);
    let late = api.join(&meeting.invite, "参加者C", None).await;
    assert_eq!(late.recording, INTERRUPTED);
    meeting.both_are_told(&INTERRUPTED).await;
    // The message can be put away.
    assert_eq!(api.stop(&meeting.host).await, RecordingState::Idle);
    meeting.both_are_told(&RecordingState::Idle).await;
    meeting.can_record_again(api, "video").await;
    assert!(server.end().await.success());

    // Without a recording nobody notices anything.
    let server = Program::start().await;
    assert_eq!(server.api.recordings(&meeting.host).await.len(), 3);
    meeting.can_record_again(&server.api, "audio").await;
    meeting.leave().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn whoever_is_recorded_when_the_server_is_killed_hears_of_it() {
    let _alone = ALONE.lock().await;
    let server = Program::start().await;
    let mut meeting = Meeting::begin(&server.api).await;
    meeting.record_video(&server.api, 8.0).await;
    let killed = UnixMillis::from(SystemTime::now());
    server.kill().await;
    // Egress knows nothing of this and goes on.
    seconds(6.0).await;
    assert_eq!(running_egress(&meeting.host.room_id).await.len(), 1);

    let started = Instant::now();
    let server = Program::start().await;
    meeting.both_are_told(&INTERRUPTED).await;
    println!("told {:?} after the start", started.elapsed());
    let running = running_egress(&meeting.host.room_id).await;
    assert!(running.is_empty(), "{running:?}");
    let listed = server.api.finished_recordings(&meeting.host).await;
    let [recording] = &listed[..] else {
        panic!("{listed:?}")
    };
    assert!(recording.interrupted);
    assert_eq!(recording.video, RecordedVideo::Complete);
    // The recorder waits two seconds for sound that comes late, and has not written that yet.
    let recorded = (killed.0 - recording.started_at.0) as f64 / 1000.0;
    let lost = recorded - check(recording);
    println!("  {lost:.2} s of sound are lost");
    assert!((0.0..3.0).contains(&lost));
    meeting.can_record_again(&server.api, "video").await;
    meeting.leave().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_meeting_that_ends_without_the_server_is_in_the_list() {
    let _alone = ALONE.lock().await;
    let server = Program::start().await;
    let mut meeting = Meeting::begin(&server.api).await;
    meeting.record_video(&server.api, 8.0).await;
    server.kill().await;
    let host = meeting.host.clone();
    meeting.leave().await;
    // Nobody is there to stop it. The media server closes the room when it has been empty for a minute, and
    // the recorder of the killed server counts as somebody for another twenty seconds.
    let left = Instant::now();
    while !running_egress(&host.room_id).await.is_empty() {
        assert!(left.elapsed().as_secs() < 120);
        seconds(0.5).await;
    }
    println!(
        "the video ended {:?} after everybody had left",
        left.elapsed()
    );

    let server = Program::start().await;
    // It is in the list as soon as its audio is ready.
    while server.api.recordings(&host).await.is_empty() {
        assert!(left.elapsed().as_secs() < 150);
        seconds(0.1).await;
    }
    let listed = server.api.finished_recordings(&host).await;
    let [recording] = &listed[..] else {
        panic!("{listed:?}")
    };
    assert!(recording.interrupted);
    assert_eq!(recording.video, RecordedVideo::Complete);
    check(recording);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn it_can_be_killed_at_any_moment() {
    const KILLS: u64 = 12;
    let _alone = ALONE.lock().await;
    let mut server = Program::start().await;
    let mut meeting = Meeting::begin(&server.api).await;
    for n in 0..KILLS {
        // Somewhere between pressing the button and having the finished video.
        let moment = 8.0 * (n as f64 + random(n)) / KILLS as f64;
        println!("killed after {moment:.2} s");
        let press = async {
            server.api.record(&meeting.host, "video").await;
            seconds(5.0).await;
            server.api.stop(&meeting.host).await;
            seconds(60.0).await;
        };
        tokio::select! {
            () = press => {}
            () = seconds(moment) => {}
        }
        server.kill().await;
        seconds(2.0 * random(n + KILLS)).await;
        server = Program::start().await;
        // While it takes up what is left.
        if n % 2 == 1 {
            seconds(random(n + 2 * KILLS)).await;
            server.kill().await;
            server = Program::start().await;
        }

        // What was told before the start may still be there.
        let asked = Instant::now();
        let mut quiet = Instant::now();
        while quiet.elapsed().as_secs() < 5 {
            let state = server.api.join(&meeting.invite, "参加者C", None).await;
            let jobs = running_egress(&meeting.host.room_id).await;
            let told = RoomMetadata::from_json(&meeting.guest_client.room.metadata()).unwrap();
            if state.recording.is_active() || told.recording.is_active() || !jobs.is_empty() {
                quiet = Instant::now();
            }
            assert!(
                asked.elapsed().as_secs() < 60,
                "{state:?} {told:?} {jobs:?}"
            );
            seconds(0.1).await;
        }
        let listed = server.api.finished_recordings(&meeting.host).await;
        println!("  {} in the list", listed.len());
        if let Some(last) = listed.last() {
            check(last);
        }
    }
    meeting.can_record_again(&server.api, "video").await;
    for recording in server.api.finished_recordings(&meeting.host).await {
        check(&recording);
    }
    meeting.leave().await;
}

/// The containers of our own copy of the stack, or only that of one service.
async fn containers(service: Option<&str>) -> Vec<String> {
    let docker = async |arguments: &[&str]| {
        let output = Command::new("docker").args(arguments).output().await;
        String::from_utf8(output.unwrap().stdout).unwrap()
    };
    let project = "com.docker.compose.project";
    let url = var("LIVEKIT_URL");
    let port = url.rsplit(':').next().unwrap();
    let publishes = format!("publish={port}");
    let format = format!("{{{{.Label \"{project}\"}}}}");
    let name = docker(&["ps", "--filter", &publishes, "--format", &format]).await;
    let name = name.trim();
    assert!(name.starts_with("clowdermeet-e2e-"), "{name:?} is not ours");
    let ours = format!("label={project}={name}");
    let mut arguments = vec!["ps", "--all", "--quiet", "--filter", &ours];
    let service = service.map(|service| format!("label=com.docker.compose.service={service}"));
    if let Some(service) = &service {
        arguments.extend(["--filter", service]);
    }
    let ids = docker(&arguments).await;
    ids.lines().map(str::to_owned).collect()
}

async fn docker(command: &str, containers: &[String]) {
    let mut docker = Command::new("docker");
    let output = docker.arg(command).args(containers).output().await.unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// What a power failure may leave of the end of a file.
#[derive(Clone, Copy, Debug)]
enum Damage {
    CutOff,
    Zeros,
}

/// Takes the last bytes from a file.
fn damage(path: &Path, bytes: u64, damage: Damage) {
    let file = File::options().write(true).open(path).unwrap();
    let length = file.metadata().unwrap().len();
    file.set_len(length.saturating_sub(bytes)).unwrap();
    if let Damage::Zeros = damage {
        file.set_len(length).unwrap();
    }
}

/// Egress could not finish the video, but there are its pieces.
fn is_rescued(recording: &RecordingSummary) {
    assert!(recording.interrupted);
    assert_eq!(recording.video, RecordedVideo::Lost);
    let is_video = |file: &RecordingFile| file.kind == RecordingFileKind::CompositeVideo;
    assert!(recording.files.iter().any(is_video));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn the_video_recorder_may_die_with_the_server() {
    let _alone = ALONE.lock().await;
    let egress = containers(Some("egress")).await;
    let server = Program::start().await;
    let mut meeting = Meeting::begin(&server.api).await;
    meeting.record_video(&server.api, 13.0).await;
    server.kill().await;
    docker("kill", &egress).await;
    docker("start", &egress).await;

    // The media server goes on saying that the video is being recorded.
    let server = Program::start().await;
    meeting.both_are_told(&INTERRUPTED).await;
    let recording = &server.api.finished_recordings(&meeting.host).await[0];
    check(recording);
    is_rescued(recording);
    // Egress takes a while to be ready.
    seconds(10.0).await;
    meeting.can_record_again(&server.api, "video").await;
    meeting.leave().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_power_failure_costs_only_the_last_seconds() {
    let _alone = ALONE.lock().await;
    let containers = containers(None).await;
    for (kind, manifest_is_there) in [(Damage::CutOff, true), (Damage::Zeros, false)] {
        println!("{kind:?}, manifest: {manifest_is_there}");
        let server = Program::start().await;
        let mut meeting = Meeting::begin(&server.api).await;
        // Longer than two pieces of the video.
        meeting.record_video(&server.api, 13.0).await;
        server.kill().await;
        docker("kill", &containers).await;

        let recordings = fs::read_dir(var("RECORDINGS_DIR")).unwrap();
        let folders = recordings.map(|entry| entry.unwrap().path());
        let folder = folders
            .max_by_key(|folder| fs::metadata(folder).unwrap().modified().unwrap())
            .unwrap();
        // Up to a second of sound, not the same everywhere, and half a sample.
        damage(&folder.join("mixed.wav"), 96_000, kind);
        damage(&folder.join("participant-1.wav"), 33_333, kind);
        let mut pieces: Vec<_> = fs::read_dir(folder.join("video.mp4.pieces"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "ts"))
            .collect();
        pieces.sort();
        println!("  {} pieces", pieces.len());
        damage(pieces.last().unwrap(), 1_000, kind);
        if !manifest_is_there {
            damage(&folder.join("manifest.json"), 100, kind);
        }

        docker("start", &containers).await;
        let asked = Instant::now();
        // As a service manager does it: the database is not there at once.
        let server = loop {
            match Program::try_start().await {
                Ok(server) => break server,
                Err(log) => assert!(asked.elapsed().as_secs() < 60, "{log}"),
            }
        };
        println!("  up after {:?}", asked.elapsed());
        let api = &server.api;

        // The clients come back by themselves, into a room that the media server had to make again.
        meeting.both_are_told(&INTERRUPTED).await;
        let listed = api.finished_recordings(&meeting.host).await;
        let [recording] = &listed[..] else {
            panic!("{listed:?}")
        };
        assert!(check(recording) > 12.0);
        is_rescued(recording);
        meeting.can_record_again(api, "video").await;
        meeting.leave().await;
        assert!(server.end().await.success());
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_finishing_that_was_interrupted_is_done_again() {
    /// The moments at which the server is killed.
    #[derive(Debug)]
    enum Moment {
        TheAudioIsFinished,
        TheVideoIsBeingWritten,
    }

    let _alone = ALONE.lock().await;
    let mut server = Program::start().await;
    let mut meeting = Meeting::begin(&server.api).await;
    for moment in [Moment::TheAudioIsFinished, Moment::TheVideoIsBeingWritten] {
        println!("{moment:?}");
        meeting.record_video(&server.api, 10.0).await;
        let before = server.api.recordings(&meeting.host).await;
        let reached = async || match moment {
            Moment::TheAudioIsFinished => {
                server.api.recordings(&meeting.host).await.len() > before.len()
            }
            Moment::TheVideoIsBeingWritten => {
                let mut folders = fs::read_dir(var("RECORDINGS_DIR")).unwrap();
                folders.any(|folder| folder.unwrap().path().join("video.mp4.finished").exists())
            }
        };
        let wait = async {
            while !reached().await {
                tokio::task::yield_now().await;
            }
        };
        let stop = async {
            server.api.stop(&meeting.host).await;
            seconds(30.0).await;
        };
        tokio::select! {
            () = wait => {}
            () = stop => panic!("it was too fast"),
        }
        server.kill().await;
        server = Program::start().await;
        meeting.both_are_told(&RecordingState::Idle).await;
        let listed = server.api.finished_recordings(&meeting.host).await;
        assert_eq!(listed[..before.len()], before);
        let [recording] = &listed[before.len()..] else {
            panic!("{listed:?}")
        };
        // Somebody had pressed stop.
        assert!(!recording.interrupted);
        assert_eq!(recording.video, RecordedVideo::Complete);
        check(recording);
    }
    meeting.can_record_again(&server.api, "audio").await;
    meeting.leave().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_second_server_leaves_a_running_recording_alone() {
    let _alone = ALONE.lock().await;
    let server = Program::start().await;
    let mut meeting = Meeting::begin(&server.api).await;
    meeting.record_video(&server.api, 3.0).await;
    let state = RoomMetadata::from_json(&meeting.guest_client.room.metadata()).unwrap();

    let elsewhere = tempfile::tempdir().unwrap();
    let elsewhere = elsewhere.path().to_str().unwrap();
    // Every PostgreSQL has this one.
    let database = var("DATABASE_URL");
    let other_database = format!("{}/postgres", database.rsplit_once('/').unwrap().0);
    for changes in [
        // Started twice by mistake.
        &[][..],
        &[("SERVER_ADDR", "127.0.0.1:0")],
        // Only the folder is the same, and only the database.
        &[
            ("SERVER_ADDR", "127.0.0.1:0"),
            ("DATABASE_URL", &other_database),
        ],
        &[
            ("SERVER_ADDR", "127.0.0.1:0"),
            ("RECORDINGS_DIR", elsewhere),
        ],
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut second = spawn(folder.path(), changes);
        let ended = tokio::time::timeout(Duration::from_secs(20), second.wait()).await;
        let log = fs::read_to_string(folder.path().join("log")).unwrap();
        assert_eq!(ended.expect("it runs").unwrap().code(), Some(1), "{log}");
        assert!(
            log.contains("another clowdermeet-server is running"),
            "{log}"
        );
    }

    seconds(2.0).await;
    let told = RoomMetadata::from_json(&meeting.guest_client.room.metadata()).unwrap();
    assert_eq!(told, state);
    assert_eq!(server.api.stop(&meeting.host).await, RecordingState::Idle);
    let recording = server
        .api
        .finished_recordings(&meeting.host)
        .await
        .remove(0);
    assert_eq!(recording.video, RecordedVideo::Complete);
    assert!(!recording.interrupted);
    assert!(check(&recording) > 18.0);
    meeting.leave().await;
}

/// Nobody asks for anything after the server was killed, and nobody who reads sees that it was.
#[tokio::test]
async fn transcripts_go_on_where_the_server_was_killed() {
    const PEOPLE: usize = 10;
    /// As many parcels as the service takes at the same moment.
    const AT_ONCE: usize = 4;
    const WRITTEN: usize = 3;

    let services = PretendServices::start().await;
    let of_today = Some(texts::text_settings("elevenlabs", true));
    let mut server = fakes::server_with(|config| config.texts = of_today).await;
    let room = server.room().await;
    let voices = (0..PEOPLE).map(|number| fakes::Voice {
        participant_id: ParticipantId(format!("p{number}")),
        display_name: "参加者A".into(),
        // One after the other, each for a second.
        samples: VOICES[number % VOICES.len()]
            .speaks(12., &[(number as f64 + 1., number as f64 + 2.)]),
    });
    *server.audio.voices.lock().unwrap() = voices.collect();
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let id = server.recordings(&room.host).await.pop().unwrap().id;
    let shown: RecordingList =
        (server.ask(Method::GET, &room.path("recordings"), &room.host, None)).await;
    let path = |rest: &str| room.path(&format!("recordings/{id}/{rest}"));

    let sent = |wanted| {
        let asked = services.asked();
        for one in &asked {
            assert_eq!(one.complaint, None);
        }
        asked.iter().filter(|one| one.wanted == wanted).count()
    };
    let is_line_of_its_speaker = |line: &TranscriptLine| {
        let number: usize = line.participant_id.0[1..].parse().unwrap();
        let begins = (number as u64 + 1) * 1_000;
        assert_eq!(line.text, VOICES[number % VOICES.len()].sentence(1));
        assert!(
            (begins - 500..begins + 500).contains(&line.start_ms),
            "{line:?}"
        );
        number
    };

    let mut running = InItsPlace::of(&mut server, &services, &[]).await;
    let mut before: Option<(Vec<TranscriptLine>, Option<Summary>)> = None;
    for round in 1..=2 {
        let first = (0..WRITTEN).map(|_| Misbehaviour::Late(Duration::ZERO));
        let then = (0..AT_ONCE).map(|_| Misbehaviour::Silence);
        services.misbehave_at(Wanted::Transcript, first.chain(then));
        services.misbehave_at(Wanted::Summary, [Misbehaviour::Silence]);
        let order = json!({
            "terms": [], "summary": true, "replace": round == 2, "shown": shown.text_services,
        });
        let address = path("transcript");
        let ordered = server.call(Method::POST, &address, &room.host, Some(order));
        let ordered = ordered.await;
        assert_eq!(ordered.0, StatusCode::ACCEPTED, "{}", ordered.1);
        let parcels = async |state: &str| {
            let of_new =
                "transcript_id = (select id from transcripts order by asked_at desc limit 1)";
            let count = format!(
                "select count(*) from transcript_parcels where state = '{state}' and {of_new}"
            );
            server.count(&count).await as usize
        };
        let sent_before = (round - 1) * (PEOPLE + AT_ONCE);
        let is_in_the_middle = async || {
            parcels("written").await == WRITTEN
                && sent(Wanted::Transcript) == sent_before + WRITTEN + AT_ONCE
        };
        server.until("it is in the middle", is_in_the_middle).await;
        running.kill().await;

        // Late enough that the old one can be read in the meantime.
        let rest = (0..PEOPLE - WRITTEN).map(|_| Misbehaviour::Late(Duration::from_millis(300)));
        services.misbehave_at(Wanted::Transcript, rest);
        running = InItsPlace::of(&mut server, &services, &[]).await;
        if let Some(before) = &before {
            let read: Transcript = server
                .ask(Method::GET, &path("transcript"), &room.host, None)
                .await;
            assert_eq!((&read.lines, &read.summary), (&before.0, &before.1));
            let TranscriptState::Complete { making, .. } = read.recording.texts.transcript else {
                panic!("{:?}", read.recording.texts);
            };
            let Some(Making {
                whole: true,
                state: MakingState::Working { percent },
            }) = making
            else {
                panic!("{making:?}");
            };
            assert!(percent >= 30, "{percent}");
        }
        let parcels = "select count(*) from transcript_parcels where state <> 'written'";
        server
            .until("all are written", async || server.count(parcels).await == 0)
            .await;
        // Those that were under way are paid twice, and no other one.
        assert_eq!(sent(Wanted::Transcript), sent_before + PEOPLE + AT_ONCE);

        // The same in the middle of its summary.
        server
            .until("the summary is under way", async || {
                sent(Wanted::Summary) == 2 * round - 1
            })
            .await;
        running.kill().await;
        running = InItsPlace::of(&mut server, &services, &[]).await;
        let summaries = "select count(*) from summaries where state = 'done' and tries = 2";
        server
            .until("there is a summary", async || {
                server.count(summaries).await == 1
            })
            .await;
        assert_eq!(sent(Wanted::Summary), 2 * round);

        let read: Transcript = server
            .ask(Method::GET, &path("transcript"), &room.host, None)
            .await;
        let lines: Vec<usize> = read.lines.iter().map(is_line_of_its_speaker).collect();
        assert_eq!(
            lines,
            (0..PEOPLE).collect::<Vec<_>>(),
            "each once, and in order"
        );
        assert!(!read.lines.iter().any(|line| line.corrected));
        assert_eq!(server.count("select count(*) from transcripts").await, 1);
        let line = &read.lines[0];
        let line = json!({"lines": [{"id": line.id, "was": line.text, "text": "直した"}]});
        let path = path("transcript/lines");
        let corrected = server
            .call(Method::PUT, &path, &room.host, Some(line))
            .await;
        assert_eq!(corrected.0, StatusCode::OK, "{}", corrected.1);
        let path = room.path(&format!("recordings/{id}/transcript"));
        let read: Transcript = server.ask(Method::GET, &path, &room.host, None).await;
        assert_eq!(read.lines[0].text, "直した");
        before = Some((read.lines, read.summary));
    }
    server
        .until("the service keeps nothing", async || {
            services.kept().is_empty()
        })
        .await;
    running.kill().await;
}
