//! What the routes of all parts of the server need: who asks, what they may do, and how a request is refused.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{self, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use clowdermeet_protocol::unseen::is_unseen;
use clowdermeet_protocol::{
    Account, ApiError, ErrorCode, LOGIN_HEADER, LoginKind, LoginToken, RecordingAccess, Role,
    RoomId, SessionToken,
};
use serde::de::DeserializeOwned;

use crate::store::{Member, has_code};
use crate::{App, Config};

pub struct Failure(ApiError);

impl Failure {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self(ApiError::new(code, message))
    }

    /// `wait` is how long it takes until it goes on.
    pub fn too_often(wait: Duration) -> Self {
        let wait_seconds = wait.as_millis().div_ceil(1000).max(1) as u32;
        Self(ApiError {
            wait_seconds: Some(wait_seconds),
            ..ApiError::new(ErrorCode::TooOften, "too often, wait before the next one")
        })
    }

    pub fn address_unknown(email: String) -> Self {
        Self(ApiError {
            email: Some(email),
            ..ApiError::new(ErrorCode::AddressUnknown, "no account has this address")
        })
    }

    pub fn internal(error: impl std::fmt::Display) -> Self {
        tracing::error!(%error, "request failed");
        Self::new(ErrorCode::Internal, "something went wrong on the server")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidRequest, message)
    }

    pub fn no_session() -> Self {
        Self::new(ErrorCode::Unauthorized, "join the room first")
    }

    pub fn no_login() -> Self {
        Self::new(ErrorCode::LoginRequired, "log in first")
    }

    pub fn not_your_room() -> Self {
        Self::new(ErrorCode::Forbidden, "not your room")
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let status = match self.0.code {
            ErrorCode::InvalidRequest
            | ErrorCode::WeakPassword
            | ErrorCode::KeyOfAnother
            | ErrorCode::CodeWrong => StatusCode::BAD_REQUEST,
            ErrorCode::Unauthorized | ErrorCode::LoginRequired | ErrorCode::LoginFailed => {
                StatusCode::UNAUTHORIZED
            }
            ErrorCode::Forbidden
            | ErrorCode::MustAsk
            | ErrorCode::EntryClosed
            | ErrorCode::RegisteringClosed
            | ErrorCode::LinkNeeded
            | ErrorCode::AddressNotAllowed => StatusCode::FORBIDDEN,
            ErrorCode::NotFound | ErrorCode::AddressUnknown => StatusCode::NOT_FOUND,
            ErrorCode::Conflict | ErrorCode::WaitingFull | ErrorCode::AddressTaken => {
                StatusCode::CONFLICT
            }
            ErrorCode::CodeOver => StatusCode::GONE,
            ErrorCode::TooManyAttempts | ErrorCode::TooOften => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Unavailable | ErrorCode::MailUnavailable | ErrorCode::SecretUnreadable => {
                StatusCode::SERVICE_UNAVAILABLE
            }
        };
        (status, Json(self.0)).into_response()
    }
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        const CHARACTER_NOT_IN_REPERTOIRE: &str = "22021";
        if is_away(&error) {
            tracing::error!(%error, "cannot reach the database");
            return Self::new(ErrorCode::Unavailable, "the database does not answer");
        }
        // The only character that PostgreSQL has no room for is 0. No id has it.
        if has_code(&error, CHARACTER_NOT_IN_REPERTOIRE) {
            return Self::invalid("there is a character in the request that cannot be there");
        }
        Self::internal(error)
    }
}

/// Whether the database is gone, restarting or out of room, as opposed to a mistake of ours.
pub fn is_away(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::PoolTimedOut | sqlx::Error::Io(_) => true,
        // PostgreSQL's classes for lost connections, lacking resources and being stopped. A connection
        // that it ends for a restart says so this way.
        sqlx::Error::Database(error) => error.code().is_some_and(|code| {
            ["08", "53", "57"]
                .iter()
                .any(|class| code.starts_with(class))
        }),
        _ => false,
    }
}

pub fn bearer(headers: &HeaderMap) -> Option<SessionToken> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    Some(SessionToken(value.strip_prefix("Bearer ")?.to_owned()))
}

pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookies = headers.get_all(header::COOKIE).iter();
    cookies
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split("; "))
        .filter_map(|cookie| cookie.split_once('='))
        .find(|(found, _)| *found == name)
        .map(|(_, value)| value.to_owned())
}

/// The login that a desktop app sends. None if it cannot be one.
pub fn login_in_header(headers: &HeaderMap) -> Option<LoginToken> {
    let login = headers.get(LOGIN_HEADER)?.to_str().ok()?;
    Some(LoginToken(login.to_owned()))
}

pub fn login_in_cookie(config: &Config, headers: &HeaderMap) -> Option<LoginToken> {
    cookie(headers, &cookie_name(config, "login")).map(LoginToken)
}

/// Whatever brings the login cookie comes out of a page, and a login in the body of the answer would be there for
/// its scripts to read. Whether the login in the cookie works makes no difference.
pub fn outside_of_pages(config: &Config, headers: &HeaderMap) -> Result<(), Failure> {
    match login_in_cookie(config, headers) {
        Some(_) => Err(Failure::new(
            ErrorCode::LoginRequired,
            "only for the desktop app",
        )),
        None => Ok(()),
    }
}

/// The name of a cookie that belongs to the whole server. With https no other host can set it.
pub fn cookie_name(config: &Config, name: &str) -> String {
    let prefix = if config.has_https() { "__Host-" } else { "" };
    format!("{prefix}clowdermeet-{name}")
}

/// The ids in an address. The one of axum refuses without an `ApiError` what is not even text.
pub struct Path<T>(pub T);

impl<T: DeserializeOwned + Send> FromRequestParts<Arc<App>> for Path<T> {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        let ids = extract::Path::from_request_parts(parts, app).await;
        let refused = |error: PathRejection| Failure::invalid(error.body_text());
        ids.map(|extract::Path(ids)| Self(ids)).map_err(refused)
    }
}

/// What a request says about who sends it. Nothing of this has been looked at yet.
#[derive(Clone, Debug, Default)]
pub struct Credentials {
    pub login: Option<LoginToken>,
    pub session: Option<SessionToken>,
}

impl FromRequestParts<Arc<App>> for Credentials {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Infallible> {
        let headers = &parts.headers;
        let login = if headers.contains_key(LOGIN_HEADER) {
            login_in_header(headers)
        } else {
            login_in_cookie(&app.config, headers)
        };
        Ok(Self {
            login,
            session: bearer(headers),
        })
    }
}

/// Whoever sends a login that works.
pub struct LoggedIn {
    pub account: Account,
    pub login: LoginToken,
    /// Where it was made. The way in which it is sent says nothing about that.
    pub kind: LoginKind,
}

impl FromRequestParts<Arc<App>> for LoggedIn {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        let Ok(Credentials { login, .. }) = Credentials::from_request_parts(parts, app).await;
        let login = login.ok_or_else(Failure::no_login)?;
        let found = app.store.account(&login).await?;
        let (account, kind) = found.ok_or_else(Failure::no_login)?;
        Ok(Self {
            account,
            login,
            kind,
        })
    }
}

impl LoggedIn {
    /// Like `require`, but only with this login. That of a guest is none here, whatever session they have.
    pub async fn require(
        &self,
        app: &App,
        room: &RoomId,
        may: impl Fn(Role) -> bool,
        otherwise: &str,
    ) -> Result<Role, Failure> {
        let who = Credentials {
            login: Some(self.login.clone()),
            session: None,
        };
        require(app, &who, room, |role, _| may(role), otherwise).await
    }
}

/// The same, for what is there for a person in a browser: with a login of a browser, as its cookie. That of a
/// desktop app is not enough however it is sent, or whoever has stolen one could make more of them with it.
pub struct InBrowser(pub LoggedIn);

impl FromRequestParts<Arc<App>> for InBrowser {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        let refused = || Failure::new(ErrorCode::LoginRequired, "log in on the web page");
        if parts.headers.contains_key(LOGIN_HEADER) {
            return Err(refused());
        }
        let who = LoggedIn::from_request_parts(parts, app).await?;
        match who.kind {
            LoginKind::Browser => Ok(Self(who)),
            LoginKind::App => Err(refused()),
        }
    }
}

/// The same, for what the desktop app does with its own login, which it sends in the header. The answer may have a
/// login in it.
pub struct InApp(pub LoggedIn);

impl FromRequestParts<Arc<App>> for InApp {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        outside_of_pages(&app.config, &parts.headers)?;
        let who = LoggedIn::from_request_parts(parts, app).await?;
        match who.kind {
            LoginKind::App => Ok(Self(who)),
            LoginKind::Browser => Err(Failure::new(
                ErrorCode::LoginRequired,
                "only for the desktop app",
            )),
        }
    }
}

pub struct Administrator(pub LoggedIn);

impl FromRequestParts<Arc<App>> for Administrator {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        let who = LoggedIn::from_request_parts(parts, app).await?;
        if !who.account.is_admin {
            return Err(Failure::new(
                ErrorCode::Forbidden,
                "only for the administrator",
            ));
        }
        Ok(Self(who))
    }
}

/// Whoever sends a room session that works. It only says which participant they are. What they may do comes
/// from `require`.
impl FromRequestParts<Arc<App>> for Member {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        let session = bearer(&parts.headers).ok_or_else(Failure::no_session)?;
        let member = app.store.member(session).await?;
        member.ok_or_else(Failure::no_session)
    }
}

/// For every route that is about a room: the role of whoever asks, if `may` agrees to it. A room that does not
/// exist is refused like one of somebody else, so nobody can try out ids.
pub async fn require(
    app: &App,
    who: &Credentials,
    room: &RoomId,
    may: impl Fn(Role, RecordingAccess) -> bool,
    otherwise: &str,
) -> Result<Role, Failure> {
    let standing = app
        .store
        .standing(who.login.as_ref(), who.session.as_ref(), room)
        .await?;
    match standing.place {
        Some((role, access)) if may(role, access) => Ok(role),
        Some(_) => Err(Failure::new(ErrorCode::Forbidden, otherwise)),
        None if standing.is_known => Err(Failure::not_your_room()),
        None => Err(Failure::no_session()),
    }
}

pub fn body<T>(json: Result<Json<T>, JsonRejection>) -> Result<T, Failure> {
    json.map(|Json(value)| value)
        .map_err(|error| Failure::invalid(error.body_text()))
}

/// What somebody has typed into a field, without white space at its ends. There has to be something to see.
pub fn text(value: &str, what: &str, max_chars: usize) -> Result<String, Failure> {
    let value = value.trim();
    let count = value.chars().count();
    if count == 0 || count > max_chars || value.chars().any(char::is_control) {
        return Err(Failure::invalid(format!(
            "{what} needs 1 to {max_chars} characters"
        )));
    }
    if is_unseen(value) {
        return Err(Failure::invalid(format!("nothing of {what} can be seen")));
    }
    Ok(value.to_owned())
}
