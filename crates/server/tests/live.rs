//! The whole server against a real media stack, with the real recorder and synthetic media:
//! `scripts/with-stack.sh cargo test -p clowdermeet-server --test live -- --ignored --nocapture`

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use clowdermeet_protocol::*;
use clowdermeet_server::media::backends::{BadWebhook, MediaServer, Occupants, RoomEvent as Hint};
use clowdermeet_server::media::livekit::LiveKit;
use livekit::participant::ParticipantTrackPermission;
use livekit::prelude::{ConnectionState, DisconnectReason};
use livekit::{Room, RoomOptions, SimulateScenario};
use livekit_api::services::room::RoomClient;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

mod support;
use support::live::sound::{hears, level, read_wav, tone};
use support::live::{Client, InCall, Server, Somebody, Stack, running_egress, var, video_running};
use support::people::Caller;

/// The real media server, noting what arrives from it.
struct Watched {
    livekit: Arc<LiveKit>,
    webhooks: Mutex<Vec<Result<String, ()>>>,
    /// How often the page of a video job has asked for the time.
    clock: AtomicUsize,
}

#[async_trait]
impl MediaServer for Watched {
    fn join_token(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        name: &str,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<LivekitToken> {
        self.livekit.join_token(room, participant, name, attributes)
    }

    fn recorder_token(&self, room: &RoomId, identity: &str) -> anyhow::Result<LivekitToken> {
        self.livekit.recorder_token(room, identity)
    }

    async fn open_room(&self, room: &RoomId) -> anyhow::Result<()> {
        self.livekit.open_room(room).await
    }

    async fn rooms(&self) -> anyhow::Result<Vec<(RoomId, RoomMetadata)>> {
        self.livekit.rooms().await
    }

    async fn set_metadata(&self, room: &RoomId, metadata: &str) -> anyhow::Result<()> {
        self.livekit.set_metadata(room, metadata).await
    }

    async fn occupants(&self, room: &RoomId) -> anyhow::Result<Occupants> {
        self.livekit.occupants(room).await
    }

    async fn set_attributes(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<()> {
        (self.livekit.set_attributes(room, participant, attributes)).await
    }

    async fn remove(&self, room: &RoomId, participant: &ParticipantId) -> anyhow::Result<()> {
        self.livekit.remove(room, participant).await
    }

    fn video_job(&self, token: &LivekitToken) -> Option<(RoomId, String)> {
        let job = self.livekit.video_job(token);
        self.clock.fetch_add(usize::from(job.is_some()), SeqCst);
        job
    }

    fn read_webhook(&self, body: &str, authorization: &str) -> Result<Option<Hint>, BadWebhook> {
        let event = serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|value| value["event"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let read = self.livekit.read_webhook(body, authorization);
        let entry = read.as_ref().map(|_| event).map_err(|_| ());
        self.webhooks.lock().unwrap().push(entry);
        read
    }
}

fn mode_of(state: &RecordingState) -> Option<RecordingMode> {
    match state {
        RecordingState::Recording { mode, .. } => Some(*mode),
        _ => None,
    }
}

/// Seconds of an MP4, from its movie header.
fn mp4_seconds(bytes: &[u8]) -> f64 {
    let header = bytes.windows(4).position(|w| w == b"mvhd").unwrap() + 4;
    let number = |at: usize, length: usize| {
        bytes[header + at..header + at + length]
            .iter()
            .fold(0u64, |n, &byte| n << 8 | u64::from(byte))
    };
    let (timescale, duration) = match bytes[header] {
        0 => (number(12, 4), number(16, 4)),
        _ => (number(20, 4), number(24, 8)),
    };
    duration as f64 / timescale as f64
}

/// The loudest sample of a 16 bit WAV file, skipping its header.
fn peak(wav: &[u8]) -> u16 {
    let (samples, _) = wav[44..].as_chunks::<2>();
    samples
        .iter()
        .map(|&sample| i16::from_le_bytes(sample).unsigned_abs())
        .max()
        .unwrap_or(0)
}

/// A new meeting with somebody who comes in as its host and somebody who does with the link alone.
async fn host_and_guest(server: &Server, access: RecordingAccess) -> (InCall, InCall, InviteToken) {
    let account = server.account("参加者A").await;
    let (_, invite) = server.create(&account, access, &[]).await;
    let host = server.join(&invite, "参加者A", Some(&account)).await;
    let guest = server.join(&invite, "参加者B", None).await;
    (host, guest, invite)
}

fn now_ms() -> u64 {
    UnixMillis::from(std::time::SystemTime::now()).0
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn nobody_can_hide_from_the_recording() {
    let stack = Stack::new().await;
    // LiveKit does not find this address with its webhooks. The server looks for itself then.
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let (host, guest, _) = host_and_guest(&server, RecordingAccess::Hosts).await;
    let zero = Instant::now();
    let host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    let guest_client = Client::connect(&guest, zero, tone(1000.0), 200).await;

    // What the guest's own client can ask for: only the host may hear them.
    let only_the_host = ParticipantTrackPermission {
        participant_identity: host.participant_id.0.clone().into(),
        allow_all: true,
        allowed_track_sids: Vec::new(),
    };
    let me = guest_client.room.local_participant();
    me.set_track_subscription_permissions(false, vec![only_the_host])
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;

    server.record(&host, "audio").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(server.stop(&host).await, RecordingState::Idle);
    let recording = server.recordings(&host).await.remove(0);
    let folder = stack.recordings_dir.join(&recording.id.0);
    let of_guest = recording.files.iter().find(|file| {
        matches!(&file.kind, RecordingFileKind::ParticipantAudio { participant_id, .. }
            if *participant_id == guest.participant_id)
    });
    let of_guest = of_guest.expect("the guest has a file");
    assert!(hears(
        &read_wav(&folder.join(&of_guest.name)),
        1000.0,
        2.0..4.0
    ));
    assert!(hears(
        &read_wav(&folder.join("mixed.wav")),
        1000.0,
        2.0..4.0
    ));

    host_client.leave().await;
    guest_client.leave().await;
    std::fs::remove_dir_all(folder).unwrap();
}

/// Everybody says one word as soon as they see that the recording runs.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn the_first_word_after_the_red_sign_is_recorded() {
    const WORD: f64 = 0.3;
    let stack = Stack::new().await;
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let zero = Instant::now();
    let (host, guest, invite) = host_and_guest(&server, RecordingAccess::Hosts).await;
    let mut people = vec![(host.clone(), 440.0), (guest, 740.0)];
    for n in 2..4 {
        let guest = server.join(&invite, "参加者C", None).await;
        people.push((guest, 440.0 + 300.0 * f64::from(n)));
    }
    let mut speakers = Vec::new();
    for (joined, hertz) in people {
        let told = Arc::new(OnceLock::new());
        let (speaks, voice) = (told.clone(), tone(hertz));
        let sound = move |t| match speaks.get() {
            Some(told) if (*told..told + WORD).contains(&t) => voice(t),
            _ => 0.0,
        };
        let client = Client::connect(&joined, zero, sound, 60).await;
        speakers.push((joined.joined.participant_id, hertz, told, client));
    }
    tokio::time::sleep(Duration::from_secs(1)).await;

    let recording = server.record(&host, "audio");
    let speaking = async {
        while speakers.iter().any(|(_, _, told, _)| told.get().is_none()) {
            for (_, _, told, client) in &speakers {
                let state = RoomMetadata::from_json(&client.room.metadata()).unwrap();
                if mode_of(&state.recording).is_some() {
                    let _ = told.set(zero.elapsed().as_secs_f64());
                }
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    tokio::join!(recording, speaking);
    tokio::time::sleep(Duration::from_secs(2)).await;
    server.stop(&host).await;

    let recording = server.recordings(&host).await.remove(0);
    let folder = stack.recordings_dir.join(&recording.id.0);
    let manifest = std::fs::read(folder.join("manifest.json")).unwrap();
    let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
    for (id, hertz, ..) in &speakers {
        let mut tracks = manifest.participants.iter();
        let track = tracks.find(|track| track.participant_id == *id).unwrap();
        let samples = read_wav(&folder.join(&track.file));
        let steps = samples.as_chunks::<480>().0.iter();
        let word: Vec<usize> = (0..)
            .zip(steps)
            .filter(|(_, step)| level(&step[..], *hertz) > 4000.0)
            .map(|(n, _)| n)
            .collect();
        let [first, .., last] = word[..] else {
            panic!("{hertz} Hz is not heard");
        };
        println!("{hertz} Hz is heard from step {first} to {last} of 10 ms");
        assert_eq!(word.len(), last - first + 1, "the word has holes: {word:?}");
        assert!(word.len() >= 27, "a part of the word is missing: {word:?}");
    }
    for (.., client) in speakers {
        client.leave().await;
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn whoever_comes_back_goes_on_in_the_same_file() {
    let stack = Stack::new().await;
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let (host, guest, _) = host_and_guest(&server, RecordingAccess::Hosts).await;
    let zero = Instant::now();
    let host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    let guest_client = Client::connect(&guest, zero, tone(1000.0), 200).await;
    server.record(&host, "audio").await;
    tokio::time::sleep(Duration::from_secs(4)).await;

    // The page is reloaded.
    guest_client.leave().await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let back = server.rejoin(&guest).await;
    let mut lost_client = Client::connect(&back, zero, tone(1000.0), 200).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    // The connection is lost, and the media server has not noticed when the person is back.
    let again = server.rejoin(&guest).await;
    let guest_client = Client::connect(&again, zero, tone(1000.0), 200).await;
    lost_client.wait_until_disconnected().await;
    // For a moment the old one is gone and the new one is not there yet.
    host_client.until_people(1).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let people = host_client.room.remote_participants().len();
    assert_eq!(people, 1, "the guest is there once");

    // A change of the setting is told to everybody while the recording goes on.
    let path = format!("/api/rooms/{}/recording-access", host.room_id);
    let body = json!({"recording_access": "everyone"});
    let _: RecordingAccessSetting = server.json(Method::PUT, &path, &host, Some(body)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let told = RoomMetadata::from_json(&guest_client.room.metadata()).unwrap();
    assert_eq!(told.recording_access, RecordingAccess::Everyone);
    assert!(told.recording.is_active());

    assert_eq!(server.stop(&host).await, RecordingState::Idle);
    let recording = server.recordings(&guest).await.remove(0);
    let folder = stack.recordings_dir.join(&recording.id.0);
    let manifest = std::fs::read(folder.join("manifest.json")).unwrap();
    let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
    let of_guest: Vec<_> = manifest
        .participants
        .iter()
        .filter(|track| track.participant_id == guest.participant_id)
        .collect();
    let [track] = of_guest[..] else {
        panic!("{:?}", manifest.participants)
    };
    assert_eq!(manifest.participants.len(), 2);
    let seconds = |samples: u64| samples as f64 / f64::from(manifest.sample_rate);
    let gaps: Vec<_> = track
        .gaps
        .iter()
        .map(|gap| (seconds(gap.start_sample), seconds(gap.length_samples)))
        .collect();
    println!("gaps of whoever came back twice: {gaps:.2?}");
    assert!(gaps[0].0 > 3.0 && gaps[0].0 < 5.0, "{gaps:?}");
    assert!(gaps[0].1 > 1.5 && gaps[0].1 < 5.0, "{gaps:?}");
    let away = gaps[0].0 + gaps[0].1;
    let sound = read_wav(&folder.join(&track.file));
    assert!(hears(&sound, 1000.0, 1.0..3.0));
    assert!(hears(&sound, 1000.0, away + 0.5..away + 2.5));

    host_client.leave().await;
    guest_client.leave().await;
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn records_a_meeting_on_the_local_stack() {
    tracing_subscriber::fmt()
        .with_env_filter("clowdermeet_server=info,clowdermeet_recorder=info")
        .init();
    let stack = Stack::new().await;
    let livekit = &stack.livekit;
    let watched = Arc::new(Watched {
        livekit: livekit.clone(),
        webhooks: Mutex::default(),
        clock: AtomicUsize::new(0),
    });
    let server = stack.serve(&var("SERVER_ADDR"), watched.clone()).await;

    let (host, guest, invite) = host_and_guest(&server, RecordingAccess::Everyone).await;

    // Nobody is connected yet.
    let path = format!("/api/rooms/{}/recording", host.room_id);
    let body = json!({"mode": "audio"});
    let (status, _) = server.call(Method::PUT, &path, &host, Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let zero = Instant::now();
    let host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    let mut guest_client = Client::connect(&guest, zero, tone(1000.0), 200).await;

    // Everybody sees the role of the others, and nobody can change their own.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let role_of_guest = || {
        let others = host_client.room.remote_participants();
        let guest = others.values().next().expect("the guest is there");
        let attributes = serde_json::to_value(guest.attributes()).unwrap();
        serde_json::from_value::<ParticipantAttributes>(attributes).unwrap()
    };
    let guest_attributes = ParticipantAttributes { role: Role::Guest };
    assert_eq!(role_of_guest(), guest_attributes);
    let me = guest_client.room.local_participant();
    let promoted = me
        .set_attributes(HashMap::from([("role".into(), "host".into())]))
        .await;
    println!("guest makes itself the host: {promoted:?}");
    assert!(promoted.is_err());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(role_of_guest(), guest_attributes);

    // A participant's media token must not be able to set the metadata.
    let as_guest = RoomClient::with_token(&var("LIVEKIT_URL"), &guest.livekit_token.0);
    let forged = as_guest
        .update_room_metadata(&host.room_id.0, r#"{"status":"idle"}"#)
        .await;
    assert!(forged.is_err(), "a guest set the room metadata");
    println!("guest cannot set metadata: {}", forged.unwrap_err());

    // Audio, then video on top.
    let asked = Instant::now();
    let state = server.record(&host, "audio").await;
    assert_eq!(mode_of(&state), Some(RecordingMode::Audio), "{state:?}");
    let seen = guest_client
        .told(|state| mode_of(state) == Some(RecordingMode::Audio))
        .await;
    assert_eq!(seen, state);
    println!("audio recording, guest told after {:?}", asked.elapsed());
    tokio::time::sleep(Duration::from_secs(4)).await;

    // Joining again must not wipe the metadata that is there.
    let late = server.join(&invite, "参加者C", None).await;
    assert_eq!(late.recording, state);
    let asked = Instant::now();
    let upgraded = server.record(&host, "video").await;
    assert_eq!(mode_of(&upgraded), Some(RecordingMode::Video));
    guest_client.told(video_running).await;
    println!("video running after {:?}", asked.elapsed());
    let mut late_client = Client::connect(&late, zero, tone(660.0), 130).await;
    let seen = late_client.told(video_running).await;
    println!("late joiner sees {seen:?}");
    tokio::time::sleep(Duration::from_secs(6)).await;
    // The server takes a job that is not in the room for dead, so it has to find the real one there.
    let jobs = livekit.occupants(&host.room_id).await.unwrap().video_jobs;
    let running = running_egress(&host.room_id).await;
    assert_eq!(jobs.len(), 1, "{jobs:?} {running:?}");
    assert!(
        running.contains(&format!("{} EGRESS_ACTIVE", jobs[0])),
        "{jobs:?} {running:?}"
    );

    let asked = Instant::now();
    assert_eq!(server.stop(&host).await, RecordingState::Idle);
    println!("stopped and finished after {:?}", asked.elapsed());
    guest_client
        .told(|state| *state == RecordingState::Idle)
        .await;

    let recording = server.finished_recordings(&guest).await.remove(0);
    println!("video finished after {:?}", asked.elapsed());
    assert_eq!(recording.video, RecordedVideo::Complete);
    let directory = stack.recordings_dir.join(&recording.id.0);
    for file in &recording.files {
        let path = format!("/api/recordings/{}/files/{}", recording.id, file.name);
        let (status, bytes) = server.call(Method::GET, &path, &guest, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(bytes.len() as u64, file.size_bytes);
        match file.kind {
            RecordingFileKind::ParticipantAudio { .. } | RecordingFileKind::MixedAudio => {
                assert_eq!(&bytes[..4], b"RIFF", "{}", file.name);
                println!("  peak {}", peak(&bytes));
                assert!(peak(&bytes) > 1000, "{} is silent", file.name);
            }
            RecordingFileKind::CompositeVideo => {
                assert_eq!(&bytes[4..8], b"ftyp");
                println!("  video lasts {:.2} s", mp4_seconds(&bytes));
            }
            RecordingFileKind::Manifest => {
                let manifest: RecordingManifest = serde_json::from_slice(&bytes).unwrap();
                let [video] = &manifest.videos[..] else {
                    panic!("{:?}", manifest.videos)
                };
                let after_audio = video.started_at.0 as i64 - manifest.started_at.0 as i64;
                println!(
                    "manifest: {} Hz, {} samples, {} tracks, video starts {after_audio} ms after audio",
                    manifest.sample_rate,
                    manifest.duration_samples,
                    manifest.participants.len(),
                );
                assert!((0..60_000).contains(&after_audio));
                assert!(now_ms() - video.started_at.0 < 60_000);
            }
        }
        println!("  {} {} bytes {:?}", file.name, file.size_bytes, file.kind);
    }
    println!("files in {}", directory.display());

    // A reload: everyone is gone for a few seconds only.
    late_client.leave().await;
    server.record(&host, "video").await;
    guest_client.told(video_running).await;
    host_client.leave().await;
    guest_client.leave().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    tokio::time::sleep(Duration::from_secs(12)).await;
    let after_reload = server.join(&invite, "参加者B", None).await.joined.recording;
    println!("after a 3 s absence of everyone: {after_reload:?}");
    assert!(after_reload.is_active(), "{after_reload:?}");

    // Stopped before the video had begun.
    assert_eq!(server.stop(&host).await, RecordingState::Idle);
    let asked = Instant::now();
    server.record(&host, "video").await;
    let state = server.stop(&host).await;
    println!(
        "video stopped at once: {state:?} after {:?}",
        asked.elapsed()
    );
    assert_eq!(state, RecordingState::Idle);
    tokio::time::sleep(Duration::from_secs(8)).await;
    let running = running_egress(&host.room_id).await;
    assert!(running.is_empty(), "still running: {running:?}");
    for recording in server.finished_recordings(&host).await {
        let names: Vec<_> = recording.files.iter().map(|file| &file.name).collect();
        println!("  {} {:?} {names:?}", recording.id, recording.video);
    }

    // Everyone leaves for good.
    server.record(&host, "video").await;
    let mut host_client = host_client;
    host_client.told(video_running).await;
    host_client.leave().await;
    let left = Instant::now();
    let before = server.recordings(&host).await.len();
    while server.recordings(&host).await.len() == before {
        assert!(left.elapsed() < Duration::from_secs(60), "still recording");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    println!("ended {:?} after the last person left", left.elapsed());
    let last = server.finished_recordings(&host).await.pop().unwrap();
    let names: Vec<_> = last
        .files
        .iter()
        .map(|file| (&file.name, file.size_bytes))
        .collect();
    println!("last recording: {names:?}");
    let state = server.join(&invite, "参加者B", None).await.joined.recording;
    println!("state afterwards: {state:?}");

    // Its page is one of ours, and the server does not take it for a foreign one.
    let asked = watched.clock.load(SeqCst);
    println!("the page that Egress records asked for the time {asked} times");
    assert!(asked > 10);
    let webhooks = watched.webhooks.lock().unwrap().clone();
    assert!(webhooks.iter().all(Result::is_ok), "{webhooks:?}");
    for wanted in ["participant_joined", "participant_left", "egress_ended"] {
        assert!(
            webhooks.iter().any(|event| event.as_deref() == Ok(wanted)),
            "no {wanted} webhook in {webhooks:?}"
        );
    }
    println!("{} signed webhooks accepted", webhooks.len());

    server.app.control.stop_all().await;
    for recording in server.recordings(&host).await {
        std::fs::remove_dir_all(stack.recordings_dir.join(recording.id.0)).unwrap();
    }
}

/// The labels that both see next to one of them. A change of the rules arrives there within a few seconds.
async fn both_see(role: Role, person: &InCall, own: &Client, other: &Client) {
    let sees =
        || own.own_role() == Some(role) && other.role_of(&person.participant_id) == Some(role);
    let what = format!("{role:?}");
    support::live::until(&what, sees).await;
}

/// Whether LiveKit lets nobody in with this token.
async fn is_refused(url: &str, token: &str) -> bool {
    match Room::connect(url, token, RoomOptions::default()).await {
        Ok((room, _events)) => {
            let _ = room.close().await;
            false
        }
        Err(error) => {
            println!("refused: {error}");
            true
        }
    }
}

/// On the list with this mark, or off it.
async fn set_invited(server: &Server, host: &InCall, person: &Somebody, co_host: Option<bool>) {
    let (room, email) = (
        format!("/api/rooms/{}", host.room_id),
        &person.account.email,
    );
    let list = format!("{room}/invited");
    let meeting: Meeting = server.json(Method::GET, &room, host, None).await;
    let control = meeting.control.expect("they are the host");
    let mut invited = control.invited.iter();
    let row = invited.find(|row| row.email.as_ref() == Some(email));
    let row = row.map(|row| format!("{list}/{}", row.id));
    let (method, path, body) = match (co_host, row) {
        (Some(co_host), None) => {
            let person = json!({"email": email, "co_host": co_host});
            (Method::POST, list, Some(person))
        }
        (Some(co_host), Some(row)) => (Method::PUT, row, Some(json!({ "co_host": co_host }))),
        (None, row) => (Method::DELETE, row.expect("they are on the list"), None),
    };
    let _: Meeting = server.json(method, &path, host, body).await;
}

async fn new_link(server: &Server, who: &InCall) {
    let path = format!("/api/rooms/{}/invite", who.room_id);
    let _: Meeting = server.json(Method::POST, &path, who, None).await;
}

async fn take_out(server: &Server, host: &InCall, person: &InCall) {
    let path = format!("/api/rooms/{}/removals", host.room_id);
    let body = json!({"participant_id": person.participant_id, "guest_entry": null});
    let _: Meeting = server.json(Method::POST, &path, host, Some(body)).await;
}

/// The finished audio of a recording: the file of one participant, and what the manifest says about it.
async fn audio_of(
    stack: &Stack,
    server: &Server,
    host: &InCall,
    person: &InCall,
) -> (Vec<i16>, usize) {
    let recording = server.recordings(host).await.remove(0);
    let folder = stack.recordings_dir.join(&recording.id.0);
    let manifest = std::fs::read(folder.join("manifest.json")).unwrap();
    let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
    let mut tracks = manifest.participants.iter();
    let track = tracks.find(|track| track.participant_id == person.participant_id);
    let track = track.expect("they have a file");
    println!(
        "{} files, gaps: {:?}",
        manifest.participants.len(),
        track.gaps
    );
    let sound = read_wav(&folder.join(&track.file));
    std::fs::remove_dir_all(folder).unwrap();
    (sound, manifest.participants.len())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_new_role_shows_without_a_new_connection() {
    let stack = Stack::new().await;
    // LiveKit does not find this address with its webhooks, so all of this works without them.
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let (host, mut person, _) = host_and_guest(&server, RecordingAccess::Hosts).await;
    let account = server.account("参加者B").await;
    set_invited(&server, &host, &account, Some(true)).await;
    let zero = Instant::now();
    let mut host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    let mut client = Client::connect(&person, zero, tone(1000.0), 200).await;
    both_see(Role::Guest, &person, &client, &host_client).await;
    server.record(&host, "audio").await;
    let started = Instant::now();
    tokio::time::sleep(Duration::from_secs(3)).await;

    // They log in, and the page asks for the same place again.
    person.account = Some(account.clone());
    let back = server.rejoin(&person).await;
    assert_eq!(
        (back.role, &back.participant_id),
        (Role::CoHost, &person.participant_id)
    );
    let asked = Instant::now();
    both_see(Role::CoHost, &person, &client, &host_client).await;
    println!("a co-host after {:?}", asked.elapsed());
    set_invited(&server, &host, &account, Some(false)).await;
    both_see(Role::Invited, &person, &client, &host_client).await;
    set_invited(&server, &host, &account, None).await;
    both_see(Role::Guest, &person, &client, &host_client).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!client.was_disturbed() && !host_client.was_disturbed());

    let recorded = started.elapsed().as_secs_f64();
    server.stop(&host).await;
    let (sound, files) = audio_of(&stack, &server, &host, &person).await;
    assert_eq!(files, 2, "they have one file");
    let mut from = 1.0;
    while from + 1.0 < recorded - 1.0 {
        assert!(
            hears(&sound, 1000.0, from..from + 1.0),
            "silent after {from} s"
        );
        from += 1.0;
    }

    // The token with which they come back by themselves is older than some of this.
    let reconnected = client
        .room
        .simulate_scenario(SimulateScenario::FullReconnect)
        .await;
    reconnected.unwrap();
    client.wait_until_reconnected().await;
    both_see(Role::Guest, &person, &client, &host_client).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    both_see(Role::Guest, &person, &client, &host_client).await;
    client.leave().await;
    host_client.leave().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_role_from_an_old_token_does_not_last() {
    let stack = Stack::new().await;
    // Without webhooks, as if they were lost.
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let (host, _, invite) = host_and_guest(&server, RecordingAccess::Hosts).await;
    let account = server.account("参加者B").await;
    set_invited(&server, &host, &account, Some(true)).await;
    let person = server.join(&invite, "参加者B", Some(&account)).await;
    assert_eq!(person.role, Role::CoHost);
    set_invited(&server, &host, &account, None).await;
    let zero = Instant::now();
    let host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    let client = Client::connect(&person, zero, tone(1000.0), 200).await;
    println!("shown at first: {:?}", client.own_role());
    let asked = Instant::now();
    both_see(Role::Guest, &person, &client, &host_client).await;
    println!("corrected after {:?}", asked.elapsed());
    assert!(asked.elapsed() < Duration::from_secs(8));
    client.leave().await;
    host_client.leave().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn a_new_link_ends_the_tokens_of_guests_who_are_not_there() {
    let stack = Stack::new().await;
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let (host, left, invite) = host_and_guest(&server, RecordingAccess::Hosts).await;
    let never_connected = server.join(&invite, "参加者C", None).await;
    let inside = server.join(&invite, "参加者D", None).await;
    let account = server.account("参加者E").await;
    set_invited(&server, &host, &account, Some(true)).await;
    let co_host = server.join(&invite, "参加者E", Some(&account)).await;
    let zero = Instant::now();
    let host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    let inside_client = Client::connect(&inside, zero, tone(700.0), 90).await;
    let client = Client::connect(&left, zero, tone(1000.0), 200).await;
    // LiveKit gives everybody who connects a fresh one.
    let fresh = client.room.token();
    assert_ne!(fresh, left.livekit_token.0);
    client.leave().await;
    let co_host_client = Client::connect(&co_host, zero, tone(1300.0), 130).await;
    co_host_client.leave().await;
    host_client.until_people(1).await;

    new_link(&server, &host).await;
    // Nobody waits for LiveKit there.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let url = &left.livekit_url;
    for (what, token) in [
        ("of somebody who has left", &left.livekit_token.0),
        ("the fresh one of the same person", &fresh),
        (
            "of somebody who never connected",
            &never_connected.livekit_token.0,
        ),
    ] {
        assert!(is_refused(url, token).await, "the token {what} works");
    }
    assert_eq!(host_client.room.remote_participants().len(), 1);

    // The co-host was away at that moment, and comes back with the token from before.
    let co_host_client = Client::connect(&co_host, zero, tone(1300.0), 130).await;
    host_client.until_people(2).await;
    tokio::time::sleep(Duration::from_secs(7)).await;
    both_see(Role::CoHost, &co_host, &co_host_client, &host_client).await;
    for client in [&co_host_client, &inside_client] {
        assert_eq!(client.room.connection_state(), ConnectionState::Connected);
    }
    for client in [co_host_client, inside_client, host_client] {
        client.leave().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn whoever_is_taken_out_does_not_come_back() {
    let stack = Stack::new().await;
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let (host, guest, invite) = host_and_guest(&server, RecordingAccess::Hosts).await;
    let zero = Instant::now();
    let host_client = Client::connect(&host, zero, tone(440.0), 60).await;
    let mut client = Client::connect(&guest, zero, tone(1000.0), 200).await;
    server.record(&host, "audio").await;
    let started = Instant::now();
    tokio::time::sleep(Duration::from_secs(5)).await;

    let fresh = client.room.token();
    let asked = Instant::now();
    take_out(&server, &host, &guest).await;
    assert_eq!(
        client.wait_until_disconnected().await,
        DisconnectReason::ParticipantRemoved
    );
    host_client.until_people(0).await;
    let out = started.elapsed().as_secs_f64();
    println!("out for both after {:?}", asked.elapsed());
    for token in [&guest.livekit_token.0, &fresh] {
        assert!(is_refused(&guest.livekit_url, token).await);
    }
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(
        server
            .join(&invite, "参加者C", None)
            .await
            .recording
            .is_active()
    );
    server.stop(&host).await;
    let (sound, _) = audio_of(&stack, &server, &host, &guest).await;
    assert!(hears(&sound, 1000.0, 1.0..out - 1.0));
    let after = &sound[((out + 1.0) * 48_000.0) as usize..];
    assert!(
        after.len() > 48_000 && after.iter().all(|&sample| sample == 0),
        "still recorded"
    );

    // Somebody who has just lost the connection.
    let second = server.join(&invite, "参加者D", None).await;
    let client = Client::connect(&second, zero, tone(1000.0), 200).await;
    host_client.until_people(1).await;
    let fresh = client.room.token();
    client.leave().await;
    host_client.until_people(0).await;
    take_out(&server, &host, &second).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    for token in [&second.livekit_token.0, &fresh] {
        assert!(is_refused(&second.livekit_url, token).await);
    }
    assert_eq!(host_client.room.remote_participants().len(), 0);
    host_client.leave().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn whoever_asks_is_nowhere_before_being_let_in() {
    let stack = Stack::new().await;
    let server = stack.serve("127.0.0.1:0", stack.livekit.clone()).await;
    let host = server.account("参加者A").await;
    let (meeting, invite) = server.create(&host, RecordingAccess::Hosts, &[]).await;
    let room = meeting.room_id;
    let path = format!("/api/rooms/{room}/guest-entry");
    let body = json!({"guest_entry": "ask"});
    let _: Meeting = server.json(Method::PUT, &path, &host, Some(body)).await;
    let has_room = async || {
        let rooms = stack.livekit.rooms().await.unwrap();
        rooms.iter().any(|(id, _)| *id == room)
    };

    let door = format!("/api/invites/{}/requests", invite.0);
    let body = json!({"display_name": "参加者B"});
    let asked: EntryRequestCreated = server.json(Method::POST, &door, (), Some(body)).await;
    let check = async || -> EntryAnswer {
        let body = json!({ "request": asked.request });
        let path = format!("{door}/check");
        server.json(Method::POST, &path, (), Some(body)).await
    };
    assert_eq!(check().await, EntryAnswer::Waiting);
    let requests = format!("/api/rooms/{room}/requests");
    let list: EntryRequestList = server.json(Method::GET, &requests, &host, None).await;
    let body = json!({"requests": [list.requests[0].id], "let_in": true});
    let path = format!("{requests}/answer");
    let _: EntryRequestList = server.json(Method::POST, &path, &host, Some(body)).await;
    assert!(matches!(check().await, EntryAnswer::LetIn { .. }));
    assert!(!has_room().await);

    let path = format!("/api/invites/{}/join", invite.0);
    let body = json!({"display_name": "another name", "request": asked.request});
    let joined = server
        .json(Method::POST, &path, Caller::default(), Some(body))
        .await;
    let guest = InCall {
        account: None,
        joined,
    };
    assert!(has_room().await);
    let zero = Instant::now();
    let client = Client::connect(&guest, zero, tone(1000.0), 200).await;
    assert_eq!(client.room.local_participant().name(), "参加者B");
    assert_eq!(client.metadata().guest_entry, GuestEntry::Ask);

    // Guest entry changes, and everybody in the call sees it.
    let path = format!("/api/rooms/{room}/guest-entry");
    let body = json!({"guest_entry": "closed"});
    let _: Meeting = server.json(Method::PUT, &path, &host, Some(body)).await;
    let is_closed = || client.metadata().guest_entry == GuestEntry::Closed;
    support::live::until("closed", is_closed).await;
    client.leave().await;
}
