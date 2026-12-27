//! Accounts and meetings on the real server, which `scripts/with-stack.sh --server` starts.

use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use clowdermeet_protocol::{
    Account, AppLoginApproval, AppLoginCode, AppLoginRequest, AppLoginResponse,
    AppLoginTokenRequest, AppLoginVerifier, CreateRoomRequest, GuestEntry, InvitedAccount,
    LOGIN_HEADER, LoginToken, Meeting, Password, PasswordLinkToken, RecordingAccess,
    SetPasswordRequest,
};
use reqwest::header::{COOKIE, SET_COOKIE};
use reqwest::{Response, Url};
use sha2::{Digest as _, Sha256};

pub fn server() -> String {
    std::env::var("CLOWDERMEET_SERVER").expect("run this with scripts/with-stack.sh --server")
}

/// Somebody's browser, for what our pages send from it. There is no window, and no page runs.
pub struct Browser {
    http: reqwest::Client,
    cookies: String,
    pub account: Account,
}

impl Browser {
    /// Logged in to an account that nobody has used before.
    pub async fn log_in() -> Self {
        static ACCOUNTS: AtomicU32 = AtomicU32::new(0);
        let number = ACCOUNTS.fetch_add(1, Ordering::Relaxed);
        let address = format!("person-{}-{number}@example.com", std::process::id());
        let program = std::env::var("E2E_SERVER").unwrap_or_else(|_| {
            let ours = "../../target/server/debug/clowdermeet-server";
            format!("{}/{ours}", env!("CARGO_MANIFEST_DIR"))
        });
        // In a folder without .env, so that it can only use the variables of the stack.
        let link = Command::new(&program)
            .args(["admin-link", &address])
            .current_dir(std::env::temp_dir())
            .output()
            .unwrap_or_else(|error| panic!("cannot run the server at {program}: {error}"));
        assert!(link.status.success(), "admin-link: {}", link.status);
        let link = String::from_utf8(link.stdout).unwrap();
        Self::set_password(link.trim(), &random()).await
    }

    /// Whoever has got this link gives the account a password, and is logged in by that.
    pub async fn set_password(link: &str, password: &str) -> Self {
        let (_, token) = link.split_once('#').expect("a password link");
        let http = reqwest::Client::new();
        let password = SetPasswordRequest {
            token: PasswordLinkToken(token.into()),
            password: Password(password.into()),
        };
        let set = http.post(route("password-links/use")).json(&password);
        let set = set.send().await.unwrap().error_for_status().unwrap();
        let cookies = set.headers().get_all(SET_COOKIE).iter();
        let cookies = cookies.map(|cookie| cookie.to_str().unwrap().split(';').next().unwrap());
        let cookies = cookies.collect::<Vec<_>>().join("; ");
        Self {
            http,
            cookies,
            account: set.json().await.unwrap(),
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
pub async fn create_meeting(host: &LoginToken, invited: Vec<InvitedAccount>) -> Meeting {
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
