//! What outlives the server program: accounts, logins, rooms, who is invited, who asks to come in, participants,
//! sessions and recordings, in PostgreSQL.
//!
//! `accounts.rs` has everything about accounts and logins, `registering.rs` how people make one and prove an address,
//! `meetings.rs` everything about rooms and the people in them, `entry.rs` guests who ask to come in, `recordings.rs`
//! recordings, and `transcripts.rs` what was said in them. `texts.rs` has what a list of recordings says about that, and
//! `services.rs` the services that people have set for it. The tables are in `migrations/`. A file there never changes
//! once a database has it. A change is a new file, named after the time at which it was written.
//!
//! Three rules keep changes that meet each other apart:
//! - Whatever changes a room, or lets somebody into it, first locks the row of the room. Every later statement
//!   then sees what was changed before.
//! - Whatever makes a login, and whatever ends all logins of an account, first locks the row of the account, and
//!   then looks whether there is still a reason for the login.
//! - Whatever looks who has an address, to write that down, and whatever gives an address to an account, first locks the
//!   address (`lock_addresses`). Otherwise somebody who is invited while they register would never find the invitation.
//!
//! **Whoever needs several of these locks takes them in this order:** the room, all addresses at once and before the first
//! row is written, accounts in the order of their ids, links for registering, proofs. Recordings come after the room, and
//! transcripts after their recording.

mod accounts;
mod entry;
mod meetings;
mod recordings;
pub mod registering;
mod services;
mod texts;
pub mod transcripts;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::migrate::{Migrate, Migrator};
use sqlx::postgres::{PgPoolOptions, PgRow};
use sqlx::{PgConnection, PgPool, Row};

pub use accounts::{
    AccountRefusal, Device, Entered, ManagingRefusal, MovingRefusal, PasswordRefusal,
};
pub use entry::{AskRefusal, RequestState};
pub use meetings::{
    Arrival, Inviting, ListRefusal, MeetingRow, Member, NewRoom, Refusal, RemovalRefusal,
};
pub use recordings::{Recorded, Unfinished};
pub use services::{NotSaved, SavedService, Whose};
pub use texts::TextView;

use crate::accounts::address;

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
    /// Two spellings of one address, from before they were brought into one form. A mail would reach the same person.
    #[error(
        "nothing was changed: these accounts have the same mail address in two spellings, so change one of them with \
         the version of the server that you used before: {0}"
    )]
    SameAddress(String),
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
        // Before anything changes, because the server from before is needed to put this right.
        store.look_for_same_addresses().await?;
        // Also looks whether the database has tables that this program does not know.
        MIGRATIONS.run(&store.0).await.map_err(sqlx::Error::from)?;
        store.bring_addresses_into_form().await?;
        if let Some(claim) = claim {
            sqlx::Connection::close(claim).await?;
        }
        Ok(store)
    }

    async fn look_for_same_addresses(&self) -> Result<(), OpenError> {
        let is_there = sqlx::query_scalar("select to_regclass('accounts') is not null");
        if !is_there.fetch_one(&self.0).await? {
            return Ok(());
        }
        let emails: Vec<String> =
            sqlx::query_scalar("select email from accounts order by created_at, id")
                .fetch_all(&self.0)
                .await?;
        let mut same: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for email in &emails {
            same.entry(in_form(email)).or_default().push(email);
        }
        let twice = same.values().filter(|emails| emails.len() > 1);
        let twice: Vec<String> = twice.map(|emails| emails.join(" and ")).collect();
        if twice.is_empty() {
            return Ok(());
        }
        Err(OpenError::SameAddress(twice.join(", ")))
    }

    /// Accounts and invitations from before `accounts::address` knew that an address can be written in several ways. SQL
    /// alone cannot do this. Usually there is nothing to do, and nothing is written.
    async fn bring_addresses_into_form(&self) -> sqlx::Result<()> {
        let mut change = self.0.begin().await?;
        for (all, bring) in [
            (
                "select email from accounts",
                "update accounts set email = $2 where email = $1",
            ),
            (
                "select distinct email from invited where email is not null",
                "update invited set email = $2 where email = $1",
            ),
        ] {
            let emails: Vec<String> = sqlx::query_scalar(all).fetch_all(&mut *change).await?;
            for email in emails {
                let new = in_form(&email);
                if new != email {
                    let bring = sqlx::query(bring).bind(email).bind(new);
                    bring.execute(&mut *change).await?;
                }
            }
        }
        change.commit().await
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

    /// Removes the sessions, logins, links and proofs that have expired, requests that nobody waits for any more,
    /// whoever cannot come back, addresses that an account has given up so long ago that it does not get them back, and
    /// the marks of devices in which nobody has logged in for as long as a browser keeps its cookie, and what the services
    /// were sent on days that no limit asks for any more. A room is never removed, because its host expects to find it in
    /// the list.
    pub async fn remove_expired(&self) -> sqlx::Result<()> {
        for query in [
            "delete from sessions where expires_at <= now()",
            "delete from logins where expires_at <= now()",
            "delete from password_links where expires_at <= now()",
            "delete from registration_links where expires_at <= now() or uses >= max_uses",
            "delete from proofs where expires_at <= now()",
            "delete from former_addresses where left_at <= now() - interval '30 days'",
            "delete from known_browsers where last_used_at <= now() - interval '400 days'",
            "delete from entry_requests where asked_at <= now() - interval '2 hours'",
            // Not sooner: the role of a host who stays in the call comes from their row.
            "delete from participants where joined_at <= now() - interval '7 days'",
            "delete from service_use where day < (now() at time zone 'utc')::date - 90",
        ] {
            again(|| sqlx::query(query).execute(&self.0)).await?;
        }
        Ok(())
    }
}

/// What cannot be brought into the form stays, so that nobody from before is locked out.
fn in_form(email: &str) -> String {
    address(email).unwrap_or_else(|| email.to_owned())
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

/// The clients know what one looks like, see `InviteToken::from_link` and `RegistrationLinkToken::from_link`.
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
