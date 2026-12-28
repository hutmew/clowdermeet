//! Everything about recordings, with a fake media server and fake recorders.

use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant, SystemTime};

use clowdermeet_protocol::*;
use clowdermeet_server::Store;
use clowdermeet_server::media::backends::VideoStatus;
use livekit_api::access_token::{AccessToken, VideoGrants};
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};

mod support;
use support::fakes::*;

#[tokio::test]
async fn role_by_action() {
    let server = server().await;
    let room = server.room().await;
    let other = server.room().await;
    let id = &room.id;
    // A finished recording, so that there is a file to ask for.
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let recording = server.recordings(&room.host).await.remove(0).id;

    let recording_path = format!("/api/rooms/{id}/recording");
    let actions = [
        ("start", Method::PUT, recording_path.clone(), Some("audio")),
        (
            "upgrade",
            Method::PUT,
            recording_path.clone(),
            Some("video"),
        ),
        ("stop", Method::DELETE, recording_path.clone(), None),
        (
            "list",
            Method::GET,
            format!("/api/rooms/{id}/recordings"),
            None,
        ),
        (
            "file",
            Method::GET,
            format!("/api/recordings/{recording}/files/mixed.wav"),
            None,
        ),
    ];
    let allowed = StatusCode::OK;
    let forbidden = StatusCode::FORBIDDEN;
    let unknown = StatusCode::UNAUTHORIZED;
    // start, upgrade, stop, list, file
    let table: [(&str, Caller, [StatusCode; 5]); 10] = [
        ("host", room.host.login(), [allowed; 5]),
        ("co-host", room.co_host.login(), [allowed; 5]),
        ("invited", room.invited.login(), [forbidden; 5]),
        ("guest", (&room.guest).into(), [forbidden; 5]),
        // The session alone is that of a guest.
        ("host logged out", room.host.session(), [forbidden; 5]),
        ("host of another room", (&other.host).into(), [forbidden; 5]),
        ("nobody", ().into(), [unknown; 5]),
        ("made up session", Caller::session("0123abcd"), [unknown; 5]),
        // The link of the meeting is no session.
        ("link", Caller::session(&room.invite.0), [unknown; 5]),
        (
            "media token",
            Caller::session(&room.host.livekit_token.0),
            [unknown; 5],
        ),
    ];

    for (who, caller, expected) in table {
        for ((action, method, path, mode), expected) in actions.iter().zip(expected) {
            // A role the client claims changes nothing.
            let body = mode.map(|mode| json!({"mode": mode, "role": "host"}));
            let (status, value) = server.call(method.clone(), path, &caller, body).await;
            assert_eq!(status, expected, "{who} {action}: {value}");
            if expected != allowed {
                let error: ApiError = serde_json::from_value(value).unwrap();
                assert!(!error.message.is_empty());
            }
        }
    }
    // Being a host somewhere shows nothing of the other rooms.
    assert_eq!(server.recordings(&other.host).await, []);
}

#[tokio::test]
async fn a_refused_call_changes_nothing() {
    let server = server().await;
    let room = server.room().await;
    assert_eq!(
        server.put(&room.guest, "video").await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(server.audio.starts.load(SeqCst), 0);
    server.put(&room.host, "audio").await;
    assert_eq!(server.delete(&room.guest).await.0, StatusCode::FORBIDDEN);
    assert!(server.state(&room).await.is_active());
    assert_eq!(server.audio.stops.load(SeqCst), 0);
}

#[tokio::test]
async fn late_joiners_are_told_before_and_on_joining() {
    let server = server().await;
    let room = server.room().await;
    let info = format!("/api/invites/{}", room.invite.0);
    let get = async || server.call(Method::GET, &info, (), None).await.1;
    assert_eq!(
        get().await,
        json!({
            "room_title": "Radio", "role": "guest", "entry": "open", "recording_active": false,
            "logged_in_as": null, "text_services": null,
        })
    );

    let (status, value) = server.put(&room.host, "audio").await;
    assert_eq!((status, value), (StatusCode::OK, audio_only()));
    assert_eq!(get().await["recording_active"], true);
    let late = server.join(&room.invite, ()).await;
    assert_eq!(serde_json::to_value(&late.recording).unwrap(), audio_only());
    assert_eq!(server.last_told(), late.recording);

    server.delete(&room.host).await;
    assert_eq!(get().await["recording_active"], false);
    assert_eq!(server.state(&room).await, RecordingState::Idle);
    assert_eq!(server.last_told(), RecordingState::Idle);
}

#[tokio::test]
async fn pressing_at_once_starts_one_recording() {
    let server = server().await;
    let room = server.room().await;
    server.audio.start_delay_ms.store(200, SeqCst);
    let (a, b, c, d) = tokio::join!(
        server.put(&room.host, "audio"),
        server.put(&room.co_host, "audio"),
        server.put(&room.host, "video"),
        server.put(&room.co_host, "video"),
    );
    for (status, value) in [a, b, c, d] {
        assert_eq!(status, StatusCode::OK, "{value}");
    }
    assert_eq!(server.audio.starts.load(SeqCst), 1);
    assert_eq!(server.video.starts.load(SeqCst), 1);
}

#[tokio::test]
async fn upgrade_and_repeats_are_idempotent() {
    let server = server().await;
    let room = server.room().await;
    for _ in 0..2 {
        assert_eq!(server.put(&room.host, "audio").await.1, audio_only());
    }
    for _ in 0..2 {
        assert_eq!(server.put(&room.co_host, "video").await.1, video_starting());
    }
    // Asking for less than is recorded does not take the video away.
    assert_eq!(server.put(&room.host, "audio").await.1, video_starting());
    assert_eq!(server.audio.starts.load(SeqCst), 1);
    assert_eq!(server.video.starts.load(SeqCst), 1);
    assert_eq!(server.audio.stops.load(SeqCst), 0);

    server.video.set(
        "job-1",
        VideoStatus::Active {
            started_at: UnixMillis(2_000),
        },
    );
    server
        .wait_for(&room, |state| {
            matches!(
                state,
                RecordingState::Recording {
                    video_started_at: Some(UnixMillis(2_000)),
                    ..
                }
            )
        })
        .await;
    assert_eq!(server.state(&room).await, server.last_told());

    for _ in 0..2 {
        let (status, value) = server.delete(&room.host).await;
        assert_eq!((status, value), (StatusCode::OK, json!({"status": "idle"})));
    }
    assert_eq!(server.audio.stops.load(SeqCst), 1);
    assert_eq!(server.recordings(&room.host).await.len(), 1);
}

#[tokio::test]
async fn stop_pressed_while_starting_stops_what_was_started() {
    let server = server().await;
    let room = server.room().await;
    server.audio.start_delay_ms.store(200, SeqCst);
    let ((started, _), (stopped, state)) = tokio::join!(server.put(&room.host, "video"), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        server.delete(&room.co_host).await
    });
    assert_eq!((started, stopped), (StatusCode::OK, StatusCode::OK));
    assert_eq!(state, json!({"status": "idle"}));
    assert_eq!(server.audio.stops.load(SeqCst), 1);
}

#[tokio::test]
async fn nothing_starts_while_a_recording_is_being_stopped() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.audio.stop_delay_ms.store(300, SeqCst);
    let (first, (early, _), second) = tokio::join!(
        server.delete(&room.host),
        async {
            server
                .wait_for(&room, |state| *state == RecordingState::Stopping)
                .await;
            server.put(&room.co_host, "video").await
        },
        server.delete(&room.co_host),
    );
    assert_eq!(early, StatusCode::CONFLICT);
    assert_eq!((first.0, second.0), (StatusCode::OK, StatusCode::OK));
    assert_eq!(server.audio.stops.load(SeqCst), 1);
    assert_eq!(server.state(&room).await, RecordingState::Idle);
    assert_eq!(server.put(&room.host, "audio").await.0, StatusCode::OK);
}

#[tokio::test]
async fn an_empty_room_or_a_silent_media_server_means_no_recording() {
    let server = server().await;
    let room = server.room().await;
    server.media.everybody_leaves();
    assert_eq!(
        server.put(&room.host, "audio").await.0,
        StatusCode::CONFLICT
    );

    server.media.connect(&room.host);
    server.media.down.store(true, SeqCst);
    assert_eq!(
        server.put(&room.host, "audio").await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let path = format!("/api/invites/{}/join", room.invite.0);
    let body = json!({"display_name": "参加者C"});
    assert_eq!(
        server.call(Method::POST, &path, (), Some(body)).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(server.audio.starts.load(SeqCst), 0);
}

#[tokio::test]
async fn a_recorder_that_does_not_start_is_reported_and_can_be_retried() {
    let server = server().await;
    let room = server.room().await;
    server.audio.fail_start.store(true, SeqCst);
    let (status, value) = server.put(&room.host, "video").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{value}");
    let state = server.state(&room).await;
    let reason = FailureReason::CouldNotStart;
    assert_eq!(state, RecordingState::Failed { reason });
    assert_eq!(server.last_told(), state);
    assert_eq!(server.video.starts.load(SeqCst), 0);
    assert_eq!(std::fs::read_dir(server.dir.path()).unwrap().count(), 0);

    server.audio.fail_start.store(false, SeqCst);
    assert_eq!(server.put(&room.host, "audio").await.1, audio_only());
}

#[tokio::test]
async fn a_recorder_that_fails_at_the_end_keeps_what_was_written() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;
    server.audio.fail_stop.store(true, SeqCst);
    let (status, state) = server.delete(&room.host).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state, failed("audio_incomplete"));
    let recording = server.finished_recordings(&room.host).await.remove(0);
    let names: Vec<_> = recording.files.iter().map(|file| &*file.name).collect();
    assert_eq!(names, ["p1.wav", "mixed.wav", "manifest.json", "video.mp4"]);
    // Stop also dismisses the failure.
    assert_eq!(server.delete(&room.host).await.1, json!({"status": "idle"}));
}

#[tokio::test]
async fn a_recorder_that_ends_by_itself_ends_the_recording_and_says_so() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;
    server.audio.ended.store(true, SeqCst);
    server
        .wait_for(&room, |state| {
            let reason = FailureReason::Interrupted;
            *state == RecordingState::Failed { reason }
        })
        .await;
    assert_eq!(server.state(&room).await, server.last_told());
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.files.len(), 4);
}

#[tokio::test]
async fn a_recorder_that_ends_because_the_room_closed_is_no_failure() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.media.everybody_leaves();
    server.audio.ended.store(true, SeqCst);
    server
        .wait_for(&room, |state| *state == RecordingState::Idle)
        .await;
}

#[tokio::test]
async fn audio_goes_on_when_the_video_does_not_start() {
    let server = server().await;
    let room = server.room().await;
    server.video.fail_start.store(true, SeqCst);
    let mut told = 0;
    for mode in ["video", "video"] {
        // The first call starts the recording, the second is an upgrade.
        told = server.media.told.lock().unwrap().len();
        let (status, _) = server.put(&room.host, mode).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            serde_json::to_value(server.state(&room).await).unwrap(),
            audio_only()
        );
        assert_eq!(server.state(&room).await, server.last_told());
    }
    // Of the upgrade people had heard before the video was asked for.
    let first = server.media.told.lock().unwrap()[told].recording.clone();
    assert_eq!(serde_json::to_value(first).unwrap(), video_starting());
    assert_eq!(server.audio.starts.load(SeqCst), 1);
    assert_eq!(server.audio.stops.load(SeqCst), 0);
}

#[tokio::test]
async fn audio_goes_on_when_the_video_fails_later() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;
    server.video.set(
        "job-1",
        VideoStatus::Failed {
            reason: "chrome crashed".into(),
        },
    );
    // Everybody learns at once that the video is gone.
    server
        .wait_for(&room, |state| {
            serde_json::to_value(state).unwrap() == recording("audio", true)
        })
        .await;
    assert_eq!(server.state(&room).await, server.last_told());
    assert_eq!(server.audio.stops.load(SeqCst), 0);

    // It can be tried again, into a new file. The first part stays lost.
    let (_, state) = server.put(&room.host, "video").await;
    assert_eq!(state, recording("video", true));
    let (_, state) = server.delete(&room.host).await;
    assert_eq!(state, failed("video_lost"));
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Lost);
    let names: Vec<_> = recording.files.iter().map(|file| &*file.name).collect();
    assert_eq!(
        names,
        ["p1.wav", "mixed.wav", "manifest.json", "video-2.mp4"]
    );
}

#[tokio::test]
async fn a_video_that_cannot_be_finished_still_leaves_the_audio() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;
    server.video.fail_stop.store(true, SeqCst);
    let (_, state) = server.delete(&room.host).await;
    assert_eq!(state, failed("video_lost"));
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Lost);
    assert_eq!(recording.files.len(), 3);
    assert!(!recording.interrupted);
}

#[tokio::test]
async fn stopping_before_the_video_began_is_no_failure() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;
    server.video.abort_next_stop.store(true, SeqCst);
    assert_eq!(server.delete(&room.host).await.1, json!({"status": "idle"}));
    assert_eq!(
        server.recordings(&room.host).await[0].video,
        RecordedVideo::None
    );
}

#[tokio::test]
async fn a_video_stop_that_gets_lost_is_sent_again() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;
    server.video.ignored_stops.store(2, SeqCst);
    assert_eq!(server.delete(&room.host).await.1, json!({"status": "idle"}));
    assert_eq!(
        server.finished_recordings(&room.host).await[0].video,
        RecordedVideo::Complete
    );
}

impl Server {
    fn status_of(&self, job: &str) -> VideoStatus {
        self.video.jobs.lock().unwrap()[job].0.clone()
    }

    async fn wait_until_stopped(&self, job: &str) {
        for _ in 0..200 {
            if self.status_of(job).has_ended() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{job} is still {:?}", self.status_of(job));
    }
}

fn names(recording: &RecordingSummary) -> Vec<&str> {
    recording.files.iter().map(|file| &*file.name).collect()
}

#[tokio::test]
async fn a_video_that_cannot_be_stopped_keeps_the_room_at_stopping() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    server.video.ignored_stops.store(usize::MAX, SeqCst);
    let pressed = UnixMillis::from(SystemTime::now());
    let (status, state) = server.delete(&room.host).await;
    assert_eq!(
        (status, state),
        (StatusCode::OK, json!({"status": "stopping"}))
    );

    // The video may still be recording, so nobody is told otherwise and nothing new starts.
    let info = format!("/api/invites/{}", room.invite.0);
    let (_, info) = server.call(Method::GET, &info, (), None).await;
    assert_eq!(info["recording_active"], true);
    assert_eq!(server.last_told(), RecordingState::Stopping);
    assert_eq!(
        server.put(&room.host, "audio").await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        server.delete(&room.co_host).await.1,
        json!({"status": "stopping"})
    );
    // The audio is finished and can be had already.
    let recording = server.recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Finishing);
    assert_eq!(names(&recording), ["p1.wav", "mixed.wav", "manifest.json"]);

    server.video.ignored_stops.store(0, SeqCst);
    server
        .wait_for(&room, |state| *state == RecordingState::Idle)
        .await;
    assert_eq!(server.state(&room).await, server.last_told());
    let listed = server.finished_recordings(&room.host).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].video, RecordedVideo::Complete);
    assert_eq!(
        names(&listed[0]),
        ["p1.wav", "mixed.wav", "manifest.json", "video.mp4"]
    );
    // The end is when stop was pressed, not when the video was done.
    assert_eq!(listed[0].ended_at, recording.ended_at);
    assert!(listed[0].ended_at.0 - pressed.0 < VIDEO_FINISH.as_millis() as u64 / 2);
    assert_eq!(server.put(&room.host, "audio").await.0, StatusCode::OK);
}

#[tokio::test]
async fn stop_does_not_hide_that_the_recording_broke_off() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    server.audio.stop_delay_ms.store(300, SeqCst);
    server.audio.ended.store(true, SeqCst);
    server
        .wait_for(&room, |state| *state == RecordingState::Stopping)
        .await;

    let (_, state) = server.delete(&room.host).await;
    assert_eq!(state, failed("interrupted"));
    let told = server.last_told();
    assert_eq!(serde_json::to_value(&told).unwrap(), state);
    assert_eq!(server.state(&room).await, told);
    // Pressed again, with the failure there to be seen.
    assert_eq!(server.delete(&room.host).await.1, json!({"status": "idle"}));
}

#[tokio::test]
async fn two_stops_at_once_both_hear_of_the_failure() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.audio.fail_stop.store(true, SeqCst);
    server.audio.stop_delay_ms.store(100, SeqCst);
    let (first, second) = tokio::join!(server.delete(&room.host), server.delete(&room.co_host));
    assert_eq!(first.1, failed("audio_incomplete"));
    assert_eq!(second.1, failed("audio_incomplete"));
    let state = server.state(&room).await;
    assert!(matches!(state, RecordingState::Failed { .. }), "{state:?}");
}

#[tokio::test]
async fn a_video_job_that_left_the_room_is_not_reported_as_recording() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    // The egress process dies. The media server goes on calling its job active.
    server.video.dead.lock().unwrap().insert("job-1".into());
    server
        .wait_for(&room, |state| {
            serde_json::to_value(state).unwrap() == recording("audio", true)
        })
        .await;
    assert_eq!(server.state(&room).await, server.last_told());
    assert_eq!(server.audio.stops.load(SeqCst), 0);

    // It was not dead after all.
    server.video.dead.lock().unwrap().clear();
    server.wait_until_stopped("job-1").await;
    let (_, state) = server.delete(&room.host).await;
    assert_eq!(state, failed("video_lost"));
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Lost);
    assert!(names(&recording).contains(&"video.mp4"));
}

#[tokio::test]
async fn stop_does_not_wait_for_a_dead_video_job() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    server.video.dead.lock().unwrap().insert("job-1".into());
    let (_, state) = server.delete(&room.host).await;
    // Not `stopping`, which is what waiting for the whole time would answer.
    assert_eq!(state, failed("video_lost"));
    let recording = server.recordings(&room.host).await.remove(0);
    assert_eq!(names(&recording), ["p1.wav", "mixed.wav", "manifest.json"]);

    // Should it record the room again, it is still stopped.
    server.video.dead.lock().unwrap().clear();
    server.wait_until_stopped("job-1").await;
}

#[tokio::test]
async fn the_manifest_has_every_video_with_its_start() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    let folder = std::fs::read_dir(server.dir.path()).unwrap().next();
    let folder = folder.unwrap().unwrap().path();
    // Stopped from outside, then added again.
    std::fs::write(folder.join("video.mp4"), VIDEO).unwrap();
    server.video.set("job-1", VideoStatus::Complete);
    server
        .wait_for(&room, |state| {
            serde_json::to_value(state).unwrap() == audio_only()
        })
        .await;
    server.put(&room.host, "video").await;
    assert_eq!(server.delete(&room.host).await.1, json!({"status": "idle"}));

    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Complete);
    let manifest = std::fs::read(folder.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(
        manifest["videos"],
        json!([
            {"file": "video.mp4", "started_at": VIDEO_STARTED_AT},
            {"file": "video-2.mp4", "started_at": VIDEO_STARTED_AT},
        ])
    );
    assert_eq!(
        names(&recording)[2..],
        ["manifest.json", "video.mp4", "video-2.mp4"]
    );
    // Whoever has the finished video does not need its pieces or the original.
    for file in ["video.mp4", "video-2.mp4"] {
        assert_ne!(std::fs::read(folder.join(file)).unwrap(), VIDEO, "{file}");
        for left in ["pieces", "finished"] {
            assert!(
                !folder.join(format!("{file}.{left}")).exists(),
                "{file}.{left}"
            );
        }
    }
}

#[tokio::test]
async fn a_video_that_cannot_be_played_counts_as_lost() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    let folder = std::fs::read_dir(server.dir.path()).unwrap().next();
    let folder = folder.unwrap().unwrap().path();
    // The job says that all is well, but the disk was full.
    std::fs::write(folder.join("video.mp4"), &VIDEO[..VIDEO.len() / 2]).unwrap();
    server.video.set("job-1", VideoStatus::Complete);
    server
        .wait_for(&room, |state| {
            serde_json::to_value(state).unwrap() == audio_only()
        })
        .await;

    server.delete(&room.host).await;
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Lost);
    assert_eq!(names(&recording), ["p1.wav", "mixed.wav", "manifest.json"]);
    // Its pieces are all that is left.
    assert!(folder.join("video.mp4.pieces").exists());
}

#[tokio::test]
async fn a_video_that_cannot_be_finished_is_offered_as_it_was_recorded() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    let folder = std::fs::read_dir(server.dir.path()).unwrap().next();
    let folder = folder.unwrap().unwrap().path();
    // There is no sound for it.
    std::fs::remove_file(folder.join("mixed.wav")).unwrap();
    server.delete(&room.host).await;
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::WithoutSound);
    assert!(names(&recording).contains(&"video.mp4"));
    assert_eq!(std::fs::read(folder.join("video.mp4")).unwrap(), VIDEO);
    for left in ["video.mp4.finished", "video.mp4.pieces"] {
        assert!(!folder.join(left).exists(), "{left}");
    }
    let manifest = std::fs::read(folder.join("manifest.json")).unwrap();
    let manifest: RecordingManifest = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(manifest.videos, []);
}

#[tokio::test]
async fn a_video_whose_start_was_not_answered_is_stopped_during_the_recording() {
    let server = server().await;
    let room = server.room().await;
    server.video.lose_answer.store(true, SeqCst);
    for (n, mode) in [(1, "video"), (2, "video")] {
        // The first call starts the recording, the second is an upgrade.
        let (status, _) = server.put(&room.host, mode).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        server.wait_until_stopped(&format!("job-{n}")).await;
    }
    // One that is asked for and answered goes on.
    server.video.lose_answer.store(false, SeqCst);
    server.record_video(&room).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!server.status_of("job-3").has_ended());
    assert_eq!(server.delete(&room.host).await.1, json!({"status": "idle"}));
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(names(&recording)[3..], ["video-3.mp4"]);
    // Nobody was told about the other two, so nothing of them may stay.
    let folder = server.dir.path().join(&recording.id.0);
    for file in ["video.mp4", "video-2.mp4"] {
        assert!(!folder.join(file).exists(), "{file}");
        assert!(!folder.join(format!("{file}.pieces")).exists(), "{file}");
    }
}

#[tokio::test]
async fn nobody_is_told_that_it_is_over_while_a_video_nobody_knew_of_goes_on() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.video.lose_answer.store(true, SeqCst);
    server.video.ignored_stops.store(usize::MAX, SeqCst);
    server.put(&room.host, "video").await;
    assert_eq!(
        server.delete(&room.host).await.1,
        json!({"status": "stopping"})
    );
    server.video.ignored_stops.store(0, SeqCst);
    server
        .wait_for(&room, |state| *state == RecordingState::Idle)
        .await;
    assert!(server.status_of("job-1").has_ended());
}

#[tokio::test]
async fn a_video_that_begins_after_the_recording_is_stopped() {
    let server = server().await;
    let room = server.room().await;
    server.video.fail_start.store(true, SeqCst);
    server.put(&room.host, "video").await;
    assert_eq!(server.delete(&room.host).await.1, json!({"status": "idle"}));

    // The request was still on its way.
    let started_at = UnixMillis(2_000);
    let late = (
        VideoStatus::Active { started_at },
        server.dir.path().join("late.mp4"),
    );
    let jobs = &server.video.jobs;
    jobs.lock().unwrap().insert("late".into(), late);
    server.wait_until_stopped("late").await;
}

/// The token that Egress gives to the page that it records.
fn page_token(room: &Room, job: &str) -> String {
    let grants = VideoGrants {
        room_join: true,
        room: room.id.0.clone(),
        recorder: true,
        ..Default::default()
    };
    let token = AccessToken::with_api_key(KEY, SECRET).with_identity(job);
    token.with_grants(grants).to_jwt().unwrap()
}

impl Server {
    async fn clock(&self, token: &str) -> (StatusCode, Value) {
        let who = Caller::session(token);
        self.call(Method::POST, "/api/egress/clock", who, None)
            .await
    }
}

#[tokio::test]
async fn only_the_page_of_a_video_job_is_told_where_the_audio_files_are() {
    let server = server().await;
    let room = server.room().await;
    let page = page_token(&room, "job-1");
    assert_eq!(server.clock(&page).await.0, StatusCode::NOT_FOUND);
    server.record_video(&room).await;
    let begin = Instant::now();
    let position = async || {
        let (status, value) = server.clock(&page).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let clock: RecordingClock = serde_json::from_value(value).unwrap();
        clock.position_ms
    };
    let first = position().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let passed = position().await - first;
    assert!(
        (100.0..=begin.elapsed().as_secs_f64() * 1000.0).contains(&passed),
        "{passed}"
    );
    for token in [&room.host.livekit_token.0, &room.host.session_token.0] {
        assert_eq!(server.clock(token).await.0, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn a_video_job_that_shows_no_sign_of_life_is_not_reported_as_recording() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    let told = server.state(&room).await;
    // Its page still asks for the time, so nobody doubts it.
    let page = page_token(&room, "job-1");
    server.clock(&page).await;
    server.video.silent.store(true, SeqCst);
    let begin = Instant::now();
    let mut asked = begin;
    while begin.elapsed() < VIDEO_SILENT * 2 {
        asked = Instant::now();
        server.clock(&page).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(server.last_told(), told);

    // It has not left the room.
    server
        .wait_for(&room, |state| {
            serde_json::to_value(state).unwrap() == recording("audio", true)
        })
        .await;
    assert!(asked.elapsed() >= VIDEO_SILENT, "{:?}", asked.elapsed());
    assert_eq!(server.state(&room).await, server.last_told());
}

#[tokio::test]
async fn a_video_job_whose_page_is_silent_goes_on_as_long_as_it_answers() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    let told = server.state(&room).await;
    tokio::time::sleep(VIDEO_SILENT * 2).await;
    assert_eq!(server.state(&room).await, told);
}

#[tokio::test]
async fn after_a_crash_the_server_ends_what_was_running() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    let server = server.crash().await;
    let reason = FailureReason::Interrupted;
    server
        .wait_for(&room, |state| *state == RecordingState::Failed { reason })
        .await;
    assert_eq!(server.state(&room).await, server.last_told());
    assert!(server.status_of("job-1").has_ended());
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Complete);
    assert_eq!(
        names(&recording),
        ["p1.wav", "mixed.wav", "manifest.json", "video.mp4"]
    );
    // As far as its audio goes.
    assert_eq!(recording.ended_at.0 - recording.started_at.0, 7_000);
    assert!(recording.interrupted);
    assert_eq!(server.put(&room.host, "audio").await.0, StatusCode::OK);
    server.delete(&room.host).await;
    assert!(!server.recordings(&room.host).await[1].interrupted);
}

#[tokio::test]
async fn after_a_power_failure_the_media_server_knows_nothing_any_more() {
    for file_is_there in [false, true] {
        let server = server().await;
        let room = server.room().await;
        server.record_video(&room).await;
        let (_, path) = server.video.jobs.lock().unwrap().remove("job-1").unwrap();
        if file_is_there {
            std::fs::write(path, VIDEO).unwrap();
        }
        server.media.rooms.lock().unwrap().clear();
        let server = server.crash().await;
        let reason = FailureReason::Interrupted;
        server
            .wait_for(&room, |state| *state == RecordingState::Failed { reason })
            .await;
        let recording = server.finished_recordings(&room.host).await.remove(0);
        assert!(recording.interrupted);
        assert_eq!(
            recording.video,
            match file_is_there {
                true => RecordedVideo::Complete,
                false => RecordedVideo::Lost,
            }
        );
    }
}

#[tokio::test]
async fn nothing_is_recorded_that_a_crash_would_make_forgotten() {
    let server = server().await;
    let room = server.room().await;
    let pool = sqlx::PgPool::connect(&server.database).await.unwrap();
    let rename = async |from: &str, to: &str| {
        let rename = format!("alter table {from} rename to {to}");
        let rename = sqlx::query(sqlx::AssertSqlSafe(rename));
        rename.execute(&pool).await.unwrap();
    };
    // The database goes away in the middle of the request.
    rename("recordings", "away").await;
    let (status, _) = server.put(&room.host, "audio").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let reason = FailureReason::CouldNotStart;
    assert_eq!(server.last_told(), RecordingState::Failed { reason });
    assert_eq!(server.audio.stops.load(SeqCst), 1);
    assert_eq!(std::fs::read_dir(server.dir.path()).unwrap().count(), 0);
    rename("away", "recordings").await;

    rename("video_jobs", "away").await;
    let (status, _) = server.put(&room.host, "video").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(server.status_of("job-1").has_ended());
    let told = serde_json::to_value(server.last_told()).unwrap();
    assert_eq!(told, audio_only());
    rename("away", "video_jobs").await;

    server.record_video(&room).await;
    let server = server.crash().await;
    server.wait_for(&room, |state| !state.is_active()).await;
    let recording = server.finished_recordings(&room.host).await.remove(0);
    assert_eq!(names(&recording)[3..], ["video-2.mp4"]);
}

#[tokio::test]
async fn a_video_that_nobody_was_told_about_does_not_survive_a_crash() {
    let mut server = server().await;
    let room = server.room().await;
    for ended in [false, true] {
        server.put(&room.host, "audio").await;
        server.video.lose_answer.store(true, SeqCst);
        server.put(&room.host, "video").await;
        let job = format!("job-{}", server.video.starts.load(SeqCst));
        if ended {
            server.delete(&room.host).await;
        }
        // The request is still on its way.
        let late = server.video.jobs.lock().unwrap().remove(&job).unwrap().1;
        server = server.crash().await;
        server.wait_for(&room, |state| !state.is_active()).await;
        let listed = server.finished_recordings(&room.host).await;
        let recording = listed.last().unwrap();
        assert!(late.starts_with(server.dir.path().join(&recording.id.0)));
        let jobs = &server.video.jobs;
        let begun = (VideoStatus::Starting, late.clone());
        jobs.lock().unwrap().insert(job.clone(), begun);
        server.wait_until_stopped(&job).await;
        for _ in 0..200 {
            if !late.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!late.exists());
        assert!(!late.with_file_name("video.mp4.pieces").exists());
        let recording = &server.recordings(&room.host).await[usize::from(ended)];
        assert_eq!(recording.video, RecordedVideo::None);
        assert_eq!(recording.interrupted, !ended);
    }
}

#[tokio::test]
async fn whoever_is_still_in_the_call_is_told_what_is_true_after_a_restart() {
    let mut server = server().await;
    let room = server.room().await;
    let told = async |server: &Server, wanted: RoomMetadata| {
        for _ in 0..200 {
            if server.media.rooms.lock().unwrap().get(&room.id) == Some(&wanted) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{:?}", server.media.rooms.lock().unwrap());
    };
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let with = |recording: RecordingState| RoomMetadata {
        recording,
        recording_access: RecordingAccess::Everyone,
        guest_entry: GuestEntry::Open,
        text_services: None,
    };
    let interrupted = RecordingState::Failed {
        reason: FailureReason::Interrupted,
    };
    let lost = RecordingState::Failed {
        reason: FailureReason::VideoLost,
    };
    let table = [
        // The recording had ended, but the media server was away when everybody should hear of it.
        (RecordingState::Stopping, interrupted),
        // Nobody has pressed the message away yet.
        (lost.clone(), lost),
        (RecordingState::Idle, RecordingState::Idle),
    ];
    for (before, after) in table {
        let rooms = &server.media.rooms;
        rooms.lock().unwrap().insert(room.id.clone(), with(before));
        server = server.crash().await;
        told(&server, with(after.clone())).await;
        assert_eq!(server.state(&room).await, after);
    }
    // The media server was started again too, and people came back.
    let rooms = &server.media.rooms;
    rooms
        .lock()
        .unwrap()
        .insert(room.id.clone(), RoomMetadata::default());
    server = server.crash().await;
    told(&server, with(RecordingState::Idle)).await;
}

#[tokio::test]
async fn a_recording_whose_folder_is_missing_is_looked_for_again() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    let folder = std::fs::read_dir(server.dir.path()).unwrap().next();
    let folder = folder.unwrap().unwrap().path();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::rename(&folder, elsewhere.path().join("away")).unwrap();
    let server = server.crash().await;
    server.wait_for(&room, |state| !state.is_active()).await;
    assert_eq!(server.recordings(&room.host).await, []);
    std::fs::rename(elsewhere.path().join("away"), &folder).unwrap();
    let server = server.crash().await;
    server
        .wait_for(&room, |state| {
            let reason = FailureReason::Interrupted;
            *state == RecordingState::Failed { reason }
        })
        .await;
    assert!(server.recordings(&room.host).await[0].interrupted);
}

#[tokio::test]
async fn a_video_that_was_being_finished_is_finished_after_a_crash() {
    let mut server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    server.delete(&room.host).await;
    let recording = server.finished_recordings(&room.host).await.remove(0);
    let folder = server.dir.path().join(&recording.id.0);
    let (video, manifest) = (folder.join("video.mp4"), folder.join("manifest.json"));
    let finished = std::fs::read(&video).unwrap();
    let database = sqlx::PgPool::connect(&server.database).await.unwrap();

    // Before it was finished, or just before it was put into its place.
    for last_step in [false, true] {
        std::fs::write(&video, VIDEO).unwrap();
        if last_step {
            std::fs::write(folder.join("video.mp4.finished"), &finished).unwrap();
        } else {
            let json = std::fs::read(&manifest).unwrap();
            let mut without: RecordingManifest = serde_json::from_slice(&json).unwrap();
            without.videos.clear();
            std::fs::write(&manifest, serde_json::to_vec(&without).unwrap()).unwrap();
        }
        sqlx::query("update recordings set video = 'finishing'")
            .execute(&database)
            .await
            .unwrap();
        server = server.crash().await;

        let listed = server.finished_recordings(&room.host).await.remove(0);
        assert_eq!(listed, recording);
        assert_eq!(server.state(&room).await, RecordingState::Idle);
        assert!(std::fs::read(&video).unwrap() == finished, "{last_step}");
    }
}

#[tokio::test]
async fn shutting_down_finishes_the_video_too() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    let server = server.restart().await;
    let recording = server.recordings(&room.host).await.remove(0);
    assert_eq!(recording.video, RecordedVideo::Complete);
    // Nobody pressed stop.
    assert!(recording.interrupted);
    let reason = FailureReason::Interrupted;
    server
        .wait_for(&room, |state| *state == RecordingState::Failed { reason })
        .await;
}

#[tokio::test]
async fn the_recording_ends_when_everyone_has_left() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;

    // Gone for less than the grace period, as on a page reload.
    server.media.everybody_leaves();
    tokio::time::sleep(GRACE / 4).await;
    server.media.connect(&room.host);
    tokio::time::sleep(GRACE * 2).await;
    assert_eq!(server.audio.stops.load(SeqCst), 0);

    server.media.everybody_leaves();
    server
        .wait_for(&room, |state| *state == RecordingState::Idle)
        .await;
    assert_eq!(server.audio.stops.load(SeqCst), 1);
    assert_eq!(server.recordings(&room.host).await.len(), 1);
}

#[tokio::test]
async fn files_are_served_to_the_room_and_nothing_else_is() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "video").await;
    server.delete(&room.host).await;

    let recording = server.finished_recordings(&room.host).await.remove(0);
    let listed: Vec<_> = recording
        .files
        .iter()
        .map(|file| (&*file.name, file.size_bytes, file.kind.clone()))
        .collect();
    let own_file = RecordingFileKind::ParticipantAudio {
        participant_id: ParticipantId("p1".into()),
        display_name: "参加者A".into(),
    };
    assert_eq!(listed[0], ("p1.wav", 8, own_file));
    assert_eq!(listed[1].2, RecordingFileKind::MixedAudio);
    assert_eq!(listed[2].2, RecordingFileKind::Manifest);
    assert_eq!(
        (listed[3].0, &listed[3].2),
        ("video.mp4", &RecordingFileKind::CompositeVideo)
    );

    let session = &room.host;
    let base = format!("/api/recordings/{}/files", recording.id);
    let (status, body) = server
        .call(Method::GET, &format!("{base}/p1.wav"), session, None)
        .await;
    assert_eq!((status, body), (StatusCode::OK, "RIFF-one".into()));
    // The server added the video to the recorder's manifest.
    let (_, manifest) = server
        .call(Method::GET, &format!("{base}/manifest.json"), session, None)
        .await;
    assert_eq!(
        manifest["videos"],
        json!([{"file": "video.mp4", "started_at": VIDEO_STARTED_AT}])
    );

    let ranged = server
        .request(Method::GET, &format!("{base}/p1.wav"), &room.host)
        .header("range", "bytes=5-")
        .send()
        .await
        .unwrap();
    assert_eq!(ranged.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(ranged.text().await.unwrap(), "one");

    // The one refusal without an `ApiError`. Players look at the header.
    let behind = server
        .request(Method::GET, &format!("{base}/p1.wav"), &room.host)
        .header("range", "bytes=8-")
        .send()
        .await
        .unwrap();
    assert_eq!(behind.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(behind.headers()["content-range"], "bytes */8");
    assert_eq!(behind.text().await.unwrap(), "");

    std::fs::write(server.dir.path().join("secret"), b"secret").unwrap();
    for name in [
        "notes.txt",
        "..%2Fsecret",
        "%2E%2E%2Fsecret",
        "..%5Csecret",
        "%2Fetc%2Fpasswd",
        "nothing.wav",
    ] {
        let (status, body) = server
            .call(Method::GET, &format!("{base}/{name}"), session, None)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{name}: {body}");
    }
    let (status, _) = server
        .call(
            Method::GET,
            "/api/recordings/..%2F/files/secret",
            session,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_running_recording_serves_no_files() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    let folder = std::fs::read_dir(server.dir.path()).unwrap().next();
    let id = folder.unwrap().unwrap().file_name().into_string().unwrap();
    let file = format!("/api/recordings/{id}/files/mixed.wav");
    let session = &room.host;
    let get = async || server.call(Method::GET, &file, session, None).await.0;
    assert_eq!(get().await, StatusCode::NOT_FOUND);
    server.delete(&room.host).await;
    assert_eq!(get().await, StatusCode::OK);
}

#[tokio::test]
async fn a_late_word_that_a_video_is_being_finished_does_not_undo_the_finished_one() {
    let server = server().await;
    let room = server.room().await;
    server.record_video(&room).await;
    server.delete(&room.host).await;
    let finished = server.finished_recordings(&room.host).await;
    let late = RecordingSummary {
        video: RecordedVideo::Finishing,
        files: Vec::new(),
        ..finished[0].clone()
    };
    let store = Store::open(&server.database).await.unwrap();
    store.save_recording(&room.id, &late).await.unwrap();
    assert_eq!(server.recordings(&room.host).await, finished);
}

#[tokio::test]
async fn shutting_down_finishes_running_recordings() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.app.control.stop_all().await;
    assert_eq!(server.audio.stops.load(SeqCst), 1);
    assert_eq!(server.recordings(&room.host).await.len(), 1);
    // Nobody would finish it.
    let (status, _) = server.put(&room.host, "audio").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn guests_and_invited_people_get_recordings_only_while_the_host_allows_it() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let recording = server.recordings(&room.host).await.remove(0).id;
    let file = format!("/api/recordings/{recording}/files/mixed.wav");
    let statuses = async |who: &InCall| {
        let (list, _) = server.list(who).await;
        let (file, _) = server.call(Method::GET, &file, who, None).await;
        [list, file]
    };
    let (hosts, everyone) = (RecordingAccess::Hosts, RecordingAccess::Everyone);
    for (access, expected) in [
        (hosts, StatusCode::FORBIDDEN),
        (everyone, StatusCode::OK),
        (hosts, StatusCode::FORBIDDEN),
    ] {
        server.allow(&room.host, access).await;
        for who in [&room.guest, &room.invited] {
            assert_eq!(statuses(who).await, [expected; 2], "{access:?}");
        }
    }
    assert_eq!(server.list(&room.co_host).await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_browser_gets_files_with_the_cookie_from_joining() {
    let server = server().await;
    let room = server.room().await;
    let other = server.room().await;
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let recording = server.recordings(&room.host).await.remove(0).id;
    let cookie = async |invite: &InviteToken| {
        let answer = server
            .request(Method::POST, &format!("/api/invites/{}/join", invite.0), ())
            .json(&json!({"display_name": "Someone"}))
            .send()
            .await
            .unwrap();
        let cookie = answer.headers()[header::SET_COOKIE].to_str().unwrap();
        let (value, rules) = cookie.split_once("; ").unwrap();
        assert_eq!(
            rules,
            "Path=/api/recordings; Max-Age=3600; HttpOnly; SameSite=Strict"
        );
        value.to_owned()
    };
    let guest = cookie(&room.invite).await;
    let stranger = cookie(&other.invite).await;
    assert!(guest.starts_with(&format!("clowdermeet-files-{}=", room.id)));
    let login = |who: &InCall| format!("clowdermeet-login={}", who.somebody().login.0);
    let (host, invited) = (login(&room.host), login(&room.invited));
    let get = async |path: &str, cookies: &str| {
        let request = server.request(Method::GET, path, ());
        let answer = request.header(header::COOKIE, cookies).send().await;
        let answer = answer.unwrap();
        (answer.status(), answer.headers().clone())
    };
    let file = format!("/api/recordings/{recording}/files/mixed.wav");
    // The host has opened the link in another tab without a login, and is the host all the same.
    let both = format!("theme=dark; {guest}; {host}");
    let (status, headers) = get(&file, &both).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(get(&file, &host).await.0, StatusCode::OK);
    assert_eq!(get(&file, &invited).await.0, StatusCode::FORBIDDEN);
    assert_eq!(get(&file, &guest).await.0, StatusCode::FORBIDDEN);
    assert_eq!(get(&file, &stranger).await.0, StatusCode::UNAUTHORIZED);
    server.allow(&room.host, RecordingAccess::Everyone).await;
    assert_eq!(get(&file, &guest).await.0, StatusCode::OK);
    assert_eq!(get(&file, &stranger).await.0, StatusCode::UNAUTHORIZED);
    // It is for players and downloads and good for nothing else.
    let list = format!("/api/rooms/{}/recordings", room.id);
    assert_eq!(get(&list, &guest).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_running_transfer_ends_when_the_permission_does() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let recording = server.recordings(&room.host).await.remove(0).id;
    // Much more than fits between the server and somebody who reads slowly.
    let size = 200_000_000;
    let path = server.dir.path().join(&recording.0).join("mixed.wav");
    std::fs::File::create(path).unwrap().set_len(size).unwrap();
    let file = format!("/api/recordings/{recording}/files/mixed.wav");
    let open = async |who: &InCall| {
        let request = server.request(Method::GET, &file, who);
        let answer = request.send().await.unwrap();
        assert_eq!(answer.content_length(), Some(size));
        answer
    };
    let (mut guest, mut host) = (open(&room.guest).await, open(&room.host).await);
    guest.chunk().await.unwrap().unwrap();
    server.allow(&room.host, RecordingAccess::Hosts).await;
    tokio::time::sleep(FILE_CHECK * 2).await;

    let mut received = 0;
    let broken_off = loop {
        match guest.chunk().await {
            Ok(Some(bytes)) => received += bytes.len() as u64,
            Ok(None) => break false,
            Err(_) => break true,
        }
    };
    assert!(broken_off, "the guest got the whole file");
    assert!(received < size / 2, "{received} bytes");
    let mut received = 0;
    while let Some(bytes) = host.chunk().await.unwrap() {
        received += bytes.len() as u64;
    }
    assert_eq!(received, size);
}
