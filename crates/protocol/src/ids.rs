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

secret!(
    /// The unguessable part of an invite link. It alone decides the role of whoever joins with it.
    InviteToken
);
secret!(
    /// Sent as `Authorization: Bearer` on every call after joining.
    SessionToken
);
secret!(
    /// Lets one participant into the media room.
    LivekitToken
);

impl InviteToken {
    /// Accepts what people paste: a whole invite link or only the token.
    pub fn from_link(link: &str) -> Option<Self> {
        let path = link.trim().split(['?', '#']).next()?;
        let token = path.trim_end_matches('/').rsplit('/').next()?;
        (!token.is_empty()).then(|| Self(token.to_owned()))
    }
}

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
