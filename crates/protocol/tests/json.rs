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
        email_proven: true,
    }
}

fn account_json() -> Value {
    json!({
        "id": "a1",
        "email": "a@example.com",
        "display_name": "参加者A",
        "is_admin": true,
        "email_proven": true,
    })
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
        email_proven: false,
    };
    let managed_json = json!({
        "id": "a2",
        "email": "b@example.com",
        "display_name": "参加者B",
        "is_admin": false,
        "disabled": true,
        "has_password": false,
        "email_proven": false,
    });
    round_trip(
        AccountList {
            accounts: vec![managed()],
        },
        json!({ "accounts": [managed_json] }),
    );
    round_trip(
        UpdateAccountRequest {
            disabled: Some(false),
            is_admin: Some(true),
            current_password: Some(Password("secret".into())),
            mark: Some(DeviceMark("m".into())),
        },
        json!({
            "disabled": false, "is_admin": true, "current_password": "secret", "mark": "m",
        }),
    );
}

#[test]
fn people() {
    round_trip(
        PeopleList {
            people: vec![
                KnownPerson {
                    email: "b@example.com".into(),
                    display_name: Some("参加者B".into()),
                },
                KnownPerson {
                    email: "c@example.com".into(),
                    display_name: None,
                },
            ],
        },
        json!({
            "people": [
                { "email": "b@example.com", "display_name": "参加者B" },
                { "email": "c@example.com", "display_name": null },
            ],
        }),
    );
}

#[test]
fn what_the_login_page_knows() {
    for (registering, name) in [
        (RegisteringOffer::Link, "link"),
        (RegisteringOffer::Free, "free"),
        (RegisteringOffer::Closed, "closed"),
    ] {
        round_trip(
            LoginOptions {
                registering,
                mail: true,
                contact: Some("help@example.com".into()),
                texts: true,
            },
            json!({
                "registering": name, "mail": true, "contact": "help@example.com", "texts": true,
            }),
        );
    }
    round_trip(
        LoginOptions {
            registering: RegisteringOffer::Link,
            mail: false,
            contact: None,
            texts: false,
        },
        json!({ "registering": "link", "mail": false, "contact": null, "texts": false }),
    );
}

#[test]
fn registering() {
    round_trip(
        RegistrationLinkRequest {
            link: RegistrationLinkToken("k".into()),
        },
        json!({ "link": "k" }),
    );
    round_trip(
        RegistrationRequest {
            email: "a@example.com".into(),
            link: Some(RegistrationLinkToken("k".into())),
        },
        json!({ "email": "a@example.com", "link": "k" }),
    );
    round_trip(
        FinishRegistrationRequest {
            proof: ProofToken("p".into()),
            display_name: "参加者A".into(),
            password: Password("secret".into()),
        },
        json!({ "proof": "p", "display_name": "参加者A", "password": "secret" }),
    );
    round_trip(
        AppFinishRegistrationRequest {
            proof: ProofToken("p".into()),
            display_name: "参加者A".into(),
            password: Password("secret".into()),
            mark: Some(DeviceMark("m".into())),
        },
        json!({ "proof": "p", "display_name": "参加者A", "password": "secret", "mark": "m" }),
    );
}

#[test]
fn proving_an_address() {
    round_trip(
        ProofStarted {
            proof: ProofToken("p".into()),
            needs_code: true,
        },
        json!({ "proof": "p", "needs_code": true }),
    );
    round_trip(
        CodeRequest {
            proof: ProofToken("p".into()),
            code: MailCode("1234 5678".into()),
        },
        json!({ "proof": "p", "code": "1234 5678" }),
    );
    round_trip(
        ProofRequest {
            proof: ProofToken("p".into()),
            mark: Some(DeviceMark("m".into())),
        },
        json!({ "proof": "p", "mark": "m" }),
    );
}

#[test]
fn a_new_password_by_mail() {
    round_trip(
        PasswordResetRequest {
            email: "a@example.com".into(),
            mark: Some(DeviceMark("m".into())),
        },
        json!({ "email": "a@example.com", "mark": "m" }),
    );
    round_trip(
        FinishPasswordResetRequest {
            proof: ProofToken("p".into()),
            password: Password("secret".into()),
        },
        json!({ "proof": "p", "password": "secret" }),
    );
    round_trip(
        AppFinishPasswordResetRequest {
            proof: ProofToken("p".into()),
            password: Password("secret".into()),
            mark: Some(DeviceMark("m".into())),
        },
        json!({ "proof": "p", "password": "secret", "mark": "m" }),
    );
}

#[test]
fn a_new_address() {
    round_trip(
        NewEmailRequest {
            email: "b@example.com".into(),
            current_password: Some(Password("secret".into())),
            mark: Some(DeviceMark("m".into())),
        },
        json!({ "email": "b@example.com", "current_password": "secret", "mark": "m" }),
    );
    round_trip(
        FinishNewEmailRequest {
            proof: ProofToken("p".into()),
            code: Some(MailCode("12345678".into())),
        },
        json!({ "proof": "p", "code": "12345678" }),
    );
}

#[test]
fn who_may_register() {
    for (who, name) in [
        (WhoMayRegister::Link, "link"),
        (WhoMayRegister::Domains, "domains"),
        (WhoMayRegister::Anybody, "anybody"),
        (WhoMayRegister::Nobody, "nobody"),
    ] {
        round_trip(who, json!(name));
    }
    round_trip(
        RegisteringSettings {
            who: WhoMayRegister::Domains,
            domains: vec!["example.com".into()],
            mail: true,
        },
        json!({ "who": "domains", "domains": ["example.com"], "mail": true }),
    );
    round_trip(
        RegisteringChange {
            who: WhoMayRegister::Nobody,
            domains: Vec::new(),
        },
        json!({ "who": "nobody", "domains": [] }),
    );
}

fn registration_link() -> RegistrationLinkEntry {
    RegistrationLinkEntry {
        id: RegistrationLinkId("k1".into()),
        made_by: person("a1", "参加者A"),
        created_at: UnixMillis(1_000),
        expires_at: UnixMillis(2_000),
        max_uses: 10,
        uses: 3,
        ending: "3f9a".into(),
    }
}

#[test]
fn registration_links() {
    round_trip(
        NewRegistrationLink { max_uses: 10 },
        json!({ "max_uses": 10 }),
    );
    let link_json = json!({
        "id": "k1",
        "made_by": { "id": "a1", "display_name": "参加者A" },
        "created_at": 1000,
        "expires_at": 2000,
        "max_uses": 10,
        "uses": 3,
        "ending": "3f9a",
    });
    round_trip(
        RegistrationLinkList {
            links: vec![registration_link()],
        },
        json!({ "links": [link_json] }),
    );
    round_trip(
        RegistrationLinkCreated {
            link: registration_link(),
            url: "http://web.test/register#k".into(),
        },
        json!({ "link": link_json, "url": "http://web.test/register#k" }),
    );
}

/// Whoever leaves something out that can be missing does not have to say so.
#[test]
fn what_can_be_missing_in_a_request() {
    fn read<T: DeserializeOwned>(sent: Value) -> T {
        serde_json::from_value(sent).unwrap()
    }
    let register: RegistrationRequest = read(json!({ "email": "a@example.com" }));
    assert_eq!(register.link, None);
    let reset: PasswordResetRequest = read(json!({ "email": "a@example.com" }));
    assert_eq!(reset.mark, None);
    let again: ProofRequest = read(json!({ "proof": "p" }));
    assert_eq!(again.mark, None);
    let sent = json!({ "proof": "p", "display_name": "参加者A", "password": "secret" });
    let finish: AppFinishRegistrationRequest = read(sent);
    assert_eq!(finish.mark, None);
    let finish: AppFinishPasswordResetRequest = read(json!({ "proof": "p", "password": "secret" }));
    assert_eq!(finish.mark, None);
    let new: NewEmailRequest = read(json!({ "email": "a@example.com" }));
    assert_eq!((new.current_password, new.mark), (None, None));
    let finish: FinishNewEmailRequest = read(json!({ "proof": "p" }));
    assert_eq!(finish.code, None);
    // Whatever is not sent stays as it is.
    let update: UpdateAccountRequest = read(json!({}));
    assert_eq!(update, UpdateAccountRequest::default());
    let update: UpdateAccountRequest = read(json!({ "disabled": true }));
    assert_eq!((update.disabled, update.is_admin), (Some(true), None));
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
                InvitedAddress {
                    email: "b@example.com".into(),
                    co_host: true,
                },
                InvitedAddress {
                    email: "c@example.com".into(),
                    co_host: false,
                },
            ],
            guest_entry: GuestEntry::Closed,
            recording_access: RecordingAccess::Everyone,
        },
        json!({
            "title": "定例ミーティング",
            "invited": [
                { "email": "b@example.com", "co_host": true },
                { "email": "c@example.com", "co_host": false },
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
        texts: true,
        control,
    };
    let control = |link_replaced| MeetingControl {
        guest_entry: GuestEntry::Ask,
        invited: vec![
            InvitedPerson {
                id: InvitedId("i1".into()),
                email: Some("b@example.com".into()),
                display_name: Some("参加者B".into()),
                co_host: true,
            },
            InvitedPerson {
                id: InvitedId("i2".into()),
                email: None,
                display_name: None,
                co_host: false,
            },
        ],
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
            "texts": true,
            "control": control,
        })
    };
    let control_json = |link_replaced: Value| {
        json!({
            "guest_entry": "ask",
            "invited": [
                {
                    "id": "i1",
                    "email": "b@example.com",
                    "display_name": "参加者B",
                    "co_host": true,
                },
                { "id": "i2", "email": null, "display_name": null, "co_host": false },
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
            text_services: Some(text_services()),
        },
        json!({
            "room_title": "定例ミーティング",
            "role": "co_host",
            "entry": "open",
            "recording_active": true,
            "logged_in_as": "参加者B",
            "text_services": text_services_json(),
        }),
    );
    round_trip(
        InviteInfo {
            room_title: "定例ミーティング".into(),
            role: Role::Guest,
            entry: GuestEntry::Ask,
            recording_active: None,
            logged_in_as: None,
            text_services: None,
        },
        json!({
            "room_title": "定例ミーティング",
            "role": "guest",
            "entry": "ask",
            "recording_active": null,
            "logged_in_as": null,
            "text_services": null,
        }),
    );
    round_trip(
        JoinRequest {
            display_name: "参加者B".into(),
            request: None,
            names_services: false,
        },
        json!({ "display_name": "参加者B", "request": null, "names_services": false }),
    );
    round_trip(
        JoinRequest {
            display_name: "参加者C".into(),
            request: Some(RequestToken("q".into())),
            names_services: true,
        },
        json!({ "display_name": "参加者C", "request": "q", "names_services": true }),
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
                texts: RecordingTexts::default(),
            }],
            text_services: Some(text_services()),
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
                "texts": {
                    "told_speech": false,
                    "told_summary": false,
                    "speech_by_host": false,
                    "summary_by_host": false,
                    "transcript": { "status": "none" },
                    "summary": { "status": "none" },
                    "version": "",
                },
            }],
            "text_services": text_services_json(),
        }),
    );
}

fn text_services() -> TextServices {
    let service = |name: &str, outside| TextService {
        name: name.into(),
        outside,
    };
    TextServices {
        speech: service("ElevenLabs", true),
        summary: Some(service("Anthropic", true)),
    }
}

fn text_services_json() -> Value {
    json!({
        "speech": { "name": "ElevenLabs", "outside": true },
        "summary": { "name": "Anthropic", "outside": true },
    })
}

#[test]
fn services_for_texts() {
    round_trip(text_services(), text_services_json());
    let speech = TextService {
        name: "Microsoft Azure".into(),
        outside: false,
    };
    round_trip(
        TextServices {
            speech,
            summary: None,
        },
        json!({ "speech": { "name": "Microsoft Azure", "outside": false }, "summary": null }),
    );
}

#[test]
fn texts_of_a_recording() {
    round_trip(
        RecordingTexts::default(),
        json!({
            "told_speech": false,
            "told_summary": false,
            "speech_by_host": false,
            "summary_by_host": false,
            "transcript": { "status": "none" },
            "summary": { "status": "none" },
            "version": "",
        }),
    );
    round_trip(
        RecordingTexts {
            told_speech: true,
            told_summary: false,
            speech_by_host: false,
            summary_by_host: true,
            transcript: TranscriptState::Complete {
                lines: 132,
                has_holes: true,
                may_fill: true,
                making: Some(Making {
                    whole: false,
                    state: MakingState::Working { percent: 40 },
                }),
            },
            summary: SummaryState::Complete,
            version: "t1-3-9000".into(),
        },
        json!({
            "told_speech": true,
            "told_summary": false,
            "speech_by_host": false,
            "summary_by_host": true,
            "transcript": {
                "status": "complete",
                "lines": 132,
                "has_holes": true,
                "may_fill": true,
                "making": { "whole": false, "state": { "status": "working", "percent": 40 } },
            },
            "summary": { "status": "complete" },
            "version": "t1-3-9000",
        }),
    );
}

#[test]
fn states_of_texts() {
    round_trip(TranscriptState::Waiting, json!({ "status": "waiting" }));
    round_trip(
        TranscriptState::Working { percent: 7 },
        json!({ "status": "working", "percent": 7 }),
    );
    round_trip(
        TranscriptState::Complete {
            lines: 0,
            has_holes: false,
            may_fill: false,
            making: None,
        },
        json!({
            "status": "complete", "lines": 0, "has_holes": false, "may_fill": false, "making": null,
        }),
    );
    let (reason, again_at) = (TextFailure::DailyLimit, Some(UnixMillis(9_000)));
    let failed = json!({ "status": "failed", "reason": "daily_limit", "again_at": 9000 });
    round_trip(TranscriptState::Failed { reason, again_at }, failed.clone());
    round_trip(MakingState::Failed { reason, again_at }, failed.clone());
    round_trip(SummaryState::Failed { reason, again_at }, failed);
    round_trip(
        Making {
            whole: true,
            state: MakingState::Waiting,
        },
        json!({ "whole": true, "state": { "status": "waiting" } }),
    );
    round_trip(SummaryState::Working, json!({ "status": "working" }));
    for (reason, name) in [
        (TextFailure::ServiceRefused, "service_refused"),
        (TextFailure::ServiceLimit, "service_limit"),
        (TextFailure::ServiceUnavailable, "service_unavailable"),
        (TextFailure::ServiceChanged, "service_changed"),
        (TextFailure::NoService, "no_service"),
        (TextFailure::DailyLimit, "daily_limit"),
        (TextFailure::FilesMissing, "files_missing"),
        (TextFailure::TooLong, "too_long"),
        (TextFailure::Declined, "declined"),
        (TextFailure::Internal, "internal"),
    ] {
        round_trip(reason, json!(name));
    }
}

#[test]
fn transcript() {
    let (first, second) = (ParticipantId("p1".into()), ParticipantId("p2".into()));
    round_trip(
        Transcript {
            room_title: "定例ミーティング".into(),
            recording: RecordingSummary {
                id: RecordingId("rec1".into()),
                video: RecordedVideo::None,
                started_at: UnixMillis(1_000),
                ended_at: UnixMillis(9_000),
                interrupted: false,
                files: Vec::new(),
                texts: RecordingTexts::default(),
            },
            text_services: Some(text_services()),
            terms: vec!["田んぼの生き物図鑑".into()],
            speakers: vec![Speaker {
                participant_id: first.clone(),
                display_name: "参加者A".into(),
            }],
            lines: vec![TranscriptLine {
                id: LineId(7),
                participant_id: first.clone(),
                start_ms: 3_000,
                end_ms: 4_500,
                text: "こんばんは。".into(),
                corrected: true,
            }],
            holes: vec![Hole {
                participant_id: second,
                start_ms: 5_000,
                end_ms: 6_000,
            }],
            summary: Some(Summary {
                made_at: UnixMillis(20_000),
                outdated: true,
                overview: "あいさつをした。".into(),
                topics: vec![Topic {
                    title: "あいさつ".into(),
                    text: "はじめに名乗った。".into(),
                    start_ms: Some(3_000),
                }],
                mentions: vec![Mention {
                    name: "田んぼの生き物図鑑".into(),
                    note: "子どものころに読んだ本".into(),
                    start_ms: None,
                }],
                decisions: vec![Decision {
                    text: "また集まる".into(),
                    start_ms: Some(4_000),
                }],
                actions: vec![NextAction {
                    text: "写真を送る".into(),
                    who: Some("参加者A".into()),
                    start_ms: None,
                }],
            }),
        },
        json!({
            "room_title": "定例ミーティング",
            "recording": {
                "id": "rec1",
                "video": "none",
                "started_at": 1000,
                "ended_at": 9000,
                "interrupted": false,
                "files": [],
                "texts": {
                    "told_speech": false,
                    "told_summary": false,
                    "speech_by_host": false,
                    "summary_by_host": false,
                    "transcript": { "status": "none" },
                    "summary": { "status": "none" },
                    "version": "",
                },
            },
            "text_services": text_services_json(),
            "terms": ["田んぼの生き物図鑑"],
            "speakers": [{ "participant_id": "p1", "display_name": "参加者A" }],
            "lines": [{
                "id": 7,
                "participant_id": "p1",
                "start_ms": 3000,
                "end_ms": 4500,
                "text": "こんばんは。",
                "corrected": true,
            }],
            "holes": [{ "participant_id": "p2", "start_ms": 5000, "end_ms": 6000 }],
            "summary": {
                "made_at": 20000,
                "outdated": true,
                "overview": "あいさつをした。",
                "topics": [
                    { "title": "あいさつ", "text": "はじめに名乗った。", "start_ms": 3000 },
                ],
                "mentions": [{
                    "name": "田んぼの生き物図鑑",
                    "note": "子どものころに読んだ本",
                    "start_ms": null,
                }],
                "decisions": [{ "text": "また集まる", "start_ms": 4000 }],
                "actions": [{ "text": "写真を送る", "who": "参加者A", "start_ms": null }],
            },
        }),
    );
}

#[test]
fn ordering_and_correcting_texts() {
    round_trip(
        MakeTranscriptRequest {
            terms: vec!["参加者A".into()],
            summary: true,
            replace: false,
            shown: text_services(),
        },
        json!({
            "terms": ["参加者A"],
            "summary": true,
            "replace": false,
            "shown": text_services_json(),
        }),
    );
    round_trip(
        TextOrder {
            shown: text_services(),
        },
        json!({ "shown": text_services_json() }),
    );
    round_trip(
        CorrectionRequest {
            lines: vec![Correction {
                id: LineId(7),
                text: "こんばんは。".into(),
                was: "こんばんわ。".into(),
            }],
        },
        json!({ "lines": [{ "id": 7, "text": "こんばんは。", "was": "こんばんわ。" }] }),
    );
    round_trip(
        Corrected {
            lines: vec![TranscriptLine {
                id: LineId(7),
                participant_id: ParticipantId("p1".into()),
                start_ms: 0,
                end_ms: 1,
                text: "こんばんは。".into(),
                corrected: true,
            }],
            late: vec![LineId(8)],
        },
        json!({
            "lines": [{
                "id": 7, "participant_id": "p1", "start_ms": 0, "end_ms": 1, "text": "こんばんは。",
                "corrected": true,
            }],
            "late": [8],
        }),
    );
}

/// An app from before cannot show to whom something may go, and does not say so either.
#[test]
fn what_is_set_for_texts() {
    round_trip(
        ServiceSettings {
            speech: SpeechSetting {
                fixed: Some(FixedSpeech {
                    service: SpeechService::ElevenLabs,
                    hours_per_day: Some(20),
                }),
                saved: Some(SavedSpeech {
                    service: SpeechService::Azure,
                    resource: Some("my-resource".into()),
                    ending: Some(Ending("wxyz".into())),
                    hours_per_day: None,
                }),
            },
            summary: SummarySetting {
                fixed: Some(FixedSummary {
                    service: SummaryService::Google,
                    model: None,
                    tokens_per_day: Some(TOKENS_PER_DAY),
                }),
                saved: Some(SavedSummary {
                    service: SummaryService::OpenAi,
                    model: "gpt-5".into(),
                    usual_model: false,
                    model_of: Some(SummaryService::Anthropic),
                    ending: None,
                    tokens_per_day: None,
                }),
            },
            ready: true,
        },
        json!({
            "speech": {
                "fixed": { "service": "elevenlabs", "hours_per_day": 20 },
                "saved": {
                    "service": "azure",
                    "resource": "my-resource",
                    "ending": "wxyz",
                    "hours_per_day": null,
                },
            },
            "summary": {
                "fixed": { "service": "google", "model": null, "tokens_per_day": 2_500_000 },
                "saved": {
                    "service": "openai",
                    "model": "gpt-5",
                    "usual_model": false,
                    "model_of": "anthropic",
                    "ending": null,
                    "tokens_per_day": null,
                },
            },
            "ready": true,
        }),
    );
}

#[test]
fn setting_a_service() {
    round_trip(
        SpeechChange {
            setting: Some(NewSpeech {
                service: SpeechService::Azure,
                resource: Some("my-resource".into()),
                key: Some(ServiceKey("a key of the tests".into())),
                hours_per_day: Some(5),
            }),
            current_password: Password("secret".into()),
            mark: Some(DeviceMark("m".into())),
        },
        json!({
            "setting": {
                "service": "azure",
                "resource": "my-resource",
                "key": "a key of the tests",
                "hours_per_day": 5,
            },
            "current_password": "secret",
            "mark": "m",
        }),
    );
    round_trip(
        SummaryChange {
            setting: Some(NewSummary {
                service: SummaryService::Anthropic,
                model: Some("claude-opus-5".into()),
                key: None,
                tokens_per_day: Some(MIN_TOKENS_PER_DAY),
            }),
            current_password: Password("secret".into()),
            mark: None,
        },
        json!({
            "setting": {
                "service": "anthropic",
                "model": "claude-opus-5",
                "key": null,
                "tokens_per_day": 1_000_000,
            },
            "current_password": "secret",
            "mark": null,
        }),
    );
    let removing = json!({ "setting": null, "current_password": "secret" });
    let removing: SpeechChange = serde_json::from_value(removing).unwrap();
    assert_eq!((removing.setting, removing.mark), (None, None));
    for (result, name) in [
        (KeyTestResult::Works, "works"),
        (KeyTestResult::Refused, "refused"),
        (KeyTestResult::UsedUp, "used_up"),
        (KeyTestResult::Unanswered, "unanswered"),
    ] {
        round_trip(KeyTest { result }, json!({ "result": name }));
    }
}

#[test]
fn whoever_does_not_name_the_services_counts_as_not_naming_them() {
    let join = json!({ "display_name": "参加者A", "request": null });
    let join: JoinRequest = serde_json::from_value(join).unwrap();
    assert!(!join.names_services);
    let rejoin: RejoinRequest = serde_json::from_value(json!({})).unwrap();
    assert!(!rejoin.names_services);
    round_trip(
        RejoinRequest {
            names_services: true,
        },
        json!({ "names_services": true }),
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
    // What does not belong to the code is not there, and not null either.
    round_trip(
        ApiError::new(ErrorCode::Forbidden, "guests cannot record"),
        json!({ "code": "forbidden", "message": "guests cannot record" }),
    );
    round_trip(
        ApiError {
            wait_seconds: Some(60),
            ..ApiError::new(ErrorCode::TooOften, "one mail a minute")
        },
        json!({ "code": "too_often", "message": "one mail a minute", "wait_seconds": 60 }),
    );
    round_trip(
        ApiError {
            email: Some("a@example.com".into()),
            ..ApiError::new(ErrorCode::AddressUnknown, "nobody has it")
        },
        json!({ "code": "address_unknown", "message": "nobody has it", "email": "a@example.com" }),
    );
    for (code, name) in [
        (ErrorCode::InvalidRequest, "invalid_request"),
        (ErrorCode::WeakPassword, "weak_password"),
        (ErrorCode::KeyOfAnother, "key_of_another"),
        (ErrorCode::CodeWrong, "code_wrong"),
        (ErrorCode::Unauthorized, "unauthorized"),
        (ErrorCode::LoginRequired, "login_required"),
        (ErrorCode::LoginFailed, "login_failed"),
        (ErrorCode::Forbidden, "forbidden"),
        (ErrorCode::MustAsk, "must_ask"),
        (ErrorCode::EntryClosed, "entry_closed"),
        (ErrorCode::RegisteringClosed, "registering_closed"),
        (ErrorCode::LinkNeeded, "link_needed"),
        (ErrorCode::AddressNotAllowed, "address_not_allowed"),
        (ErrorCode::NotFound, "not_found"),
        (ErrorCode::AddressUnknown, "address_unknown"),
        (ErrorCode::Conflict, "conflict"),
        (ErrorCode::WaitingFull, "waiting_full"),
        (ErrorCode::AddressTaken, "address_taken"),
        (ErrorCode::CodeOver, "code_over"),
        (ErrorCode::TooManyAttempts, "too_many_attempts"),
        (ErrorCode::TooOften, "too_often"),
        (ErrorCode::Internal, "internal"),
        (ErrorCode::Unavailable, "unavailable"),
        (ErrorCode::MailUnavailable, "mail_unavailable"),
        (ErrorCode::SecretUnreadable, "secret_unreadable"),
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
        text_services: Some(text_services()),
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
            "text_services": text_services_json(),
        }),
    );
    let never_set = RoomMetadata::from_json("").unwrap();
    assert_eq!(never_set.recording, RecordingState::Idle);
    assert_eq!(never_set.recording_access, RecordingAccess::Hosts);
    assert_eq!(never_set.guest_entry, GuestEntry::Ask);
    assert_eq!(never_set.text_services, None);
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
            text_services: None,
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
        format!("{:?}", RegistrationLinkToken(secret())),
        format!("{:?}", ProofToken(secret())),
        format!("{:?}", MailCode(secret())),
        format!("{:?}", ServiceKey(secret())),
        format!(
            "{:?}",
            RegistrationLinkCreated {
                link: registration_link(),
                url: secret(),
            }
        ),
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
        format!("https://meet.example.com/register#{digits}"),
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

#[test]
fn registration_link_is_found_only_in_a_whole_link() {
    let digits = "0123456789abcdef".repeat(4);
    let token = Some(RegistrationLinkToken(digits.clone()));
    for pasted in [
        format!("https://meet.example.com/register#{digits}"),
        format!(" http://127.0.0.1:5183/register#{digits}\n"),
    ] {
        assert_eq!(
            RegistrationLinkToken::from_link(&pasted),
            token,
            "{pasted:?}"
        );
    }
    for pasted in [
        String::new(),
        digits.clone(),
        format!("#{digits}"),
        "https://meet.example.com/register".to_owned(),
        "https://meet.example.com/register#".to_owned(),
        // Links of something else.
        format!("https://meet.example.com/join/{digits}"),
        format!("https://meet.example.com/password#{digits}"),
        format!("https://meet.example.com/register/{digits}"),
        // Broken off, one digit too many, and with something behind it.
        format!("https://meet.example.com/register#{}", &digits[..63]),
        format!("https://meet.example.com/register#{digits}0"),
        format!("https://meet.example.com/register#{digits}。"),
        format!(
            "https://meet.example.com/register#{}",
            digits.to_uppercase()
        ),
    ] {
        assert_eq!(
            RegistrationLinkToken::from_link(&pasted),
            None,
            "{pasted:?}"
        );
    }
}

#[test]
fn a_code_can_be_typed_in_several_ways() {
    for typed in [
        "12345678",
        "1234 5678",
        " 1234-5678\n",
        "１２３４５６７８",
        "１２３４\u{3000}５６７８",
        "1234ー5678",
        "1234－5678",
        "1 2 3 4 – 5 6 7 8",
    ] {
        assert_eq!(MailCode(typed.into()).digits(), "12345678", "{typed:?}");
    }
    // Nothing else is taken out, so it stays wrong.
    for typed in ["", "1234", "1234.5678", "1234x5678", "123456789"] {
        assert_eq!(MailCode(typed.into()).digits(), typed);
    }
}
