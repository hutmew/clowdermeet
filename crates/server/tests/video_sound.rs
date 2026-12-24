//! Measures whether the sound of finished videos fits the audio files, with the decoder of macOS, so that a
//! mistake of our own shows. Takes about two minutes:
//! `scripts/with-stack.sh cargo test -p clowdermeet-server --test video_sound -- --ignored --nocapture`
//!
//! e2e/quick.test.ts looks at the pictures.

use std::time::{Duration, Instant};

use clowdermeet_protocol::*;
use clowdermeet_server::media::backends::MediaServer;
use livekit_api::services::egress::EgressClient;
use reqwest::Method;
use serde_json::json;

mod support;
use support::clicks::{TARGET_MS, fits, sound};
use support::live::{Client, Server, Stack, var, video_running};

const VIDEO_SECONDS: Duration = Duration::from_secs(12);

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/with-stack.sh"]
async fn the_sound_of_a_finished_video_is_that_of_the_audio_files() {
    let stack = Stack::new();
    let server = stack
        .serve(&var("SERVER_ADDR"), stack.livekit.clone())
        .await;
    let mut good = true;
    for (name, music, audio_first, videos) in [
        ("video from the start", false, false, 1),
        ("video added later", false, true, 1),
        ("music without a pause", true, false, 1),
        ("a video that is lost and added again", true, true, 2),
    ] {
        println!("{name}");
        let recording = record(&stack, &server, music, audio_first, videos).await;
        assert_eq!(recording.video, RecordedVideo::Complete);
        let folder = stack.recordings_dir.join(&recording.id.0);
        let manifest = std::fs::read(folder.join("manifest.json")).unwrap();
        let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
        assert_eq!(manifest.videos.len(), videos);
        for video in &manifest.videos {
            good &= fits(&folder, &manifest, video);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
    assert!(good, "more than {TARGET_MS} ms away");
}

async fn record(
    stack: &Stack,
    server: &Server,
    music: bool,
    audio_first: bool,
    videos: usize,
) -> RecordingSummary {
    let body = json!({
        "title": "Clicks", "host_name": "Hana", "co_host_names": ["Ken"],
        "recording_access": "hosts",
    });
    let created: CreateRoomResponse = server
        .json(Method::POST, "/api/rooms", None, Some(body))
        .await;
    let host = server.join(&created.invites.host.token, "Hana").await;
    let ken = server.join(&created.invites.co_hosts[0].token, "Ken").await;
    let zero = Instant::now();
    let mut client = Client::connect(&host, zero, move |t| sound(music, 0, t), 60).await;
    let other = Client::connect(&ken, zero, move |t| sound(music, 1, t), 200).await;

    if audio_first {
        server.record(&host, "audio").await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    for n in 0..videos {
        if n > 0 {
            // From outside, so that the server has to notice it.
            let (key, secret) = (var("LIVEKIT_API_KEY"), var("LIVEKIT_API_SECRET"));
            let egress = EgressClient::with_api_key(&var("LIVEKIT_URL"), &key, &secret);
            let occupants = stack.livekit.occupants(&host.room_id).await.unwrap();
            egress.stop_egress(&occupants.video_jobs[0]).await.unwrap();
            client
                .told(|state| state.is_active() && !video_running(state))
                .await;
        }
        server.record(&host, "video").await;
        client.told(video_running).await;
        tokio::time::sleep(VIDEO_SECONDS).await;
    }
    assert_eq!(server.stop(&host).await, RecordingState::Idle);
    client.leave().await;
    other.leave().await;
    server.finished_recordings(&host).await.remove(0)
}
