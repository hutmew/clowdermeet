use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Body of every response with a 4xx or 5xx status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ApiError {
    pub code: ErrorCode,
    /// For people reading logs. Clients decide on `code`.
    pub message: String,
    /// With `TooOften`: when it goes on. Missing with everything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub wait_seconds: Option<u32>,
    /// With `AddressUnknown`: which one. Missing with everything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub email: Option<String>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            wait_seconds: None,
            email: None,
        }
    }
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
    /// 400: this key looks like one of another service than the one that was chosen.
    KeyOfAnother,
    /// 400: this is not the code from the mail.
    CodeWrong,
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
    /// 403: nobody can register on this server.
    RegisteringClosed,
    /// 403: registering needs a link that works, and this request or proof has none.
    LinkNeeded,
    /// 403: nobody can register with an address of this domain, without a link.
    AddressNotAllowed,
    /// 404: also the answer to an unknown invite. On the routes with a `ProofToken` it means that this proof is
    /// over: begin again.
    NotFound,
    /// 404: nobody here has this address. Only on a server without mail.
    AddressUnknown,
    /// 409: not possible in the current state, such as starting while the last recording stops.
    Conflict,
    /// 409: no place for another request to come in.
    WaitingFull,
    /// 409: another account has this address.
    AddressTaken,
    /// 410: the fifth wrong code, and whatever comes after it. Another mail helps.
    CodeOver,
    /// 429: too many attempts to log in. Wait before the next one.
    TooManyAttempts,
    /// 429: too many mails, or too many starts without one. `wait_seconds` says when it goes on.
    TooOften,
    /// 500
    Internal,
    /// 503: the media server or the recorder does not answer.
    Unavailable,
    /// 503: no mail goes out now, or this server never sends any.
    MailUnavailable,
    /// 503: the server cannot read the file with the secret that seals the keys which people save. Whoever runs the
    /// server has to look at it.
    SecretUnreadable,
}
