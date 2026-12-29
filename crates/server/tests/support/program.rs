//! The real program.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

use super::database::{self, new_database};
use super::fakes::Server;
use super::services::{NOWHERE, PretendServices};

/// Runs in this folder and ends with the test.
///
/// It reads no `.env` of whoever runs the tests, wherever their temporary folder is. The program takes the nearest one, in
/// its own folder or in any above it, and that is an empty one here. Otherwise a test could write to a real mail server.
/// Nor does it take a service for texts from the environment, because that would cost money.
pub fn program_in(folder: &Path) -> Command {
    database::start();
    std::fs::write(folder.join(".env"), "").unwrap();
    let mut program = Command::new(env!("CARGO_BIN_EXE_clowdermeet-server"));
    program.current_dir(folder).kill_on_drop(true);
    program.envs(OF_TEXTS.map(|name| (name, "")));
    program
}

/// The settings of transcripts and summaries.
const OF_TEXTS: [&str; 15] = [
    "SPEECH_SERVICE",
    "SPEECH_KEY",
    "SPEECH_URL",
    "SPEECH_HOURS_PER_DAY",
    "SUMMARY_SERVICE",
    "SUMMARY_KEY",
    "SUMMARY_MODEL",
    "SUMMARY_URL",
    "SUMMARY_TOKENS_PER_DAY",
    "SPEECH_URL_ELEVENLABS",
    "SPEECH_URL_AZURE",
    "SUMMARY_URL_ANTHROPIC",
    "SUMMARY_URL_OPENAI",
    "SUMMARY_URL_GOOGLE",
    "KEYS_SECRET_FILE",
];

/// Where the services are for what is set on a page.
const ADDRESSES: [&str; 5] = [
    "SPEECH_URL_ELEVENLABS",
    "SPEECH_URL_AZURE",
    "SUMMARY_URL_ANTHROPIC",
    "SUMMARY_URL_OPENAI",
    "SUMMARY_URL_GOOGLE",
];

/// The whole server with a database of its own, these variables, and no media server.
pub async fn running_server(folder: &Path, variables: &[(&str, &str)]) -> Child {
    let mut program = program_in(folder);
    program
        .env_clear()
        .env("DATABASE_URL", new_database().await)
        .env("SERVER_ADDR", "127.0.0.1:0")
        .env("RECORDINGS_DIR", "recordings")
        .env("WEB_DIR", "web")
        .env("WEB_ORIGIN", "http://localhost:5183")
        .env("LIVEKIT_URL", "ws://127.0.0.1:1")
        .env("LIVEKIT_API_KEY", "key")
        .env("LIVEKIT_API_SECRET", "secret")
        .env("EGRESS_RECORDINGS_DIR", "/recordings")
        .env("EGRESS_PAGE_URL", "http://127.0.0.1:1/egress/")
        .envs(ADDRESSES.map(|name| (name, NOWHERE)))
        .envs(variables.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    program.spawn().unwrap()
}

/// Waits until a line with this in it comes, and returns everything until then.
pub async fn until_it_says(output: impl AsyncRead + Unpin, wanted: &str) -> String {
    let mut lines = BufReader::new(output).lines();
    let mut said = String::new();
    let found = async {
        while let Some(line) = lines.next_line().await.unwrap() {
            said += &line;
            said.push('\n');
            if line.contains(wanted) {
                return true;
            }
        }
        false
    };
    let found = tokio::time::timeout(Duration::from_secs(20), found).await;
    assert_eq!(found, Ok(true), "it never says: {wanted}\n{said}");
    said
}

/// The server starts with these variables, and has said this by then or says it soon.
pub async fn starts_and_says(variables: &[(&str, &str)], expected: &str) {
    let folder = tempfile::tempdir().unwrap();
    let mut running = running_server(folder.path(), variables).await;
    let (out, log) = (
        running.stdout.take().unwrap(),
        running.stderr.take().unwrap(),
    );
    let started = until_it_says(out, "listening on http://");
    tokio::join!(started, until_it_says(log, expected));
    running.kill().await.unwrap();
}

/// The real program in place of a server with fakes: the same database, recordings and logins. It has no media server, so
/// nobody can record anything any more.
pub struct InItsPlace {
    program: Child,
    log: JoinHandle<String>,
    _folder: TempDir,
}

impl InItsPlace {
    /// Its services for texts are these. Whatever is asked of `server` goes to the program from now on.
    pub async fn of(
        server: &mut Server,
        services: &PretendServices,
        variables: &[(&str, &str)],
    ) -> Self {
        if !server.ended.is_finished() {
            server.shutdown.notify_one();
            (&mut server.ended).await.unwrap();
        }
        let folder = tempfile::tempdir().unwrap();
        let recordings = server.dir.path().to_str().unwrap();
        // One that is free. The program does not say which one it has got if it may choose.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = free.local_addr().unwrap().to_string();
        drop(free);
        let mut all = vec![
            ("DATABASE_URL", &*server.database),
            ("SERVER_ADDR", &address),
            ("RECORDINGS_DIR", recordings),
            ("WEB_ORIGIN", "http://web.test"),
            ("SPEECH_SERVICE", "elevenlabs"),
            ("SPEECH_KEY", "letmein-one"),
            ("SPEECH_URL", &services.url),
            ("SUMMARY_KEY", "letmein-two"),
            ("SUMMARY_URL", &services.url),
        ];
        all.extend(variables);
        let mut program = running_server(folder.path(), &all).await;
        let mut stderr = program.stderr.take().unwrap();
        // Read all the time, because a program whose output nobody takes stands still.
        let log = tokio::spawn(async move {
            let mut log = String::new();
            stderr.read_to_string(&mut log).await.unwrap();
            log
        });
        until_it_says(program.stdout.take().unwrap(), "listening on http://").await;
        server.base = format!("http://{address}");
        Self {
            program,
            log,
            _folder: folder,
        }
    }

    /// kill -9. Returns everything that it has written into its log.
    pub async fn kill(mut self) -> String {
        self.program.kill().await.unwrap();
        self.log.await.unwrap()
    }
}
