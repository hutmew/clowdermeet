//! The HTTP client, and the backend on top of it, against a small server that checks what arrives.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::body::Bytes;
use axum::extract::{OriginalUri, Path};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use clowdermeet_desktop::api::{Api, Failure};
use clowdermeet_desktop::backend::{
    Backend as _, LostCall, MeetingChange, NotJoined, Online, RoomAccess,
};
use clowdermeet_desktop::call::{AudioMode, CallError};
use clowdermeet_protocol::{
    Account, AccountId, ApiError, AppLoginCode, AppLoginResponse, AppLoginVerifier,
    CreateRoomRequest, EntryAnswer, EntryDecision, EntryRequest, EntryRequestCreated,
    EntryRequestId, EntryRequestList, ErrorCode, GuestEntry, InviteInfo, InviteToken,
    InvitedAccount, JoinResponse, LivekitToken, LoginToken, MeetingList, ParticipantId, PeopleList,
    RecordingAccess, RecordingAccessSetting, RecordingMode, RecordingState, RemovalRequest,
    RequestToken, Role, RoomId, SessionToken, StartRecordingRequest, UnixMillis, WebAddress,
};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::timeout;

mod support;
use support::fake::{meeting, person};

async fn serve(router: Router) -> (Api, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let api = Api::new(format!("http://{address}").parse().unwrap()).unwrap();
    (api, address)
}

fn refuse(status: StatusCode, code: ErrorCode) -> (StatusCode, Json<ApiError>) {
    let message = String::new();
    (status, Json(ApiError { code, message }))
}

fn online(api: Api) -> Online {
    Online::new(Handle::current(), api, AudioMode::Synthetic)
}

/// Gives every request the same answer and keeps what arrived.
#[derive(Clone)]
struct Recorder {
    address: SocketAddr,
    api: Api,
    arrived: Arc<Mutex<Vec<Arrived>>>,
    answer: Arc<Mutex<(StatusCode, String)>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Arrived {
    /// Method and address.
    request: String,
    login: Option<String>,
    session: Option<String>,
    body: Value,
}

impl Recorder {
    async fn start() -> Self {
        let arrived = Arc::<Mutex<Vec<Arrived>>>::default();
        let answer = Arc::new(Mutex::new((StatusCode::OK, "null".to_owned())));
        let (notes, answers) = (arrived.clone(), answer.clone());
        let router = Router::new().fallback(
            move |method: Method,
                  OriginalUri(uri): OriginalUri,
                  headers: HeaderMap,
                  body: Bytes| {
                let header = |name: &str| Some(headers.get(name)?.to_str().unwrap().to_owned());
                notes.lock().unwrap().push(Arrived {
                    request: format!("{method} {uri}"),
                    login: header("clowdermeet-login"),
                    session: header("authorization"),
                    body: serde_json::from_slice(&body).unwrap_or_default(),
                });
                let answer = answers.lock().unwrap().clone();
                async { answer }
            },
        );
        let (api, address) = serve(router).await;
        Self {
            address,
            api,
            arrived,
            answer,
        }
    }

    fn answers(&self, answer: impl Serialize) {
        let answer = serde_json::to_string(&answer).unwrap();
        *self.answer.lock().unwrap() = (StatusCode::OK, answer);
    }

    fn answers_nothing(&self) {
        *self.answer.lock().unwrap() = (StatusCode::NO_CONTENT, String::new());
    }

    fn refuses(&self, status: StatusCode, code: ErrorCode) {
        let (status, Json(error)) = refuse(status, code);
        *self.answer.lock().unwrap() = (status, serde_json::to_string(&error).unwrap());
    }

    fn take(&self) -> Vec<Arrived> {
        std::mem::take(&mut *self.arrived.lock().unwrap())
    }

    /// The only request since the last time was this one.
    #[track_caller]
    fn expect(&self, request: &str, body: Value) {
        let arrived = self.take();
        let [one] = &arrived[..] else {
            panic!("{arrived:?}");
        };
        assert_eq!((one.request.as_str(), &one.body), (request, &body));
    }
}

fn room() -> RoomId {
    RoomId("room".into())
}

fn invite() -> InviteToken {
    InviteToken("abc".into())
}

fn session() -> SessionToken {
    SessionToken("session".into())
}

fn request() -> RequestToken {
    RequestToken("request".into())
}

fn login() -> LoginToken {
    LoginToken("login".into())
}

fn account_b() -> AccountId {
    person("b").id
}

fn account() -> Account {
    Account {
        id: person("a").id,
        email: "a@example.com".into(),
        display_name: "参加者A".into(),
        is_admin: false,
    }
}

fn new_meeting() -> CreateRoomRequest {
    CreateRoomRequest {
        title: "定例".into(),
        invited: vec![InvitedAccount {
            account_id: account_b(),
            co_host: true,
        }],
        guest_entry: GuestEntry::Ask,
        recording_access: RecordingAccess::Everyone,
    }
}

fn removal() -> RemovalRequest {
    RemovalRequest {
        participant_id: ParticipantId("them".into()),
        guest_entry: Some(GuestEntry::Ask),
    }
}

fn decision() -> EntryDecision {
    EntryDecision {
        requests: vec![EntryRequestId("one".into()), EntryRequestId("two".into())],
        let_in: true,
    }
}

/// The media server that it names is not there.
fn admission() -> JoinResponse {
    JoinResponse {
        room_id: room(),
        room_title: "定例".into(),
        participant_id: ParticipantId("us".into()),
        role: Role::Guest,
        logged_in_as: None,
        session_token: session(),
        livekit_url: "ws://127.0.0.1:1".into(),
        livekit_token: LivekitToken("token".into()),
        recording: RecordingState::Idle,
        recording_access: RecordingAccess::Hosts,
        guest_entry: GuestEntry::Open,
    }
}

#[tokio::test]
async fn whatever_was_pasted_stays_one_part_of_the_address() {
    let router = Router::new().route(
        "/api/invites/{invite}",
        get(|Path(invite): Path<String>| async move {
            Json(InviteInfo {
                room_title: invite,
                role: Role::Guest,
                entry: GuestEntry::Open,
                recording_active: Some(true),
                logged_in_as: None,
            })
        }),
    );
    let (api, _) = serve(router).await;
    for pasted in ["abc_DEF-123", "a b%2Fc", "招待", "a/../../rooms"] {
        let info = api.invite(&InviteToken(pasted.into())).await.unwrap();
        assert_eq!(info.room_title, pasted);
        assert_eq!(info.recording_active, Some(true));
    }
}

#[tokio::test]
async fn recording_requests_carry_the_session_and_report_refusals() {
    let allowed = |headers: &HeaderMap| headers["authorization"] == "Bearer host-session";
    let router = Router::new().route(
        "/api/rooms/{room}/recording",
        put(
            move |headers: HeaderMap, Json(request): Json<StartRecordingRequest>| async move {
                assert_eq!(request.mode, RecordingMode::Video);
                match allowed(&headers) {
                    true => Ok(Json(RecordingState::Starting)),
                    false => Err(refuse(StatusCode::FORBIDDEN, ErrorCode::Forbidden)),
                }
            },
        )
        .delete(|| async { Json(RecordingState::Stopping) }),
    );
    let (api, _) = serve(router).await;
    let start = async |session: &str| {
        let session = SessionToken(session.into());
        api.start_recording(&room(), &session, RecordingMode::Video)
            .await
    };
    assert_eq!(start("host-session").await, Ok(RecordingState::Starting));
    assert_eq!(
        start("guest-session").await,
        Err(Failure::Refused(ErrorCode::Forbidden))
    );
    let session = SessionToken("host-session".into());
    assert_eq!(
        api.stop_recording(&room(), &session).await,
        Ok(RecordingState::Stopping)
    );
}

#[tokio::test]
async fn joining_tells_the_clock_of_the_server() {
    let router = Router::new().route(
        "/api/invites/{invite}/join",
        post(|| async {
            let in_an_hour = SystemTime::now() + Duration::from_secs(3600);
            let date = httpdate::fmt_http_date(in_an_hour);
            ([("date", date)], Json(admission()))
        }),
    );
    let (api, _) = serve(router).await;
    let (joined, clock) = api.join(&invite(), "参加者A".into(), None).await.unwrap();
    assert_eq!(joined.room_title, "定例");
    let ahead = clock.now().0 as i64 - UnixMillis::from(SystemTime::now()).0 as i64;
    assert!((3_599_000..=3_601_000).contains(&ahead), "{ahead} ms");
}

#[tokio::test]
async fn a_missing_server_and_a_strange_answer_are_told_apart() {
    let (api, _) = serve(Router::new()).await;
    assert_eq!(api.invite(&invite()).await, Err(Failure::UnreadableAnswer));

    let api = nobody().await;
    assert_eq!(api.invite(&invite()).await, Err(Failure::Unreachable));
}

async fn nobody() -> Api {
    let nobody = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = nobody.local_addr().unwrap();
    drop(nobody);
    Api::new(format!("http://{address}").parse().unwrap()).unwrap()
}

#[tokio::test]
async fn every_question_about_accounts_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = &server.api;

    server.answers(account());
    assert_eq!(api.account().await, Ok(account()));
    server.expect("GET /api/account", Value::Null);

    let origin = "https://meet.example.com".to_owned();
    server.answers(WebAddress { origin });
    let address = api.web_address().await.unwrap();
    assert_eq!(address.as_str(), "https://meet.example.com/");
    server.expect("GET /api/web-address", Value::Null);

    let people = vec![person("b"), person("c")];
    server.answers(PeopleList {
        people: people.clone(),
    });
    assert_eq!(api.people().await, Ok(people));
    server.expect("GET /api/people", Value::Null);

    let response = AppLoginResponse {
        login_token: login(),
        account: account(),
    };
    server.answers(response.clone());
    let code = AppLoginCode("code".into());
    let finished = api.finish_login(code, AppLoginVerifier("verifier".into()));
    assert_eq!(finished.await, Ok(response));
    server.expect(
        "POST /api/app-logins/token",
        json!({"code": "code", "verifier": "verifier"}),
    );
}

#[tokio::test]
async fn every_question_about_meetings_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = &server.api;
    let one = meeting("room", "定例", Role::Host, GuestEntry::Ask);

    let list = MeetingList {
        meetings: vec![one.clone()],
        more: true,
    };
    server.answers(list.clone());
    assert_eq!(api.meetings(20).await, Ok(list));
    server.expect("GET /api/rooms?count=20", Value::Null);

    server.answers(one.clone());
    let one = Ok(one);
    assert_eq!(api.create(&new_meeting()).await, one);
    server.expect(
        "POST /api/rooms",
        json!({
            "title": "定例",
            "invited": [{"account_id": "account-b", "co_host": true}],
            "guest_entry": "ask",
            "recording_access": "everyone",
        }),
    );
    assert_eq!(api.meeting(&room()).await, one);
    server.expect("GET /api/rooms/room", Value::Null);
    assert_eq!(api.invite_account(&room(), &account_b(), true).await, one);
    server.expect(
        "PUT /api/rooms/room/invited/account-b",
        json!({"co_host": true}),
    );
    assert_eq!(api.uninvite_account(&room(), &account_b()).await, one);
    server.expect("DELETE /api/rooms/room/invited/account-b", Value::Null);
    let closed = GuestEntry::Closed;
    assert_eq!(api.set_guest_entry(&room(), closed).await, one);
    server.expect(
        "PUT /api/rooms/room/guest-entry",
        json!({"guest_entry": "closed"}),
    );
    assert_eq!(api.replace_invite(&room()).await, one);
    server.expect("POST /api/rooms/room/invite", Value::Null);
    assert_eq!(api.remove(&room(), &removal()).await, one);
    server.expect(
        "POST /api/rooms/room/removals",
        json!({"participant_id": "them", "guest_entry": "ask"}),
    );

    let recording_access = RecordingAccess::Everyone;
    server.answers(RecordingAccessSetting { recording_access });
    let set = api.set_recording_access(&room(), recording_access).await;
    assert_eq!(set, Ok(recording_access));
    server.expect(
        "PUT /api/rooms/room/recording-access",
        json!({"recording_access": "everyone"}),
    );
}

#[tokio::test]
async fn every_question_about_coming_in_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = &server.api;

    server.answers(EntryRequestCreated { request: request() });
    let asked = api.ask(&invite(), "参加者D".into()).await;
    assert_eq!(asked, Ok(request()));
    server.expect(
        "POST /api/invites/abc/requests",
        json!({"display_name": "参加者D"}),
    );

    for answer in [
        EntryAnswer::Waiting,
        EntryAnswer::LetIn {
            recording_active: true,
        },
        EntryAnswer::Refused,
        EntryAnswer::Closed,
        EntryAnswer::Ended,
    ] {
        server.answers(answer);
        assert_eq!(api.check(&invite(), request()).await, Ok(answer));
        server.expect(
            "POST /api/invites/abc/requests/check",
            json!({"request": "request"}),
        );
    }

    server.answers_nothing();
    assert_eq!(api.withdraw(&invite(), request()).await, Ok(()));
    server.expect(
        "POST /api/invites/abc/requests/withdraw",
        json!({"request": "request"}),
    );

    server.answers(admission());
    let invite = invite();
    let joined = api.join(&invite, "参加者D".into(), Some(request())).await;
    assert_eq!(joined.unwrap().0, admission());
    server.expect(
        "POST /api/invites/abc/join",
        json!({"display_name": "参加者D", "request": "request"}),
    );
    let joined = api.join(&invite, "参加者D".into(), None).await;
    assert_eq!(joined.unwrap().0, admission());
    server.expect(
        "POST /api/invites/abc/join",
        json!({"display_name": "参加者D", "request": null}),
    );
    let back = api.rejoin(&room(), &session()).await;
    assert_eq!(back.unwrap().0, admission());
    let [arrived] = &server.take()[..] else {
        panic!("one request");
    };
    assert_eq!(arrived.request, "POST /api/rooms/room/rejoin");
    assert_eq!(arrived.session.as_deref(), Some("Bearer session"));

    let requests = vec![EntryRequest {
        id: EntryRequestId("one".into()),
        display_name: "参加者D".into(),
        account_name: None,
        asked_at: UnixMillis(5),
    }];
    server.answers(EntryRequestList {
        requests: requests.clone(),
    });
    assert_eq!(api.requests(&room()).await, Ok(requests.clone()));
    server.expect("GET /api/rooms/room/requests", Value::Null);
    let left = api.answer_requests(&room(), &decision()).await;
    assert_eq!(left, Ok(requests));
    server.expect(
        "POST /api/rooms/room/requests/answer",
        json!({"requests": ["one", "two"], "let_in": true}),
    );
}

/// What comes back does not matter here.
async fn ask_everything(api: &Api) {
    let _ = api.account().await;
    let _ = api.web_address().await;
    let (code, verifier) = ("code".into(), "verifier".into());
    let _ = api
        .finish_login(AppLoginCode(code), AppLoginVerifier(verifier))
        .await;
    let _ = api.people().await;
    let _ = api.meetings(20).await;
    let _ = api.create(&new_meeting()).await;
    let _ = api.meeting(&room()).await;
    let _ = api.invite_account(&room(), &account_b(), true).await;
    let _ = api.uninvite_account(&room(), &account_b()).await;
    let _ = api.set_guest_entry(&room(), GuestEntry::Ask).await;
    let hosts = RecordingAccess::Hosts;
    let _ = api.set_recording_access(&room(), hosts).await;
    let _ = api.replace_invite(&room()).await;
    let _ = api.requests(&room()).await;
    let _ = api.answer_requests(&room(), &decision()).await;
    let _ = api.remove(&room(), &removal()).await;
    let _ = api.invite(&invite()).await;
    let _ = api.ask(&invite(), "参加者A".into()).await;
    let _ = api.check(&invite(), request()).await;
    let _ = api.withdraw(&invite(), request()).await;
    let _ = api.join(&invite(), "参加者A".into(), None).await;
    let _ = api.rejoin(&room(), &session()).await;
    let audio = RecordingMode::Audio;
    let _ = api.start_recording(&room(), &session(), audio).await;
    let _ = api.stop_recording(&room(), &session()).await;
}

#[tokio::test]
async fn the_login_goes_along_with_every_request_and_with_none_before_and_after() {
    let server = Recorder::start().await;
    let logins = |arrived: &[Arrived]| -> Vec<Option<String>> {
        arrived.iter().map(|one| one.login.clone()).collect()
    };
    ask_everything(&server.api).await;
    let before = server.take();
    assert_eq!(before.len(), 23);
    assert_eq!(logins(&before), vec![None; 23]);

    // A copy shares the login, as the background work of the app has one.
    let copy = server.api.clone();
    assert!(copy.log_in(&login()).unwrap().is_none());
    ask_everything(&server.api).await;
    let with_login = server.take();
    assert_eq!(logins(&with_login), vec![Some("login".into()); 23]);
    let without_login = |mut one: Arrived| {
        one.login = None;
        one
    };
    let with_login: Vec<_> = with_login.into_iter().map(without_login).collect();
    assert_eq!(with_login, before);

    let ended = server.api.log_out().expect("there was a login");
    ask_everything(&copy).await;
    assert_eq!(logins(&server.take()), vec![None; 23]);
    assert!(copy.log_out().is_none());

    server.answers_nothing();
    assert_eq!(server.api.end_login(ended).await, Ok(()));
    let [arrived] = &server.take()[..] else {
        panic!("one request");
    };
    assert_eq!(arrived.request, "POST /api/logout");
    assert_eq!(arrived.login.as_deref(), Some("login"));
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let elsewhere = Recorder::start().await;
    let target = format!("http://{}/api/account", elsewhere.address);
    for status in [StatusCode::FOUND, StatusCode::TEMPORARY_REDIRECT] {
        let target = target.clone();
        let router =
            Router::new().fallback(move || async move { (status, [("location", target)]) });
        let (api, _) = serve(router).await;
        api.log_in(&login()).unwrap();
        assert_eq!(api.account().await, Err(Failure::UnreadableAnswer));
        let created = api.create(&new_meeting()).await;
        assert_eq!(created, Err(Failure::UnreadableAnswer));
    }
    assert_eq!(elsewhere.take(), []);
}

#[tokio::test]
async fn a_login_never_crosses_the_network_in_the_clear() {
    let offers = |server: &str| online(Api::new(server.parse().unwrap()).unwrap()).offers_login();
    for safe in [
        "https://meet.example.com",
        "http://localhost:8787",
        "http://127.0.0.1:8787",
        "http://127.1.2.3",
        "http://[::1]:8787",
    ] {
        assert!(offers(safe), "{safe}");
    }
    for open in [
        "http://meet.example.com",
        "http://192.168.0.2:8787",
        "http://localhost.example.com",
        "http://127.0.0.1.example.com",
        "http://0.0.0.0:8787",
        "http://[::2]",
    ] {
        assert!(!offers(open), "{open}");
        let api = Api::new(open.parse().unwrap()).unwrap();
        assert!(matches!(api.log_in(&login()), Err(Failure::NotEncrypted)));
        assert!(api.log_out().is_none(), "the login was kept");
        let backend = online(api);
        let resumed = backend.resume_login(login()).await;
        assert_eq!(resumed, Err(Failure::NotEncrypted));
        let started = backend.start_login().await;
        assert!(matches!(started, Err(Failure::NotEncrypted)));
    }
}

#[tokio::test]
async fn a_login_that_the_server_does_not_know_is_dropped_and_any_other_failure_keeps_it() {
    let server = Recorder::start().await;
    let backend = online(server.api.clone());
    let has_login = || server.take().pop().unwrap().login.is_some();
    let login_required = Failure::Refused(ErrorCode::LoginRequired);

    server.answers(account());
    assert_eq!(backend.resume_login(login()).await, Ok(account()));
    assert!(has_login());
    assert_eq!(backend.account().await, Ok(account()));
    assert!(has_login());

    server.refuses(StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable);
    let resumed = backend.resume_login(login()).await;
    assert_eq!(resumed, Err(Failure::Refused(ErrorCode::Unavailable)));
    server.take();
    let _ = backend.meetings(20).await;
    assert!(has_login());

    server.refuses(StatusCode::UNAUTHORIZED, ErrorCode::LoginRequired);
    let resumed = backend.resume_login(login()).await;
    assert_eq!(resumed, Err(login_required.clone()));
    server.take();
    let _ = backend.meetings(20).await;
    assert!(!has_login());

    // What cannot be sent cannot be a login. Nothing is asked.
    let broken = LoginToken("a\nb".into());
    assert_eq!(backend.resume_login(broken).await, Err(login_required));
    assert_eq!(server.take(), []);

    let away = nobody().await;
    let backend = online(away.clone());
    let resumed = backend.resume_login(login()).await;
    assert_eq!(resumed, Err(Failure::Unreachable));
    assert!(away.log_out().is_some());
}

#[tokio::test]
async fn logging_out_ends_the_login_at_the_server_and_tells_if_that_failed() {
    let server = Recorder::start().await;
    let backend = online(server.api.clone());
    assert_eq!(backend.log_out().await, Ok(()));
    assert_eq!(server.take(), []);

    server.api.log_in(&login()).unwrap();
    server.answers_nothing();
    assert_eq!(backend.log_out().await, Ok(()));
    let [arrived] = &server.take()[..] else {
        panic!("one request");
    };
    assert_eq!(arrived.request, "POST /api/logout");
    assert_eq!(arrived.login.as_deref(), Some("login"));

    server.api.log_in(&login()).unwrap();
    server.refuses(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal);
    let failed = Err(Failure::Refused(ErrorCode::Internal));
    assert_eq!(backend.log_out().await, failed);
    assert!(server.api.log_out().is_none());
}

#[tokio::test]
async fn only_web_pages_are_opened() {
    let server = Recorder::start().await;
    for origin in [
        "file:///Applications/Calculator.app",
        "javascript:alert(1)",
        "x-apple.systempreferences:com.apple.preference.security",
        "meet.example.com",
        "",
    ] {
        server.answers(WebAddress {
            origin: origin.into(),
        });
        let address = server.api.web_address().await;
        assert_eq!(address, Err(Failure::UnreadableAnswer), "{origin}");
        let attempt = online(server.api.clone()).start_login().await;
        assert!(matches!(attempt, Err(Failure::UnreadableAnswer)));
    }
}

#[tokio::test]
async fn changes_of_a_meeting_return_it_as_it_is_then() {
    let server = Recorder::start().await;
    let backend = online(server.api.clone());
    let one = meeting("room", "定例", Role::Host, GuestEntry::Ask);
    server.answers(one.clone());
    let one = Ok(one);
    for (change, request) in [
        (
            MeetingChange::GuestEntry(GuestEntry::Open),
            "PUT /api/rooms/room/guest-entry",
        ),
        (
            MeetingChange::Invite {
                account: account_b(),
                co_host: false,
            },
            "PUT /api/rooms/room/invited/account-b",
        ),
        (
            MeetingChange::Uninvite(account_b()),
            "DELETE /api/rooms/room/invited/account-b",
        ),
        (MeetingChange::NewLink, "POST /api/rooms/room/invite"),
    ] {
        assert_eq!(backend.change(room(), change).await, one);
        assert_eq!(server.take()[0].request, request);
    }

    // The answer to this one is not the meeting, so it is asked for afterwards.
    let access = RecordingAccess::Everyone;
    let router = Router::new()
        .route(
            "/api/rooms/{room}/recording-access",
            put(|setting: Json<RecordingAccessSetting>| async move { setting }),
        )
        .route(
            "/api/rooms/{room}",
            get(|| async { Json(meeting("room", "定例", Role::Host, GuestEntry::Ask)) }),
        );
    let (api, _) = serve(router).await;
    let change = MeetingChange::RecordingAccess(access);
    assert_eq!(
        online(api).change(room(), change).await.unwrap().title,
        "定例"
    );

    server.answers(MeetingList {
        meetings: Vec::new(),
        more: false,
    });
    backend.meetings(100_000).await.unwrap();
    server.expect("GET /api/rooms?count=500", Value::Null);
}

/// The server lets us in, and then the media server is not there. No device is opened before that.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_was_let_in_comes_back_with_the_session_if_the_call_fails() {
    let server = Recorder::start().await;
    let backend = online(server.api.clone());
    server.answers(admission());
    let no_call = Failure::NoCall(CallError::Unreachable);
    let lost = LostCall {
        access: RoomAccess {
            room: room(),
            session: session(),
        },
        muted: false,
    };
    let joined = backend.join(invite(), "参加者A".into(), Some(request()), false);
    let failed = joined.await.err().expect("there is no media server");
    assert_eq!(failed.failure, no_call);
    assert_eq!(failed.lost, Some(lost.clone()));

    let muted = LostCall {
        muted: true,
        ..lost
    };
    let failed = backend.rejoin(muted.clone(), false).await.err().unwrap();
    assert_eq!(failed.failure, no_call);
    assert_eq!(failed.lost, Some(muted.clone()));

    server.refuses(StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable);
    let failed = backend.rejoin(muted.clone(), false).await.err().unwrap();
    assert_eq!(failed.failure, Failure::Refused(ErrorCode::Unavailable));
    assert_eq!(failed.lost, Some(muted.clone()));

    for (status, code) in [
        (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized),
        (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
        (StatusCode::FORBIDDEN, ErrorCode::MustAsk),
        (StatusCode::FORBIDDEN, ErrorCode::EntryClosed),
    ] {
        server.refuses(status, code);
        let failed = backend.rejoin(muted.clone(), false).await.err().unwrap();
        assert_eq!(failed.failure, Failure::Refused(code));
        assert_eq!(failed.lost, None, "{code:?}");
        // Whoever was not let in has nothing to come back to.
        let joined = backend.join(invite(), "参加者A".into(), None, false).await;
        let failed = joined.err().unwrap();
        assert_eq!(failed.failure, Failure::Refused(code));
        assert_eq!(failed.lost, None);
    }
}

/// Closing the lobby drops the answer. Before the server has let somebody in that has to be enough: they would be
/// asked for the microphone afterwards, and the others would see them come and go.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_turns_back_at_the_door_never_gets_into_the_call() {
    for turns_back in [false, true] {
        for comes_back in [false, true] {
            let media = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let livekit_url = format!("ws://{}", media.local_addr().unwrap());
            let (asked, door) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
            let (asks, opens) = (asked.clone(), door.clone());
            let router = Router::new().fallback(async move || {
                asks.notify_one();
                opens.notified().await;
                Json(JoinResponse {
                    livekit_url,
                    ..admission()
                })
            });
            let (api, _) = serve(router).await;
            let backend = online(api);
            let entry = match comes_back {
                false => backend.join(invite(), "参加者A".into(), None, false),
                true => {
                    let access = RoomAccess {
                        room: room(),
                        session: session(),
                    };
                    let lost = LostCall {
                        access,
                        muted: false,
                    };
                    backend.rejoin(lost, false)
                }
            };
            asked.notified().await;
            // Without this it goes on, also while nobody looks at it.
            let entry = (!turns_back).then_some(entry);
            door.notify_one();
            let patience = Duration::from_millis(if turns_back { 500 } else { 10_000 });
            let connecting = timeout(patience, media.accept()).await;
            assert_eq!(connecting.is_err(), turns_back, "back: {comes_back}");
            drop(entry);
        }
    }
}

/// The server says whether there is a recording when it lets somebody in, and that may be news to them.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_connected_to_a_recording_that_they_do_not_know_of() {
    let media = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = Recorder::start().await;
    let backend = online(server.api.clone());
    let recorded = |recording| JoinResponse {
        livekit_url: format!("ws://{}", media.local_addr().unwrap()),
        recording,
        ..admission()
    };
    let lost = |muted| LostCall {
        access: RoomAccess {
            room: room(),
            session: session(),
        },
        muted,
    };
    let is_recorded = |muted| NotJoined {
        failure: Failure::Recorded,
        lost: Some(lost(muted)),
    };
    for recording in [
        RecordingState::Starting,
        RecordingState::Recording {
            mode: RecordingMode::Audio,
            started_at: UnixMillis(1),
            video_started_at: None,
            video_lost: false,
        },
    ] {
        server.answers(recorded(recording));
        let joining = backend.join(invite(), "参加者A".into(), Some(request()), false);
        assert_eq!(joining.await.err(), Some(is_recorded(false)));
        let coming_back = backend.rejoin(lost(true), false);
        assert_eq!(coming_back.await.err(), Some(is_recorded(true)));
    }
    let nobody = timeout(Duration::from_millis(300), media.accept()).await;
    assert!(nobody.is_err(), "somebody has connected");

    for (recording, knows) in [
        (RecordingState::Starting, true),
        (RecordingState::Idle, false),
    ] {
        server.answers(recorded(recording));
        let entry = backend.rejoin(lost(false), knows);
        let connecting = timeout(Duration::from_secs(10), media.accept()).await;
        assert!(connecting.is_ok(), "they know: {knows}");
        drop(entry);
    }
}

#[tokio::test]
async fn asking_who_we_are_in_a_call_does_not_connect_again() {
    let server = Recorder::start().await;
    let backend = online(server.api.clone());
    server.api.log_in(&login()).unwrap();
    server.answers(JoinResponse {
        role: Role::CoHost,
        ..admission()
    });
    let access = RoomAccess {
        room: room(),
        session: session(),
    };
    // With the media server away this would fail if it connected.
    assert_eq!(backend.identify(access).await, Ok(Role::CoHost));
    let [arrived] = &server.take()[..] else {
        panic!("one request");
    };
    assert_eq!(arrived.request, "POST /api/rooms/room/rejoin");
    assert_eq!(arrived.login.as_deref(), Some("login"));
    assert_eq!(arrived.session.as_deref(), Some("Bearer session"));
}
