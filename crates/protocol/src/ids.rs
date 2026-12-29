use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
        #[ts(export_to = "protocol.ts")]
        pub struct $name(pub String);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

/// Like `id!`, but the value never shows up in debug output and there is no `Display`.
macro_rules! secret {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
        #[ts(export_to = "protocol.ts")]
        pub struct $name(pub String);

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(redacted)"))
            }
        }
    };
}

id!(RoomId);
id!(
    /// Also the identity of the participant in the media room.
    ParticipantId
);
id!(RecordingId);
id!(
    /// Stays the same when the address or the name of the account changes.
    AccountId
);
id!(
    /// Names a login to end it. It is not its secret and gives nothing.
    LoginId
);
id!(
    /// Names a request to come in, for the host and the co-hosts. It is not its secret and gives nothing.
    EntryRequestId
);
id!(
    /// Names an entry in the list of a meeting's invited people. It stays the same when its account changes its
    /// address.
    InvitedId
);
id!(
    /// Names a link with which people register, to take it back. It is not its secret and gives nothing.
    RegistrationLinkId
);

secret!(
    /// The last part of a meeting's link. With it people come in as guests, or ask to, and it gives no
    /// other right.
    InviteToken
);
secret!(
    /// What joining gives. It says which participant somebody is, and gives a guest's rights in this one room
    /// at most. Sent as `Authorization: Bearer`.
    SessionToken
);
secret!(
    /// Lets one participant into the media room.
    LivekitToken
);
secret!(
    /// Has all rights of an account. A browser has it in a cookie that scripts cannot read, the desktop app
    /// sends it in the header `Clowdermeet-Login`.
    LoginToken
);
secret!(
    /// By this the server knows that an account has logged in on this computer before, so that wrong passwords
    /// from elsewhere do not hold it up. It gives no right. The desktop app has it from its first login on and
    /// keeps it when it logs out, as a browser keeps its cookie for this.
    DeviceMark
);
secret!(
    /// As it was typed. The server brings different spellings of the same characters into one form.
    Password
);
secret!(
    /// The part after `#` in the link that sets a password. Good for one use.
    PasswordLinkToken
);
secret!(
    /// The part after `#` in the link with which people register.
    RegistrationLinkToken
);
secret!(
    /// Belongs to the client that has begun to prove an address. With it and the code from the mail they finish.
    ProofToken
);
secret!(
    /// The code from a mail, as it was typed. Spaces, hyphens and full-width digits do not matter.
    MailCode
);
secret!(
    /// Belongs to whoever asks to come in. With it they learn the answer, take the request back, and join once.
    /// It works only together with the link of the meeting.
    RequestToken
);
secret!(
    /// Of an account with a speech service or with whoever has a model. It goes to the server and never comes back.
    ServiceKey
);
secret!(
    /// What the page `/app-login` hands to the desktop app. Good for a minute, for one use, and only together
    /// with the `AppLoginVerifier`.
    AppLoginCode
);
secret!(
    /// Made by the desktop app for one attempt to log in. Until the end only its hash leaves the app.
    AppLoginVerifier
);

impl Drop for Password {
    /// Memory that is free again is not cleared by itself. This reaches only this copy.
    fn drop(&mut self) {
        let mut text = std::mem::take(&mut self.0).into_bytes();
        text.fill(0);
        // Nobody reads the zeros, so the compiler could leave them out otherwise.
        std::hint::black_box(&text);
    }
}

/// Whether the server could have made it: this many hex digits in lower case.
fn is_hex(token: &str, length: usize) -> bool {
    let is_digit = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    token.len() == length && token.bytes().all(is_digit)
}

impl InviteToken {
    /// Accepts what people paste: a whole invite link or only the token. Everything that cannot be a token is
    /// `None`. The server makes them of 64 hex digits in lower case, and meetings from before there were
    /// accounts have 32.
    pub fn from_link(link: &str) -> Option<Self> {
        let path = link.trim().split(['?', '#']).next()?;
        let token = path.trim_end_matches('/').rsplit('/').next()?;
        let is_token = is_hex(token, 32) || is_hex(token, 64);
        is_token.then(|| Self(token.to_owned()))
    }
}

impl RegistrationLinkToken {
    /// Accepts only a whole link, `{WEB_ORIGIN}/register#{token}`. A token alone could be one of something else,
    /// such as a meeting.
    pub fn from_link(link: &str) -> Option<Self> {
        let (_, token) = link.trim().split_once("/register#")?;
        is_hex(token, 64).then(|| Self(token.to_owned()))
    }
}

impl MailCode {
    /// The form in which codes are compared: full-width digits as plain ones, and without spaces and hyphens,
    /// also those that a Japanese keyboard types in their place.
    pub fn digits(&self) -> String {
        let is_between = |c: &char| {
            let is_hyphen = matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FF0D}');
            c.is_whitespace() || is_hyphen || matches!(c, 'ー' | 'ｰ')
        };
        let plain = |c| match c {
            '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
            c => c,
        };
        self.0
            .chars()
            .filter(|c| !is_between(c))
            .map(plain)
            .collect()
    }
}

/// Names a line of a transcript, and nothing in another one. A number in JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct LineId(pub u32);

/// Milliseconds since 1970-01-01 UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "protocol.ts")]
pub struct UnixMillis(pub u64);

impl From<SystemTime> for UnixMillis {
    /// Times before 1970 become 0.
    fn from(time: SystemTime) -> Self {
        let since_epoch = time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
        Self(since_epoch.as_millis() as u64)
    }
}
