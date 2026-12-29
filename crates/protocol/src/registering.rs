//! Registering, a new password by mail, a new address, and who may register.
//!
//! All three ways to prove an address are alike: a start with the address gives a [`ProofToken`], a mail brings a
//! code, and the proof with the right code finishes it.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    DeviceMark, MailCode, Password, Person, ProofToken, RegistrationLinkId, RegistrationLinkToken,
    UnixMillis,
};

/// How many links for registering can work at the same time.
pub const MAX_REGISTRATION_LINKS: usize = 50;
/// How many domains can be in [`RegisteringSettings`].
pub const MAX_DOMAINS: usize = 20;

/// `GET /api/login`: what the pages for people without a login have to know about this server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct LoginOptions {
    pub registering: RegisteringOffer,
    /// Whether this server sends mail. Without it there are no codes, and no new password for whoever has
    /// forgotten theirs.
    pub mail: bool,
    /// One line that whoever runs the server has set for people who need help.
    pub contact: Option<String>,
    /// Whether speech is set for the whole server, or there are transcripts from before. Only for clients from before
    /// each host could have services of their own. The others ask the meeting, see [`Meeting::texts`].
    ///
    /// [`Meeting::texts`]: crate::Meeting::texts
    pub texts: bool,
}

/// What a stranger has to know about registering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum RegisteringOffer {
    /// Only with a link.
    Link,
    /// At least some can do without a link.
    Free,
    Closed,
}

/// `POST /api/registration-links/read`: whether the link works.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RegistrationLinkRequest {
    pub link: RegistrationLinkToken,
}

/// `POST /api/registrations`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RegistrationRequest {
    pub email: String,
    #[serde(default)]
    pub link: Option<RegistrationLinkToken>,
}

/// `POST /api/password-resets`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct PasswordResetRequest {
    pub email: String,
    /// From the app, if it has one. A browser has its cookie.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// The answer to every start. It is the same for every address, whether somebody has it or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ProofStarted {
    pub proof: ProofToken,
    /// False on a server without mail, where the step with the code is left out.
    pub needs_code: bool,
}

/// `POST /api/proofs/code`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct CodeRequest {
    pub proof: ProofToken,
    pub code: MailCode,
}

/// `POST /api/proofs/mail`: another mail with a new code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct ProofRequest {
    pub proof: ProofToken,
    /// From the app, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// `POST /api/registrations/finish`: makes the account and logs this browser in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct FinishRegistrationRequest {
    pub proof: ProofToken,
    pub display_name: String,
    pub password: Password,
}

/// `POST /api/app-logins/registration`: the same in the desktop app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppFinishRegistrationRequest {
    pub proof: ProofToken,
    pub display_name: String,
    pub password: Password,
    /// The one that the app has, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// `POST /api/password-resets/finish`: sets the password and logs this browser in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct FinishPasswordResetRequest {
    pub proof: ProofToken,
    pub password: Password,
}

/// `POST /api/app-logins/password-reset`: the same in the desktop app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct AppFinishPasswordResetRequest {
    pub proof: ProofToken,
    pub password: Password,
    /// The one that the app has, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// `POST /api/account/email`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct NewEmailRequest {
    pub email: String,
    /// Can be missing only for the address that the account has already, to prove it.
    #[serde(default)]
    pub current_password: Option<Password>,
    /// From the app, if it has one.
    #[serde(default)]
    pub mark: Option<DeviceMark>,
}

/// `PUT /api/account/email`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct FinishNewEmailRequest {
    pub proof: ProofToken,
    /// Can be missing only if `ProofStarted` has said that none is needed.
    #[serde(default)]
    pub code: Option<MailCode>,
}

/// It is about registering and nothing else: an account can change to any address that its owner can prove.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export_to = "protocol.ts")]
pub enum WhoMayRegister {
    /// Only whoever has a link.
    Link,
    /// Also addresses of the domains in the list.
    Domains,
    Anybody,
    /// Links do not work either.
    Nobody,
}

/// `GET /api/registering`, and the answer to `PUT` there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RegisteringSettings {
    pub who: WhoMayRegister,
    /// Up to [`MAX_DOMAINS`]. `example.com` does not cover `sub.example.com`.
    pub domains: Vec<String>,
    /// Whether this server sends mail. Without it `domains` and `anybody` work like `link`.
    pub mail: bool,
}

/// `PUT /api/registering`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RegisteringChange {
    pub who: WhoMayRegister,
    pub domains: Vec<String>,
}

/// `POST /api/registration-links`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct NewRegistrationLink {
    /// How many people can register with it: 1, 10 or 100.
    pub max_uses: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RegistrationLinkEntry {
    pub id: RegistrationLinkId,
    pub made_by: Person,
    pub created_at: UnixMillis,
    pub expires_at: UnixMillis,
    pub max_uses: u32,
    /// How many have registered with it.
    pub uses: u32,
    /// The last four characters of the link, so that people can tell the links of the list apart.
    pub ending: String,
}

/// `GET /api/registration-links`: those that work, the newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RegistrationLinkList {
    pub links: Vec<RegistrationLinkEntry>,
}

/// The answer to `POST /api/registration-links`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct RegistrationLinkCreated {
    pub link: RegistrationLinkEntry,
    /// `{WEB_ORIGIN}/register#{token}`. The server cannot repeat it.
    pub url: String,
}

/// The address has the token in it, so it stays out of debug output like the token itself.
impl fmt::Debug for RegistrationLinkCreated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("RegistrationLinkCreated");
        shown.field("link", &self.link).finish_non_exhaustive()
    }
}
