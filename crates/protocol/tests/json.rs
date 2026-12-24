use std::fmt::Debug;

use clowdermeet_protocol::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// The JSON is the contract, so each case spells it out instead of only comparing Rust with Rust.
#[track_caller]
fn round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: T, expected: Value) {
    assert_eq!(serde_json::to_value(&value).unwrap(), expected);
    assert_eq!(serde_json::from_value::<T>(expected).unwrap(), value);
}

fn recording_video() -> RecordingState {
    RecordingState::Recording {
        mode: RecordingMode::Video,
        started_at: UnixMillis(1_000),
        video_started_at: Some(UnixMillis(2_000)),
        video_lost: false,
    }
}

#[test]
fn create_room() {
    let named = |name: &str, token: &str| NamedInvite {
        name: name.into(),
        token: InviteToken(token.into()),
        url: format!("http://web/join/{token}"),
    };
    round_trip(
        CreateRoomRequest {
            title: "夜のラジオ".into(),
            host_name: "葵".into(),
            co_host_names: vec!["蓮".into()],
            recording_access: RecordingAccess::Everyone,
        },
        json!({
            "title": "夜のラジオ",
            "host_name": "葵",
            "co_host_names": ["蓮"],
            "recording_access": "everyone",
        }),
    );
    round_trip(
        CreateRoomResponse {
            room_id: RoomId("r1".into()),
            invites: RoomInvites {
                host: named("葵", "h"),
                co_hosts: vec![named("蓮", "c")],
                guest: Invite {
                    token: InviteToken("g".into()),
                    url: "http://web/join/g".into(),
                },
            },
        },
        json!({
            "room_id": "r1",
            "invites": {
                "host": { "name": "葵", "token": "h", "url": "http://web/join/h" },
                "co_hosts": [{ "name": "蓮", "token": "c", "url": "http://web/join/c" }],
                "guest": { "token": "g", "url": "http://web/join/g" },
            },
        }),
    );
}

#[test]
fn join() {
    round_trip(
        InviteInfo {
            room_title: "夜のラジオ".into(),
            role: Role::CoHost,
            recording_active: true,
        },
        json!({ "room_title": "夜のラジオ", "role": "co_host", "recording_active": true }),
    );
    round_trip(
        JoinRequest {
            display_name: "蓮".into(),
        },
        json!({ "display_name": "蓮" }),
    );
    round_trip(
        JoinResponse {
            room_id: RoomId("r1".into()),
            room_title: "夜のラジオ".into(),
            participant_id: ParticipantId("p1".into()),
            role: Role::Guest,
            session_token: SessionToken("s".into()),
            livekit_url: "ws://127.0.0.1:7880".into(),
            livekit_token: LivekitToken("l".into()),
            recording: RecordingState::Idle,
            recording_access: RecordingAccess::Hosts,
        },
        json!({
            "room_id": "r1",
            "room_title": "夜のラジオ",
            "participant_id": "p1",
            "role": "guest",
            "session_token": "s",
            "livekit_url": "ws://127.0.0.1:7880",
            "livekit_token": "l",
            "recording": { "status": "idle" },
            "recording_access": "hosts",
        }),
    );
}

#[test]
fn recording_access_setting() {
    round_trip(
        RecordingAccessSetting {
            recording_access: RecordingAccess::Hosts,
        },
        json!({ "recording_access": "hosts" }),
    );
}

#[test]
fn participant_attributes() {
    round_trip(
        ParticipantAttributes { role: Role::CoHost },
        json!({ "role": "co_host" }),
    );
}

#[test]
fn recording_states() {
    round_trip(
        StartRecordingRequest {
            mode: RecordingMode::Audio,
        },
        json!({ "mode": "audio" }),
    );
    round_trip(RecordingState::Idle, json!({ "status": "idle" }));
    round_trip(RecordingState::Starting, json!({ "status": "starting" }));
    round_trip(
        RecordingState::Recording {
            mode: RecordingMode::Audio,
            started_at: UnixMillis(1_000),
            video_started_at: None,
            video_lost: true,
        },
        json!({
            "status": "recording", "mode": "audio", "started_at": 1000, "video_started_at": null,
            "video_lost": true,
        }),
    );
    round_trip(
        recording_video(),
        json!({
            "status": "recording", "mode": "video", "started_at": 1000, "video_started_at": 2000,
            "video_lost": false,
        }),
    );
    round_trip(RecordingState::Stopping, json!({ "status": "stopping" }));
    for (reason, name) in [
        (FailureReason::CouldNotStart, "could_not_start"),
        (FailureReason::AudioIncomplete, "audio_incomplete"),
        (FailureReason::Interrupted, "interrupted"),
        (FailureReason::VideoLost, "video_lost"),
    ] {
        round_trip(
            RecordingState::Failed { reason },
            json!({ "status": "failed", "reason": name }),
        );
    }
}

#[test]
fn recording_list() {
    let file = |name: &str, kind| RecordingFile {
        name: name.into(),
        size_bytes: 7,
        kind,
    };
    round_trip(
        RecordingList {
            recordings: vec![RecordingSummary {
                id: RecordingId("rec1".into()),
                video: RecordedVideo::Complete,
                started_at: UnixMillis(1_000),
                ended_at: UnixMillis(9_000),
                interrupted: true,
                files: vec![
                    file(
                        "p1.wav",
                        RecordingFileKind::ParticipantAudio {
                            participant_id: ParticipantId("p1".into()),
                            display_name: "葵".into(),
                        },
                    ),
                    file("mixed.wav", RecordingFileKind::MixedAudio),
                    file("composite.mp4", RecordingFileKind::CompositeVideo),
                    file("manifest.json", RecordingFileKind::Manifest),
                ],
            }],
        },
        json!({
            "recordings": [{
                "id": "rec1",
                "video": "complete",
                "started_at": 1000,
                "ended_at": 9000,
                "interrupted": true,
                "files": [
                    {
                        "name": "p1.wav",
                        "size_bytes": 7,
                        "kind": {
                            "type": "participant_audio",
                            "participant_id": "p1",
                            "display_name": "葵",
                        },
                    },
                    { "name": "mixed.wav", "size_bytes": 7, "kind": { "type": "mixed_audio" } },
                    { "name": "composite.mp4", "size_bytes": 7, "kind": { "type": "composite_video" } },
                    { "name": "manifest.json", "size_bytes": 7, "kind": { "type": "manifest" } },
                ],
            }],
        }),
    );
}

#[test]
fn recorded_video() {
    round_trip(RecordedVideo::None, json!("none"));
    round_trip(RecordedVideo::Finishing, json!("finishing"));
    round_trip(RecordedVideo::Complete, json!("complete"));
    round_trip(RecordedVideo::WithoutSound, json!("without_sound"));
    round_trip(RecordedVideo::Lost, json!("lost"));
}

#[test]
fn manifest() {
    round_trip(
        RecordingManifest {
            recording_id: RecordingId("rec1".into()),
            room_id: RoomId("r1".into()),
            started_at: UnixMillis(1_000),
            sample_rate: 48_000,
            duration_samples: 480_000,
            participants: vec![AudioTrack {
                participant_id: ParticipantId("p1".into()),
                display_name: "葵".into(),
                file: "p1.wav".into(),
                offset_samples: 4_800,
                gaps: vec![Gap {
                    start_sample: 96_000,
                    length_samples: 960,
                }],
            }],
            mixed_file: "mixed.wav".into(),
            videos: vec![
                CompositeVideo {
                    file: "video.mp4".into(),
                    started_at: UnixMillis(2_000),
                },
                CompositeVideo {
                    file: "video-2.mp4".into(),
                    started_at: UnixMillis(5_000),
                },
            ],
        },
        json!({
            "recording_id": "rec1",
            "room_id": "r1",
            "started_at": 1000,
            "sample_rate": 48000,
            "duration_samples": 480000,
            "participants": [{
                "participant_id": "p1",
                "display_name": "葵",
                "file": "p1.wav",
                "offset_samples": 4800,
                "gaps": [{ "start_sample": 96000, "length_samples": 960 }],
            }],
            "mixed_file": "mixed.wav",
            "videos": [
                { "file": "video.mp4", "started_at": 2000 },
                { "file": "video-2.mp4", "started_at": 5000 },
            ],
        }),
    );
}

#[test]
fn errors() {
    round_trip(
        ApiError {
            code: ErrorCode::Forbidden,
            message: "guests cannot record".into(),
        },
        json!({ "code": "forbidden", "message": "guests cannot record" }),
    );
}

#[test]
fn room_metadata() {
    let metadata = RoomMetadata {
        recording: RecordingState::Stopping,
        recording_access: RecordingAccess::Everyone,
    };
    assert_eq!(
        RoomMetadata::from_json(&metadata.to_json()).unwrap(),
        metadata
    );
    round_trip(
        metadata,
        json!({ "recording": { "status": "stopping" }, "recording_access": "everyone" }),
    );
    let never_set = RoomMetadata::from_json("").unwrap();
    assert_eq!(never_set.recording, RecordingState::Idle);
    assert_eq!(never_set.recording_access, RecordingAccess::Hosts);
    assert!(RoomMetadata::from_json("not json").is_err());
}

#[test]
fn only_hosts_control_recording() {
    assert!(Role::Host.can_control_recording());
    assert!(Role::CoHost.can_control_recording());
    assert!(!Role::Guest.can_control_recording());
}

#[test]
fn guests_see_recordings_only_if_everyone_may() {
    use RecordingAccess::{Everyone, Hosts};
    for access in [Hosts, Everyone] {
        assert!(Role::Host.can_see_recordings(access));
        assert!(Role::CoHost.can_see_recordings(access));
    }
    assert!(!Role::Guest.can_see_recordings(Hosts));
    assert!(Role::Guest.can_see_recordings(Everyone));
}

#[test]
fn only_the_host_changes_who_sees_recordings() {
    assert!(Role::Host.can_change_recording_access());
    assert!(!Role::CoHost.can_change_recording_access());
    assert!(!Role::Guest.can_change_recording_access());
}

#[test]
fn people_are_warned_while_audio_may_be_captured() {
    assert!(RecordingState::Starting.is_active());
    assert!(recording_video().is_active());
    assert!(RecordingState::Stopping.is_active());
    assert!(!RecordingState::Idle.is_active());
    let reason = FailureReason::VideoLost;
    assert!(!RecordingState::Failed { reason }.is_active());
}

#[test]
fn tokens_stay_out_of_debug_output() {
    assert!(!format!("{:?}", InviteToken("letmein".into())).contains("letmein"));
}

#[test]
fn invite_token_is_found_in_what_people_paste() {
    let token = Some(InviteToken("abc_-1".into()));
    assert_eq!(
        InviteToken::from_link("http://127.0.0.1:5183/join/abc_-1"),
        token
    );
    assert_eq!(
        InviteToken::from_link(" http://127.0.0.1:5183/join/abc_-1/?x=1#y\n"),
        token
    );
    assert_eq!(InviteToken::from_link("abc_-1"), token);
    assert_eq!(InviteToken::from_link("  "), None);
}
