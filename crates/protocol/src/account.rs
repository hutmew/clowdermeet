//! Accounts, and the logins to them.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    AccountId, AppLoginCode, AppLoginVerifier, DeviceMark, LoginId, LoginToken, Password,
    PasswordLinkToken, UnixMillis,
};

/// The header in which the desktop app sends its [`LoginToken`]. If a request has it, the server does not look
/// at the login cookie.
pub const LOGIN_HEADER: &str = "Clowdermeet-Login";

/// An account as its owner sees it. The answer to logging in, and to `GET /api/account`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Account {
    pub id: AccountId,
    pub email: String,
    pub display_name: String,
    /// Manages accounts. It gives no right in the meetings of others.
    pub is_admin: bool,
    /// A mail has reached the person at this address. Without that nobody gets a new password by mail.
    pub email_proven: bool,
}

/// `PUT /api/account`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct UpdateOwnAccountRequest {
    pub display_name: String,
}

/// `PUT /api/account/password`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ChangePasswordRequest {
    pub current: Password,
    pub new: Password,
}

/// `GET /api/account/logins`, the last used first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct LoginList {
    pub logins: Vec<LoginEntry>,
}

/// A browser or a desktop app in which the account is logged in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct LoginEntry {
    pub id: LoginId,
    pub kind: LoginKind,
    /// Fixed words that the server chose, like "Chrome / macOS". Never what a client has sent.
    pub label: String,
    pub created_at: UnixMillis,
    /// To within 5 minutes.
    pub last_used_at: UnixMillis,
    /// The one that asks.
    pub current: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum LoginKind {
    Browser,
    App,
}

/// `POST /api/login`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct LoginRequest {
    pub email: String,
    pub password: Password,
}

/// `POST /api/password-links/read`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct PasswordLinkRequest {
    pub token: PasswordLinkToken,
}

/// Whose link it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct PasswordLinkInfo {
    pub email: String,
    pub display_name: String,
}

/// `POST /api/password-links/use`: sets the password and logs this browser in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct SetPasswordRequest {
    pub token: PasswordLinkToken,
    pub password: Password,
}

/// An account as the administrator sees it. Also the answer to `PUT /api/accounts/{account_id}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ManagedAccount {
    pub id: AccountId,
    pub email: String,
    pub display_name: String,
    pub is_admin: bool,
    /// Stopped: nobody can log in to it, and its logins have ended.
    pub disabled: bool,
    pub has_password: bool,
    /// As in `Account`.
    pub email_proven: bool,
}

/// `GET /api/accounts`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AccountList {
    pub accounts: Vec<ManagedAccount>,
}

/// `PUT /api/accounts/{account_id}`: only what is there is changed, so that two administrators with lists of
/// different age do not undo each other.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct UpdateAccountRequest {
    /// Stops the account, or starts it again. Whoever is stopped is no administrator any more.
    #[serde(default)]
    pub disabled: Option<bool>,
    #[serde(default)]
    pub is_admin: Option<bool>,
    /// Of whoever asks. Needed to make somebody an administrator, and for nothing else.
    #[serde(default)]
    pub current_password: Option<Password>,
    /// From the app, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// An account as others see it who have to do with it: the host of a meeting, whoever replaced its link, and
/// whoever made a link for registering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Person {
    pub id: AccountId,
    pub display_name: String,
}

/// Somebody whom the asker has invited before. Inviting this address again means the same person, also if they
/// have another one by now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct KnownPerson {
    /// As people write it, with a Japanese domain in its letters.
    pub email: String,
    /// Null until they have come into a meeting of the asker. With an address that the asker has not used for them
    /// before, null until they come again.
    pub display_name: Option<String>,
}

/// `GET /api/people`: whom the asker has invited to meetings, the last invited first, at most 500. On a server without
/// mail nobody whose address is still nobody's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct PeopleList {
    pub people: Vec<KnownPerson>,
}

/// `GET /api/web-address`: where the pages are. The desktop app only knows where the server is, and opens pages
/// with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct WebAddress {
    /// `WEB_ORIGIN` in the form that browsers send, without a slash at the end.
    pub origin: String,
}

/// `POST /api/app-logins`: somebody in a browser lets the desktop app in to their account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppLoginRequest {
    /// The SHA-256 of the app's `AppLoginVerifier`, in lower-case hex.
    pub challenge: String,
}

/// The answer to `POST /api/app-logins`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppLoginApproval {
    pub code: AppLoginCode,
}

/// `POST /api/app-logins/token`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppLoginTokenRequest {
    pub code: AppLoginCode,
    pub verifier: AppLoginVerifier,
    /// The one that the app has, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// `POST /api/app-logins/password`: somebody types their password into the desktop app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppPasswordLoginRequest {
    pub email: String,
    pub password: Password,
    /// The one that the app has, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// `PUT /api/app-logins/password`: the same as `PUT /api/account/password`, in the desktop app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppChangePasswordRequest {
    pub current: Password,
    pub new: Password,
    /// The one that the app has, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// A login of the app's own. The answer to `POST /api/app-logins/token`, to both routes at
/// `/api/app-logins/password`, to `POST /api/app-logins/registration` and to
/// `POST /api/app-logins/password-reset`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppLoginResponse {
    /// Takes the place of the login that the app has had so far.
    pub login_token: LoginToken,
    pub account: Account,
    /// The one to send from now on, also after logging out.
    pub mark: DeviceMark,
}
