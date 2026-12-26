//! The login of the app: where it is kept, how it begins and ends, and the pages that the app leaves to the browser.
//! `Login` is what all screens share, and `view` is what they show of it.

mod login;
pub mod view;

use std::cell::RefCell;
use std::rc::Rc;

use clowdermeet_protocol::{Account, AccountId, AppLoginResponse, ErrorCode, LoginToken, RoomId};
use gpui_kit::{App, AppContext as _, Task};
use reqwest::Url;

use super::outside::Outside;
use crate::api::Failure;
use crate::backend::Backend;
pub use login::{Attempt, Login, LoginEvent, Who};

/// What is left of a login when the app quits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptLogin {
    pub token: LoginToken,
    /// Of the account. To show who is logged in while the server does not answer.
    pub name: String,
}

/// Keeps one login.
pub trait LoginStore {
    fn read(&self, cx: &App) -> Task<anyhow::Result<Option<KeptLogin>>>;
    /// In place of the one that is there.
    fn write(&self, login: &KeptLogin, cx: &App) -> Task<anyhow::Result<()>>;
    fn delete(&self, cx: &App) -> Task<anyhow::Result<()>>;
}

/// The Keychain of macOS. It may ask the person first, so an answer can take long.
pub struct Keychain {
    /// Under this address it finds the login again. Each server has its own.
    server: String,
}

impl Keychain {
    pub fn new(server: &Url) -> Self {
        Self {
            server: server.to_string(),
        }
    }
}

impl LoginStore for Keychain {
    fn read(&self, cx: &App) -> Task<anyhow::Result<Option<KeptLogin>>> {
        let reading = cx.read_credentials(&self.server);
        cx.background_spawn(async move {
            let Some((name, token)) = reading.await? else {
                return Ok(None);
            };
            let token = LoginToken(String::from_utf8(token)?);
            Ok(Some(KeptLogin { token, name }))
        })
    }

    fn write(&self, login: &KeptLogin, cx: &App) -> Task<anyhow::Result<()>> {
        cx.write_credentials(&self.server, &login.name, login.token.0.as_bytes())
    }

    fn delete(&self, cx: &App) -> Task<anyhow::Result<()>> {
        cx.delete_credentials(&self.server)
    }
}

/// Only until the app quits.
#[derive(Default)]
pub struct InMemory(RefCell<Option<KeptLogin>>);

impl LoginStore for InMemory {
    fn read(&self, _: &App) -> Task<anyhow::Result<Option<KeptLogin>>> {
        Task::ready(Ok(self.0.borrow().clone()))
    }

    fn write(&self, login: &KeptLogin, _: &App) -> Task<anyhow::Result<()>> {
        self.0.replace(Some(login.clone()));
        Task::ready(Ok(()))
    }

    fn delete(&self, _: &App) -> Task<anyhow::Result<()>> {
        self.0.replace(None);
        Task::ready(Ok(()))
    }
}

/// Who the app belongs to when it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resumed {
    LoggedOut,
    LoggedIn(Account),
    /// There is a login, but the server did not say whose it is. Requests carry it all the same. Ask
    /// `Backend::account` again later.
    Unknown {
        name: String,
        failure: Failure,
    },
}

/// Goes on with the login of the last time, and forgets it if the server does not know it any more.
pub fn resume(backend: &Rc<dyn Backend>, outside: &Outside, cx: &App) -> Task<Resumed> {
    let reading = of_the_last_time(backend, outside, cx);
    let (backend, outside) = (backend.clone(), outside.clone());
    cx.spawn(async move |cx| {
        let Some(kept) = reading.await else {
            return Resumed::LoggedOut;
        };
        let going_on = cx.update(|cx| go_on(kept, &backend, &outside, cx));
        going_on.await
    })
}

/// The first half of `resume`. The server has not been asked by then, but there is a name to show.
fn of_the_last_time(
    backend: &Rc<dyn Backend>,
    outside: &Outside,
    cx: &App,
) -> Task<Option<KeptLogin>> {
    if !backend.offers_login() {
        return Task::ready(None);
    }
    let reading = outside.logins.read(cx);
    cx.spawn(async move |_| {
        reading.await.unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read the login of the last time");
            None
        })
    })
}

/// The second half. Every request carries the login as soon as this returns.
fn go_on(
    KeptLogin { token, name }: KeptLogin,
    backend: &Rc<dyn Backend>,
    outside: &Outside,
    cx: &App,
) -> Task<Resumed> {
    let logins = outside.logins.clone();
    let answer = backend.resume_login(token);
    cx.spawn(async move |cx| match answer.await {
        Ok(account) => Resumed::LoggedIn(account),
        Err(Failure::Refused(ErrorCode::LoginRequired)) => {
            cx.update(|cx| warn_if_failed(logins.delete(cx), cx));
            Resumed::LoggedOut
        }
        Err(failure) => Resumed::Unknown { name, failure },
    })
}

/// Call this with what `LoginAttempt::login` returns, so that the login is there at the next start. If it cannot be
/// kept, it works until the app quits.
pub fn keep(login: &AppLoginResponse, outside: &Outside, cx: &App) {
    let login = KeptLogin {
        token: login.login_token.clone(),
        name: login.account.display_name.clone(),
    };
    warn_if_failed(outside.logins.write(&login, cx), cx);
}

/// Also right after an answer `login_required`, which says that the login has ended somewhere else.
pub fn log_out(backend: &Rc<dyn Backend>, outside: &Outside, cx: &App) {
    warn_if_failed(outside.logins.delete(cx), cx);
    let ending = backend.log_out();
    cx.spawn(async move |_| {
        if let Err(error) = ending.await {
            tracing::warn!(%error, "the server still knows the login that was ended here");
        }
    })
    .detach();
}

fn warn_if_failed(keeping: Task<anyhow::Result<()>>, cx: &App) {
    cx.spawn(async move |_| {
        if let Err(error) = keeping.await {
            tracing::warn!(%error, "could not change the login that is kept for the next start");
        }
    })
    .detach();
}

/// What the app leaves to the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Recordings(RoomId),
    Settings,
    Accounts,
}

impl Page {
    /// `site` is where the pages are. The account is that of the app: the browser may be logged in as somebody else,
    /// and then the page says so.
    pub fn address(&self, site: &Url, account: &AccountId) -> Url {
        let parts = match self {
            Self::Recordings(room) => vec!["meetings", &room.0, "recordings"],
            Self::Settings => vec!["settings"],
            Self::Accounts => vec!["accounts"],
        };
        let mut address = site.clone();
        address
            .path_segments_mut()
            .expect("the backend only gives http and https addresses")
            .clear()
            .extend(parts);
        address.set_fragment(Some(&format!("account={account}")));
        address
    }

    /// Opens it in the browser. A failure is one to show: nothing was opened then.
    pub fn open(
        self,
        account: AccountId,
        backend: &Rc<dyn Backend>,
        outside: &Outside,
        cx: &App,
    ) -> Task<Result<(), Failure>> {
        let site = backend.web_address();
        let browse = outside.browse.clone();
        cx.spawn(async move |cx| {
            let address = self.address(&site.await?, &account);
            cx.update(|cx| browse("page", &address, cx));
            Ok(())
        })
    }
}
