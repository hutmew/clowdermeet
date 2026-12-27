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
use clowdermeet_desktop::backend::{Backend as _, By, LoginAttempt, NewLogin, Online};
use clowdermeet_desktop::call::{Colour, Equipment};
use clowdermeet_desktop::login::{Listener, challenge};
use clowdermeet_desktop::ui::account::{InMemory, Kept, KeptLogin, Login, LoginStore, Who};
use clowdermeet_desktop::ui::outside::{LOGIN_PAGE, Outside};
use clowdermeet_protocol::{
    Account, ApiError, AppLoginResponse, AppLoginTokenRequest, DeviceMark, ErrorCode, LoginToken,
    Password, Role, WebAddress,
};
use futures_util::FutureExt as _;
use gpui_kit::{App, AppContext as _, Entity, Task, TestAppContext};
use reqwest::Url;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::time::timeout;

mod support;
use support::fake::{FakeServer, LOGIN, MARK, PASSWORD, Question, person};
use support::mac::Mac;

/// Knows one code, and says what it was asked.
#[derive(Clone, Default)]
struct Server {
    verifiers: Arc<Mutex<Vec<String>>>,
    /// The logins that came along with the questions for a new one.
    replaced: Arc<Mutex<Vec<Option<String>>>>,
    ended: Arc<Mutex<Vec<String>>>,
}

const RIGHT: &str = "right-code";

impl Server {
    async fn start(self) -> Online {
        let (verifiers, replaced) = (self.verifiers, self.replaced);
        let finish = async move |headers: HeaderMap,
                                 Json(request): Json<AppLoginTokenRequest>|
                    -> Response {
            let login = headers.get("clowdermeet-login");
            let login = login.map(|login| login.to_str().unwrap().to_owned());
            replaced.lock().unwrap().push(login);
            verifiers.lock().unwrap().push(request.verifier.0);
            match request.code.0.as_str() {
                RIGHT => Json(AppLoginResponse {
                    login_token: LoginToken("new-login".into()),
                    account: account(),
                    mark: DeviceMark("mark".into()),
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
        Online::new(Handle::current(), api, Equipment::Synthetic(Colour::Red))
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
    let mut news = backend.new_logins();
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

    assert_eq!(login.await, Ok(account()));
    let NewLogin { answer, by } = news.recv().await.unwrap();
    assert_eq!((answer.account, by), (account(), By::Browser));
    // What the app keeps for the next start.
    assert_eq!(answer.login_token, LoginToken("new-login".into()));
    assert_eq!(answer.mark, DeviceMark("mark".into()));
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
    assert_eq!(login.await.unwrap(), account());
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
        assert_eq!(login.await.unwrap(), account());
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
    assert_eq!(login.await.unwrap(), account());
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
    assert_eq!(logged_in, Ok(account()));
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

    let away = Online::new(
        Handle::current(),
        nobody().await,
        Equipment::Synthetic(Colour::Red),
    );
    assert!(matches!(
        away.start_login().await,
        Err(Failure::Unreachable)
    ));
}

/// Each question for a new one carries the one before, and with the answer the server has ended that.
#[tokio::test]
async fn a_new_login_ends_the_one_before() {
    let server = Server::default();
    let backend = server.clone().start().await;
    // The server is asked whose it is, does not know it, and it is gone again.
    let old = LoginToken("old-login".into());
    assert!(backend.resume_login(old).await.is_err());
    for _ in 0..2 {
        let LoginAttempt { page, login } = start(&backend).await;
        visit(read_page(&page).0, "/?code=right-code").await;
        login.await.unwrap();
    }
    let replaced = server.replaced.lock().unwrap().clone();
    assert_eq!(replaced, [None, Some("new-login".to_owned())]);
    // So nothing is left to do for the app.
    assert!(server.ended.lock().unwrap().is_empty());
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
    fn read(&self, cx: &App) -> Task<anyhow::Result<Kept>> {
        self.answer(self.logins.read(cx))
    }

    fn write(&self, kept: &Kept, cx: &App) -> Task<anyhow::Result<()>> {
        self.answer(self.logins.write(kept, cx))
    }
}

fn kept(login: Option<&str>, mark: &str) -> Kept {
    Kept {
        login: login.map(|token| KeptLogin {
            token: LoginToken(token.into()),
            name: "参加者A".into(),
        }),
        mark: Some(DeviceMark(mark.into())),
    }
}

fn of_the_last_time() -> Kept {
    kept(Some("of-the-last-time"), "mark-of-the-last-time")
}

/// An app that starts with a login from the last time.
struct Start {
    server: Rc<FakeServer>,
    store: Rc<Watched>,
    outside: Outside,
}

impl Start {
    fn new(cx: &mut TestAppContext) -> Self {
        let server = FakeServer::new(Role::Host);
        server.is_logged_in.set(false);
        let store = Rc::new(Watched::default());
        let written = cx.update(|cx| store.logins.write(&of_the_last_time(), cx));
        written.detach();
        let outside = Outside {
            logins: store.clone(),
            ..Mac::new(cx).outside
        };
        Self {
            server,
            store,
            outside,
        }
    }

    /// Everything has answered by then.
    fn open(&self, cx: &mut TestAppContext) -> Entity<Login> {
        let (backend, outside) = (self.server.clone(), self.outside.clone());
        let login = cx.new(|cx| Login::new(backend, outside, cx));
        cx.run_until_parked();
        login
    }

    fn who(&self, cx: &mut TestAppContext) -> Who {
        let login = self.open(cx);
        login.read_with(cx, |login, _| login.who().clone())
    }

    fn kept(&self) -> Kept {
        self.store.logins.kept()
    }
}

#[gpui_kit::test]
fn the_login_of_the_last_time_goes_on(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    assert_eq!(start.who(cx), Who::Known(account()));
    assert_eq!(start.kept(), of_the_last_time());
    let mark = start.server.mark.borrow().clone();
    assert_eq!(mark, of_the_last_time().mark);
}

/// The mark stays. With it nobody can keep the owner of the account out by typing wrong passwords.
#[gpui_kit::test]
fn a_login_that_the_server_does_not_know_is_forgotten(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let refused = Failure::Refused(ErrorCode::LoginRequired);
    start.server.fails(Question::ResumeLogin, refused);
    assert_eq!(start.who(cx), Who::Nobody);
    assert_eq!(start.kept(), kept(None, "mark-of-the-last-time"));
}

#[gpui_kit::test]
fn a_server_that_does_not_answer_ends_no_login(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    for failure in [
        Failure::Unreachable,
        Failure::Refused(ErrorCode::Internal),
        Failure::UnreadableAnswer,
    ] {
        start.server.fails(Question::ResumeLogin, failure);
        assert_eq!(start.who(cx), Who::Named("参加者A".into()));
        assert_eq!(start.kept(), of_the_last_time());
    }
}

#[gpui_kit::test]
fn without_a_login_from_the_last_time_nothing_is_asked(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    // If anybody on the way could read the login, not even the store is.
    start.server.offers_login.set(false);
    assert_eq!(start.who(cx), Who::Nobody);
    assert_eq!(start.store.asked.get(), 0);
    start.server.offers_login.set(true);

    start.store.refuses.set(true);
    assert_eq!(start.who(cx), Who::Nobody);
    start.store.refuses.set(false);
    let written = cx.update(|cx| start.store.logins.write(&kept(None, "mark"), cx));
    written.detach();
    assert_eq!(start.who(cx), Who::Nobody);
    assert_eq!(start.server.times(Question::ResumeLogin), 0);
}

#[gpui_kit::test]
fn a_new_login_is_kept_and_logging_out_leaves_the_mark(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let login = start.open(cx);
    let password = Password(PASSWORD.into());
    let logging_in = start.server.log_in("a@example.com".into(), password);
    assert_eq!(logging_in.now_or_never(), Some(Ok(account())));
    cx.run_until_parked();
    assert_eq!(start.kept(), kept(Some(LOGIN), MARK));

    // Every login takes the place of the one before, also the one after another password.
    let new = Password("nine quiet otters swim".into());
    let changing = start.server.change_password(Password(PASSWORD.into()), new);
    assert_eq!(changing.now_or_never(), Some(Ok(account())));
    cx.run_until_parked();
    assert_eq!(start.kept(), kept(Some("login-of-a-2"), MARK));

    // The person is logged out here also if the server does not hear of it.
    start.server.fails(Question::LogOut, Failure::Unreachable);
    login.update(cx, |login, cx| login.log_out(cx));
    assert!(!start.server.is_logged_in.get());
    cx.run_until_parked();
    assert_eq!(start.kept(), kept(None, MARK));
    assert_eq!(start.server.times(Question::LogOut), 1);
}

/// The first answer that comes back may be older than the login.
#[gpui_kit::test]
fn an_old_refusal_logs_nobody_out(cx: &mut TestAppContext) {
    let start = Start::new(cx);
    let login = start.open(cx);
    let refused = Failure::Refused(ErrorCode::LoginRequired);
    login.update(cx, |login, cx| login.heard(&refused, cx));
    let who = login.read_with(cx, |login, _| login.who().clone());
    assert_eq!(who, Who::Known(account()));
    start.server.is_logged_in.set(false);
    login.update(cx, |login, cx| login.heard(&refused, cx));
    let who = login.read_with(cx, |login, _| login.who().clone());
    assert_eq!(who, Who::Nobody);
}

#[gpui_kit::test]
fn in_the_background_nothing_outside_the_app_changes(cx: &mut TestAppContext) {
    let quiet = Equipment::Synthetic(Colour::Red);
    let outside = Outside::in_background(quiet, None);
    // The credentials of gpui's test platform keep nothing, so this one has to be a store of its own.
    let written = cx.update(|cx| outside.logins.write(&of_the_last_time(), cx));
    written.detach();
    let reading = cx.update(|cx| outside.logins.read(cx));
    let read = reading.now_or_never().unwrap().unwrap();
    assert_eq!(read, of_the_last_time());

    let page = "https://meet.example.com/app-login".parse().unwrap();
    cx.update(|cx| (outside.browse)(LOGIN_PAGE, &page, cx));
    assert_eq!(cx.opened_url(), None);

    let server = "http://127.0.0.1:8787".parse().unwrap();
    let mac = Outside::of_this_mac(&server, quiet, None);
    cx.update(|cx| (mac.browse)(LOGIN_PAGE, &page, cx));
    assert_eq!(cx.opened_url().as_deref(), Some(page.as_str()));
}

/// Whoever starts the app with `--devices synthetic` is told that no sound comes from the speakers. That counts for
/// recordings too, also outside a call.
#[test]
fn recordings_are_heard_only_on_the_real_speakers() {
    let server = "http://127.0.0.1:8787".parse().unwrap();
    let quiet = Equipment::Synthetic(Colour::Red);
    assert!(Outside::of_this_mac(&server, Equipment::Real, None).aloud);
    assert!(!Outside::of_this_mac(&server, quiet, None).aloud);
    for equipment in [Equipment::Real, quiet] {
        assert!(!Outside::in_background(equipment, None).aloud);
    }
}
