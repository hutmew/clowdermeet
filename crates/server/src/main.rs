use std::env;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow, bail, ensure};
use clowdermeet_server::logging::{hide_messages_of_panics, subscriber};
use clowdermeet_server::mail::smtp::Smtp;
use clowdermeet_server::mail::{self, MailSettings, Mailer, mail_test};
use clowdermeet_server::media::backends::Recorder;
use clowdermeet_server::media::egress::Egress;
use clowdermeet_server::media::livekit::LiveKit;
use clowdermeet_server::transcripts::commands::{SpeechTest, SummaryTest};
use clowdermeet_server::transcripts::{Addresses, Services, SummarySettings, TextSettings};
use clowdermeet_server::{
    App, Config, Store, Timing, admin_link, password_link, serve, set_address, trusted_proxies,
    web_origin,
};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::util::SubscriberInitExt as _;

/// What NIST recommends at most for a password alone. SP 800-63B-4, reauthentication at AAL1.
const LOGIN_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const SESSION_TTL: Duration = Duration::from_secs(24 * 3600);
/// How long a server that was killed may take to be gone completely.
const LAST_BREATH: Duration = Duration::from_secs(5);
/// What is logged if RUST_LOG does not say it. PostgreSQL has a notice for every table that is there already.
const LOG: &str = "info,sqlx::postgres::notice=warn";
const AGAIN: Duration = Duration::from_millis(100);
/// Where the secret is that seals the keys which people save, if `.env` does not say it.
const KEYS_SECRET_FILE: &str = "keys.secret";
const HELP: &str = "\
usage: clowdermeet-server [COMMAND]

Without a command it runs the server. The commands also work while it runs.

admin-link ADDRESS
    Prints a link that sets the password of the account with this mail address. If there is no such account, it
    makes one. If there is, its password and its logins stop working at once, and it is started again if it was
    stopped. The account is an administrator from then on. This is how the first person gets in. An administrator
    makes links for registering for everybody else, on the page /accounts (アカウント管理).

password-link ADDRESS
    Prints such a link for an account that is there, for somebody who has forgotten the password and cannot get a
    mail. Its password and its logins stop working at once. It makes no account and nobody an administrator.

set-address PRESENT NEW
    Gives the account with the mail address PRESENT the address NEW. Its password and its logins stop working at
    once. For somebody who has lost the mailbox, or whose address somebody else has changed.

mail-test ADDRESS
    Sends one mail with the settings MAIL_... and prints what the mail server has said.

speech-test [--settings FILE] [--terms FILE] [--no-language] WAV
    Sends up to the first 10 minutes of speech in this file to the speech service that SPEECH_... has, as for a
    transcript, and prints the lines, how much was sent and how long it took. The file is one person's from a
    recording, such as recordings/ID/participant-1.wav. With --terms the names and special words in this file go
    along, one on each line. Without it none do, though they would for a transcript. With --no-language the request
    does not say that Japanese is spoken, which is for SPEECH_SERVICE=azure alone. This costs money at the service.

summary-test [--settings FILE] [TEXT]
    Has the model that SUMMARY_... has make a summary of a short talk that is built in, or of a transcript that was
    saved as a file, and prints it with the number of tokens. This costs money at the service.

    To compare two services, write SPEECH_... and SUMMARY_... of the second one into a file of its own, such as
    .env.azure, and name it with --settings. It counts in place of what stands in .env then.";

fn var(name: &str) -> anyhow::Result<String> {
    env::var(name).with_context(|| format!("{name} is not set, run scripts/setup-env.sh"))
}

/// For what the server can do without. In .env it is there and empty then.
fn optional(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    hide_messages_of_panics();
    // What the environment has already wins, so .env is not needed if everything is there.
    let dotenv = match dotenvy::dotenv() {
        Ok(path) => Some(path),
        Err(error) if error.not_found() => None,
        Err(error) => return Err(cannot_read(error)),
    };
    let wanted = EnvFilter::try_from_default_env().unwrap_or_else(|_| LOG.into());
    subscriber(wanted, io::stderr).init();
    // It works beside a server that is running, so it comes before the locks.
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        [] => {}
        ["admin-link", address] => return print_admin_link(address).await,
        ["password-link", address] => return print_password_link(address).await,
        ["set-address", present, new] => return change_address(present, new).await,
        ["mail-test", address] => return test_mail(address).await,
        ["speech-test", ref options @ ..] => return SpeechTest::read(options)?.run(optional).await,
        ["summary-test", ref options @ ..] => {
            return SummaryTest::read(options)?.run(optional).await;
        }
        _ => bail!(HELP),
    }

    // Before anything is locked or opened, so that a wrong setting stops nothing that runs.
    let web_origin = exact_web_origin()?;
    let mail = MailSettings::read(optional)?;
    let mailer = match &mail {
        Some(settings) => Some(Arc::new(Smtp::new(settings, &web_origin)?) as Arc<dyn Mailer>),
        None => {
            tracing::info!("this server sends no mail, because MAIL_HOST is not set");
            None
        }
    };
    let texts = TextSettings::read(optional)?;
    let summaries = SummarySettings::alone(optional)?;
    let addresses = Addresses::read(optional)?;
    if let Some(settings) = &texts {
        tracing::info!("{settings}");
    } else {
        tracing::info!(
            "by .env alone this server makes no transcripts, because SPEECH_SERVICE is not set. An administrator can \
             set a service on the page /server (サーバーの設定), and else everybody with an account on /settings"
        );
    }
    let services = match (&texts, &summaries) {
        (Some(settings), _) => Services::new(settings)?,
        (None, Some(settings)) => {
            tracing::info!("{settings}, for everybody who has transcripts");
            Services::only_summaries(settings)?
        }
        (None, None) => Services::default(),
    };
    let contact = mail::contact(optional("CONTACT"))?;
    let proxies = optional("TRUSTED_PROXIES").unwrap_or_default();
    let trusted_proxies = trusted_proxies(&web_origin, &proxies)?;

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

    let web_dir = root.join(var("WEB_DIR")?);
    let keys_secret = optional("KEYS_SECRET_FILE").unwrap_or_else(|| KEYS_SECRET_FILE.to_owned());
    let keys_secret = root.join(keys_secret);
    ensure!(
        !(is_below(&keys_secret, &recordings_dir) || is_below(&keys_secret, &web_dir)),
        "KEYS_SECRET_FILE cannot be in RECORDINGS_DIR, which the program that records the pictures sees too, nor in \
         WEB_DIR, which everybody can load"
    );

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
        web_dir,
        login_ttl: LOGIN_TTL,
        session_ttl: SESSION_TTL,
        mail,
        texts,
        summaries,
        keys_secret,
        addresses,
        trusted_proxies,
        contact,
        timing: Timing::default(),
    };
    let app = App::new(
        config,
        store,
        Arc::new(livekit),
        Arc::new(Recorder),
        Arc::new(egress),
        mailer,
        services,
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

/// Says which line of `.env` it is, and nothing of what stands there, because that may be a secret. The error has it.
fn cannot_read(error: dotenvy::Error) -> anyhow::Error {
    let dotenvy::Error::LineParse(..) = error else {
        return anyhow!("cannot read .env: {error}");
    };
    // The same file that was found before: the nearest one.
    let folder = env::current_dir().unwrap_or_default();
    let mut files = folder.ancestors().map(|folder| folder.join(".env"));
    let text = files.find(|file| file.is_file()).map(fs::read_to_string);
    let line = match text {
        Some(Ok(text)) => format!("line {}", first_wrong_line(&text)),
        _ => "a line".to_owned(),
    };
    anyhow!(
        "{line} of .env is not NAME=value. A value with a space, a quote or a # in it stands between single quotes"
    )
}

/// Where the text stops being variables. A value can go over several lines, so that is the line after the longest
/// beginning that can be read.
fn first_wrong_line(text: &str) -> usize {
    let text = text.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let can_be_read = |count: &usize| {
        let beginning = lines[..*count].concat();
        dotenvy::from_read_iter(beginning.as_bytes()).all(|variable| variable.is_ok())
    };
    (0..lines.len()).rfind(can_be_read).unwrap_or_default() + 1
}

/// Whether the file is in this folder, or would be if somebody made it. Also by another way there.
fn is_below(file: &Path, folder: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let of_file = file.parent().map(real).unwrap_or_default();
    of_file.starts_with(real(folder))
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

fn has_mail() -> bool {
    optional("MAIL_HOST").is_some()
}

/// Only the address of the page goes to stdout.
async fn print_admin_link(address: &str) -> anyhow::Result<()> {
    let web_origin = exact_web_origin()?;
    let store = open_store().await?;
    let link = admin_link(&store, &web_origin, address, has_mail()).await?;
    println!("{link}");
    Ok(())
}

/// Only the address of the page goes to stdout.
async fn print_password_link(address: &str) -> anyhow::Result<()> {
    let web_origin = exact_web_origin()?;
    let store = open_store().await?;
    println!("{}", password_link(&store, &web_origin, address).await?);
    Ok(())
}

async fn change_address(present: &str, new: &str) -> anyhow::Result<()> {
    let store = open_store().await?;
    println!("{}", set_address(&store, present, new, has_mail()).await?);
    Ok(())
}

/// Needs no database.
async fn test_mail(address: &str) -> anyhow::Result<()> {
    let web_origin = exact_web_origin()?;
    let settings = MailSettings::read(optional)?;
    let contact = mail::contact(optional("CONTACT"))?;
    let said = mail_test(settings.as_ref(), &web_origin, contact.as_deref(), address).await?;
    println!("{said}");
    Ok(())
}
