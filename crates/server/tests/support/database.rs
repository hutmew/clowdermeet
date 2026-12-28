//! An empty database for each test, in a PostgreSQL that lives as long as the test program.

use std::process::{Child, Command, Stdio};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use sqlx::{AssertSqlSafe, Connection, PgConnection};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

struct Postgres {
    /// Everything is kept in memory, and nothing is written for the case of a crash.
    _container: Child,
    address: String,
}

/// The container ends when its input does, which is when this process is gone, however it ends.
const RUN: &str = "docker-entrypoint.sh postgres -c fsync=off -c synchronous_commit=off \
    -c full_page_writes=off -c max_connections=1000 >/dev/null 2>&1 & cat; kill -INT $!; wait";

static POSTGRES: LazyLock<Postgres> = LazyLock::new(|| {
    let name = format!("clowdermeet-test-{}", std::process::id());
    let container = Command::new("docker")
        .args(["run", "--rm", "--interactive", "--pull", "never"])
        .args(["--name", &name, "--publish", "127.0.0.1::5432"])
        .args(["--tmpfs", "/var/lib/postgresql/data"])
        .args(["--env", "POSTGRES_HOST_AUTH_METHOD=trust"])
        .args(["--entrypoint", "sh", "postgres:17-alpine", "-c", RUN])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .expect("these tests need docker");
    let docker = |arguments: &[&str]| {
        let output = Command::new("docker").args(arguments).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        output.status.success().then_some(text)
    };
    let started = Instant::now();
    // Over TCP, because the server that prepares the folder answers on its socket only.
    while docker(&["exec", &name, "pg_isready", "--host", "127.0.0.1"]).is_none() {
        assert!(started.elapsed() < Duration::from_secs(60), "no database");
        std::thread::sleep(Duration::from_millis(50));
    }
    Postgres {
        _container: container,
        address: docker(&["port", &name, "5432"]).unwrap().trim().to_owned(),
    }
});

/// Starts the PostgreSQL if nobody has yet.
///
/// macOS cannot open a pipe that a child gets only on purpose. So a child that starts at the same moment as another one can
/// hold the pipe with the other's output, and then that never ends before both have. The container lives as long as the
/// test program, so it has to be there before anybody waits for the end of an output.
pub fn start() {
    LazyLock::force(&POSTGRES);
}

/// The address of a new database without any tables.
pub async fn new_database() -> String {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("test_{}", COUNT.fetch_add(1, Ordering::Relaxed));
    let server = format!("postgres://postgres@{}", POSTGRES.address);
    let mut connection = PgConnection::connect(&format!("{server}/postgres"))
        .await
        .unwrap();
    sqlx::query(AssertSqlSafe(format!("create database {name}")))
        .execute(&mut connection)
        .await
        .unwrap();
    format!("{server}/{name}")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Open,
    /// Connections are closed, as when the database is stopped.
    Down,
    /// Nothing gets through and nobody says so, as when its machine stands still.
    Stalled,
}

/// Stands between a server and its database, and can take the database away.
pub struct Relay {
    /// The database as seen through here.
    pub url: String,
    way: watch::Sender<Way>,
}

impl Relay {
    pub async fn to(database: &str) -> Self {
        let (server, name) = database.rsplit_once('/').unwrap();
        let (user, address) = server.rsplit_once('@').unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("{user}@{}/{name}", listener.local_addr().unwrap());
        let (way, seen) = watch::channel(Way::Open);
        let address = address.to_owned();
        tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await.unwrap();
                let (address, mut way) = (address.clone(), seen.clone());
                tokio::spawn(async move {
                    if *way.borrow() == Way::Down {
                        return;
                    }
                    let server = TcpStream::connect(address).await.unwrap();
                    let (from_client, to_client) = client.into_split();
                    let (from_server, to_server) = server.into_split();
                    let (up, down) = (way.clone(), way.clone());
                    tokio::select! {
                        () = pass(from_client, to_server, up) => {}
                        () = pass(from_server, to_client, down) => {}
                        _ = way.wait_for(|way| *way == Way::Down) => {}
                    }
                });
            }
        });
        Self { url, way }
    }

    pub fn set(&self, way: Way) {
        self.way.send_replace(way);
    }
}

async fn pass(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    mut way: watch::Receiver<Way>,
) {
    let mut buffer = [0; 8192];
    while let Ok(length @ 1..) = from.read(&mut buffer).await {
        if way.wait_for(|way| *way != Way::Stalled).await.is_err()
            || to.write_all(&buffer[..length]).await.is_err()
        {
            return;
        }
    }
}
