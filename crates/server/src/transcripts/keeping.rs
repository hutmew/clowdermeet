//! The keys that people save on a screen: how the database has them, and the secret with which they are sealed.
//!
//! A key is sealed with AES-256-GCM and bound to its [`Place`]: whose it is, for which kind, for which service, and what
//! else stands in its row. A row that somebody copies to another account does not open there, and one whose service was
//! changed does not either, so no key gets to a service that it is not for. Nor can somebody who only writes into the
//! database have a dearer model used, or more of it in a day.
//!
//! The secret is in a file of its own and never in the database. So whoever has a copy of the database has no key.
//! Nothing here says a key or the secret, neither in an error nor in the log.

use std::io::{self, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::rand;
use clowdermeet_protocol::AccountId;
use tokio::sync::Mutex;
use tracing::warn;

use super::Kind;
use super::settings::Key;

/// Of the secret, in bytes. The file has two hex digits for each.
const SECRET: usize = 32;

/// What a sealed key belongs to. It opens nowhere else.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    /// None: the whole server.
    pub owner: Option<&'a AccountId>,
    pub kind: Kind,
    /// Like `Speech::id`.
    pub service: &'a str,
    /// The resource of Azure, which is a part of the address.
    pub resource: Option<&'a str>,
    /// None: the usual one.
    pub model: Option<&'a str>,
    /// Hours or tokens.
    pub per_day: Option<u64>,
}

impl Place<'_> {
    /// Different for any two places: no part can have a line break in it, and none is there and empty.
    fn text(&self) -> String {
        let owner = self.owner.map(|account| format!("account {account}"));
        let owner = owner.unwrap_or_else(|| "server".to_owned());
        let (kind, service) = (self.kind.id(), self.service);
        let (resource, model) = (self.resource, self.model);
        let (resource, model) = (resource.unwrap_or_default(), model.unwrap_or_default());
        let per_day = self.per_day.map(|number| number.to_string());
        let per_day = per_day.unwrap_or_default();
        format!(
            "clowdermeet service key 1\n{owner}\n{kind}\n{service}\n{resource}\n{model}\n{per_day}"
        )
    }
}

/// Why a key does not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Closed {
    #[error("there is no file with the secret")]
    NoSecret,
    #[error("the file with the secret cannot be read, or has something else in it")]
    Unreadable,
    #[error("it was sealed with another secret, or for another place")]
    AnotherSeal,
}

/// Why a key cannot be sealed.
#[derive(Debug, thiserror::Error)]
pub enum Unsealed {
    /// There is a file, and whoever runs the server has to look at it. A new one in its place would close all keys.
    #[error("the file with the secret cannot be read, or has something else in it")]
    Unreadable,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// Knows where the secret is, and asks the file each time: whoever takes it away takes all keys away at once.
pub struct Keeping {
    file: PathBuf,
    /// Two who save the first key at the same moment would make two secrets.
    making: Mutex<()>,
}

impl Keeping {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            making: Mutex::default(),
        }
    }

    /// Makes the secret if there is none yet. One that cannot be read stays where it is, because keys may hang on it.
    pub async fn seal(&self, place: Place<'_>, key: &str) -> Result<Vec<u8>, Unsealed> {
        let secret = {
            let _alone = self.making.lock().await;
            match self.secret().await {
                Err(Closed::NoSecret) => {
                    let file = self.file.clone();
                    let made = tokio::task::spawn_blocking(move || make(&file)).await;
                    made.map_err(anyhow::Error::from)??;
                    warn!(file = %self.file.display(), "there is a new secret for the keys that people save");
                    self.secret().await
                }
                secret => secret,
            }
        };
        let secret = secret.map_err(|_| Unsealed::Unreadable)?;
        let mut sealed = key.as_bytes().to_vec();
        let nonce = secret.seal_in_place_append_tag(Aad::from(place.text()), &mut sealed);
        let nonce = nonce.map_err(anyhow::Error::from)?;
        Ok([&nonce.as_ref()[..], &sealed].concat())
    }

    /// Whether somebody else on this computer can read the file. The server makes it for its owner alone, but one that
    /// comes out of a backup can have other rights.
    pub async fn is_open_to_others(&self) -> bool {
        let file = tokio::fs::metadata(&self.file).await;
        file.is_ok_and(|file| file.permissions().mode() & 0o077 != 0)
    }

    pub async fn open(&self, place: Place<'_>, sealed: &[u8]) -> Result<Key, Closed> {
        let secret = self.secret().await?;
        let (nonce, sealed) = sealed
            .split_at_checked(NONCE_LEN)
            .ok_or(Closed::AnotherSeal)?;
        let another = |_| Closed::AnotherSeal;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(another)?;
        let mut sealed = sealed.to_vec();
        let key = secret
            .open_in_place(nonce, Aad::from(place.text()), &mut sealed)
            .map_err(another)?;
        let key = String::from_utf8(key.to_vec()).map_err(|_| Closed::AnotherSeal)?;
        Ok(Key::new(key))
    }

    async fn secret(&self) -> Result<RandomizedNonceKey, Closed> {
        let text = match tokio::fs::read_to_string(&self.file).await {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Closed::NoSecret),
            Err(_) => return Err(Closed::Unreadable),
        };
        let secret = bytes_of(text.trim()).ok_or(Closed::Unreadable)?;
        RandomizedNonceKey::new(&AES_256_GCM, &secret).map_err(|_| Closed::Unreadable)
    }
}

fn bytes_of(hex: &str) -> Option<[u8; SECRET]> {
    let mut bytes = [0; SECRET];
    if hex.len() != 2 * SECRET || !hex.is_ascii() {
        return None;
    }
    for (byte, digits) in bytes.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
    }
    Some(bytes)
}

/// Whole or not at all: it gets its name only when everything is on the disk. Only its owner can read it, from the first
/// moment on.
fn make(file: &Path) -> anyhow::Result<()> {
    let mut secret = [0; SECRET];
    rand::fill(&mut secret)?;
    let text: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    let mut beside = file.as_os_str().to_owned();
    beside.push(".new");
    let beside = PathBuf::from(beside);
    // One that a crash has left has nothing in it that anybody needs.
    match std::fs::remove_file(&beside) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    let mut open = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&beside)?;
    writeln!(open, "{text}")?;
    open.sync_all()?;
    Ok(std::fs::rename(&beside, file)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "sk_0123456789abcdef";

    fn account(id: &str) -> AccountId {
        AccountId(id.to_owned())
    }

    fn speech(owner: Option<&AccountId>) -> Place<'_> {
        Place {
            owner,
            kind: Kind::Speech,
            service: "azure",
            resource: Some("one"),
            model: Some("a"),
            per_day: Some(20),
        }
    }

    #[tokio::test]
    async fn a_key_opens_only_in_its_place() {
        let folder = tempfile::tempdir().unwrap();
        let keeping = Keeping::new(folder.path().join("keys.secret"));
        let (a, b) = (account("a"), account("b"));
        let place = speech(Some(&a));
        let sealed = keeping.seal(place, KEY).await.unwrap();
        assert!(
            !sealed
                .windows(4)
                .any(|part| KEY.as_bytes().windows(4).any(|of| of == part))
        );
        assert_eq!(keeping.open(place, &sealed).await.unwrap().expose(), KEY);
        for other in [
            speech(Some(&b)),
            speech(None),
            Place {
                kind: Kind::Summary,
                ..place
            },
            Place {
                service: "elevenlabs",
                ..place
            },
            Place {
                resource: Some("two"),
                ..place
            },
            Place {
                resource: None,
                ..place
            },
            Place {
                model: Some("b"),
                ..place
            },
            Place {
                model: None,
                ..place
            },
            Place {
                per_day: Some(21),
                ..place
            },
            Place {
                per_day: None,
                ..place
            },
        ] {
            let closed = keeping.open(other, &sealed).await.unwrap_err();
            assert_eq!(closed, Closed::AnotherSeal, "{other:?}");
        }
        let mut damaged = sealed.clone();
        *damaged.last_mut().unwrap() ^= 1;
        for wrong in [&damaged[..], &sealed[..20], &[]] {
            let closed = keeping.open(place, wrong).await.unwrap_err();
            assert_eq!(closed, Closed::AnotherSeal);
        }
        // The same key does not look the same twice.
        assert_ne!(keeping.seal(place, KEY).await.unwrap(), sealed);
    }

    #[tokio::test]
    async fn the_secret_is_made_once_and_only_for_its_owner() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("keys.secret");
        let keeping = Keeping::new(file.clone());
        let closed = keeping.open(speech(None), &[0; 40]).await.unwrap_err();
        assert_eq!(closed, Closed::NoSecret);
        assert!(!file.exists(), "nobody has saved anything yet");
        let all = (0..8).map(|_| keeping.seal(speech(None), KEY));
        for sealed in futures_util::future::join_all(all).await {
            let key = keeping.open(speech(None), &sealed.unwrap()).await.unwrap();
            assert_eq!(key.expose(), KEY);
        }
        let mode = file.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(!keeping.is_open_to_others().await);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(keeping.is_open_to_others().await);
        let files = std::fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(files, 1);
    }

    #[tokio::test]
    async fn without_the_right_secret_nothing_opens() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("keys.secret");
        let keeping = Keeping::new(file.clone());
        let sealed = keeping.seal(speech(None), KEY).await.unwrap();
        for unreadable in ["", "letmein", &"z".repeat(64), &"0".repeat(63)] {
            std::fs::write(&file, unreadable).unwrap();
            let closed = keeping.open(speech(None), &sealed).await.unwrap_err();
            assert_eq!(closed, Closed::Unreadable);
            // It may be the right one with a mistake in it, so it stays.
            let unsealed = keeping.seal(speech(None), KEY).await.unwrap_err();
            assert!(matches!(unsealed, Unsealed::Unreadable), "{unsealed}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), unreadable);
        }
        std::fs::write(&file, "0".repeat(64)).unwrap();
        let closed = keeping.open(speech(None), &sealed).await.unwrap_err();
        assert_eq!(closed, Closed::AnotherSeal);
        std::fs::remove_file(&file).unwrap();
        let closed = keeping.open(speech(None), &sealed).await.unwrap_err();
        assert_eq!(closed, Closed::NoSecret);
        keeping.seal(speech(None), KEY).await.unwrap();
        let closed = keeping.open(speech(None), &sealed).await.unwrap_err();
        assert_eq!(closed, Closed::AnotherSeal);
    }
}
