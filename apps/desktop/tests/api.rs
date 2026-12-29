//! The HTTP client, and the backend on top of it, against a small server that checks what arrives.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::body::{Body, Bytes};
use axum::extract::{OriginalUri, Path};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use clowdermeet_desktop::api::{Api, Failure};
use clowdermeet_desktop::backend::{
    AccountChange, Backend as _, By, FileOf, FileStream, LostCall, MeetingChange, NewLogin,
    NotJoined, Online, RecordingsOf, RoomAccess, ServiceChange, ServiceKind, ServicesOf, TextFile,
    TextsOf,
};
use clowdermeet_desktop::call::{CallError, Choices, Colour, Equipment};
use clowdermeet_protocol::{
    Account, AccountId, AccountList, ApiError, AppLoginCode, AppLoginResponse, AppLoginVerifier,
    Corrected, Correction, CorrectionRequest, CreateRoomRequest, DeviceMark, EntryAnswer,
    EntryDecision, EntryRequest, EntryRequestCreated, EntryRequestId, EntryRequestList, ErrorCode,
    GuestEntry, InviteInfo, InviteToken, InvitedAddress, InvitedId, JoinResponse, KeyTest,
    KeyTestResult, LineId, LivekitToken, LoginId, LoginKind, LoginList, LoginOptions, LoginToken,
    MailCode, MakeTranscriptRequest, MeetingList, NewSpeech, ParticipantId, Password, PeopleList,
    ProofStarted, ProofToken, RecordingAccess, RecordingAccessSetting, RecordingId, RecordingList,
    RecordingMode, RecordingState, RecordingTexts, RegisteringChange, RegisteringOffer,
    RegisteringSettings, RegistrationLinkCreated, RegistrationLinkId, RegistrationLinkList,
    RegistrationLinkToken, RemovalRequest, RequestToken, Role, RoomId, ServiceKey, ServiceSettings,
    SessionToken, SpeechChange, SpeechService, SpeechSetting, StartRecordingRequest, SummaryChange,
    SummarySetting, TextOrder, Transcript, UnixMillis, UpdateAccountRequest, WebAddress,
    WhoMayRegister,
};
use futures_util::stream;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::timeout;

mod support;
use support::fake::registering::{registration_link, registration_link_entry};
use support::fake::services::{anthropic, azure};
use support::fake::transcripts::{line, services};
use support::fake::{known, login_entry, managed, meeting, person, recorded};

async fn serve(router: Router) -> (Api, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let api = Api::new(format!("http://{address}").parse().unwrap()).unwrap();
    (api, address)
}

fn refuse(status: StatusCode, code: ErrorCode) -> (StatusCode, Json<ApiError>) {
    (status, Json(ApiError::new(code, "")))
}

fn online(api: Api) -> Online {
    Online::new(Handle::current(), api, Equipment::Synthetic(Colour::Red))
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
    range: Option<String>,
    body: Value,
}

impl Arrived {
    fn read(method: &Method, uri: &Uri, headers: &HeaderMap, body: &Bytes) -> Self {
        let header = |name: &str| Some(headers.get(name)?.to_str().unwrap().to_owned());
        Self {
            request: format!("{method} {uri}"),
            login: header("clowdermeet-login"),
            session: header("authorization"),
            range: header("range"),
            body: serde_json::from_slice(body).unwrap_or_default(),
        }
    }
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
                let arrived = Arrived::read(&method, &uri, &headers, &body);
                notes.lock().unwrap().push(arrived);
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

/// Every request waits until the test answers it.
struct Patient {
    api: Api,
    arriving: mpsc::UnboundedReceiver<(Arrived, oneshot::Sender<Response>)>,
}

impl Patient {
    async fn start() -> Self {
        let (arrives, arriving) = mpsc::unbounded_channel();
        let router = Router::new().fallback(
            move |method: Method,
                  OriginalUri(uri): OriginalUri,
                  headers: HeaderMap,
                  body: Bytes| {
                let (answer, answered) = oneshot::channel();
                let arrived = Arrived::read(&method, &uri, &headers, &body);
                arrives.send((arrived, answer)).unwrap();
                async { answered.await.expect("the test answers") }
            },
        );
        let (api, _) = serve(router).await;
        Self { api, arriving }
    }

    async fn next(&mut self) -> (Arrived, oneshot::Sender<Response>) {
        let arriving = timeout(Duration::from_secs(10), self.arriving.recv());
        arriving.await.expect("a request arrives").unwrap()
    }

    /// Long enough for whatever wants to come.
    async fn expect_nothing(&mut self) {
        let arriving = timeout(Duration::from_millis(200), self.arriving.recv()).await;
        assert!(arriving.is_err(), "{:?}", arriving.unwrap().unwrap().0);
    }
}

/// The answer to somebody who has logged in.
fn logged_in(token: &str, account: Account) -> AppLoginResponse {
    AppLoginResponse {
        login_token: LoginToken(token.into()),
        account,
        mark: DeviceMark(format!("mark-of-{token}")),
    }
}

fn login_required() -> Response {
    refuse(StatusCode::UNAUTHORIZED, ErrorCode::LoginRequired).into_response()
}

fn password() -> Password {
    Password("four quiet otters".into())
}

fn new_password() -> Password {
    Password("nine quiet otters".into())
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

fn invited_b() -> InvitedId {
    InvitedId("invited-b".into())
}

fn proof() -> ProofToken {
    ProofToken("proof".into())
}

fn mail_code() -> MailCode {
    MailCode("1234 5678".into())
}

/// Whoever has it may register.
fn link_token() -> RegistrationLinkToken {
    RegistrationLinkToken::from_link(&registration_link("one")).unwrap()
}

fn recording() -> RecordingId {
    RecordingId("recording".into())
}

fn texts_of(session: Option<SessionToken>) -> TextsOf {
    TextsOf {
        room: room(),
        recording: recording(),
        session,
    }
}

fn text_order() -> TextOrder {
    TextOrder { shown: services() }
}

fn transcript_order() -> MakeTranscriptRequest {
    MakeTranscriptRequest {
        terms: vec!["田んぼ".into()],
        summary: true,
        replace: false,
        shown: services(),
    }
}

fn corrections() -> CorrectionRequest {
    let correction = Correction {
        id: LineId(3),
        text: "カエル".into(),
        was: "かえる".into(),
    };
    CorrectionRequest {
        lines: vec![correction],
    }
}

fn file_of(session: Option<SessionToken>) -> FileOf {
    FileOf {
        recording: recording(),
        name: "a/b.wav".into(),
        session,
    }
}

fn account() -> Account {
    Account {
        id: person("a").id,
        email: "a@example.com".into(),
        display_name: "参加者A".into(),
        is_admin: false,
        email_proven: true,
    }
}

fn new_meeting() -> CreateRoomRequest {
    CreateRoomRequest {
        title: "定例".into(),
        invited: vec![address_b()],
        guest_entry: GuestEntry::Ask,
        recording_access: RecordingAccess::Everyone,
    }
}

/// As a co-host.
fn address_b() -> InvitedAddress {
    InvitedAddress {
        email: "b@example.com".into(),
        co_host: true,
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
                text_services: None,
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

    let people = vec![known("b"), known("c")];
    server.answers(PeopleList {
        people: people.clone(),
    });
    assert_eq!(api.people().await, Ok(people));
    server.expect("GET /api/people", Value::Null);

    server.answers(account());
    assert_eq!(api.rename("参加者B".into()).await, Ok(account()));
    server.expect("PUT /api/account", json!({"display_name": "参加者B"}));

    let logins = vec![login_entry("one", LoginKind::App)];
    server.answers(LoginList {
        logins: logins.clone(),
    });
    assert_eq!(api.logins().await, Ok(logins));
    server.expect("GET /api/account/logins", Value::Null);
    server.answers_nothing();
    let one = LoginId("one".into());
    assert_eq!(api.end_other_login(&one).await, Ok(()));
    server.expect("DELETE /api/account/logins/one", Value::Null);
    assert_eq!(api.end_other_logins().await, Ok(()));
    server.expect("DELETE /api/account/logins", Value::Null);

    server.answers(account());
    let finished = api.finish_new_email(proof(), Some(mail_code())).await;
    assert_eq!(finished, Ok(account()));
    server.expect(
        "PUT /api/account/email",
        json!({"proof": "proof", "code": "1234 5678"}),
    );
    // On a server without mail there is none.
    assert_eq!(api.finish_new_email(proof(), None).await, Ok(account()));
    server.expect(
        "PUT /api/account/email",
        json!({"proof": "proof", "code": null}),
    );
}

#[tokio::test]
async fn every_step_to_an_account_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = &server.api;

    let options = LoginOptions {
        registering: RegisteringOffer::Free,
        mail: true,
        contact: Some("内線 1234".into()),
        texts: true,
    };
    server.answers(options.clone());
    assert_eq!(api.login_options().await, Ok(options));
    server.expect("GET /api/login", Value::Null);

    let started = ProofStarted {
        proof: proof(),
        needs_code: true,
    };
    server.answers(started.clone());
    let email = || String::from("e@example.com");
    let registering = api.start_registering(email(), Some(link_token()));
    assert_eq!(registering.await, Ok(started.clone()));
    server.expect(
        "POST /api/registrations",
        json!({"email": "e@example.com", "link": link_token().0}),
    );
    let registering = api.start_registering(email(), None);
    assert_eq!(registering.await, Ok(started));
    server.expect(
        "POST /api/registrations",
        json!({"email": "e@example.com", "link": null}),
    );

    server.answers_nothing();
    assert_eq!(api.prove(proof(), mail_code()).await, Ok(()));
    server.expect(
        "POST /api/proofs/code",
        json!({"proof": "proof", "code": "1234 5678"}),
    );
}

/// By it the server knows this Mac, so that strangers cannot keep its owner from a new password.
#[tokio::test]
async fn the_mark_goes_along_wherever_there_is_a_place_for_it() {
    let server = Recorder::start().await;
    let api = &server.api;
    for mark in [None, Some("mark-of-the-last-time")] {
        if let Some(mark) = mark {
            api.resume_mark(DeviceMark(mark.into()));
        }
        let started = ProofStarted {
            proof: proof(),
            needs_code: true,
        };
        server.answers(started.clone());
        let resetting = api.start_password_reset("a@example.com".into()).await;
        assert_eq!(resetting, Ok(started.clone()));
        server.expect(
            "POST /api/password-resets",
            json!({"email": "a@example.com", "mark": mark}),
        );
        let new_email = api.start_new_email("f@example.com".into(), Some(password()));
        assert_eq!(new_email.await, Ok(started.clone()));
        server.expect(
            "POST /api/account/email",
            json!({
                "email": "f@example.com",
                "current_password": "four quiet otters",
                "mark": mark,
            }),
        );
        let same_email = api.start_new_email("a@example.com".into(), None);
        assert_eq!(same_email.await, Ok(started));
        server.expect(
            "POST /api/account/email",
            json!({"email": "a@example.com", "current_password": null, "mark": mark}),
        );
        server.answers_nothing();
        assert_eq!(api.send_code_again(proof()).await, Ok(()));
        server.expect(
            "POST /api/proofs/mail",
            json!({"proof": "proof", "mark": mark}),
        );
        server.answers(managed(person("b")));
        let change = UpdateAccountRequest {
            is_admin: Some(true),
            current_password: Some(password()),
            ..Default::default()
        };
        let changed = api.change_account(&account_b(), change).await;
        assert_eq!(changed, Ok(managed(person("b"))));
        assert_eq!(server.take()[0].body["mark"], json!(mark));
    }
}

#[tokio::test]
async fn every_question_of_an_administrator_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = &server.api;
    let one = managed(person("b"));

    let accounts = vec![one.clone()];
    server.answers(AccountList {
        accounts: accounts.clone(),
    });
    assert_eq!(api.accounts().await, Ok(accounts));
    server.expect("GET /api/accounts", Value::Null);

    let settings = RegisteringSettings {
        who: WhoMayRegister::Domains,
        domains: vec!["example.com".into()],
        mail: true,
    };
    server.answers(settings.clone());
    assert_eq!(api.registering().await, Ok(settings.clone()));
    server.expect("GET /api/registering", Value::Null);
    let set = api.set_registering(&only_example()).await;
    assert_eq!(set, Ok(settings));
    server.expect(
        "PUT /api/registering",
        json!({"who": "domains", "domains": ["example.com"]}),
    );

    let link = registration_link_entry("one");
    server.answers(RegistrationLinkList {
        links: vec![link.clone()],
    });
    assert_eq!(api.registration_links().await, Ok(vec![link.clone()]));
    server.expect("GET /api/registration-links", Value::Null);
    let created = RegistrationLinkCreated {
        url: registration_link("one"),
        link,
    };
    server.answers(created.clone());
    assert_eq!(api.make_registration_link(10).await, Ok(created));
    server.expect("POST /api/registration-links", json!({"max_uses": 10}));
    server.answers_nothing();
    assert_eq!(api.end_registration_link(&link_id()).await, Ok(()));
    server.expect("DELETE /api/registration-links/one", Value::Null);
}

/// Two administrators with lists of different age do not undo each other.
#[tokio::test]
async fn a_change_of_an_account_names_only_what_changes() {
    let server = Recorder::start().await;
    let backend = online(server.api.clone());
    let one = managed(person("b"));
    server.answers(one.clone());
    let with = |field: &str, value: Value| {
        let mut body = json!({
            "disabled": null,
            "is_admin": null,
            "current_password": null,
            "mark": null,
        });
        body[field] = value;
        body
    };
    for (change, body) in [
        (AccountChange::Stop, with("disabled", true.into())),
        (AccountChange::Resume, with("disabled", false.into())),
        (AccountChange::TakeRoleAway, with("is_admin", false.into())),
    ] {
        let changed = backend.change_account(account_b(), change, None).await;
        assert_eq!(changed, Ok(one.clone()));
        server.expect("PUT /api/accounts/account-b", body);
    }
    let change = AccountChange::MakeAdministrator;
    let changed = backend.change_account(account_b(), change, Some(password()));
    assert_eq!(changed.await, Ok(one));
    let mut body = with("is_admin", true.into());
    body["current_password"] = "four quiet otters".into();
    server.expect("PUT /api/accounts/account-b", body);
}

#[tokio::test]
async fn a_refusal_says_how_long_to_wait_and_whom_nobody_knows() {
    let server = Recorder::start().await;
    let answers = |error: ApiError| {
        let error = serde_json::to_string(&error).unwrap();
        *server.answer.lock().unwrap() = (StatusCode::BAD_REQUEST, error);
    };
    answers(ApiError {
        wait_seconds: Some(3600),
        ..ApiError::new(ErrorCode::TooOften, "")
    });
    let refused = server
        .api
        .start_password_reset("a@example.com".into())
        .await;
    let wait_seconds = 3600;
    assert_eq!(refused, Err(Failure::TooOften { wait_seconds }));

    answers(ApiError {
        email: Some("e@example.com".into()),
        ..ApiError::new(ErrorCode::AddressUnknown, "")
    });
    let refused = server.api.create(&new_meeting()).await;
    let unknown = Failure::AddressUnknown("e@example.com".into());
    assert_eq!(refused, Err(unknown));

    // Even if it leaves them out there is something to say.
    for code in [ErrorCode::TooOften, ErrorCode::AddressUnknown] {
        answers(ApiError::new(code, ""));
        let refused = server.api.create(&new_meeting()).await;
        assert_eq!(refused, Err(Failure::Refused(code)));
    }
}

/// The mark of the last login goes along with the next one, whichever way that takes.
#[tokio::test]
async fn every_way_to_a_login_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = &server.api;
    let mut news = api.new_logins();
    let mut expect_news = |token: &str, by| {
        let answer = logged_in(token, account());
        assert_eq!(news.try_recv(), Ok(NewLogin { answer, by }));
        assert!(news.is_empty());
    };

    server.answers(logged_in("first", account()));
    let email = String::from("a@example.com");
    assert_eq!(api.log_in(email, password()).await, Ok(account()));
    server.expect(
        "POST /api/app-logins/password",
        json!({"email": "a@example.com", "password": "four quiet otters", "mark": null}),
    );
    expect_news("first", By::Password);

    server.answers(logged_in("second", account()));
    let code = AppLoginCode("code".into());
    let finished = api.finish_login(code, AppLoginVerifier("verifier".into()));
    assert_eq!(finished.await, Ok(account()));
    server.expect(
        "POST /api/app-logins/token",
        json!({"code": "code", "verifier": "verifier", "mark": "mark-of-first"}),
    );
    expect_news("second", By::Browser);

    server.answers(logged_in("third", account()));
    let changed = api.change_password(password(), new_password()).await;
    assert_eq!(changed, Ok(account()));
    let [arrived] = &server.take()[..] else {
        panic!("one request");
    };
    assert_eq!(arrived.request, "PUT /api/app-logins/password");
    assert_eq!(arrived.login.as_deref(), Some("second"));
    let body = json!({
        "current": "four quiet otters",
        "new": "nine quiet otters",
        "mark": "mark-of-second",
    });
    assert_eq!(arrived.body, body);
    expect_news("third", By::NewPassword);
    let _ = api.people().await;
    assert_eq!(server.take()[0].login.as_deref(), Some("third"));

    server.answers(logged_in("fourth", account()));
    let registered = api.register(proof(), "参加者A".into(), password()).await;
    assert_eq!(registered, Ok(account()));
    server.expect(
        "POST /api/app-logins/registration",
        json!({
            "proof": "proof",
            "display_name": "参加者A",
            "password": "four quiet otters",
            "mark": "mark-of-third",
        }),
    );
    expect_news("fourth", By::Proof);
    server.answers(logged_in("fifth", account()));
    let reset = api.reset_password(proof(), new_password()).await;
    assert_eq!(reset, Ok(account()));
    server.expect(
        "POST /api/app-logins/password-reset",
        json!({
            "proof": "proof",
            "password": "nine quiet otters",
            "mark": "mark-of-fourth",
        }),
    );
    expect_news("fifth", By::Proof);
    let _ = api.people().await;
    assert_eq!(server.take()[0].login.as_deref(), Some("fifth"));

    // Somebody who is not logged in has no password to change. A mark from before is older than the one there is.
    api.log_out();
    api.resume_mark(DeviceMark("mark-of-the-last-time".into()));
    let refused = Err(Failure::Refused(ErrorCode::LoginRequired));
    let changed = api.change_password(password(), new_password()).await;
    assert_eq!(changed, refused);
    assert_eq!(server.take(), []);
    let _ = api.log_in("a@example.com".into(), password()).await;
    assert_eq!(server.take()[0].body["mark"], "mark-of-fifth");
}

#[tokio::test]
async fn every_question_about_recordings_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let recordings = vec![recorded("recording", UnixMillis(5))];
    let list = RecordingList {
        recordings,
        text_services: Some(services()),
    };
    server.answers(list.clone());
    for (login, session) in [(false, true), (true, false), (true, true)] {
        let api = Api::new(format!("http://{}", server.address).parse().unwrap()).unwrap();
        if login {
            api.resume_login(&self::login()).unwrap();
        }
        let of = RecordingsOf {
            room: room(),
            session: session.then(self::session),
        };
        assert_eq!(api.recordings(&of).await, Ok(list.clone()));
        let [arrived] = &server.take()[..] else {
            panic!("one request");
        };
        assert_eq!(arrived.request, "GET /api/rooms/room/recordings");
        assert_eq!(arrived.login.is_some(), login);
        assert_eq!(arrived.session.is_some(), session);
    }
}

#[tokio::test]
async fn every_question_about_texts_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = &server.api;
    let of = texts_of(Some(session()));
    let shown = json!({
        "speech": {"name": "ElevenLabs", "outside": true},
        "summary": {"name": "Anthropic", "outside": true},
    });

    let transcript = Transcript {
        room_title: "定例".into(),
        recording: recorded("recording", UnixMillis(5)),
        text_services: Some(services()),
        terms: vec!["田んぼ".into()],
        speakers: Vec::new(),
        lines: vec![line(3, "a", 1000, "かえる")],
        holes: Vec::new(),
        summary: None,
    };
    server.answers(transcript.clone());
    assert_eq!(api.transcript(&of).await, Ok(transcript));
    let address = "/api/rooms/room/recordings/recording";
    server.expect(&format!("GET {address}/transcript"), Value::Null);

    let texts = RecordingTexts {
        told_speech: true,
        version: "one".into(),
        ..RecordingTexts::default()
    };
    server.answers(texts.clone());
    let texts = Ok(texts);
    assert_eq!(api.make_transcript(&of, &transcript_order()).await, texts);
    server.expect(
        &format!("POST {address}/transcript"),
        json!({"terms": ["田んぼ"], "summary": true, "replace": false, "shown": shown}),
    );
    assert_eq!(api.retry_transcript(&of, &text_order()).await, texts);
    server.expect(
        &format!("POST {address}/transcript/retry"),
        json!({"shown": shown}),
    );
    assert_eq!(api.make_summary(&of, &text_order()).await, texts);
    server.expect(&format!("POST {address}/summary"), json!({"shown": shown}));

    let corrected = Corrected {
        lines: vec![line(3, "a", 1000, "カエル")],
        late: vec![LineId(4)],
    };
    server.answers(corrected.clone());
    assert_eq!(api.correct_lines(&of, &corrections()).await, Ok(corrected));
    server.expect(
        &format!("PUT {address}/transcript/lines"),
        json!({"lines": [{"id": 3, "text": "カエル", "was": "かえる"}]}),
    );

    server.answers_nothing();
    assert_eq!(api.stop_transcript(&of).await, Ok(()));
    server.expect(&format!("DELETE {address}/transcript/making"), Value::Null);
    assert_eq!(api.delete_transcript(&of).await, Ok(()));
    server.expect(&format!("DELETE {address}/transcript"), Value::Null);
    assert_eq!(api.stop_summary(&of).await, Ok(()));
    server.expect(&format!("DELETE {address}/summary/making"), Value::Null);
    assert_eq!(api.delete_summary(&of).await, Ok(()));
    server.expect(&format!("DELETE {address}/summary"), Value::Null);

    server.refuses(StatusCode::CONFLICT, ErrorCode::Conflict);
    let refused = api.make_summary(&of, &text_order()).await;
    assert_eq!(refused, Err(Failure::Refused(ErrorCode::Conflict)));
}

#[tokio::test]
async fn texts_come_with_the_login_the_session_or_both() {
    let mut server = Patient::start().await;
    let api = server.api.clone();
    let text = "\u{feff}定例\n";
    for (has_login, has_session) in [(false, true), (true, false), (true, true)] {
        api.log_out();
        if has_login {
            api.resume_login(&login()).unwrap();
        }
        let of = texts_of(has_session.then(session));
        let expected = |request: &str| Arrived {
            request: request.into(),
            login: has_login.then(|| "login".into()),
            session: has_session.then(|| "Bearer session".into()),
            range: None,
            body: Value::Null,
        };
        let answering = async {
            let (arrived, answer) = server.next().await;
            answer.send(().into_response()).unwrap();
            arrived
        };
        let (_, arrived) = tokio::join!(api.transcript(&of), answering);
        let address = "GET /api/rooms/room/recordings/recording/transcript";
        assert_eq!(arrived, expected(address));

        let answering = async {
            let (arrived, answer) = server.next().await;
            let name = "attachment; filename=\"transcript-20261228-2105.txt\"";
            let headers = [("content-disposition", name)];
            answer.send((headers, text).into_response()).unwrap();
            arrived
        };
        let (file, arrived) = tokio::join!(api.transcript_file(&of, 540), answering);
        let as_sent = TextFile {
            name: "transcript-20261228-2105.txt".into(),
            bytes: text.into(),
        };
        assert_eq!(file, Ok(as_sent));
        let address = "GET /api/recordings/recording/transcript.txt?utc_offset=540";
        assert_eq!(arrived, expected(address));
    }
    // West of Greenwich, and a file that could end up anywhere.
    let answering = async {
        let (arrived, answer) = server.next().await;
        let headers = [("content-disposition", "attachment; filename=\"../a.txt\"")];
        answer.send((headers, text).into_response()).unwrap();
        arrived.request
    };
    let of = texts_of(None);
    let (file, request) = tokio::join!(api.transcript_file(&of, -480), answering);
    assert_eq!(file, Err(Failure::UnreadableAnswer));
    assert!(request.ends_with("/transcript.txt?utc_offset=-480"));
}

fn part_of_a_file(range: &str, body: impl Into<Body>) -> Response {
    let headers = [("content-range", range)];
    (StatusCode::PARTIAL_CONTENT, headers, body.into()).into_response()
}

async fn read_all(mut stream: FileStream) -> Result<Vec<u8>, Failure> {
    let mut read = Vec::new();
    while let Some(piece) = stream.next().await {
        read.extend(piece?);
    }
    Ok(read)
}

#[tokio::test]
async fn a_part_of_a_file_comes_with_the_login_the_session_or_both() {
    let mut server = Patient::start().await;
    let api = server.api.clone();
    let bytes: Vec<u8> = (0..100).collect();
    for (has_login, has_session) in [(false, true), (true, false), (true, true)] {
        api.log_out();
        if has_login {
            api.resume_login(&login()).unwrap();
        }
        let of = file_of(has_session.then(session));
        let answering = async {
            let (arrived, answer) = server.next().await;
            let body = bytes.clone();
            answer
                .send(part_of_a_file("bytes 100-199/1234", body))
                .unwrap();
            arrived
        };
        let (stream, arrived) = tokio::join!(api.file(&of, 100..200), answering);
        assert_eq!(read_all(stream.ok().unwrap()).await, Ok(bytes.clone()));
        let expected = Arrived {
            request: "GET /api/recordings/recording/files/a%2Fb.wav".into(),
            login: has_login.then(|| "login".into()),
            session: has_session.then(|| "Bearer session".into()),
            range: Some("bytes=100-199".into()),
            body: Value::Null,
        };
        assert_eq!(arrived, expected);
    }
    // There is nothing to ask for.
    let nothing = api.file(&file_of(None), 7..7).await.ok().unwrap();
    assert_eq!(read_all(nothing).await, Ok(Vec::new()));
    server.expect_nothing().await;
}

#[tokio::test]
async fn only_the_right_part_of_a_file_is_taken() {
    let elsewhere = Recorder::start().await;
    let target = format!("http://{}/file", elsewhere.address);
    let mut server = Patient::start().await;
    let api = server.api.clone();
    api.resume_login(&login()).unwrap();
    let of = file_of(Some(session()));
    let whole = vec![0; 100];
    let refused = |code| Err(Failure::Refused(code));
    let forbidden = refuse(StatusCode::FORBIDDEN, ErrorCode::Forbidden).into_response();
    for (answer, expected) in [
        (
            part_of_a_file("bytes 0-99/100", whole.clone()),
            Ok(whole.clone()),
        ),
        // The whole file instead of the part.
        (
            whole.clone().into_response(),
            Err(Failure::UnreadableAnswer),
        ),
        (
            part_of_a_file("bytes 1-100/200", whole.clone()),
            Err(Failure::UnreadableAnswer),
        ),
        (
            part_of_a_file("", whole.clone()),
            Err(Failure::UnreadableAnswer),
        ),
        (
            (StatusCode::TEMPORARY_REDIRECT, [("location", target)]).into_response(),
            Err(Failure::UnreadableAnswer),
        ),
        (forbidden, refused(ErrorCode::Forbidden)),
        // It breaks off.
        (
            part_of_a_file("bytes 0-99/100", vec![0; 10]),
            Err(Failure::Unreachable),
        ),
        (
            part_of_a_file("bytes 0-99/100", {
                let broken = std::io::Error::other("the disk is gone");
                Body::from_stream(stream::iter([Ok(vec![0; 10]), Err(broken)]))
            }),
            Err(Failure::Unreachable),
        ),
    ] {
        let answering = async {
            let (_, asks) = server.next().await;
            asks.send(answer).unwrap();
        };
        let (stream, ()) = tokio::join!(api.file(&of, 0..100), answering);
        let read = match stream {
            Ok(stream) => read_all(stream).await,
            Err(failure) => Err(failure),
        };
        assert_eq!(read, expected);
    }
    assert_eq!(elsewhere.take(), []);
}

/// Everything else has to be answered within half a minute. A long file only has to go on coming.
#[tokio::test]
async fn a_file_takes_as_long_as_it_takes() {
    let mut server = Patient::start().await;
    let api = server.api.clone();
    let of = file_of(None);
    let (pieces, sent) = mpsc::unbounded_channel::<Result<Vec<u8>, std::io::Error>>();
    let answering = async {
        let (_, asks) = server.next().await;
        let body = stream::unfold(sent, async |mut sent| Some((sent.recv().await?, sent)));
        let answer = part_of_a_file("bytes 0-49/50", Body::from_stream(body));
        asks.send(answer).unwrap();
    };
    let (stream, ()) = tokio::join!(api.file(&of, 0..50), answering);
    let mut stream = stream.ok().unwrap();
    // While something blocks, the clock goes on only when it is told to.
    let (awake, sleeps) = std::sync::mpsc::channel::<()>();
    let still = tokio::task::spawn_blocking(move || sleeps.recv());
    tokio::time::pause();
    for _ in 0..5 {
        pieces.send(Ok(vec![1; 10])).unwrap();
        assert_eq!(stream.next().await, Some(Ok(vec![1; 10])));
        tokio::time::advance(Duration::from_secs(20)).await;
    }
    assert!(stream.next().await.is_none());
    drop(awake);
    let _ = still.await;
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
            "invited": [{"email": "b@example.com", "co_host": true}],
            "guest_entry": "ask",
            "recording_access": "everyone",
        }),
    );
    assert_eq!(api.meeting(&room()).await, one);
    server.expect("GET /api/rooms/room", Value::Null);
    assert_eq!(api.invite_address(&room(), &address_b()).await, one);
    server.expect(
        "POST /api/rooms/room/invited",
        json!({"email": "b@example.com", "co_host": true}),
    );
    assert_eq!(api.set_co_host(&room(), &invited_b(), false).await, one);
    server.expect(
        "PUT /api/rooms/room/invited/invited-b",
        json!({"co_host": false}),
    );
    assert_eq!(api.uninvite(&room(), &invited_b()).await, one);
    server.expect("DELETE /api/rooms/room/invited/invited-b", Value::Null);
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
        json!({"display_name": "参加者D", "request": "request", "names_services": true}),
    );
    let joined = api.join(&invite, "参加者D".into(), None).await;
    assert_eq!(joined.unwrap().0, admission());
    server.expect(
        "POST /api/invites/abc/join",
        json!({"display_name": "参加者D", "request": null, "names_services": true}),
    );
    let back = api.rejoin(&room(), &session()).await;
    assert_eq!(back.unwrap().0, admission());
    let [arrived] = &server.take()[..] else {
        panic!("one request");
    };
    assert_eq!(arrived.request, "POST /api/rooms/room/rejoin");
    assert_eq!(arrived.session.as_deref(), Some("Bearer session"));
    assert_eq!(arrived.body, json!({"names_services": true}));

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

fn only_example() -> RegisteringChange {
    RegisteringChange {
        who: WhoMayRegister::Domains,
        domains: vec!["example.com".into()],
    }
}

fn link_id() -> RegistrationLinkId {
    RegistrationLinkId("one".into())
}

fn new_speech(mark: Option<&str>) -> SpeechChange {
    SpeechChange {
        setting: Some(NewSpeech {
            service: SpeechService::Azure,
            resource: Some("meetings-speech".into()),
            key: Some(ServiceKey("0123456789abcdef".into())),
            hours_per_day: Some(20),
        }),
        current_password: password(),
        mark: mark.map(|mark| DeviceMark(mark.into())),
    }
}

fn no_summary(mark: Option<&str>) -> SummaryChange {
    SummaryChange {
        setting: None,
        current_password: password(),
        mark: mark.map(|mark| DeviceMark(mark.into())),
    }
}

/// The own ones, and those of the whole server. Both changes name this Mac by its mark.
#[tokio::test]
async fn every_question_about_the_services_goes_to_its_own_route() {
    let server = Recorder::start().await;
    let api = server.api.clone();
    api.resume_mark(DeviceMark("mark-of-the-last-time".into()));
    let backend = online(api);
    let settings = ServiceSettings {
        speech: SpeechSetting {
            fixed: None,
            saved: Some(azure()),
        },
        summary: SummarySetting {
            fixed: None,
            saved: Some(anthropic()),
        },
        ready: true,
    };
    for (of, route) in [
        (ServicesOf::Own, "/api/account/text-services"),
        (ServicesOf::Everybody, "/api/text-services"),
    ] {
        server.answers(settings.clone());
        assert_eq!(backend.services(of).await, Ok(settings.clone()));
        server.expect(&format!("GET {route}"), Value::Null);

        let speech = ServiceChange::Speech(new_speech(None).setting);
        let set = backend.set_service(of, speech, password()).await;
        assert_eq!(set, Ok(settings.clone()));
        server.expect(
            &format!("PUT {route}/speech"),
            json!(new_speech(Some("mark-of-the-last-time"))),
        );
        let removed = backend.set_service(of, ServiceChange::Summary(None), password());
        assert_eq!(removed.await, Ok(settings.clone()));
        server.expect(
            &format!("PUT {route}/summary"),
            json!(no_summary(Some("mark-of-the-last-time"))),
        );

        let result = KeyTestResult::UsedUp;
        server.answers(KeyTest { result });
        for (kind, name) in [
            (ServiceKind::Speech, "speech"),
            (ServiceKind::Summary, "summary"),
        ] {
            assert_eq!(backend.try_key(of, kind).await, Ok(result));
            server.expect(&format!("POST {route}/{name}/test"), Value::Null);
        }
    }
}

/// Without the change of the password, for which there has to be a login.
const QUESTIONS: usize = 67;

/// What comes back does not matter here.
async fn ask_everything(api: &Api) {
    let _ = api.account().await;
    let _ = api.web_address().await;
    let (code, verifier) = ("code".into(), "verifier".into());
    let _ = api
        .finish_login(AppLoginCode(code), AppLoginVerifier(verifier))
        .await;
    let _ = api.log_in("a@example.com".into(), password()).await;
    let _ = api.rename("参加者A".into()).await;
    let _ = api.logins().await;
    let _ = api.end_other_login(&LoginId("one".into())).await;
    let _ = api.end_other_logins().await;
    let _ = api.accounts().await;
    let stopped = UpdateAccountRequest {
        disabled: Some(true),
        ..Default::default()
    };
    let _ = api.change_account(&account_b(), stopped).await;
    let _ = api.login_options().await;
    let email = || String::from("a@example.com");
    let _ = api.start_registering(email(), Some(link_token())).await;
    let _ = api.start_password_reset(email()).await;
    let _ = api.prove(proof(), mail_code()).await;
    let _ = api.send_code_again(proof()).await;
    let _ = api.register(proof(), "参加者A".into(), password()).await;
    let _ = api.reset_password(proof(), password()).await;
    let _ = api.start_new_email(email(), Some(password())).await;
    let _ = api.finish_new_email(proof(), Some(mail_code())).await;
    let _ = api.registering().await;
    let _ = api.set_registering(&only_example()).await;
    let _ = api.registration_links().await;
    let _ = api.make_registration_link(1).await;
    let _ = api.end_registration_link(&link_id()).await;
    let _ = api.own_services().await;
    let _ = api.set_own_speech(new_speech(None)).await;
    let _ = api.set_own_summary(no_summary(None)).await;
    let _ = api.try_own_speech().await;
    let _ = api.try_own_summary().await;
    let _ = api.services().await;
    let _ = api.set_speech(new_speech(None)).await;
    let _ = api.set_summary(no_summary(None)).await;
    let _ = api.try_speech().await;
    let _ = api.try_summary().await;
    let of = RecordingsOf {
        room: room(),
        session: None,
    };
    let _ = api.recordings(&of).await;
    let _ = api.file(&file_of(None), 0..5).await;
    let of = texts_of(None);
    let _ = api.transcript(&of).await;
    let _ = api.make_transcript(&of, &transcript_order()).await;
    let _ = api.retry_transcript(&of, &text_order()).await;
    let _ = api.stop_transcript(&of).await;
    let _ = api.delete_transcript(&of).await;
    let _ = api.correct_lines(&of, &corrections()).await;
    let _ = api.make_summary(&of, &text_order()).await;
    let _ = api.stop_summary(&of).await;
    let _ = api.delete_summary(&of).await;
    let _ = api.transcript_file(&of, 0).await;
    let _ = api.people().await;
    let _ = api.meetings(20).await;
    let _ = api.create(&new_meeting()).await;
    let _ = api.meeting(&room()).await;
    let _ = api.invite_address(&room(), &address_b()).await;
    let _ = api.set_co_host(&room(), &invited_b(), true).await;
    let _ = api.uninvite(&room(), &invited_b()).await;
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
    assert_eq!(before.len(), QUESTIONS);
    assert_eq!(logins(&before), vec![None; QUESTIONS]);

    // A copy shares the login, as the background work of the app has one.
    let copy = server.api.clone();
    copy.resume_login(&login()).unwrap();
    ask_everything(&server.api).await;
    let with_login = server.take();
    assert_eq!(logins(&with_login), vec![Some("login".into()); QUESTIONS]);
    let without_login = |mut one: Arrived| {
        one.login = None;
        one
    };
    let with_login: Vec<_> = with_login.into_iter().map(without_login).collect();
    assert_eq!(with_login, before);

    let ended = server.api.log_out().expect("there was a login");
    ask_everything(&copy).await;
    assert_eq!(logins(&server.take()), vec![None; QUESTIONS]);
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
        api.resume_login(&login()).unwrap();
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
        assert_eq!(api.resume_login(&login()), Err(Failure::NotEncrypted));
        assert!(api.log_out().is_none(), "the login was kept");
        let backend = online(api);
        let resumed = backend.resume_login(login()).await;
        assert_eq!(resumed, Err(Failure::NotEncrypted));
        let started = backend.start_login().await;
        assert!(matches!(started, Err(Failure::NotEncrypted)));
    }
}

/// This address leads to this computer too, but nothing says so.
#[tokio::test]
async fn no_password_and_no_proof_is_sent_in_the_clear() {
    let server = Recorder::start().await;
    let open = format!("http://0.0.0.0:{}", server.address.port());
    let backend = online(Api::new(open.parse().unwrap()).unwrap());
    let not_encrypted = Err(Failure::NotEncrypted);
    let logged_in = backend.log_in("a@example.com".into(), password()).await;
    assert_eq!(logged_in, not_encrypted);
    let changed = backend.change_password(password(), new_password()).await;
    assert_eq!(changed, not_encrypted);
    let registered = backend.register(proof(), "参加者A".into(), password());
    assert_eq!(registered.await, not_encrypted);
    let reset = backend.reset_password(proof(), password()).await;
    assert_eq!(reset, not_encrypted);
    let finished = backend.finish_new_email(proof(), Some(mail_code())).await;
    assert_eq!(finished, not_encrypted);
    let not_encrypted = Err(Failure::NotEncrypted);
    let email = || String::from("a@example.com");
    for started in [
        backend.start_registering(email(), Some(link_token())),
        backend.start_password_reset(email()),
        backend.start_new_email(email(), Some(password())),
    ] {
        assert_eq!(started.await, not_encrypted);
    }
    let not_encrypted = Err(Failure::NotEncrypted);
    for done in [
        backend.prove(proof(), mail_code()),
        backend.send_code_again(proof()),
    ] {
        assert_eq!(done.await, not_encrypted);
    }
    let change = AccountChange::MakeAdministrator;
    let changed = backend.change_account(account_b(), change, Some(password()));
    assert_eq!(changed.await, Err(Failure::NotEncrypted));
    for of in [ServicesOf::Own, ServicesOf::Everybody] {
        for change in [
            ServiceChange::Speech(new_speech(None).setting),
            ServiceChange::Summary(None),
        ] {
            let set = backend.set_service(of, change, password()).await;
            assert_eq!(set, Err(Failure::NotEncrypted));
        }
    }
    assert_eq!(server.take(), []);

    let _ = backend.people().await;
    assert_eq!(server.take().len(), 1, "nothing could have arrived");
}

/// Two windows, or the browser and the password. Only the first one becomes a login.
#[tokio::test]
async fn of_two_who_log_in_at_once_the_first_one_counts() {
    let mut server = Patient::start().await;
    let backend = online(server.api.clone());
    let mut news = backend.new_logins();
    let email = || String::from("a@example.com");
    let first = backend.log_in(email(), password());
    let (_, answer) = server.next().await;
    let second = backend.log_in(email(), password());
    let proven = backend.register(proof(), "参加者A".into(), password());
    server.expect_nothing().await;
    let response = Json(logged_in("first", account())).into_response();
    answer.send(response).unwrap();
    assert_eq!(first.await, Ok(account()));
    assert_eq!(second.await, Err(Failure::OtherLogin));
    assert_eq!(proven.await, Err(Failure::OtherLogin));
    server.expect_nothing().await;
    assert_eq!(news.recv().await.unwrap().by, By::Password);
    assert!(news.is_empty());

    // Whoever asks afterwards knows of the first one, and the server ends that.
    let third = backend.log_in(email(), password());
    let (arrived, answer) = server.next().await;
    assert_eq!(arrived.login.as_deref(), Some("first"));
    let response = Json(logged_in("third", account())).into_response();
    answer.send(response).unwrap();
    assert_eq!(third.await, Ok(account()));
}

/// The server may have a new login by then that nobody else knows.
#[tokio::test]
async fn a_login_that_is_under_way_is_put_in_place_also_if_nobody_waits_for_it() {
    let mut server = Patient::start().await;
    let backend = online(server.api.clone());
    let mut news = backend.new_logins();
    drop(backend.log_in("a@example.com".into(), password()));
    let (_, answer) = server.next().await;
    let response = Json(logged_in("first", account())).into_response();
    answer.send(response).unwrap();
    assert_eq!(news.recv().await.unwrap().answer.account, account());
    assert!(backend.has_login());
}

#[tokio::test]
async fn what_is_asked_while_the_login_changes_waits_and_stays_with_its_account() {
    let mut server = Patient::start().await;
    let backend = online(server.api.clone());
    assert!(server.api.resume_login(&login()).is_ok());
    let whose = backend.account();
    let (_, answer) = server.next().await;
    answer.send(Json(account()).into_response()).unwrap();
    assert_eq!(whose.await, Ok(account()));

    let changing = backend.change_password(password(), new_password());
    let (_, answer) = server.next().await;
    let asked = backend.people();
    server.expect_nothing().await;
    let response = Json(logged_in("second", account())).into_response();
    answer.send(response).unwrap();
    assert_eq!(changing.await, Ok(account()));
    let (arrived, answer) = server.next().await;
    assert_eq!(arrived.request, "GET /api/people");
    assert_eq!(arrived.login.as_deref(), Some("second"));
    let nobody = PeopleList { people: Vec::new() };
    answer.send(Json(nobody).into_response()).unwrap();
    assert_eq!(asked.await, Ok(Vec::new()));

    // Now somebody else logs in. What the first one has asked for does not happen in their name.
    let other = Account {
        id: account_b(),
        ..account()
    };
    let changing = backend.log_in("b@example.com".into(), password());
    let (_, answer) = server.next().await;
    let asked = backend.create(new_meeting());
    let response = Json(logged_in("of-b", other.clone())).into_response();
    answer.send(response).unwrap();
    assert_eq!(changing.await, Ok(other));
    assert_eq!(asked.await, Err(Failure::OtherLogin));
    server.expect_nothing().await;
}

#[tokio::test]
async fn an_old_refusal_ends_no_newer_login() {
    let mut server = Patient::start().await;
    let backend = online(server.api.clone());
    let other = Account {
        id: account_b(),
        ..account()
    };
    for (next, goes_out_again) in [(account(), true), (other, false)] {
        let first = backend.log_in("a@example.com".into(), password());
        let (_, answer) = server.next().await;
        let response = Json(logged_in("first", account())).into_response();
        answer.send(response).unwrap();
        first.await.unwrap();

        let asked = backend.people();
        let (_, late) = server.next().await;
        let second = backend.log_in("next@example.com".into(), password());
        let (_, answer) = server.next().await;
        let response = Json(logged_in("second", next)).into_response();
        answer.send(response).unwrap();
        second.await.unwrap();
        // The answer to the question of before comes only now, and is about the login that is gone.
        late.send(login_required()).unwrap();
        if goes_out_again {
            let (arrived, answer) = server.next().await;
            assert_eq!(arrived.request, "GET /api/people");
            assert_eq!(arrived.login.as_deref(), Some("second"));
            let nobody = PeopleList { people: Vec::new() };
            answer.send(Json(nobody).into_response()).unwrap();
            assert_eq!(asked.await, Ok(Vec::new()));
        } else {
            assert_eq!(asked.await, Err(Failure::OtherLogin));
            server.expect_nothing().await;
        }
        assert!(backend.has_login());
    }

    // The refusal of the present one ends it.
    let asked = backend.people();
    let (_, answer) = server.next().await;
    answer.send(login_required()).unwrap();
    assert_eq!(asked.await, Err(Failure::Refused(ErrorCode::LoginRequired)));
    assert!(!backend.has_login());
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

    server.api.resume_login(&login()).unwrap();
    server.answers_nothing();
    assert_eq!(backend.log_out().await, Ok(()));
    let [arrived] = &server.take()[..] else {
        panic!("one request");
    };
    assert_eq!(arrived.request, "POST /api/logout");
    assert_eq!(arrived.login.as_deref(), Some("login"));

    server.api.resume_login(&login()).unwrap();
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
                email: "b@example.com".into(),
                co_host: false,
            },
            "POST /api/rooms/room/invited",
        ),
        (
            MeetingChange::CoHost {
                id: invited_b(),
                co_host: true,
            },
            "PUT /api/rooms/room/invited/invited-b",
        ),
        (
            MeetingChange::Uninvite(invited_b()),
            "DELETE /api/rooms/room/invited/invited-b",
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
        choices: Choices::default(),
        stay: None,
    };
    let joined = backend.join(
        invite(),
        "参加者A".into(),
        Some(request()),
        Choices::default(),
        false,
    );
    let failed = joined.await.err().expect("there is no media server");
    assert_eq!(failed.failure, no_call);
    assert_eq!(failed.lost, Some(lost.clone()));

    let muted = LostCall {
        choices: Choices {
            microphone: false,
            camera: true,
            ..Choices::default()
        },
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
        let choices = Choices::default();
        let joined = backend.join(invite(), "参加者A".into(), None, choices, false);
        let failed = joined.await.err().unwrap();
        assert_eq!(failed.failure, Failure::Refused(code));
        assert_eq!(failed.lost, None);
    }
}

/// Closing the page before joining drops the answer. Before the server has let somebody in that has to be enough: they would be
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
                false => {
                    let choices = Choices::default();
                    backend.join(invite(), "参加者A".into(), None, choices, false)
                }
                true => {
                    let access = RoomAccess {
                        room: room(),
                        session: session(),
                    };
                    let lost = LostCall {
                        access,
                        choices: Choices::default(),
                        stay: None,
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
    let choices = |microphone| Choices {
        microphone,
        ..Choices::default()
    };
    let lost = |microphone| LostCall {
        access: RoomAccess {
            room: room(),
            session: session(),
        },
        choices: choices(microphone),
        stay: None,
    };
    let is_recorded = |microphone| NotJoined {
        failure: Failure::Recorded,
        lost: Some(lost(microphone)),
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
        let joining = backend.join(
            invite(),
            "参加者A".into(),
            Some(request()),
            choices(true),
            false,
        );
        assert_eq!(joining.await.err(), Some(is_recorded(true)));
        let coming_back = backend.rejoin(lost(false), false);
        assert_eq!(coming_back.await.err(), Some(is_recorded(false)));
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
    server.api.resume_login(&login()).unwrap();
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
