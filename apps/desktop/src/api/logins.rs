//! The login that the requests carry, and what happens to the others while it changes.
//!
//! One change goes after the other. Whatever is asked meanwhile waits, and goes out with the new login if that belongs to
//! the same account. What somebody has asked for in one account never happens in the name of another.

use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use clowdermeet_protocol::{AccountId, AppLoginResponse, DeviceMark, ErrorCode, LoginToken};
use reqwest::header::HeaderValue;
use tokio::sync::{OwnedMutexGuard, mpsc};

use super::Failure;

#[derive(Default)]
pub(super) struct Logins {
    present: RwLock<Present>,
    /// Whoever changes the login holds it, from before the question to the server until the answer is in place.
    turn: Arc<tokio::sync::Mutex<()>>,
    listeners: Mutex<Vec<mpsc::UnboundedSender<NewLogin>>>,
}

#[derive(Default)]
struct Present {
    login: Option<Held>,
    /// It stays when the login ends.
    mark: Option<DeviceMark>,
    /// How many logins there have been.
    count: u64,
}

/// A login that requests carry.
#[derive(Clone)]
pub(super) struct Held {
    pub header: HeaderValue,
    number: u64,
    /// The number of the first login of this account in a row.
    person: u64,
    /// None until the server has said it.
    account: Option<AccountId>,
}

/// In whose name something is asked for.
#[derive(Clone)]
pub(super) struct Asker {
    login: Option<Held>,
    count: u64,
}

/// How somebody has come to a login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Password,
    Browser,
    /// They have proven their address, with a new account or a new password.
    Proof,
    /// They were logged in and have another password now. The account is the same.
    NewPassword,
}

/// The app has a login that it did not have before. It is in place already, and what has to be kept for the next start
/// is the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewLogin {
    pub answer: AppLoginResponse,
    pub by: By,
}

/// A login that requests no longer carry, but that the server still knows.
pub struct EndedLogin(pub(super) HeaderValue);

/// What comes after the answer `login_required`.
pub(super) enum Refused {
    /// That login has ended.
    Over,
    /// Meanwhile there is another one of the same account.
    Again(Held),
    /// Meanwhile somebody else has logged in.
    OtherPerson,
}

impl Logins {
    pub fn asker(&self) -> Asker {
        let present = self.read();
        Asker {
            login: present.login.clone(),
            count: present.count,
        }
    }

    /// With which login the question may go out. Waits as long as that is changing.
    pub async fn admit(&self, asker: &Asker) -> Result<Option<Held>, Failure> {
        // What nobody has asked for goes out without a login, whoever is there now.
        let Some(asked) = &asker.login else {
            return Ok(None);
        };
        drop(self.turn.lock().await);
        match &self.read().login {
            Some(held) if held.person == asked.person => Ok(Some(held.clone())),
            Some(_) => Err(Failure::OtherLogin),
            None => Err(Failure::Refused(ErrorCode::LoginRequired)),
        }
    }

    /// The server does not know the login that was `used`. If it is the present one, no request carries it any more.
    pub async fn refused(&self, used: &Held) -> Refused {
        drop(self.turn.lock().await);
        let mut present = self.write();
        match &present.login {
            Some(held) if held.number == used.number => {
                present.login = None;
                Refused::Over
            }
            Some(held) if held.person == used.person => Refused::Again(held.clone()),
            Some(_) => Refused::OtherPerson,
            None => Refused::Over,
        }
    }

    /// Waits for the others who change the login. Then nobody else does until the turn is dropped. Refuses if somebody
    /// has logged in since `asker` was taken. Also gives the login that is there now.
    pub async fn take_turn(
        &self,
        asker: &Asker,
    ) -> Result<(OwnedMutexGuard<()>, Option<Held>), Failure> {
        let turn = self.turn.clone().lock_owned().await;
        let present = self.read();
        match present.count == asker.count {
            true => Ok((turn, present.login.clone())),
            false => Err(Failure::OtherLogin),
        }
    }

    /// Call it with the turn. `replaced` was sent along, and the server has ended it. Gives the new login back if nobody
    /// wants it any more.
    pub fn put(
        &self,
        answer: AppLoginResponse,
        by: By,
        replaced: Option<&Held>,
    ) -> Result<Option<EndedLogin>, Failure> {
        let header = header(&answer.login_token).ok_or(Failure::UnreadableAnswer)?;
        let mut present = self.write();
        present.mark = Some(answer.mark.clone());
        let before = present.login.as_ref();
        if by == By::NewPassword
            && before.map(|held| held.number) != replaced.map(|held| held.number)
        {
            // They have logged out while the answer was on its way.
            return Ok(Some(EndedLogin(header)));
        }
        let account = answer.account.id.clone();
        let same_person = before
            .filter(|held| by == By::NewPassword || held.account.as_ref() == Some(&account))
            .map(|held| held.person);
        present.fill(header, same_person, Some(account));
        drop(present);
        let mut listeners = self.lock_listeners();
        listeners.retain(|listener| {
            let answer = answer.clone();
            listener.send(NewLogin { answer, by }).is_ok()
        });
        Ok(None)
    }

    /// The login of the last time. False if it can be none.
    pub fn resume(&self, login: &LoginToken) -> bool {
        let Some(header) = header(login) else {
            return false;
        };
        self.write().fill(header, None, None);
        true
    }

    /// Whose login the asker has.
    pub fn is_of(&self, asker: &Asker, account: &AccountId) {
        let mut present = self.write();
        if let (Some(held), Some(asked)) = (&mut present.login, &asker.login)
            && held.person == asked.person
        {
            held.account = Some(account.clone());
        }
    }

    pub fn take(&self) -> Option<EndedLogin> {
        let held = self.write().login.take()?;
        Some(EndedLogin(held.header))
    }

    pub fn is_there(&self) -> bool {
        self.read().login.is_some()
    }

    pub fn mark(&self) -> Option<DeviceMark> {
        self.read().mark.clone()
    }

    /// The one of the last time, unless there is a newer one.
    pub fn resume_mark(&self, mark: DeviceMark) {
        self.write().mark.get_or_insert(mark);
    }

    /// Every login from now on that somebody has got here.
    pub fn listen(&self) -> mpsc::UnboundedReceiver<NewLogin> {
        let (listener, news) = mpsc::unbounded_channel();
        self.lock_listeners().push(listener);
        news
    }

    fn read(&self) -> RwLockReadGuard<'_, Present> {
        self.present.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Present> {
        self.present.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_listeners(&self) -> std::sync::MutexGuard<'_, Vec<mpsc::UnboundedSender<NewLogin>>> {
        self.listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Present {
    fn fill(&mut self, header: HeaderValue, person: Option<u64>, account: Option<AccountId>) {
        self.count += 1;
        self.login = Some(Held {
            header,
            number: self.count,
            person: person.unwrap_or(self.count),
            account,
        });
    }
}

/// None for what cannot be a header, and so is none of the server's logins.
fn header(LoginToken(login): &LoginToken) -> Option<HeaderValue> {
    let mut header = HeaderValue::from_str(login).ok()?;
    header.set_sensitive(true);
    Some(header)
}
