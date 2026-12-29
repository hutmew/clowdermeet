//! Accounts and meetings on the real server, which `scripts/with-stack.sh --server` starts.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use clowdermeet_protocol::{
    Account, AppLoginApproval, AppLoginCode, AppLoginRequest, AppLoginResponse,
    AppLoginTokenRequest, AppLoginVerifier, CreateRoomRequest, FinishRegistrationRequest,
    GuestEntry, InvitedAddress, LOGIN_HEADER, LoginToken, Meeting, Password, PasswordLinkToken,
    ProofStarted, RecordingAccess, RegistrationLinkToken, RegistrationRequest, SetPasswordRequest,
};
use reqwest::header::{COOKIE, SET_COOKIE};
use reqwest::{Response, Url};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

#[path = "../../../../crates/server/tests/support/mail.rs"]
mod mail;
use mail::Receiver;

pub fn server() -> String {
    std::env::var("CLOWDERMEET_SERVER").expect("run this with scripts/with-stack.sh --server")
}

/// Somebody's browser, for what our pages send from it. There is no window, and no page runs.
pub struct Browser {
    http: reqwest::Client,
    cookies: String,
    pub account: Account,
}

/// An address that nobody has used before.
pub fn new_address() -> String {
    static ADDRESSES: AtomicU32 = AtomicU32::new(0);
    let number = ADDRESSES.fetch_add(1, Ordering::Relaxed);
    format!("person-{}-{number}@example.com", std::process::id())
}

/// A folder for the server to run in, with an `.env` that says nothing. Without one it would look in the folders above,
/// and could find that of somebody at work. It is gone with this.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static FOLDERS: AtomicU32 = AtomicU32::new(0);
        let number = FOLDERS.fetch_add(1, Ordering::Relaxed);
        let name = format!("clowdermeet-program-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".env"), "").unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The server, which can only use the variables of the stack there.
fn program(folder: &Folder) -> Command {
    let program = std::env::var("E2E_SERVER").unwrap_or_else(|_| {
        let ours = "../../target/server/debug/clowdermeet-server";
        format!("{}/{ours}", env!("CARGO_MANIFEST_DIR"))
    });
    let mut program = Command::new(program);
    program.current_dir(&folder.0);
    program
}

/// The link that a command of the server prints for this address: `admin-link` or `password-link`.
pub fn link_of(command: &str, address: &str) -> String {
    link_from(program(&Folder::new()), command, address)
}

fn link_from(mut program: Command, command: &str, address: &str) -> String {
    let link = program.args([command, address]).output();
    let link = link.unwrap_or_else(|error| panic!("cannot run {program:?}: {error}"));
    assert!(link.status.success(), "{command}: {}", link.status);
    String::from_utf8(link.stdout).unwrap().trim().to_owned()
}

/// Another server, with a database of its own. It sends mail, to `mail` and nowhere else. It ends with this.
pub struct ServerWithMail {
    pub address: String,
    pub mail: Receiver,
    settings: Vec<(&'static str, String)>,
    folder: Folder,
    server: Child,
}

impl ServerWithMail {
    pub async fn start() -> Self {
        let database = std::env::var("E2E_DATABASE_FOR_MAIL");
        let database = database.expect("run this with scripts/with-stack.sh --server");
        let mail = Receiver::start().await;
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let place = free.local_addr().unwrap().to_string();
        drop(free);
        let address = format!("http://{place}");
        let folder = Folder::new();
        let settings = vec![
            ("DATABASE_URL", database),
            // Not the folder itself, where the secret for the saved keys goes.
            (
                "RECORDINGS_DIR",
                folder.0.join("recordings").display().to_string(),
            ),
            ("SERVER_ADDR", place),
            ("WEB_ORIGIN", address.clone()),
            ("MAIL_HOST", "127.0.0.1".into()),
            ("MAIL_PORT", mail.port.to_string()),
            ("MAIL_SECURITY", "none".into()),
            ("MAIL_FROM", "meet@example.com".into()),
        ];
        let mut server = program(&folder);
        server.envs(settings.clone());
        server.stdout(Stdio::null()).stderr(Stdio::null());
        let this = Self {
            server: server.spawn().unwrap(),
            address,
            mail,
            settings,
            folder,
        };
        let asking = async || reqwest::get(format!("{}/api/login", this.address)).await;
        let mut waited = Duration::ZERO;
        while asking().await.is_err() {
            assert!(waited < Duration::from_secs(20), "it does not start");
            waited += Duration::from_millis(100);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        this
    }

    pub fn link_of(&self, command: &str, address: &str) -> String {
        let mut program = program(&self.folder);
        program.envs(self.settings.clone());
        link_from(program, command, address)
    }
}

impl Drop for ServerWithMail {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

impl Browser {
    /// Logged in to an account that nobody has used before, of an administrator.
    pub async fn log_in() -> Self {
        Self::set_password(&link_of("admin-link", &new_address()), &random()).await
    }

    /// Whoever has got this link gives the account a password, and is logged in by that. On the server that has made the
    /// link.
    pub async fn set_password(link: &str, password: &str) -> Self {
        let password = SetPasswordRequest {
            token: PasswordLinkToken(token_of(link)),
            password: Password(password.into()),
        };
        let route = Url::parse(link).unwrap().join("/api/password-links/use");
        Self::logged_in_by(route.unwrap().as_str(), &password).await
    }

    /// Whoever has got this link for registering makes an account, and is logged in by that. The server must not send
    /// mail: otherwise there is a step more, with a code.
    pub async fn register(link: &str, display_name: &str, password: &str) -> Self {
        let wanted = RegistrationRequest {
            email: new_address(),
            link: Some(RegistrationLinkToken(token_of(link))),
        };
        let http = reqwest::Client::new();
        let started = http.post(route("registrations")).json(&wanted).send();
        let started = started.await.unwrap().error_for_status().unwrap();
        let ProofStarted { proof, needs_code } = started.json().await.unwrap();
        assert!(!needs_code, "the server sends mail");
        let finish = FinishRegistrationRequest {
            proof,
            display_name: display_name.into(),
            password: Password(password.into()),
        };
        Self::logged_in_by(&route("registrations/finish"), &finish).await
    }

    async fn logged_in_by(route: &str, request: &impl Serialize) -> Self {
        let http = reqwest::Client::new();
        let answer = http.post(route).json(request).send().await.unwrap();
        let answer = answer.error_for_status().unwrap();
        let cookies = answer.headers().get_all(SET_COOKIE).iter();
        let cookies = cookies.map(|cookie| cookie.to_str().unwrap().split(';').next().unwrap());
        let cookies = cookies.collect::<Vec<_>>().join("; ");
        Self {
            http,
            cookies,
            account: answer.json().await.unwrap(),
        }
    }

    /// The person presses 許可する on the page that the app has opened, and the browser goes back to the app.
    pub async fn allow(&self, page: &Url) -> reqwest::Result<Response> {
        let (_, challenge) = told(page);
        let AppLoginCode(code) = self.approve(challenge.into()).await;
        go_back(page, &code).await
    }

    async fn approve(&self, challenge: String) -> AppLoginCode {
        let allowing = self.http.post(route("app-logins"));
        let allowing = allowing
            .header(COOKIE, &self.cookies)
            .json(&AppLoginRequest { challenge })
            .send();
        let approval = allowing.await.unwrap().error_for_status().unwrap();
        let AppLoginApproval { code } = approval.json().await.unwrap();
        code
    }

    /// In the settings of the account: everywhere but in this browser.
    pub async fn end_all_other_logins(&self) {
        let ending = self.http.delete(route("account/logins"));
        let ending = ending.header(COOKIE, &self.cookies).send();
        ending.await.unwrap().error_for_status().unwrap();
    }
}

/// The browser goes back to the app that has opened this page. Fails if nobody listens there any more.
pub async fn go_back(page: &Url, code: &str) -> reqwest::Result<Response> {
    let (port, _) = told(page);
    reqwest::get(format!("http://127.0.0.1:{port}/?code={code}")).await
}

/// The port and the challenge that the app tells its page.
fn told(page: &Url) -> (&str, &str) {
    let told = page.fragment().and_then(|told| told.strip_prefix("port="));
    let told = told.and_then(|told| told.split_once("&challenge="));
    told.expect("a page that the app has opened")
}

/// Makes an account and logs the desktop app in to it, without the way through the app.
pub async fn log_in() -> AppLoginResponse {
    let browser = Browser::log_in().await;
    let verifier = random();
    let code = browser.approve(hex(&Sha256::digest(&verifier))).await;
    let verifier = AppLoginVerifier(verifier);
    let login = reqwest::Client::new()
        .post(route("app-logins/token"))
        .json(&AppLoginTokenRequest {
            code,
            verifier,
            mark: None,
        })
        .send();
    let login = login.await.unwrap().error_for_status().unwrap();
    login.json().await.unwrap()
}

/// Guests come in without asking.
pub async fn create_meeting(host: &LoginToken, invited: Vec<InvitedAddress>) -> Meeting {
    let request = CreateRoomRequest {
        title: "テスト".into(),
        invited,
        guest_entry: GuestEntry::Open,
        recording_access: RecordingAccess::Hosts,
    };
    let created = reqwest::Client::new()
        .post(route("rooms"))
        .header(LOGIN_HEADER, &host.0)
        .json(&request)
        .send();
    let created = created.await.unwrap().error_for_status().unwrap();
    created.json().await.unwrap()
}

fn token_of(link: &str) -> String {
    let (_, token) = link.split_once('#').expect("a link with a token");
    token.to_owned()
}

fn route(path: &str) -> String {
    format!("{}/api/{path}", server())
}

/// Also good for a password.
fn random() -> String {
    hex(&rand::random::<[u8; 32]>())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
