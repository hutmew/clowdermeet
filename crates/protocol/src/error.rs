use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Body of every response with a 4xx or 5xx status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ApiError {
    pub code: ErrorCode,
    /// For people reading logs. Clients decide on `code`.
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum ErrorCode {
    /// 400, and 405 for a method that the address does not have.
    InvalidRequest,
    /// 400: the new password is too easy to guess. One that is too short or too long is an
    /// `InvalidRequest`.
    WeakPassword,
    /// 401: no room session that works, nor a login on the routes where that would do too.
    Unauthorized,
    /// 401: this route needs a login that works.
    LoginRequired,
    /// 401: address and password do not belong together, or the present password is wrong. An account that is
    /// not there, is stopped or has no password gets the same answer.
    LoginFailed,
    /// 403: the login or the session works, but its role or room does not allow this. Also the answer to
    /// changes that a foreign web page asks for.
    Forbidden,
    /// 403: guests have to ask, and nobody has let this one in.
    MustAsk,
    /// 403: guests cannot come in.
    EntryClosed,
    /// 404: also the answer to an unknown invite.
    NotFound,
    /// 409: not possible in the current state, such as starting while the last recording stops.
    Conflict,
    /// 409: no place for another request to come in.
    WaitingFull,
    /// 429: too many attempts to log in. Wait before the next one.
    TooManyAttempts,
    /// 500
    Internal,
    /// 503: the media server or the recorder does not answer.
    Unavailable,
}
