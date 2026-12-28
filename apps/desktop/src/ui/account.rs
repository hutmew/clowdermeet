//! The login of the app: where it is kept, how it begins and how it ends. `Login` is what all screens share, and `view`
//! is what they show of it. `form` is where somebody logs in, on a page of its own or in `dialog`, and `code` where they prove an address.

pub mod code;
pub mod dialog;
pub mod form;
mod login;
pub mod parts;
pub mod view;

use std::cell::RefCell;

use clowdermeet_protocol::{DeviceMark, LoginToken};
use gpui_kit::{App, AppContext as _, Task};
use reqwest::Url;
use serde::{Deserialize, Serialize};

pub use login::{Login, LoginEvent, Who};

/// What the app keeps when it quits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub login: Option<KeptLogin>,
    /// Stays when the login ends. By it the server knows that the account has logged in here before.
    pub mark: Option<DeviceMark>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptLogin {
    pub token: LoginToken,
    /// Of the account. To show who is logged in while the server does not answer.
    pub name: String,
}

pub trait LoginStore {
    /// Something that cannot be understood counts as nothing.
    fn read(&self, cx: &App) -> Task<anyhow::Result<Kept>>;
    /// In place of what is there.
    fn write(&self, kept: &Kept, cx: &App) -> Task<anyhow::Result<()>>;
}

/// The Keychain of macOS. It may ask the person first, so an answer can take long.
pub struct Keychain {
    /// Under this address it finds the entry again. Each server has its own.
    server: String,
}

impl Keychain {
    pub fn new(server: &Url) -> Self {
        Self {
            server: server.to_string(),
        }
    }
}

/// One entry and not two, because macOS may ask the person about each.
#[derive(Serialize, Deserialize)]
struct Entry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    login: Option<LoginToken>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mark: Option<DeviceMark>,
}

/// Stands in the Keychain where the name of the account is while somebody is logged in.
const NO_NAME: &str = "clowdermeet";

fn to_entry(kept: &Kept) -> anyhow::Result<(&str, Vec<u8>)> {
    let entry = Entry {
        login: kept.login.as_ref().map(|login| login.token.clone()),
        mark: kept.mark.clone(),
    };
    let name = kept.login.as_ref().map_or(NO_NAME, |login| &login.name);
    Ok((name, serde_json::to_vec(&entry)?))
}

fn from_entry(name: String, secret: &[u8]) -> Kept {
    let Ok(Entry { login, mark }) = serde_json::from_slice(secret) else {
        tracing::warn!("the entry in the Keychain is not one of this version");
        return Kept::default();
    };
    Kept {
        login: login.map(|token| KeptLogin { token, name }),
        mark,
    }
}

impl LoginStore for Keychain {
    fn read(&self, cx: &App) -> Task<anyhow::Result<Kept>> {
        let reading = cx.read_credentials(&self.server);
        cx.background_spawn(async move {
            Ok(match reading.await? {
                Some((name, secret)) => from_entry(name, &secret),
                None => Kept::default(),
            })
        })
    }

    fn write(&self, kept: &Kept, cx: &App) -> Task<anyhow::Result<()>> {
        if *kept == Kept::default() {
            return cx.delete_credentials(&self.server);
        }
        match to_entry(kept) {
            Ok((name, secret)) => cx.write_credentials(&self.server, name, &secret),
            Err(error) => Task::ready(Err(error)),
        }
    }
}

/// Only until the app quits.
#[derive(Default)]
pub struct InMemory(RefCell<Kept>);

impl InMemory {
    pub fn with(kept: Kept) -> Self {
        Self(RefCell::new(kept))
    }

    pub fn kept(&self) -> Kept {
        self.0.borrow().clone()
    }
}

impl LoginStore for InMemory {
    fn read(&self, _: &App) -> Task<anyhow::Result<Kept>> {
        Task::ready(Ok(self.kept()))
    }

    fn write(&self, kept: &Kept, _: &App) -> Task<anyhow::Result<()>> {
        self.0.replace(kept.clone());
        Task::ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_keychain_gets_can_be_read_again() {
        let login = KeptLogin {
            token: LoginToken("login".into()),
            name: "参加者A".into(),
        };
        let mark = DeviceMark("mark".into());
        let logged_in = Kept {
            login: Some(login),
            mark: Some(mark.clone()),
        };
        let logged_out = Kept {
            login: None,
            mark: Some(mark),
        };
        let (name, secret) = to_entry(&logged_in).unwrap();
        assert_eq!(name, "参加者A");
        assert_eq!(secret, br#"{"login":"login","mark":"mark"}"#);
        assert_eq!(from_entry(name.into(), &secret), logged_in);
        let (name, secret) = to_entry(&logged_out).unwrap();
        assert_eq!((name, &*secret), (NO_NAME, &br#"{"mark":"mark"}"#[..]));
        assert_eq!(from_entry(name.into(), &secret), logged_out);
        // The one of an earlier version was the login alone.
        assert_eq!(from_entry("参加者A".into(), b"login"), Kept::default());
    }
}
