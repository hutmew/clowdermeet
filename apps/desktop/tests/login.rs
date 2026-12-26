//! Logging in through the browser with real connections on this computer, and what the window makes of it.

use std::cell::Cell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse as _, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clowdermeet_desktop::api::{Api, Failure};
use clowdermeet_desktop::backend::{Backend, LoginAttempt, Online};
use clowdermeet_desktop::call::AudioMode;
use clowdermeet_desktop::login::{Listener, challenge};
use clowdermeet_desktop::ui::account::{self, InMemory, KeptLogin, LoginStore, Page, Resumed};
use clowdermeet_desktop::ui::outside::{LOGIN_PAGE, Outside};
use clowdermeet_protocol::{
    Account, ApiError, AppLoginResponse, AppLoginTokenRequest, ErrorCode, LoginToken, Role, RoomId,
    WebAddress,
};
use futures_util::FutureExt as _;
use gpui_kit::{App, Task, TestAppContext};
use reqwest::Url;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::time::timeout;

mod support;
use support::fake::{FakeServer, LOGIN, Question, person, room};

/// Knows one code, and says what it was asked.
#[derive(Clone, Default)]
struct Server {
    verifiers: Arc<Mutex<Vec<String>>>,
    ended: Arc<Mutex<Vec<String>>>,
}

const RIGHT: &str = "right-code";

impl Server {
    async fn start(self) -> Online {
        let verifiers = self.verifiers;
        let finish = async move |Json(request): Json<AppLoginTokenRequest>| -> Response {
            verifiers.lock().unwrap().push(request.verifier.0);
            match request.code.0.as_str() {
                RIGHT => Json(AppLoginResponse {
                    login_token: LoginToken("new-login".into()),
                    account: account(),
                })
                .into_response(),
                "broken" => refuse(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal),
                _ => refuse(StatusCode::UNAUTHORIZED, ErrorCode::LoginFailed),
            }
        };
        let ended = self.ended;
        let logout = async move |headers: HeaderMap| {
            let login = headers["clowdermeet-login"].to_str().unwrap().to_owned();
            ended.lock().unwrap().push(login);
            StatusCode::NO_CONTENT
        };
        let who = async |headers: HeaderMap| match headers.get("clowdermeet-login") {
            Some(login) if login == "new-login" => Json(account()).into_response(),
            _ => refuse(StatusCode::UNAUTHORIZED, ErrorCode::LoginRequired),
        };
        let origin = "https://meet.example.com".to_owned();
        let router = Router::new()
            .route(
                "/api/web-address",
                get(async || Json(WebAddress { origin })),
            )
            .route("/api/app-logins/token", post(finish))
            .route("/api/logout", post(logout))
            .route("/api/account", get(who));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let api = Api::new(format!("http://{address}").parse().unwrap()).unwrap();
        Online::new(Handle::current(), api, AudioMode::Synthetic)
    }
}

fn refuse(status: StatusCode, code: ErrorCode) -> Response {
    let message = String::new();
    (status, Json(ApiError { code, message })).into_response()
}

fn account() -> Account {
    Account {
        id: person("a").id,
        email: "a@example.com".into(),
        display_name: "参加者A".into(),
        is_admin: false,
    }
}

async fn start(backend: &Online) -> LoginAttempt {
    let attempt = backend.start_login().await;
    attempt.unwrap_or_else(|failure| panic!("{failure}"))
}

/// Port and challenge, as the page reads them.
fn read_page(page: &Url) -> (SocketAddr, String) {
    let (port, challenge) = page.fragment().unwrap().split_once('&').unwrap();
    let port = port.strip_prefix("port=").unwrap().parse::<u16>().unwrap();
    let challenge = challenge.strip_prefix("challenge=").unwrap();
    (([127, 0, 0, 1], port).into(), challenge.to_owned())
}

/// The whole answer. It ends because the app closes the connection.
async fn send(app: SocketAddr, request: &str) -> String {
    let mut browser = TcpStream::connect(app).await.unwrap();
    browser.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    browser.read_to_string(&mut answer).await.unwrap();
    answer
}

/// As browsers do it.
async fn visit(app: SocketAddr, target: &str) -> String {
    let request = format!(
        "GET {target} HTTP/1.1\r\nHost: {app}\r\nCookie: other-program=secret-cookie\r\n\r\n"
    );
    send(app, &request).await
}

async fn is_closed(app: SocketAddr) -> bool {
    // The task that has the port ends a moment after it was told to.
    for _ in 0..100 {
        if TcpStream::connect(app).await.is_err() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

#[tokio::test]
async fn the_browser_brings_a_login_for_the_app() {
    let server = Server::default();
    let backend = server.clone().start().await;
    let LoginAttempt { page, login } = start(&backend).await;
    let (app, seen) = read_page(&page);
    assert!(app.port() >= 1024);
    assert_eq!(
        page.as_str(),
        format!(
            "https://meet.example.com/app-login#port={}&challenge={seen}",
            app.port()
        )
    );
    assert_eq!(
        backend.account().await,
        Err(Failure::Refused(ErrorCode::LoginRequired))
    );

    let answer = visit(app, "/?code=right-code").await;
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(
        answer
            .contains("ログインしました。アプリに戻ってください。このページは閉じてかまいません。")
    );
    let source = env!("CARGO_PKG_REPOSITORY");
    assert!(answer.contains(&format!(r#"<a href="{source}">ソースコード</a>"#)));
    // The address of the page has the code in it.
    assert!(answer.contains("Referrer-Policy: no-referrer\r\n"));

    let login = login.await.unwrap();
    assert_eq!(login.account, account());
    assert_eq!(login.login_token, LoginToken("new-login".into()));
    assert_eq!(backend.account().await, Ok(account()));
    assert!(is_closed(app).await);

    // The server learns first the hash and at the end what was hashed.
    let verifiers = server.verifiers.lock().unwrap().clone();
    let [verifier] = &verifiers[..] else {
        panic!("{} verifiers", verifiers.len());
    };
    let verifier = clowdermeet_protocol::AppLoginVerifier(verifier.clone());
    assert_eq!(challenge(&verifier), seen);
    assert!(server.ended.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nothing_but_the_right_code_ends_the_waiting() {
    let backend = Server::default().start().await;
    let LoginAttempt { page, login } = start(&backend).await;
    let (app, _) = read_page(&page);

    for other in [
        "/",
        "/favicon.ico",
        "/?state=x",
        "/app-login?code=right-code",
    ] {
        let answer = visit(app, other).await;
        assert!(answer.starts_with("HTTP/1.1 404 Not Found\r\n"), "{other}");
    }
    let posted = format!("POST /?code={RIGHT} HTTP/1.1\r\nHost: {app}\r\n\r\n");
    assert!(send(app, &posted).await.starts_with("HTTP/1.1 404"));

    let wrong = visit(app, "/?code=wrong").await;
    assert!(wrong.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{wrong}");
    assert!(wrong.contains("ログインできませんでした。アプリからもう一度お試しください。"));
    assert!(
        !wrong.contains("wrong"),
        "the page repeats what it was sent"
    );

    // Nobody reads on for ever until the first line ends.
    let long = format!("/?code={RIGHT}&more={}", "x".repeat(8 * 1024));
    assert!(visit(app, &long).await.starts_with("HTTP/1.1 404"));

    // Somebody who hangs up.
    drop(TcpStream::connect(app).await.unwrap());

    let answer = visit(app, "/?code=right-code").await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert_eq!(login.await.unwrap().account, account());
}

/// The browser sends along the cookies of every other program that has pages on this computer.
#[tokio::test]
async fn long_headers_keep_nobody_from_logging_in() {
    for length in [9 * 1024, 2 * 1024 * 1024] {
        let backend = Server::default().start().await;
        let LoginAttempt { page, login } = start(&backend).await;
        let (app, _) = read_page(&page);
        let cookies = "x".repeat(length);
        let headers = format!("HTTP/1.1\r\nHost: {app}\r\nCookie: {cookies}\r\n\r\n");
        let visiting = async {
            let other = send(app, &format!("GET /favicon.ico {headers}")).await;
            let answer = send(app, &format!("GET /?code={RIGHT} {headers}")).await;
            (other, answer)
        };
        let (other, answer) = timeout(Duration::from_secs(5), visiting).await.unwrap();
        assert!(other.starts_with("HTTP/1.1 404"), "{other}");
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(answer.ends_with("</html>\n"), "{answer}");
        assert_eq!(login.await.unwrap().account, account());
    }
}

/// Any page in the browser can open as many as it likes, and again and again.
#[tokio::test]
async fn silent_connections_keep_nobody_from_logging_in() {
    let backend = Server::default().start().await;
    let LoginAttempt { page, login } = start(&backend).await;
    let (app, _) = read_page(&page);
    let mut silent = Vec::new();
    for number in [8, 100] {
        for _ in 0..number {
            silent.push(TcpStream::connect(app).await.unwrap());
        }
        let visiting = timeout(Duration::from_secs(5), visit(app, "/?code=wrong"));
        let answer = visiting.await.expect("nobody has to wait for a place");
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
    }
    let visiting = timeout(Duration::from_secs(5), visit(app, "/?code=right-code"));
    let answer = visiting.await.expect("nobody has to wait for a place");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert_eq!(login.await.unwrap().account, account());
}

#[tokio::test]
async fn a_request_can_come_in_pieces() {
    let backend = Server::default().start().await;
    let LoginAttempt { page, login } = start(&backend).await;
    let (app, _) = read_page(&page);
    let mut browser = TcpStream::connect(app).await.unwrap();
    browser.set_nodelay(true).unwrap();
    for piece in [
        "GET /?code=ri",
        "ght-code HTTP/1.1\r",
        "\nHost: 127.0.0.1\r\n\r",
        "\n",
    ] {
        browser.write_all(piece.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Also with a browser that does not hang up when it has its answer.
    let logged_in = timeout(Duration::from_secs(5), login).await.unwrap();
    assert_eq!(logged_in.unwrap().account, account());
}

#[tokio::test]
async fn giving_up_closes_the_port() {
    let backend = Server::default().start().await;
    let LoginAttempt { page, login } = start(&backend).await;
    let (app, _) = read_page(&page);
    assert!(TcpStream::connect(app).await.is_ok());
    drop(login);
    assert!(is_closed(app).await);
    assert_eq!(
        backend.account().await,
        Err(Failure::Refused(ErrorCode::LoginRequired))
    );
}

#[tokio::test]
async fn the_waiting_has_an_end() {
    let backend = nobody().await;
    let listener = Listener::open().await.unwrap();
    let page = listener.page(&"https://meet.example.com".parse().unwrap());
    let (app, _) = read_page(&page);
    let waiting = listener.wait(backend, Duration::from_millis(50));
    let outcome = timeout(Duration::from_secs(5), waiting).await.unwrap();
    assert_eq!(outcome, Err(Failure::LoginTooLate));
    assert!(is_closed(app).await);
}

async fn nobody() -> Api {
    let nobody = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = nobody.local_addr().unwrap();
    drop(nobody);
    Api::new(format!("http://{address}").parse().unwrap()).unwrap()
}

/// Another try with the same code would not help, and the person should not wait in front of an app that waits.
#[tokio::test]
async fn a_server_that_fails_ends_the_waiting() {
    let backend = Server::default().start().await;
    let LoginAttempt { page, login } = start(&backend).await;
    let (app, _) = read_page(&page);
    let answer = visit(app, "/?code=broken").await;
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
    assert_eq!(login.await, Err(Failure::Refused(ErrorCode::Internal)));
    assert!(is_closed(app).await);

    let listener = Listener::open().await.unwrap();
    let page = listener.page(&"https://meet.example.com".parse().unwrap());
    let (app, _) = read_page(&page);
    let waiting = tokio::spawn(listener.wait(nobody().await, Duration::from_secs(5)));
    visit(app, "/?code=right-code").await;
    assert_eq!(waiting.await.unwrap(), Err(Failure::Unreachable));

    let away = Online::new(Handle::current(), nobody().await, AudioMode::Synthetic);
    assert!(matches!(
        away.start_login().await,
        Err(Failure::Unreachable)
    ));
}

#[tokio::test]
async fn a_new_login_ends_the_one_before() {
    let server = Server::default();
    let backend = server.clone().start().await;
    // The server is asked whose it is, does not know it, and it is gone again.
    let old = LoginToken("old-login".into());
    assert!(backend.resume_login(old).await.is_err());
    for expected in [Vec::<&str>::new(), vec!["new-login"]] {
        let LoginAttempt { page, login } = start(&backend).await;
        visit(read_page(&page).0, "/?code=right-code").await;
        login.await.unwrap();
        for _ in 0..100 {
            if server.ended.lock().unwrap().len() == expected.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(*server.ended.lock().unwrap(), expected);
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What the other tests do meanwhile gets into this log too: for a single thread `tracing` does not turn on what
/// another thread has already found turned off.
#[tokio::test]
async fn no_secret_gets_into_a_log() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let server = Server::default();
    let backend = server.clone().start().await;
    let LoginAttempt { page, login } = start(&backend).await;
    let (app, seen) = read_page(&page);
    visit(app, "/favicon.ico").await;
    visit(app, "/?code=wrong-code").await;
    visit(app, "/?code=right-code").await;
    login.await.unwrap();
    backend.account().await.unwrap();
    backend.log_out().await.unwrap();

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("the server refused"), "nothing was logged");
    let verifier = server.verifiers.lock().unwrap()[0].clone();
    for secret in [
        "secret-cookie",
        "wrong-code",
        RIGHT,
        "new-login",
        &verifier,
        &seen,
    ] {
        assert!(!log.contains(secret), "{secret} was logged");
    }
}

/// A store that says what was asked of it, and can refuse like the Keychain.
#[derive(Default)]
struct Watched {
    logins: InMemory,
    refuses: Cell<bool>,
    asked: Cell<usize>,
}

impl Watched {
    fn answer<T: 'static>(&self, answer: Task<anyhow::Result<T>>) -> Task<anyhow::Result<T>> {
        self.asked.update(|times| times + 1);
        match self.refuses.get() {
            true => Task::ready(Err(anyhow::anyhow!("the person pressed Deny"))),
            false => answer,
        }
    }
}

impl LoginStore for Watched {
    fn read(&self, cx: &App) -> Task<anyhow::Result<Option<KeptLogin>>> {
        self.answer(self.logins.read(cx))
    }

    fn write(&self, login: &KeptLogin, cx: &App) -> Task<anyhow::Result<()>> {
        self.answer(self.logins.write(login, cx))
    }

    fn delete(&self, cx: &App) -> Task<anyhow::Result<()>> {
        self.answer(self.logins.delete(cx))
    }
}

fn kept() -> KeptLogin {
    KeptLogin {
        token: LoginToken("of-the-last-time".into()),
        name: "参加者A".into(),
    }
}

/// An app that starts with a login from the last time.
struct Start {
    server: Rc<FakeServer>,
    backend: Rc<dyn Backend>,
    store: Rc<Watched>,
    outside: Outside,
}

impl Start {
    fn new(cx: &mut TestAppContext) -> Self {
        let server = FakeServer::new(Role::Host);
        server.is_logged_in.set(false);
        let store = Rc::new(Watched::default());
        cx.update(|cx| store.logins.write(&kept(), cx)).detach();
        let outside = Outside {
            logins: store.clone(),
            ..Outside::in_background()
        };
        Self {
            backend: server.clone(),
            server,
            store,
            outside,
        }
    }

    fn resume(&self, cx: &mut TestAppContext) -> Resumed {
        let resuming = cx.update(|cx| account::resume(&self.backend, &self.outside, cx));
        cx.run_until_parked();
        resuming.now_or_never().expect("everything has answered")
    }

    fn is_kept(&self, cx: &mut TestAppContext) -> Option<KeptLogin> {
        let reading = cx.update(|cx| self.store.logins.read(cx));
        reading.now_or_never().unwrap().unwrap()
    }
}

#[gpui_kit::test]
fn the_login_of_the_last_time_goes_on(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    assert_eq!(start.resume(cx), Resumed::LoggedIn(account()));
    assert_eq!(start.is_kept(cx), Some(kept()));
}

#[gpui_kit::test]
fn a_login_that_the_server_does_not_know_is_forgotten(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let refused = Failure::Refused(ErrorCode::LoginRequired);
    start.server.fails(Question::ResumeLogin, refused);
    assert_eq!(start.resume(cx), Resumed::LoggedOut);
    assert_eq!(start.is_kept(cx), None);
}

#[gpui_kit::test]
fn a_server_that_does_not_answer_ends_no_login(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    for failure in [
        Failure::Unreachable,
        Failure::Refused(ErrorCode::Internal),
        Failure::UnreadableAnswer,
    ] {
        start.server.fails(Question::ResumeLogin, failure.clone());
        let unknown = Resumed::Unknown {
            name: "参加者A".into(),
            failure,
        };
        assert_eq!(start.resume(cx), unknown);
        assert_eq!(start.is_kept(cx), Some(kept()));
    }
}

#[gpui_kit::test]
fn without_a_login_from_the_last_time_nothing_is_asked(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    // If anybody on the way could read the login, not even the store is.
    start.server.offers_login.set(false);
    assert_eq!(start.resume(cx), Resumed::LoggedOut);
    assert_eq!(start.store.asked.get(), 0);
    start.server.offers_login.set(true);

    start.store.refuses.set(true);
    assert_eq!(start.resume(cx), Resumed::LoggedOut);
    start.store.refuses.set(false);
    cx.update(|cx| start.store.logins.delete(cx)).detach();
    assert_eq!(start.resume(cx), Resumed::LoggedOut);
    assert_eq!(start.server.times(Question::ResumeLogin), 0);
}

#[gpui_kit::test]
fn a_new_login_is_kept_and_logging_out_removes_it(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let login = AppLoginResponse {
        login_token: LoginToken(LOGIN.into()),
        account: account(),
    };
    cx.update(|cx| account::keep(&login, &start.outside, cx));
    cx.run_until_parked();
    let new = KeptLogin {
        token: login.login_token,
        name: "参加者A".into(),
    };
    assert_eq!(start.is_kept(cx), Some(new));

    start.server.is_logged_in.set(true);
    // The person is logged out here also if the server does not hear of it.
    start.server.fails(Question::LogOut, Failure::Unreachable);
    cx.update(|cx| account::log_out(&start.backend, &start.outside, cx));
    assert!(!start.server.is_logged_in.get());
    cx.run_until_parked();
    assert_eq!(start.is_kept(cx), None);
    assert_eq!(start.server.times(Question::LogOut), 1);
}

#[gpui_kit::test]
fn in_the_background_nothing_outside_the_app_changes(cx: &mut TestAppContext) {
    let outside = Outside::in_background();
    // The credentials of gpui's test platform keep nothing, so this one has to be a store of its own.
    cx.update(|cx| outside.logins.write(&kept(), cx)).detach();
    let read = |cx: &mut TestAppContext| {
        let reading = cx.update(|cx| outside.logins.read(cx));
        reading.now_or_never().unwrap().unwrap()
    };
    assert_eq!(read(cx), Some(kept()));
    cx.update(|cx| outside.logins.delete(cx)).detach();
    assert_eq!(read(cx), None);

    let page = "https://meet.example.com/app-login".parse().unwrap();
    cx.update(|cx| (outside.browse)(LOGIN_PAGE, &page, cx));
    assert_eq!(cx.opened_url(), None);

    let mac = Outside::of_this_mac(&"http://127.0.0.1:8787".parse().unwrap());
    cx.update(|cx| (mac.browse)(LOGIN_PAGE, &page, cx));
    assert_eq!(cx.opened_url().as_deref(), Some(page.as_str()));
}

#[gpui_kit::test]
fn pages_open_in_the_browser_with_the_account_of_the_app(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let backend: Rc<dyn Backend> = server.clone();
    let outside = Outside::of_this_mac(&"http://127.0.0.1:8787".parse().unwrap());
    let open = |page: Page, cx: &mut TestAppContext| {
        let opening = cx.update(|cx| page.open(account().id, &backend, &outside, cx));
        cx.run_until_parked();
        opening.now_or_never().expect("the server has answered")
    };
    for (page, address) in [
        (
            Page::Recordings(room()),
            "https://meet.example.com/meetings/room/recordings#account=account-a",
        ),
        (
            Page::Settings,
            "https://meet.example.com/settings#account=account-a",
        ),
        (
            Page::Accounts,
            "https://meet.example.com/accounts#account=account-a",
        ),
    ] {
        assert_eq!(open(page, cx), Ok(()));
        assert_eq!(cx.opened_url().as_deref(), Some(address));
    }

    // Ids come from the server. Whatever is in them, they stay one part of the address.
    let strange = Page::Recordings(RoomId("../a?b#c".into()));
    assert_eq!(open(strange, cx), Ok(()));
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://meet.example.com/meetings/..%2Fa%3Fb%23c/recordings#account=account-a")
    );

    server.fails(Question::WebAddress, Failure::Unreachable);
    assert_eq!(open(Page::Settings, cx), Err(Failure::Unreachable));
    assert!(!cx.opened_url().unwrap().contains("settings"));
}
