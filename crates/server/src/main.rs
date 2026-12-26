use std::env;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use clowdermeet_server::media::backends::Recorder;
use clowdermeet_server::media::egress::Egress;
use clowdermeet_server::media::livekit::LiveKit;
use clowdermeet_server::{App, Config, Store, Timing, admin_link, serve, web_origin};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

/// What NIST recommends at most for a password alone. SP 800-63B-4, reauthentication at AAL1.
const LOGIN_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const SESSION_TTL: Duration = Duration::from_secs(24 * 3600);
/// How long a server that was killed may take to be gone completely.
const LAST_BREATH: Duration = Duration::from_secs(5);
/// What is logged if RUST_LOG does not say it. PostgreSQL has a notice for every table that is there already.
const LOG: &str = "info,sqlx::postgres::notice=warn";
const AGAIN: Duration = Duration::from_millis(100);
const HELP: &str = "\
usage: clowdermeet-server [admin-link ADDRESS]

Without arguments it runs the server.

admin-link prints a link that sets the password of the account with this mail address. If there is no such
account, it makes one. If there is, its password and its logins stop working at once.
Every account made with it is an administrator, and one that was there before becomes one.
An administrator makes all other accounts on the page /accounts (アカウント管理).";

fn var(name: &str) -> anyhow::Result<String> {
    env::var(name).with_context(|| format!("{name} is not set, run scripts/setup-env.sh"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // What the environment has already wins, so .env is not needed if everything is there.
    let dotenv = match dotenvy::dotenv() {
        Ok(path) => Some(path),
        Err(error) if error.not_found() => None,
        // The error has the line in it, which may be a secret.
        Err(_) => bail!(".env has a line that is not NAME=value"),
    };
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| LOG.into()))
        .with_writer(io::stderr)
        .init();
    // It works beside a server that is running, so it comes before the locks.
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        [] => {}
        ["admin-link", address] => return print_admin_link(address).await,
        _ => bail!(HELP),
    }

    // Relative folders are relative to the folder of .env, wherever this is run from.
    let root = dotenv.as_deref().and_then(Path::parent);
    let root = root.unwrap_or(Path::new("."));
    let recordings_dir = root.join(var("RECORDINGS_DIR")?);
    fs::create_dir_all(&recordings_dir)?;
    // A second server would take the recording that the first one is making for one that was left over, and
    // end it. The database alone is not enough, it forgets who uses it when it is restarted.
    let _lock = tokio::time::timeout(LAST_BREATH, lock(&recordings_dir))
        .await
        .context("another clowdermeet-server is running with this recordings folder")??;

    let livekit_url = var("LIVEKIT_URL")?;
    let (key, secret) = (var("LIVEKIT_API_KEY")?, var("LIVEKIT_API_SECRET")?);
    let livekit = LiveKit::new(&livekit_url, &key, &secret);
    let egress = Egress::new(
        &livekit_url,
        &key,
        &secret,
        &var("EGRESS_RECORDINGS_DIR")?,
        &var("EGRESS_PAGE_URL")?,
    );
    let web_origin = exact_web_origin()?;
    let store = open_store().await?;
    let _claim = store
        .claim()
        .await?
        .context("another clowdermeet-server is running with this database")?;
    if !store.has_accounts().await? {
        tracing::warn!(
            "nobody can log in yet. For the first account: clowdermeet-server admin-link ADDRESS"
        );
    }
    let config = Config {
        web_origin,
        livekit_url,
        recordings_dir,
        web_dir: root.join(var("WEB_DIR")?),
        login_ttl: LOGIN_TTL,
        session_ttl: SESSION_TTL,
        timing: Timing::default(),
    };
    let app = App::new(
        config,
        store,
        Arc::new(livekit),
        Arc::new(Recorder),
        Arc::new(egress),
    );

    let address = var("SERVER_ADDR")?;
    let listener = TcpListener::bind(&address)
        .await
        .with_context(|| format!("cannot listen on {address}"))?;
    println!("listening on http://{address}");

    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let shutdown = async {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    };
    (serve(app, listener, shutdown).await).context("cannot look for unfinished recordings")
}

/// Waits until no other server uses the folder. Others are kept out until the answer is dropped.
async fn lock(folder: &Path) -> io::Result<File> {
    let folder = File::open(folder)?;
    loop {
        match folder.try_lock() {
            Ok(()) => return Ok(folder),
            Err(TryLockError::WouldBlock) => tokio::time::sleep(AGAIN).await,
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

fn exact_web_origin() -> anyhow::Result<String> {
    web_origin(&var("WEB_ORIGIN")?).context("WEB_ORIGIN does not work")
}

async fn open_store() -> anyhow::Result<Store> {
    let store = Store::open(&var("DATABASE_URL")?).await;
    store.context("cannot use the database")
}

/// Also works while the server runs. Only the address goes to stdout.
async fn print_admin_link(address: &str) -> anyhow::Result<()> {
    let web_origin = exact_web_origin()?;
    let store = open_store().await?;
    println!("{}", admin_link(&store, &web_origin, address).await?);
    Ok(())
}
