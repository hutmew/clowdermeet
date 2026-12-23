//! The HTTP API of the contract and the pages. `main.rs` wires it to LiveKit and the recorder, tests to
//! fakes.
//!
//! There are two parts. `media` and `store/recordings.rs` have everything about recordings. The rest has
//! rooms, people and what is needed to run the server. They meet in few places:
//! - `media::Control` tells the other part the state of a recording, and brings the media room up to date
//!   before somebody comes in and after a setting was changed (`announce`).
//! - `store::Store` tells `media` who somebody is (`Member`) and what the host has set.
//! - `http` has what the routes of both need.

mod api;
mod http;
pub mod media;
mod store;
mod web;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tracing::warn;

pub use media::{Control, Timing};
pub use store::Store;

use media::backends::{AudioRecorder, MediaServer, VideoRecorder};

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
    shutdown.await;
    cleaning.abort();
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

#[derive(Clone, Debug)]
pub struct Config {
    /// Invite links start with it.
    pub web_origin: String,
    /// Where clients and the recorder reach the media server.
    pub livekit_url: String,
    pub recordings_dir: PathBuf,
    /// The built web client. It may be missing, as during development.
    pub web_dir: PathBuf,
    pub invite_ttl: Duration,
    pub session_ttl: Duration,
    pub timing: Timing,
}

pub struct App {
    pub control: Arc<Control>,
    config: Config,
    media: Arc<dyn MediaServer>,
    store: Store,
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
            config,
            media,
            store,
        })
    }
}
