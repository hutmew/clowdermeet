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

fn person(id: &str, name: &str) -> Person {
    Person {
        id: AccountId(id.into()),
        display_name: name.into(),
    }
}

fn account() -> Account {
    Account {
        id: AccountId("a1".into()),
        email: "a@example.com".into(),
        display_name: "参加者A".into(),
        is_admin: true,
    }
}

fn account_json() -> Value {
    json!({ "id": "a1", "email": "a@example.com", "display_name": "参加者A", "is_admin": true })
}

#[test]
fn logging_in() {
    round_trip(
        LoginRequest {
            email: "a@example.com".into(),
            password: Password("secret".into()),
        },
        json!({ "email": "a@example.com", "password": "secret" }),
    );
    round_trip(account(), account_json());
}

#[test]
fn own_account() {
    round_trip(
        UpdateOwnAccountRequest {
            display_name: "参加者A".into(),
        },
        json!({ "display_name": "参加者A" }),
    );
    round_trip(
        ChangePasswordRequest {
            current: Password("old".into()),
            new: Password("new".into()),
        },
        json!({ "current": "old", "new": "new" }),
    );
    round_trip(
        LoginList {
            logins: vec![
                LoginEntry {
                    id: LoginId("l1".into()),
                    kind: LoginKind::Browser,
                    label: "Chrome / macOS".into(),
                    created_at: UnixMillis(1_000),
                    last_used_at: UnixMillis(2_000),
                    current: true,
                },
                LoginEntry {
                    id: LoginId("l2".into()),
                    kind: LoginKind::App,
                    label: "clowdermeet アプリ".into(),
                    created_at: UnixMillis(500),
                    last_used_at: UnixMillis(600),
                    current: false,
                },
            ],
        },
        json!({
            "logins": [
                {
                    "id": "l1",
                    "kind": "browser",
                    "label": "Chrome / macOS",
                    "created_at": 1000,
                    "last_used_at": 2000,
                    "current": true,
                },
                {
                    "id": "l2",
                    "kind": "app",
                    "label": "clowdermeet アプリ",
                    "created_at": 500,
                    "last_used_at": 600,
                    "current": false,
                },
            ],
        }),
    );
}

#[test]
fn password_links() {
    round_trip(
        PasswordLinkRequest {
            token: PasswordLinkToken("t".into()),
        },
        json!({ "token": "t" }),
    );
    round_trip(
        PasswordLinkInfo {
            email: "a@example.com".into(),
            display_name: "参加者A".into(),
        },
        json!({ "email": "a@example.com", "display_name": "参加者A" }),
    );
    round_trip(
        SetPasswordRequest {
            token: PasswordLinkToken("t".into()),
            password: Password("secret".into()),
        },
        json!({ "token": "t", "password": "secret" }),
    );
}

#[test]
fn managing_accounts() {
    let managed = || ManagedAccount {
        id: AccountId("a2".into()),
        email: "b@example.com".into(),
        display_name: "参加者B".into(),
        is_admin: false,
        disabled: true,
        has_password: false,
    };
    let managed_json = json!({
        "id": "a2",
        "email": "b@example.com",
        "display_name": "参加者B",
        "is_admin": false,
        "disabled": true,
        "has_password": false,
    });
    round_trip(
        AccountList {
            accounts: vec![managed()],
        },
        json!({ "accounts": [managed_json] }),
    );
    round_trip(
        CreateAccountRequest {
            email: "b@example.com".into(),
            display_name: "参加者B".into(),
        },
        json!({ "email": "b@example.com", "display_name": "参加者B" }),
    );
    round_trip(
        CreateAccountResponse {
            account: managed(),
            password_link: PasswordLink {
                url: "http://web.test/password#t".into(),
            },
        },
        json!({
            "account": managed_json,
            "password_link": { "url": "http://web.test/password#t" },
        }),
    );
    round_trip(
        UpdateAccountRequest {
            email: "b@example.com".into(),
            display_name: "参加者B".into(),
            disabled: true,
        },
        json!({ "email": "b@example.com", "display_name": "参加者B", "disabled": true }),
    );
}

#[test]
fn people() {
    round_trip(
        PeopleList {
            people: vec![person("a2", "参加者B")],
        },
        json!({ "people": [{ "id": "a2", "display_name": "参加者B" }] }),
    );
}

#[test]
fn login_of_the_app() {
    round_trip(
        WebAddress {
            origin: "http://web.test".into(),
        },
        json!({ "origin": "http://web.test" }),
    );
    round_trip(
        AppLoginRequest {
            challenge: "0a".into(),
        },
        json!({ "challenge": "0a" }),
    );
    round_trip(
        AppLoginApproval {
            code: AppLoginCode("c".into()),
        },
        json!({ "code": "c" }),
    );
    round_trip(
        AppLoginTokenRequest {
            code: AppLoginCode("c".into()),
            verifier: AppLoginVerifier("v".into()),
            mark: Some(DeviceMark("m".into())),
        },
        json!({ "code": "c", "verifier": "v", "mark": "m" }),
    );
    round_trip(
        AppPasswordLoginRequest {
            email: "a@example.com".into(),
            password: Password("secret".into()),
            mark: Some(DeviceMark("m".into())),
        },
        json!({ "email": "a@example.com", "password": "secret", "mark": "m" }),
    );
    round_trip(
        AppChangePasswordRequest {
            current: Password("old".into()),
            new: Password("new".into()),
            mark: None,
        },
        json!({ "current": "old", "new": "new", "mark": null }),
    );
    round_trip(
        AppLoginResponse {
            login_token: LoginToken("l".into()),
            account: account(),
            mark: DeviceMark("m".into()),
        },
        json!({ "login_token": "l", "account": account_json(), "mark": "m" }),
    );
    assert_eq!(LOGIN_HEADER, "Clowdermeet-Login");
}

/// An app that has never logged in does not have to say so, nor one from before there were marks.
#[test]
fn a_missing_mark_is_none() {
    let fetch = json!({ "code": "c", "verifier": "v" });
    let fetch: AppLoginTokenRequest = serde_json::from_value(fetch).unwrap();
    assert_eq!(fetch.mark, None);
    let log_in = json!({ "email": "a@example.com", "password": "secret" });
    let log_in: AppPasswordLoginRequest = serde_json::from_value(log_in).unwrap();
    assert_eq!(log_in.mark, None);
    let change = json!({ "current": "old", "new": "new" });
    let change: AppChangePasswordRequest = serde_json::from_value(change).unwrap();
    assert_eq!(change.mark, None);
}

#[test]
fn create_room() {
    round_trip(
        CreateRoomRequest {
            title: "定例ミーティング".into(),
            invited: vec![
                InvitedAccount {
                    account_id: AccountId("a2".into()),
                    co_host: true,
                },
                InvitedAccount {
                    account_id: AccountId("a3".into()),
                    co_host: false,
                },
            ],
            guest_entry: GuestEntry::Closed,
            recording_access: RecordingAccess::Everyone,
        },
        json!({
            "title": "定例ミーティング",
            "invited": [
                { "account_id": "a2", "co_host": true },
                { "account_id": "a3", "co_host": false },
            ],
            "guest_entry": "closed",
            "recording_access": "everyone",
        }),
    );
}

#[test]
fn meetings() {
    let meeting = |role, control| Meeting {
        room_id: RoomId("r1".into()),
        title: "定例ミーティング".into(),
        url: "http://web.test/join/i".into(),
        created_at: UnixMillis(1_000),
        last_used_at: UnixMillis(2_000),
        role,
        host: person("a1", "参加者A"),
        recording_access: RecordingAccess::Hosts,
        people_inside: 3,
        control,
    };
    let control = |link_replaced| MeetingControl {
        guest_entry: GuestEntry::Ask,
        invited: vec![InvitedPerson {
            person: person("a2", "参加者B"),
            co_host: true,
        }],
        link_replaced,
        waiting: 2,
    };
    let replaced = LinkReplaced {
        by: person("a2", "参加者B"),
        at: UnixMillis(1_500),
    };
    let meeting_json = |role: &str, control: Value| {
        json!({
            "room_id": "r1",
            "title": "定例ミーティング",
            "url": "http://web.test/join/i",
            "created_at": 1000,
            "last_used_at": 2000,
            "role": role,
            "host": { "id": "a1", "display_name": "参加者A" },
            "recording_access": "hosts",
            "people_inside": 3,
            "control": control,
        })
    };
    let control_json = |link_replaced: Value| {
        json!({
            "guest_entry": "ask",
            "invited": [
                { "person": { "id": "a2", "display_name": "参加者B" }, "co_host": true },
            ],
            "link_replaced": link_replaced,
            "waiting": 2,
        })
    };
    round_trip(
        MeetingList {
            meetings: vec![
                meeting(Role::Host, Some(control(None))),
                meeting(Role::CoHost, Some(control(Some(replaced)))),
                meeting(Role::Invited, None),
            ],
            more: true,
        },
        json!({
            "meetings": [
                meeting_json("host", control_json(Value::Null)),
                meeting_json("co_host", control_json(json!({
                    "by": { "id": "a2", "display_name": "参加者B" },
                    "at": 1500,
                }))),
                meeting_json("invited", Value::Null),
            ],
            "more": true,
        }),
    );
}

#[test]
fn changing_a_meeting() {
    round_trip(InvitedSetting { co_host: true }, json!({ "co_host": true }));
    round_trip(
        GuestEntrySetting {
            guest_entry: GuestEntry::Open,
        },
        json!({ "guest_entry": "open" }),
    );
    round_trip(
        RemovalRequest {
            participant_id: ParticipantId("p1".into()),
            guest_entry: Some(GuestEntry::Ask),
        },
        json!({ "participant_id": "p1", "guest_entry": "ask" }),
    );
    round_trip(
        RemovalRequest {
            participant_id: ParticipantId("p1".into()),
            guest_entry: None,
        },
        json!({ "participant_id": "p1", "guest_entry": null }),
    );
}

#[test]
fn guest_entry() {
    round_trip(GuestEntry::Open, json!("open"));
    round_trip(GuestEntry::Ask, json!("ask"));
    round_trip(GuestEntry::Closed, json!("closed"));
    assert_eq!(GuestEntry::default(), GuestEntry::Ask);
}

#[test]
fn asking_to_come_in() {
    round_trip(
        EntryRequestForm {
            display_name: "参加者C".into(),
        },
        json!({ "display_name": "参加者C" }),
    );
    round_trip(
        EntryRequestCreated {
            request: RequestToken("q".into()),
        },
        json!({ "request": "q" }),
    );
    round_trip(
        EntryRequestProof {
            request: RequestToken("q".into()),
        },
        json!({ "request": "q" }),
    );
    round_trip(EntryAnswer::Waiting, json!({ "status": "waiting" }));
    round_trip(
        EntryAnswer::LetIn {
            recording_active: true,
        },
        json!({ "status": "let_in", "recording_active": true }),
    );
    round_trip(EntryAnswer::Refused, json!({ "status": "refused" }));
    round_trip(EntryAnswer::Closed, json!({ "status": "closed" }));
    round_trip(EntryAnswer::Ended, json!({ "status": "ended" }));
}

#[test]
fn answering_requests() {
    let request = |id: &str, name: &str, account: Option<&str>| EntryRequest {
        id: EntryRequestId(id.into()),
        display_name: name.into(),
        account_name: account.map(Into::into),
        asked_at: UnixMillis(1_000),
    };
    round_trip(
        EntryRequestList {
            requests: vec![
                request("e1", "参加者C", None),
                request("e2", "参加者D", Some("参加者E")),
            ],
        },
        json!({
            "requests": [
                { "id": "e1", "display_name": "参加者C", "account_name": null, "asked_at": 1000 },
                { "id": "e2", "display_name": "参加者D", "account_name": "参加者E", "asked_at": 1000 },
            ],
        }),
    );
    round_trip(
        EntryDecision {
            requests: vec![EntryRequestId("e1".into()), EntryRequestId("e2".into())],
            let_in: false,
        },
        json!({ "requests": ["e1", "e2"], "let_in": false }),
    );
}

#[test]
fn join() {
    round_trip(
        InviteInfo {
            room_title: "定例ミーティング".into(),
            role: Role::CoHost,
            entry: GuestEntry::Open,
            recording_active: Some(true),
            logged_in_as: Some("参加者B".into()),
        },
        json!({
            "room_title": "定例ミーティング",
            "role": "co_host",
            "entry": "open",
            "recording_active": true,
            "logged_in_as": "参加者B",
        }),
    );
    round_trip(
        InviteInfo {
            room_title: "定例ミーティング".into(),
            role: Role::Guest,
            entry: GuestEntry::Ask,
            recording_active: None,
            logged_in_as: None,
        },
        json!({
            "room_title": "定例ミーティング",
            "role": "guest",
            "entry": "ask",
            "recording_active": null,
            "logged_in_as": null,
        }),
    );
    round_trip(
        JoinRequest {
            display_name: "参加者B".into(),
            request: None,
        },
        json!({ "display_name": "参加者B", "request": null }),
    );
    round_trip(
        JoinRequest {
            display_name: "参加者C".into(),
            request: Some(RequestToken("q".into())),
        },
        json!({ "display_name": "参加者C", "request": "q" }),
    );
    round_trip(
        JoinResponse {
            room_id: RoomId("r1".into()),
            room_title: "定例ミーティング".into(),
            participant_id: ParticipantId("p1".into()),
            role: Role::Invited,
            logged_in_as: Some("参加者B".into()),
            session_token: SessionToken("s".into()),
            livekit_url: "ws://127.0.0.1:7880".into(),
            livekit_token: LivekitToken("l".into()),
            recording: RecordingState::Idle,
            recording_access: RecordingAccess::Hosts,
            guest_entry: GuestEntry::Ask,
        },
        json!({
            "room_id": "r1",
            "room_title": "定例ミーティング",
            "participant_id": "p1",
            "role": "invited",
            "logged_in_as": "参加者B",
            "session_token": "s",
            "livekit_url": "ws://127.0.0.1:7880",
            "livekit_token": "l",
            "recording": { "status": "idle" },
            "recording_access": "hosts",
            "guest_entry": "ask",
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
    for (role, name) in [
        (Role::Host, "host"),
        (Role::CoHost, "co_host"),
        (Role::Invited, "invited"),
        (Role::Guest, "guest"),
    ] {
        round_trip(ParticipantAttributes { role }, json!({ "role": name }));
    }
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
                            display_name: "参加者A".into(),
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
                            "display_name": "参加者A",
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
                display_name: "参加者A".into(),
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
                "display_name": "参加者A",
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
    for (code, name) in [
        (ErrorCode::InvalidRequest, "invalid_request"),
        (ErrorCode::WeakPassword, "weak_password"),
        (ErrorCode::Unauthorized, "unauthorized"),
        (ErrorCode::LoginRequired, "login_required"),
        (ErrorCode::LoginFailed, "login_failed"),
        (ErrorCode::Forbidden, "forbidden"),
        (ErrorCode::MustAsk, "must_ask"),
        (ErrorCode::EntryClosed, "entry_closed"),
        (ErrorCode::NotFound, "not_found"),
        (ErrorCode::Conflict, "conflict"),
        (ErrorCode::WaitingFull, "waiting_full"),
        (ErrorCode::TooManyAttempts, "too_many_attempts"),
        (ErrorCode::Internal, "internal"),
        (ErrorCode::Unavailable, "unavailable"),
    ] {
        round_trip(code, json!(name));
    }
}

#[test]
fn room_metadata() {
    let metadata = RoomMetadata {
        recording: RecordingState::Stopping,
        recording_access: RecordingAccess::Everyone,
        guest_entry: GuestEntry::Open,
    };
    assert_eq!(
        RoomMetadata::from_json(&metadata.to_json()).unwrap(),
        metadata
    );
    round_trip(
        metadata,
        json!({
            "recording": { "status": "stopping" },
            "recording_access": "everyone",
            "guest_entry": "open",
        }),
    );
    let never_set = RoomMetadata::from_json("").unwrap();
    assert_eq!(never_set.recording, RecordingState::Idle);
    assert_eq!(never_set.recording_access, RecordingAccess::Hosts);
    assert_eq!(never_set.guest_entry, GuestEntry::Ask);
    assert!(RoomMetadata::from_json("not json").is_err());
}

/// The media server can still have such a room when a new version of our server starts.
#[test]
fn room_metadata_from_before_guest_entry() {
    let old = r#"{"recording":{"status":"starting"},"recording_access":"everyone"}"#;
    assert_eq!(
        RoomMetadata::from_json(old).unwrap(),
        RoomMetadata {
            recording: RecordingState::Starting,
            recording_access: RecordingAccess::Everyone,
            guest_entry: GuestEntry::Ask,
        },
    );
}

const ROLES: [Role; 4] = [Role::Host, Role::CoHost, Role::Invited, Role::Guest];

#[test]
fn what_each_role_may_do() {
    use RecordingAccess::{Everyone, Hosts};
    // In the order of `ROLES`.
    let may = |rule: &dyn Fn(Role) -> bool| ROLES.map(rule);
    let hosts = [true, true, false, false];
    let host_alone = [true, false, false, false];

    assert_eq!(may(&Role::can_control_recording), hosts);
    assert_eq!(may(&|role| role.can_see_recordings(Hosts)), hosts);
    assert_eq!(may(&|role| role.can_see_recordings(Everyone)), [true; 4]);
    assert_eq!(may(&Role::can_manage_entry), hosts);
    assert_eq!(may(&Role::can_change_recording_access), host_alone);
}

#[test]
fn who_can_take_out_whom() {
    // The other person's role is in the order of `ROLES`.
    for (role, others) in [
        (Role::Host, [false, true, true, true]),
        (Role::CoHost, [false, false, false, true]),
        (Role::Invited, [false; 4]),
        (Role::Guest, [false; 4]),
    ] {
        assert_eq!(
            ROLES.map(|other| role.can_remove(other)),
            others,
            "{role:?}"
        );
    }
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
fn secrets_stay_out_of_debug_output() {
    let secret = || "letmein".to_owned();
    for shown in [
        format!("{:?}", InviteToken(secret())),
        format!("{:?}", SessionToken(secret())),
        format!("{:?}", LivekitToken(secret())),
        format!("{:?}", LoginToken(secret())),
        format!("{:?}", DeviceMark(secret())),
        format!("{:?}", Password(secret())),
        format!("{:?}", PasswordLinkToken(secret())),
        format!("{:?}", RequestToken(secret())),
        format!("{:?}", AppLoginCode(secret())),
        format!("{:?}", AppLoginVerifier(secret())),
        format!("{:?}", PasswordLink { url: secret() }),
    ] {
        assert!(!shown.contains("letmein"), "{shown}");
    }
}

#[test]
fn invite_token_is_found_in_what_people_paste() {
    // The second one is of a meeting from before there were accounts.
    for text in ["0123456789abcdef".repeat(4), "0123456789abcdef".repeat(2)] {
        let token = Some(InviteToken(text.clone()));
        for pasted in [
            format!("http://127.0.0.1:5183/join/{text}"),
            format!(" http://127.0.0.1:5183/join/{text}/?x=1#y\n"),
            text,
        ] {
            assert_eq!(InviteToken::from_link(&pasted), token, "{pasted}");
        }
    }
}

#[test]
fn what_cannot_be_an_invite_token_is_none() {
    let digits = "0123456789abcdef".repeat(4);
    for pasted in [
        "  ".to_owned(),
        "abc".to_owned(),
        "明日の会議".to_owned(),
        "https://meet.example.com/".to_owned(),
        "https://meet.example.com/join/".to_owned(),
        format!("https://meet.example.com/password#{digits}"),
        // Broken off, one digit too many, and with something behind it.
        format!("https://meet.example.com/join/{}", &digits[..63]),
        format!("https://meet.example.com/join/{digits}0"),
        format!("https://meet.example.com/join/{digits}。"),
        // As long as a token, but the server does not use these letters.
        digits.to_uppercase(),
        digits.replace('f', "g"),
        digits.replace('f', "_"),
        digits.replace('f', "\0"),
        // 64 bytes, and 64 characters.
        format!("{}a", "あ".repeat(21)),
        "０".repeat(64),
    ] {
        assert_eq!(InviteToken::from_link(&pasted), None, "{pasted:?}");
    }
}
