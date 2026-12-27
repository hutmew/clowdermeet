//! What outlives the server program: accounts, logins, rooms, who is invited, who asks to come in, participants,
//! sessions and recordings, in PostgreSQL.
//!
//! `accounts.rs` has everything about accounts and logins, `meetings.rs` everything about rooms and the people in
//! them, `entry.rs` guests who ask to come in, and `recordings.rs` recordings. The tables are in `migrations/`. A
//! file there never changes once a database has it. A change is a new file, named after the time at which it was
//! written.
//!
//! Two rules keep changes that meet each other apart:
//! - Whatever changes a room, or lets somebody into it, first locks the row of the room. Every later statement
//!   then sees what was changed before.
//! - Whatever makes a login, and whatever ends all logins of an account, first locks the row of the account, and
//!   then looks whether there is still a reason for the login.

mod accounts;
mod entry;
mod meetings;
mod recordings;

use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::migrate::{Migrate, Migrator};
use sqlx::postgres::{PgPoolOptions, PgRow};
use sqlx::{PgConnection, PgPool, Row};

pub use accounts::{AccountRefusal, Device, Entered, PasswordRefusal};
pub use entry::{AskRefusal, RequestState};
pub use meetings::{Arrival, ListRefusal, MeetingRow, Member, NewRoom, Refusal, RemovalRefusal};
pub use recordings::Unfinished;

/// How long a request waits for a database that does not answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// Any number, but always the same.
const CLAIM: i64 = 0x61_69_6D_65_65_74;
/// How long a server that was killed may take to be gone completely.
const LAST_BREATH: Duration = Duration::from_secs(5);
const AGAIN: Duration = Duration::from_millis(100);

static MIGRATIONS: Migrator = sqlx::migrate!();

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("stop the other clowdermeet-server first: the tables have to change")]
    InUse,
}

#[derive(Clone)]
pub struct Store(PgPool);

impl Store {
    /// Connects and brings the tables up to date. They change only while no server uses the database.
    pub async fn open(url: &str) -> Result<Self, OpenError> {
        let pool = PgPoolOptions::new()
            .acquire_timeout(PATIENCE)
            .connect(url)
            .await?;
        let store = Self(pool);
        let claim = match store.tables_have_to_change().await? {
            true => Some(store.claim().await?.ok_or(OpenError::InUse)?),
            false => None,
        };
        // Also looks whether the database has tables that this program does not know.
        MIGRATIONS.run(&store.0).await.map_err(sqlx::Error::from)?;
        if let Some(claim) = claim {
            sqlx::Connection::close(claim).await?;
        }
        Ok(store)
    }

    async fn tables_have_to_change(&self) -> sqlx::Result<bool> {
        let mut connection = self.0.acquire().await?;
        let table = &MIGRATIONS.table_name;
        // A new database does not have this one either.
        connection.ensure_migrations_table(table).await?;
        let applied = connection.list_applied_migrations(table).await?;
        let is_applied = |version| applied.iter().any(|migration| migration.version == version);
        Ok(!MIGRATIONS
            .iter()
            .all(|migration| is_applied(migration.version)))
    }

    /// None if another server uses this database, and goes on doing so. Otherwise no other one can as long as the
    /// answer is kept and the database is not restarted.
    pub async fn claim(&self) -> sqlx::Result<Option<PgConnection>> {
        let mut connection = self.0.acquire().await?.detach();
        let asked = Instant::now();
        loop {
            let claimed = sqlx::query_scalar("select pg_try_advisory_lock($1)")
                .bind(CLAIM)
                .fetch_one(&mut connection)
                .await?;
            if claimed {
                return Ok(Some(connection));
            }
            if asked.elapsed() >= LAST_BREATH {
                return Ok(None);
            }
            tokio::time::sleep(AGAIN).await;
        }
    }

    /// Removes the sessions, logins and links that have expired, requests that nobody waits for any more, whoever
    /// cannot come back, and the marks of devices in which nobody has logged in for as long as a browser keeps its
    /// cookie. A room is never removed, because its host expects to find it in the list.
    pub async fn remove_expired(&self) -> sqlx::Result<()> {
        for query in [
            "delete from sessions where expires_at <= now()",
            "delete from logins where expires_at <= now()",
            "delete from password_links where expires_at <= now()",
            "delete from known_browsers where last_used_at <= now() - interval '400 days'",
            "delete from entry_requests where asked_at <= now() - interval '2 hours'",
            // Not sooner: the role of a host who stays in the call comes from their row.
            "delete from participants where joined_at <= now() - interval '7 days'",
        ] {
            again(|| sqlx::query(query).execute(&self.0)).await?;
        }
        Ok(())
    }
}

/// Runs a transaction again that has met another one at the wrong moment: a login that it was about to write down
/// was deleted, or both waited for each other and PostgreSQL ended this one. The next run finds what is there
/// now.
async fn again<T, F>(mut run: impl FnMut() -> F) -> sqlx::Result<T>
where
    F: Future<Output = sqlx::Result<T>>,
{
    const FOREIGN_KEY_VIOLATION: &str = "23503";
    const DEADLOCK_DETECTED: &str = "40P01";
    const RUNS: usize = 5;
    for _ in 1..RUNS {
        match run().await {
            Err(error)
                if has_code(&error, FOREIGN_KEY_VIOLATION)
                    || has_code(&error, DEADLOCK_DETECTED) => {}
            result => return result,
        }
    }
    run().await
}

pub fn has_code(error: &sqlx::Error, code: &str) -> bool {
    matches!(error, sqlx::Error::Database(error) if error.code().as_deref() == Some(code))
}

/// Whether there is a row already that has to be the only one of its kind.
fn is_taken(error: &sqlx::Error) -> bool {
    has_code(error, "23505")
}

/// Tokens are looked up by their hash, so how long a lookup takes says nothing about a token, and the
/// server does not keep the tokens themselves.
fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token).into()
}

fn random_hex<const BYTES: usize>() -> String {
    // `rand::random` uses the thread's cryptographically secure generator.
    rand::random::<[u8; BYTES]>()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// For ids, which have to be unique but protect nothing on their own.
pub fn new_id() -> String {
    random_hex::<16>()
}

/// The clients know what one looks like, see `InviteToken::from_link`.
pub fn new_token() -> String {
    random_hex::<32>()
}

/// The database has the enums of the contract under the names that they have in JSON.
fn to_text(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(name)) => name,
        other => unreachable!("not an enum without fields: {other:?}"),
    }
}

fn from_text<T: DeserializeOwned>(name: String) -> sqlx::Result<T> {
    serde_json::from_value(Value::String(name)).map_err(|error| sqlx::Error::Decode(error.into()))
}

/// One of the enums, from a column.
fn word<T: DeserializeOwned>(row: &PgRow, column: &str) -> sqlx::Result<T> {
    from_text(row.try_get(column)?)
}
