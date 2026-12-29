//! The HTTP API of the contract and the pages. `main.rs` wires it to LiveKit and the recorder, tests to
//! fakes.
//!
//! There are three parts. `media` and `store/recordings.rs` have everything about recordings, and `transcripts` what was
//! said in them as text. The rest has accounts, rooms, people and what is needed to run the server. They meet in few
//! places:
//! - `media::Control` tells the other part the state of a recording, and brings the media room up to date
//!   before somebody comes in and after a setting was changed (`announce`).
//! - `http::require` tells `media` what somebody may do, and `store::Store` what the host has set.
//! - `http` has what the routes of all parts need.
//! - `transcripts::Sources` says which services make the texts of a meeting. People are told about them before anything of
//!   theirs leaves this server: in a link, in the media room, and in the list of recordings.
//!
//! `registering`, `mail` and `limits` are how people make an account and prove an address on their own: the routes, the
//! mails with the codes, and how often somebody may have one.
//!
//! What somebody may do in a meeting follows from their login alone, and a room session gives the rights of a
//! guest at most. The database answers this for every request (`Store::standing`), so a change counts at once.
//! `roles` brings the media room after it.

mod accounts;
mod api;
mod entry;
mod http;
pub mod limits;
pub mod logging;
pub mod mail;
pub mod media;
mod passwords;
mod registering;
mod roles;
mod store;
pub mod transcripts;
mod web;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, ensure};
use clowdermeet_protocol::RoomId;
use tokio::net::TcpListener;
use tokio::sync::{Notify, oneshot};
use tracing::warn;
use url::{Host, Url};

pub use accounts::{admin_link, password_link, set_address};
pub use media::{Control, Timing};
pub use passwords::Place;
pub use store::{AccountRefusal, Device, Entered, OpenError, PasswordRefusal, Store};

use limits::{Limits, TrustedProxies};
use mail::texts::Texts;
use mail::{MailSettings, Mailer, Post};
use media::backends::{AudioRecorder, MediaServer, VideoRecorder};
use passwords::Passwords;
use transcripts::{Addresses, Services, Sources, SummarySettings, TextSettings, Worker};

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
    if let Some(post) = &app.post {
        post.begin();
    }
    let (close, closed) = oneshot::channel::<()>();
    // With the address of whoever has connected, see `limits::Origin`.
    let router = api::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let serving = axum::serve(listener, router).with_graceful_shutdown(async {
        let _ = closed.await;
    });
    let serving = tokio::spawn(serving.into_future());
    let cleaning = tokio::spawn(clean_up(app.clone()));
    let forgetting = tokio::spawn(forget_leftovers(app.clone()));
    let keeping_roles = tokio::spawn(roles::keep_roles(app.clone()));
    app.sources.look_at_keys().await;
    let making_texts = tokio::spawn(app.worker.clone().run());
    shutdown.await;
    cleaning.abort();
    forgetting.abort();
    keeping_roles.abort();
    // Nobody waits for a service. The next start goes on with what is open.
    making_texts.abort();
    drop(close);
    app.control.stop_all().await;
    let _ = tokio::time::timeout(LAST_ANSWERS, serving).await;
    Ok(())
}

/// At the start, and then from time to time.
async fn clean_up(app: Arc<App>) {
    let mut due = tokio::time::interval(CLEAN_UP_EVERY);
    loop {
        due.tick().await;
        if let Err(error) = app.store.remove_expired().await {
            warn!(%error, "cannot remove what has expired");
        }
    }
}

/// As often, but not together with it: a speech service that does not answer must not keep anything from being removed.
async fn forget_leftovers(app: Arc<App>) {
    let mut due = tokio::time::interval(CLEAN_UP_EVERY);
    loop {
        due.tick().await;
        app.worker.forget_leftovers().await;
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

/// The value of `TRUSTED_PROXIES` for a server that people reach at `web_origin`. This server speaks only http, so with
/// https there is a proxy in front of it for certain. Refuses to go on if nobody has said which: all people would
/// count as one then, and a single stranger could keep everybody from registering.
pub fn trusted_proxies(web_origin: &str, text: &str) -> anyhow::Result<TrustedProxies> {
    let proxies = TrustedProxies::read(text).context("TRUSTED_PROXIES does not work")?;
    ensure!(
        !proxies.is_empty() || !web_origin.starts_with("https://"),
        "TRUSTED_PROXIES is not set. WEB_ORIGIN begins with https, so a proxy stands in front of this server, and the \
         server has to know its address. For a proxy on the same machine: TRUSTED_PROXIES=127.0.0.1"
    );
    Ok(proxies)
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
    /// None: this server sends no mail.
    pub mail: Option<MailSettings>,
    /// What `.env` says about transcripts, and about summaries with them. It counts for the whole server. None: people
    /// can set what they use on a page.
    pub texts: Option<TextSettings>,
    /// What `.env` says about summaries if it says nothing about transcripts.
    pub summaries: Option<SummarySettings>,
    /// The file with the secret that seals the keys which people save on a page. The server makes it when it is needed.
    pub keys_secret: PathBuf,
    /// Where the services are for those keys.
    pub addresses: Addresses,
    pub trusted_proxies: TrustedProxies,
    /// One line for people who need help. Everybody who opens the server can read it.
    pub contact: Option<String>,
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
    /// None on a server without mail.
    post: Option<Post>,
    pub texts: Texts,
    sources: Arc<Sources>,
    worker: Arc<Worker>,
    limits: Limits,
    app_codes: accounts::AppCodes,
    /// Told whenever somebody's role may be another one, or their right to be in a call may have ended.
    roles_changed: Notify,
    /// How many people are in each call, for the dashboard. `roles::keep_roles` fills it.
    inside: Mutex<HashMap<RoomId, usize>>,
}

impl App {
    /// `mailer` is what `Config::mail` describes, and there if that is. The same holds for `services` and
    /// `Config::texts`, or `Config::summaries`.
    pub fn new(
        config: Config,
        store: Store,
        media: Arc<dyn MediaServer>,
        audio: Arc<dyn AudioRecorder>,
        video: Arc<dyn VideoRecorder>,
        mailer: Option<Arc<dyn Mailer>>,
        services: Services,
    ) -> Arc<Self> {
        let recorders = (audio, video);
        let sources = Arc::new(Sources::new(&config, store.clone(), services));
        let control = Control::new(
            &config,
            media.clone(),
            recorders,
            store.clone(),
            sources.clone(),
        );
        Arc::new(Self {
            control,
            worker: Worker::new(&config, store.clone(), sources.clone()),
            sources,
            passwords: Passwords::new(config.timing.password_patience),
            limits: Limits::new(mailer.is_some()),
            post: mailer.map(|mailer| Post::new(mailer, config.timing.mail)),
            texts: Texts::new(&config.web_origin, config.contact.as_deref()),
            config,
            media,
            store,
            app_codes: accounts::AppCodes::default(),
            roles_changed: Notify::new(),
            inside: Mutex::default(),
        })
    }

    /// Whether people can prove an address on this server.
    fn has_mail(&self) -> bool {
        self.post.is_some()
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
    fn with_https_the_proxy_has_to_be_named() {
        for origin in ["http://localhost:5183", "https://meet.example.com"] {
            assert!(!trusted_proxies(origin, "127.0.0.1").unwrap().is_empty());
            let wrong = trusted_proxies(origin, "proxy").unwrap_err().to_string();
            assert!(wrong.contains("TRUSTED_PROXIES"), "{wrong}");
        }
        assert!(
            trusted_proxies("http://localhost:5183", "")
                .unwrap()
                .is_empty()
        );
        for text in ["", " ", ","] {
            let refusal = trusted_proxies("https://meet.example.com", text).unwrap_err();
            assert!(refusal.to_string().contains("TRUSTED_PROXIES=127.0.0.1"));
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
