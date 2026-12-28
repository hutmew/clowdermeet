//! Who asks the server for something, with a login, a room session, both or none.

use std::ops::Deref;
use std::time::Duration;

use clowdermeet_protocol::*;
use clowdermeet_server::{Device, Entered, Store};
use reqwest::header;
use sqlx::PgPool;

/// What a request says about who sends it.
#[derive(Clone, Debug, Default)]
pub struct Caller {
    pub login: Option<LoginToken>,
    pub session: Option<SessionToken>,
    /// Sent as a browser does it, and not in the header of the desktop app. This says nothing about which of them
    /// has logged in, see `Server::in_browser`.
    pub login_is_cookie: bool,
    /// What a proxy says about where the request comes from.
    pub origin: Option<String>,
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

    /// The same login, sent as the cookie of a browser.
    pub fn by_cookie(self) -> Self {
        Self {
            login_is_cookie: true,
            ..self
        }
    }

    /// The same through a proxy. It counts only on a server that trusts 127.0.0.1.
    pub fn behind_proxy(self, origin: &str) -> Self {
        Self {
            origin: Some(origin.to_owned()),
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
    /// Of the device in which they have logged in.
    pub mark: DeviceMark,
}

impl From<Entered> for Somebody {
    fn from(entered: Entered) -> Self {
        Self {
            account: entered.account,
            login: entered.login,
            mark: entered.browser,
        }
    }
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

/// An account as an administrator could make it before people registered on their own: without a password, and with an
/// address that nobody has proven.
pub async fn add_account(pool: &PgPool, email: &str, name: &str) -> AccountId {
    let add = "insert into accounts (id, email, display_name)
        values (gen_random_uuid()::text, $1, $2) returning id";
    let add = sqlx::query_scalar(add).bind(email).bind(name);
    AccountId(add.fetch_one(pool).await.unwrap())
}

/// A new account with a proven address, logged in. It has no password that works, because hashing one takes long.
pub async fn new_account(
    pool: &PgPool,
    store: &Store,
    email: &str,
    name: &str,
    ttl: Duration,
) -> Somebody {
    let id = add_account(pool, email, name).await;
    let hash = "of no password";
    let prove = "update accounts set password_hash = $2, email_proven_at = now() where id = $1";
    let prove = sqlx::query(prove).bind(&id.0).bind(hash);
    prove.execute(pool).await.unwrap();
    let entered = store.log_in(&id, hash, &device(), ttl).await;
    entered.unwrap().unwrap().into()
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
    if let Some(origin) = &who.origin {
        request = request.header("x-forwarded-for", origin);
    }
    request
}
