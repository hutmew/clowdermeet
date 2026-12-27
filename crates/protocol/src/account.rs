//! Accounts, and the logins to them.

use std::fmt;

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
}

/// `GET /api/accounts`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AccountList {
    pub accounts: Vec<ManagedAccount>,
}

/// `POST /api/accounts`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CreateAccountRequest {
    pub email: String,
    pub display_name: String,
}

/// `PUT /api/accounts/{account_id}`: all three, also those that stay as they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct UpdateAccountRequest {
    pub email: String,
    pub display_name: String,
    pub disabled: bool,
}

/// The answer to `POST /api/accounts/{account_id}/password-link`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct PasswordLink {
    /// The page that sets a password: `{WEB_ORIGIN}/password#{token}`. The server cannot repeat it.
    pub url: String,
}

/// The address has the token in it, so it stays out of debug output like the token itself.
impl fmt::Debug for PasswordLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasswordLink(redacted)")
    }
}

/// The answer to `POST /api/accounts`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CreateAccountResponse {
    pub account: ManagedAccount,
    pub password_link: PasswordLink,
}

/// What everybody with an account may know about another one, to invite them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct Person {
    pub id: AccountId,
    pub display_name: String,
}

/// `GET /api/people`: every account that is not stopped, without the one that asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct PeopleList {
    pub people: Vec<Person>,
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

/// A login of the app's own. The answer to `POST /api/app-logins/token` and to both routes at
/// `/api/app-logins/password`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppLoginResponse {
    /// Takes the place of the login that the app has had so far.
    pub login_token: LoginToken,
    pub account: Account,
    /// The one to send from now on, also after logging out.
    pub mark: DeviceMark,
}
