//! The HTTP API of the contract and the pages. `main.rs` wires it to LiveKit and the recorder, tests to
//! fakes.
//!
//! There are two parts. `media` and `store/recordings.rs` have everything about recordings. The rest has
//! accounts, rooms, people and what is needed to run the server. They meet in few places:
//! - `media::Control` tells the other part the state of a recording, and brings the media room up to date
//!   before somebody comes in and after a setting was changed (`announce`).
//! - `http::require` tells `media` what somebody may do, and `store::Store` what the host has set.
//! - `http` has what the routes of all parts need.
//!
//! What somebody may do in a meeting follows from their login alone, and a room session gives the rights of a
//! guest at most. The database answers this for every request (`Store::standing`), so a change counts at once.
//! `roles` brings the media room after it.

mod accounts;
mod api;
mod entry;
mod http;
pub mod media;
mod passwords;
mod roles;
mod store;
mod web;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, ensure};
use clowdermeet_protocol::RoomId;
use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot};
use tracing::warn;
use url::{Host, Url};

pub use media::{Control, Timing};
pub use passwords::Place;
pub use store::{AccountRefusal, Device, Entered, OpenError, PasswordRefusal, Store};

use media::backends::{AudioRecorder, MediaServer, VideoRecorder};
use passwords::Passwords;

const CLEAN_UP_EVERY: Duration = Duration::from_secs(3600);

/// How long whoever still waits for an answer has to get it once all recordings are finished.
const LAST_ANSWERS: Duration = Duration::from_secs(1);

/// Serves the API until `shutdown` resolves, and then finishes the recordings. A request that takes
/// long, or that never arrives completely, does not hold that up.
///
/// It first takes up all recordings that were not finished, so no other server may use the same database.
pub async fn serve(
    app: Arc<App>,
    listener: TcpListener,
    shutdown: impl Future<Output = ()>,
) -> sqlx::Result<()> {
    // Before anybody can start a new recording in a room whose last one is not over.
    app.control.recover().await?;
    let (close, closed) = oneshot::channel::<()>();
    let serving = axum::serve(listener, api::router(app.clone())).with_graceful_shutdown(async {
        let _ = closed.await;
    });
    let serving = tokio::spawn(serving.into_future());
    let cleaning = tokio::spawn(clean_up(app.store.clone()));
    let keeping_roles = tokio::spawn(roles::keep_roles(app.clone()));
    shutdown.await;
    cleaning.abort();
    keeping_roles.abort();
    drop(close);
    app.control.stop_all().await;
    let _ = tokio::time::timeout(LAST_ANSWERS, serving).await;
    Ok(())
}

/// At the start, and then from time to time.
async fn clean_up(store: Store) {
    let mut due = tokio::time::interval(CLEAN_UP_EVERY);
    loop {
        due.tick().await;
        if let Err(error) = store.remove_expired().await {
            warn!(%error, "cannot remove what has expired");
        }
    }
}

/// Where people reach the pages, in the form in which browsers send it: `https://Meet.Example.com:443/` becomes
/// `https://meet.example.com`. Refuses what cannot be one.
pub fn web_origin(text: &str) -> anyhow::Result<String> {
    let url = Url::parse(text).context("it is no address")?;
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "it has to begin with https:// or http://"
    );
    ensure!(
        matches!(url.path(), "" | "/") && url.query().is_none() && url.fragment().is_none(),
        "there can be nothing behind the host name and the port"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "there can be no user name in it"
    );
    if url.scheme() == "http" && !is_this_computer(&url) {
        warn!(
            "WEB_ORIGIN is http and not https: passwords cross the network for everybody to read"
        );
    }
    Ok(url.origin().ascii_serialization())
}

fn is_this_computer(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// The page on which the administrator with this address sets a password. Makes the account if there is none,
/// and shuts everybody out of it who is in.
pub async fn admin_link(store: &Store, web_origin: &str, typed: &str) -> anyhow::Result<String> {
    let email = accounts::address(typed).context("this is no mail address")?;
    let name = email.split('@').next().unwrap_or_default();
    let token = store.admin_link(&email, name).await?;
    Ok(accounts::password_link_url(web_origin, &token))
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Links to the pages start with it. In the form that `web_origin` returns.
    pub web_origin: String,
    /// Where clients and the recorder reach the media server.
    pub livekit_url: String,
    pub recordings_dir: PathBuf,
    /// The built web client. It may be missing, as during development.
    pub web_dir: PathBuf,
    /// How long somebody stays logged in, whether they use it or not.
    pub login_ttl: Duration,
    /// How long a room session lasts from coming in. Nothing renews it.
    pub session_ttl: Duration,
    pub timing: Timing,
}

impl Config {
    fn has_https(&self) -> bool {
        self.web_origin.starts_with("https://")
    }
}

pub struct App {
    pub control: Arc<Control>,
    pub passwords: Passwords,
    config: Config,
    media: Arc<dyn MediaServer>,
    store: Store,
    app_codes: accounts::AppCodes,
    /// Told whenever somebody's role may be another one, or their right to be in a call may have ended.
    roles_changed: Notify,
    /// How many people are in each call, for the dashboard. `roles::keep_roles` fills it.
    inside: Mutex<HashMap<RoomId, usize>>,
}

impl App {
    pub fn new(
        config: Config,
        store: Store,
        media: Arc<dyn MediaServer>,
        audio: Arc<dyn AudioRecorder>,
        video: Arc<dyn VideoRecorder>,
    ) -> Arc<Self> {
        let control = Control::new(&config, media.clone(), audio, video, store.clone());
        Arc::new(Self {
            control,
            passwords: Passwords::new(config.timing.password_patience),
            config,
            media,
            store,
            app_codes: accounts::AppCodes::default(),
            roles_changed: Notify::new(),
            inside: Mutex::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_web_origin_is_what_a_browser_sends() {
        for (text, expected) in [
            ("https://Meet.Example.com:443/", "https://meet.example.com"),
            ("https://meet.example.com", "https://meet.example.com"),
            (
                "https://meet.example.com:8443",
                "https://meet.example.com:8443",
            ),
            ("http://127.0.0.1:80/", "http://127.0.0.1"),
            ("http://[::1]:5183", "http://[::1]:5183"),
            ("https://例え.test", "https://xn--r8jz45g.test"),
        ] {
            assert_eq!(web_origin(text).unwrap(), expected, "{text}");
        }
        for text in [
            "",
            "meet.example.com",
            "ftp://meet.example.com",
            "https://meet.example.com/meet",
            "https://meet.example.com/?a=b",
            "https://meet.example.com/#a",
            "https://user@meet.example.com",
            "https://user:secret@meet.example.com",
        ] {
            assert!(web_origin(text).is_err(), "{text}");
        }
    }

    #[test]
    fn only_this_computer_does_without_https() {
        let is_ours = |text| is_this_computer(&Url::parse(text).unwrap());
        for text in [
            "http://127.0.0.1:5183",
            "http://localhost",
            "http://a.localhost",
            "http://[::1]",
        ] {
            assert!(is_ours(text), "{text}");
        }
        for text in [
            "http://192.168.1.2",
            "http://localhost.example.com",
            "http://meet.test",
        ] {
            assert!(!is_ours(text), "{text}");
        }
    }
}
