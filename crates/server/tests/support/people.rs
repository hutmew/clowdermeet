//! Who asks the server for something, with a login, a room session, both or none.

use std::ops::Deref;
use std::time::Duration;

use clowdermeet_protocol::*;
use clowdermeet_server::{Device, Store};
use reqwest::header;

/// What a request says about who sends it.
#[derive(Clone, Debug, Default)]
pub struct Caller {
    pub login: Option<LoginToken>,
    pub session: Option<SessionToken>,
    /// As a browser has it, and not in the header of the desktop app.
    pub login_is_cookie: bool,
}

impl Caller {
    pub fn session(token: &str) -> Self {
        Self {
            session: Some(SessionToken(token.to_owned())),
            ..Self::default()
        }
    }

    pub fn login(token: &str) -> Self {
        Self {
            login: Some(LoginToken(token.to_owned())),
            ..Self::default()
        }
    }

    pub fn in_browser(self) -> Self {
        Self {
            login_is_cookie: true,
            ..self
        }
    }
}

/// Nobody.
impl From<()> for Caller {
    fn from((): ()) -> Self {
        Self::default()
    }
}

/// Only with the room session.
impl From<&JoinResponse> for Caller {
    fn from(joined: &JoinResponse) -> Self {
        Self::session(&joined.session_token.0)
    }
}

impl From<&Somebody> for Caller {
    fn from(somebody: &Somebody) -> Self {
        Self::login(&somebody.login.0)
    }
}

/// As from a page in the call: with the login too, if there is one.
impl From<&InCall> for Caller {
    fn from(person: &InCall) -> Self {
        Self {
            login: person.account.as_ref().map(|account| account.login.clone()),
            ..Self::from(&person.joined)
        }
    }
}

impl From<&Caller> for Caller {
    fn from(caller: &Caller) -> Self {
        caller.clone()
    }
}

/// Somebody who is logged in, outside of any meeting.
#[derive(Clone, Debug)]
pub struct Somebody {
    pub account: Account,
    pub login: LoginToken,
}

impl Somebody {
    pub fn id(&self) -> &AccountId {
        &self.account.id
    }
}

/// Somebody in a call.
#[derive(Clone, Debug)]
pub struct InCall {
    pub account: Option<Somebody>,
    pub joined: JoinResponse,
}

impl InCall {
    pub fn somebody(&self) -> &Somebody {
        self.account.as_ref().expect("this is a guest")
    }

    /// Only the login, without the session.
    pub fn login(&self) -> Caller {
        self.somebody().into()
    }

    /// Only the session, without the login.
    pub fn session(&self) -> Caller {
        (&self.joined).into()
    }
}

impl Deref for InCall {
    type Target = JoinResponse;

    fn deref(&self) -> &JoinResponse {
        &self.joined
    }
}

/// The desktop app, as far as the server knows.
pub fn device() -> Device {
    Device {
        kind: LoginKind::App,
        label: "test".into(),
        replaces: None,
        browser: None,
    }
}

/// A new account, logged in. It has no password that works, because hashing one takes long.
pub async fn new_account(store: &Store, email: &str, name: &str, ttl: Duration) -> Somebody {
    let (_, link) = store.create_account(email, name).await.unwrap().unwrap();
    let device = device();
    let entered = store.use_password_link(&link, "of no password", &device, ttl);
    let entered = entered.await.unwrap().unwrap();
    Somebody {
        account: entered.account,
        login: entered.login,
    }
}

/// Sends along what the caller has.
pub fn sent_by(request: reqwest::RequestBuilder, who: &Caller) -> reqwest::RequestBuilder {
    let mut request = request;
    if let Some(LoginToken(login)) = &who.login {
        request = if who.login_is_cookie {
            request.header(header::COOKIE, format!("clowdermeet-login={login}"))
        } else {
            request.header(LOGIN_HEADER, login)
        };
    }
    if let Some(SessionToken(session)) = &who.session {
        request = request.bearer_auth(session);
    }
    request
}
