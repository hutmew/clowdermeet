//! What a person logs in with: a browser that keeps its cookies, and the desktop app that keeps its login and its mark.

use std::cell::RefCell;
use std::collections::BTreeMap;

use clowdermeet_protocol::*;
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};

use super::fakes::*;

pub const PASSWORD: &str = "correct horse battery staple";
pub const OTHER: &str = "青い自転車とあめの日のねこ三匹";
pub const WRONG: &str = "nobody ever had this password";
pub const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) \
    Chrome/140.0.0.0 Safari/537.36";

/// The SHA-256 of "abc", which stands in for what the desktop app makes up.
pub const CHALLENGE: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

const OK: StatusCode = StatusCode::OK;
const NO_CONTENT: StatusCode = StatusCode::NO_CONTENT;

/// Keeps the cookies that it gets, like a browser.
pub struct Browser<'a> {
    server: &'a Server,
    pub cookies: RefCell<BTreeMap<String, String>>,
}

impl<'a> Browser<'a> {
    pub fn new(server: &'a Server) -> Self {
        Self {
            server,
            cookies: RefCell::default(),
        }
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call_as((), method, path, body).await
    }

    /// With a room session too.
    pub async fn call_as(
        &self,
        who: impl Into<Caller>,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let cookies: Vec<_> = (self.cookies.borrow().iter())
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let mut request = (self.server.request(method, path, who))
            .header(header::COOKIE, cookies.join("; "))
            .header(header::USER_AGENT, CHROME);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let answer = request.send().await.unwrap();
        for cookie in answer.headers().get_all(header::SET_COOKIE) {
            let cookie = cookie.to_str().unwrap();
            let (pair, rules) = cookie.split_once("; ").unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            let mut cookies = self.cookies.borrow_mut();
            if rules.split("; ").any(|rule| rule == "Max-Age=0") {
                cookies.remove(name);
            } else {
                cookies.insert(name.to_owned(), value.to_owned());
            }
        }
        answer_of(answer).await
    }

    pub async fn log_in(&self, email: &str, password: &str) -> (StatusCode, Value) {
        let body = json!({"email": email, "password": password});
        self.call(Method::POST, "/api/login", Some(body)).await
    }

    pub async fn use_link(&self, link: &PasswordLinkToken, password: &str) -> (StatusCode, Value) {
        let body = json!({"token": link, "password": password});
        self.call(Method::POST, "/api/password-links/use", Some(body))
            .await
    }

    pub async fn change_password(&self, current: &str, new: &str) -> (StatusCode, Value) {
        let body = json!({"current": current, "new": new});
        self.call(Method::PUT, "/api/account/password", Some(body))
            .await
    }

    /// Whether it is logged in.
    pub async fn is_in(&self) -> bool {
        self.call(Method::GET, "/api/account", None).await.0 == OK
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        let name = format!("clowdermeet-{name}");
        self.cookies.borrow().get(&name).cloned()
    }

    pub fn login(&self) -> Caller {
        Caller::login(&self.cookie("login").expect("it is not logged in"))
    }

    /// What the page `/app-login` hands to the desktop app.
    pub async fn approve_app(&self) -> Value {
        let body = Some(json!({ "challenge": CHALLENGE }));
        let (status, value) = self.call(Method::POST, "/api/app-logins", body).await;
        assert_eq!(status, OK, "{value}");
        value["code"].clone()
    }

    /// The same browser at this moment, as seen by somebody who has copied its cookies.
    pub fn copy(&self) -> Self {
        Self {
            server: self.server,
            cookies: self.cookies.clone(),
        }
    }

    pub async fn come_in(&self, invite: &InviteToken) -> JoinResponse {
        let path = format!("/api/invites/{}/join", invite.0);
        let body = json!({"display_name": "Someone"});
        let (status, value) = self.call(Method::POST, &path, Some(body)).await;
        assert_eq!(status, OK, "{value}");
        let joined = serde_json::from_value(value).unwrap();
        self.server.media.connect(&joined);
        joined
    }
}

pub const APP_PASSWORD: &str = "/api/app-logins/password";
pub const APP_TOKEN: &str = "/api/app-logins/token";

/// Keeps its login and its mark, like the desktop app.
pub struct DesktopApp<'a> {
    server: &'a Server,
    pub login: RefCell<Option<LoginToken>>,
    pub mark: RefCell<Option<DeviceMark>>,
}

impl<'a> DesktopApp<'a> {
    pub fn new(server: &'a Server) -> Self {
        Self {
            server,
            login: RefCell::default(),
            mark: RefCell::default(),
        }
    }

    pub fn login(&self) -> Caller {
        Caller {
            login: self.login.borrow().clone(),
            ..Caller::default()
        }
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.server.call(method, path, self.login(), body).await
    }

    /// One of the routes that give it a login.
    pub async fn enter(&self, method: Method, path: &str, mut body: Value) -> (StatusCode, Value) {
        body["mark"] = json!(*self.mark.borrow());
        let request = self.server.request(method, path, self.login()).json(&body);
        let answer = request.send().await.unwrap();
        assert!(!answer.headers().contains_key(header::SET_COOKIE), "{path}");
        let answer = answer_of(answer).await;
        if answer.0 == OK {
            let entered: AppLoginResponse = serde_json::from_value(answer.1.clone()).unwrap();
            self.login.replace(Some(entered.login_token));
            self.mark.replace(Some(entered.mark));
        }
        answer
    }

    pub async fn log_in(&self, email: &str, password: &str) -> (StatusCode, Value) {
        let body = json!({"email": email, "password": password});
        self.enter(Method::POST, APP_PASSWORD, body).await
    }

    pub async fn log_in_through(&self, browser: &Browser<'_>) -> (StatusCode, Value) {
        let body = json!({"code": browser.approve_app().await, "verifier": "abc"});
        self.enter(Method::POST, APP_TOKEN, body).await
    }

    pub async fn change_password(&self, current: &str, new: &str) -> (StatusCode, Value) {
        let body = json!({"current": current, "new": new});
        self.enter(Method::PUT, APP_PASSWORD, body).await
    }

    pub async fn log_out(&self) {
        let answer = self.call(Method::POST, "/api/logout", None).await;
        assert_eq!(answer.0, NO_CONTENT);
        self.login.replace(None);
    }

    pub async fn is_in(&self) -> bool {
        self.call(Method::GET, "/api/account", None).await.0 == OK
    }

    /// The same app at this moment, as seen by somebody who has copied what it keeps.
    pub fn copy(&self) -> Self {
        Self {
            server: self.server,
            login: self.login.clone(),
            mark: self.mark.clone(),
        }
    }

    /// The same mark and no login.
    pub fn only_mark(&self) -> Self {
        Self {
            login: RefCell::default(),
            ..self.copy()
        }
    }
}

pub fn code(answer: &(StatusCode, Value)) -> (u16, &str) {
    (answer.0.as_u16(), answer.1["code"].as_str().unwrap_or(""))
}

/// A new account without a password, and the link that sets one.
pub async fn with_link(server: &Server, email: &str, name: &str) -> (AccountId, PasswordLinkToken) {
    let id = add_account(&server.pool, email, name).await;
    let link = server.store.make_password_link(&id).await.unwrap();
    (id, link.unwrap())
}

/// A new account with `PASSWORD`, and the browser in which it was set.
pub async fn with_password<'a>(
    server: &'a Server,
    email: &str,
    name: &str,
) -> (AccountId, Browser<'a>) {
    let (id, link) = with_link(server, email, name).await;
    let browser = Browser::new(server);
    let answer = browser.use_link(&link, PASSWORD).await;
    assert_eq!(answer.0, OK, "{}", answer.1);
    (id, browser)
}

/// Four addresses: of nobody, of somebody who has proven it, of somebody who has not, and of somebody who is stopped.
pub async fn four_kinds(server: &Server, n: usize) -> [String; 4] {
    let email = |kind: &str| format!("{kind}{n:03}@example.com");
    for (kind, is_proven, is_stopped) in [
        ("prov", true, false),
        ("unpr", false, false),
        ("stop", true, true),
    ] {
        let id = add_account(&server.pool, &email(kind), "参加者A").await;
        let set = format!(
            "update accounts set disabled = {is_stopped}, password_hash = 'none',
                 email_proven_at = case when {is_proven} then now() end where id = '{id}'"
        );
        server.sql(&set).await;
    }
    ["none", "prov", "unpr", "stop"].map(email)
}

/// Somebody new, with the role.
pub async fn administrator(server: &Server) -> Somebody {
    let somebody = server.account().await;
    let change = format!(
        "update accounts set is_admin = true where id = '{}'",
        somebody.id()
    );
    server.sql(&change).await;
    somebody
}
