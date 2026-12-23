//! What outlives the server program: rooms, invites, participants, sessions and recordings, in PostgreSQL.
//!
//! `meetings.rs` has everything about people, `recordings.rs` everything about recordings. The tables are in
//! `migrations/`. A file there never changes once a database has it. A change is a new file, named after the
//! time at which it was written.

mod meetings;
mod recordings;

use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgConnection, PgPool};

pub use meetings::{Invitation, Member, Room};
pub use recordings::Unfinished;

/// How long a request waits for a database that does not answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// Any number, but always the same.
const CLAIM: i64 = 0x61_69_6D_65_65_74;

#[derive(Clone)]
pub struct Store(PgPool);

impl Store {
    /// Connects and brings the tables up to date.
    pub async fn open(url: &str) -> sqlx::Result<Self> {
        let pool = PgPoolOptions::new()
            .acquire_timeout(PATIENCE)
            .connect(url)
            .await?;
        sqlx::migrate!().run(&pool).await?;
        Ok(Self(pool))
    }

    /// None if another server uses this database. Otherwise no other one can as long as the answer is kept
    /// and the database is not restarted.
    pub async fn claim(&self) -> sqlx::Result<Option<PgConnection>> {
        let mut connection = self.0.acquire().await?.detach();
        let claimed = sqlx::query_scalar("select pg_try_advisory_lock($1)")
            .bind(CLAIM)
            .fetch_one(&mut connection)
            .await?;
        Ok(if claimed { Some(connection) } else { None })
    }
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

fn new_token() -> String {
    random_hex::<32>()
}

/// The database has the enums of the contract under the names that they have in JSON.
pub fn to_text(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(name)) => name,
        other => unreachable!("not an enum without fields: {other:?}"),
    }
}

fn from_text<T: DeserializeOwned>(name: String) -> sqlx::Result<T> {
    serde_json::from_value(Value::String(name)).map_err(|error| sqlx::Error::Decode(error.into()))
}
