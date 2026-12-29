//! The services that people have set on a page. The keys in here are sealed, see `transcripts::keeping`.

use clowdermeet_protocol::{AccountId, LoginToken, RoomId};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row as _};

use super::accounts::{is_administrator, lock_account};
use super::{Store, again};
use crate::transcripts::Kind;

/// A setting as the database has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedService {
    /// None: the whole server.
    pub owner: Option<AccountId>,
    pub kind: Kind,
    pub service: String,
    pub resource: Option<String>,
    /// None: the usual one.
    pub model: Option<String>,
    /// Only for the whole server.
    pub per_day: Option<u64>,
    pub sealed: Vec<u8>,
}

/// Whose settings are wanted. Those for the whole server come along with each of them.
#[derive(Clone, Copy, Debug)]
pub enum Whose<'a> {
    Server,
    Account(&'a AccountId),
    HostOf(&'a RoomId),
    /// Of every account.
    Everybody,
}

/// Whoever wants to save or remove something may not do that any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAllowed;

/// Why something was not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSaved {
    NotAllowed,
    /// The key was to stay, and it is another one by now or gone.
    Overtaken,
}

impl Store {
    pub async fn saved_services(&self, whose: Whose<'_>) -> sqlx::Result<Vec<SavedService>> {
        let (account, room, all) = match whose {
            Whose::Server => (None, None, false),
            Whose::Account(account) => (Some(&*account.0), None, false),
            Whose::HostOf(room) => (None, Some(&*room.0), false),
            Whose::Everybody => (None, None, true),
        };
        let rows = sqlx::query(
            "select account_id, kind, service, resource, model, per_day, sealed
             from service_settings
             where $3 or account_id is null or account_id = $1
                 or account_id = (select owner_id from rooms where id = $2)",
        );
        let rows = rows.bind(account).bind(room).bind(all);
        rows.fetch_all(&self.0).await?.iter().map(saved).collect()
    }

    /// Puts it in place of what was there. For the whole server `asked_by` has to be the login of an administrator, and
    /// for an account one of its own. `kept` is there if nobody has typed a key: the one out of which the new one was
    /// sealed. Without looking at it again, a key that somebody else removes at the same moment would come back.
    pub async fn save_service(
        &self,
        asked_by: &LoginToken,
        new: &SavedService,
        kept: Option<&[u8]>,
    ) -> sqlx::Result<Result<(), NotSaved>> {
        again(async || {
            let mut change = self.0.begin().await?;
            if !may_change(&mut change, asked_by, new.owner.as_ref()).await? {
                return Ok(Err(NotSaved::NotAllowed));
            }
            if let Some(kept) = kept {
                let is_there: Option<i32> = sqlx::query_scalar(
                    "select 1 from service_settings
                     where account_id is not distinct from $1 and kind = $2 and sealed = $3 for update",
                )
                .bind(new.owner.as_ref().map(|account| &account.0))
                .bind(new.kind.id())
                .bind(kept)
                .fetch_optional(&mut *change)
                .await?;
                if is_there.is_none() {
                    return Ok(Err(NotSaved::Overtaken));
                }
            }
            sqlx::query(
                "insert into service_settings (account_id, kind, service, resource, model, per_day, sealed)
                 values ($1, $2, $3, $4, $5, $6, $7)
                 on conflict (account_id, kind) do update
                 set service = excluded.service, resource = excluded.resource, model = excluded.model,
                     per_day = excluded.per_day, sealed = excluded.sealed, saved_at = now()",
            )
            .bind(new.owner.as_ref().map(|account| &account.0))
            .bind(new.kind.id())
            .bind(&new.service)
            .bind(&new.resource)
            .bind(&new.model)
            .bind(new.per_day.map(|number| number as i64))
            .bind(&new.sealed)
            .execute(&mut *change)
            .await?;
            change.commit().await?;
            Ok(Ok(()))
        })
        .await
    }

    /// Returns the service that was set, or None if there was nothing.
    pub async fn remove_service(
        &self,
        asked_by: &LoginToken,
        owner: Option<&AccountId>,
        kind: Kind,
    ) -> sqlx::Result<Result<Option<String>, NotAllowed>> {
        again(async || {
            let mut change = self.0.begin().await?;
            if !may_change(&mut change, asked_by, owner).await? {
                return Ok(Err(NotAllowed));
            }
            let removed = sqlx::query_scalar(
                "delete from service_settings
                 where account_id is not distinct from $1 and kind = $2 returning service",
            )
            .bind(owner.map(|account| &account.0))
            .bind(kind.id())
            .fetch_optional(&mut *change)
            .await?;
            change.commit().await?;
            Ok(Ok(removed))
        })
        .await
    }
}

fn saved(row: &PgRow) -> sqlx::Result<SavedService> {
    let owner: Option<String> = row.try_get("account_id")?;
    let kind: &str = row.try_get("kind")?;
    let per_day: Option<i64> = row.try_get("per_day")?;
    Ok(SavedService {
        owner: owner.map(AccountId),
        // The table takes no other word.
        kind: match kind {
            "speech" => Kind::Speech,
            _ => Kind::Summary,
        },
        service: row.try_get("service")?,
        resource: row.try_get("resource")?,
        model: row.try_get("model")?,
        per_day: per_day.map(|number| number as u64),
        sealed: row.try_get("sealed")?,
    })
}

/// Whether this login still works, and for what is to be changed. Behind the lock of the account: one that is stopped at
/// the same moment would leave a key behind otherwise, or an administrator who is none any more a setting for everybody.
async fn may_change(
    change: &mut PgConnection,
    login: &LoginToken,
    owner: Option<&AccountId>,
) -> sqlx::Result<bool> {
    let who: Option<String> =
        sqlx::query_scalar("select account_id from working_logins where token_hash = $1")
            .bind(super::hash(&login.0))
            .fetch_optional(&mut *change)
            .await?;
    let Some(who) = who.map(AccountId) else {
        return Ok(false);
    };
    lock_account(change, &who).await?;
    if owner.is_none() {
        return is_administrator(change, login).await;
    }
    let still_works: bool = sqlx::query_scalar(
        "select exists (select from working_logins where token_hash = $1 and account_id = $2)",
    )
    .bind(super::hash(&login.0))
    .bind(&who.0)
    .fetch_one(change)
    .await?;
    Ok(still_works && owner == Some(&who))
}

/// All that this account has saved. Behind its lock, when it is stopped.
pub(super) async fn forget_services(
    change: &mut PgConnection,
    account: &AccountId,
) -> sqlx::Result<()> {
    sqlx::query("delete from service_settings where account_id = $1")
        .bind(&account.0)
        .execute(change)
        .await?;
    Ok(())
}
