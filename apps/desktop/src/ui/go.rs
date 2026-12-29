//! From one screen to the next: where somebody wants to go, and what they take along.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{
    Meeting, RecordingAccess, RecordingId, RegistrationLinkToken, Role, RoomId,
};
use gpui_kit::SharedString;

use super::assistant::Assistant;
use crate::backend::{Joined, LostCall, RoomAccess};
use crate::call::{Choices, EndReason};

/// The one event of every screen. Only `AppView` changes the screen.
#[derive(Clone)]
pub enum Go {
    /// The first page: the dashboard, or logging in, or the page for a link if no login is offered. During a call it
    /// opens in a second window.
    Home,
    Link,
    Create,
    Meeting {
        /// As the server had it a moment ago, so that there is something to show at once.
        meeting: Box<Meeting>,
        /// It has just been made, and nobody has the link yet.
        is_new: bool,
    },
    /// Those of a meeting, for the account that is logged in.
    Records(RoomId),
    /// Those that somebody may see because they were in the call.
    RecordsAfterCall(Rc<Ending>),
    /// The same page with what was said in one of them in place of the list, to which it leads back.
    Transcript {
        ending: Rc<Ending>,
        recording: RecordingId,
    },
    /// Of the own account.
    Settings,
    /// Of everybody, for administrators.
    Accounts,
    /// What counts for the whole server, for administrators too.
    Server,
    /// Ends the login, and leads to the first page.
    LogOut,
    /// Making an account. This and the next two never leave the place of a page that needs a login, so what somebody wanted
    /// there comes after it. From a dialog the first two open a window of their own, which begins with nothing filled in.
    Register {
        link: Option<RegistrationLinkToken>,
        /// What stood in the form for logging in.
        email: String,
    },
    /// A new password for whoever has forgotten theirs.
    Forgot {
        email: String,
    },
    /// From those two back to logging in, and on after their last step. With a login it leads to what was wanted.
    LogIn,
    /// The page before joining, or straight back into the call if the place there is still good.
    Prejoin(Box<Prefill>),
    /// Into the call. Whoever handles it takes it out.
    Joined(Rc<Cell<Option<Entered>>>),
    /// The call is over. Whoever has lost the connection comes back by itself.
    Ended(Rc<Ending>),
}

impl Go {
    pub fn prejoin(prefill: Prefill) -> Self {
        Self::Prejoin(Box::new(prefill))
    }

    pub fn joined(entered: Entered) -> Self {
        Self::Joined(Rc::new(Cell::new(Some(entered))))
    }
}

/// What a window begins with.
pub enum First {
    /// With a link the page before joining, whoever is logged in, and otherwise the first page.
    Prefill(Box<Prefill>),
    /// The page for making an account, and the first page after it.
    Register,
    /// The page for a new password, and the first page after it.
    Forgot,
}

impl From<Prefill> for First {
    fn from(prefill: Prefill) -> Self {
        Self::Prefill(Box::new(prefill))
    }
}

/// What the page before joining begins with.
#[derive(Clone, Default)]
pub struct Prefill {
    /// Empty only at the start of the app.
    pub link: String,
    pub name: Option<String>,
    pub join_when_ready: bool,
    /// Joining goes on with this call, unless the person changes the name first.
    pub lost: Option<LostCall>,
    /// Why they are here and not in the call.
    pub problem: Option<SharedString>,
    pub choices: Choices,
    /// There is none in the product yet.
    pub assistant: Option<Assistant>,
    pub pace: Pace,
}

/// How long things take while somebody waits to be let in. Only pictures have other times than the default.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// Between two questions whether somebody has answered.
    pub check: Duration,
    /// After this the page says whom to contact.
    pub late: Duration,
    /// After being refused.
    pub ask_again: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            check: Duration::from_secs(3),
            late: Duration::from_secs(3 * 60),
            ask_again: Duration::from_secs(60),
        }
    }
}

/// Somebody has come into a call.
pub struct Entered {
    pub joined: Joined,
    /// For joining again after it.
    pub again: Prefill,
}

/// How a call ended, and how it stood with this person until then.
#[derive(Clone)]
pub struct Ending {
    pub reason: EndReason,
    /// Of the meeting.
    pub title: SharedString,
    pub access: RoomAccess,
    pub role: Role,
    pub recording_access: RecordingAccess,
    /// Its `lost` is what is left of the call. Only a lost connection leaves something.
    pub again: Prefill,
}

impl Ending {
    /// Whoever was taken out has lost that along with their place.
    pub fn can_see_recordings(&self) -> bool {
        self.reason != EndReason::Removed && self.role.can_see_recordings(self.recording_access)
    }
}
