use std::time::Duration;

use clowdermeet_protocol::{
    Account, AccountId, DeviceMark, LoginEntry, LoginId, LoginKind, LoginToken, ManagedAccount,
    PasswordLinkInfo, PasswordLinkToken, Person, UnixMillis,
};
use sqlx::PgConnection;

use super::{Store, again, from_text, hash, is_taken, new_id, new_token, to_text};
use crate::accounts::{MAX_NAME_CHARS, name_key};

/// How many browsers and apps an account knows at most. Each of them has its own count of wrong passwords, and an open
/// browser can let in any number of apps without the password.
const MAX_KNOWN_DEVICES: i64 = 20;

/// Where somebody logs in.
#[derive(Clone, Debug)]
pub struct Device {
    pub kind: LoginKind,
    /// Fixed words that the server chose.
    pub label: String,
    /// The login that it has had so far. The new one takes its place, also for the calls that run under it.
    pub replaces: Option<LoginToken>,
    /// What the browser or the app has sent as its mark.
    pub browser: Option<DeviceMark>,
}

/// Somebody who has just logged in.
#[derive(Clone, Debug)]
pub struct Entered {
    pub account: Account,
    pub login: LoginToken,
    /// The mark that the browser or the app has from now on.
    pub browser: DeviceMark,
}

/// What it takes to check a password.
#[derive(Clone, Debug)]
pub struct PasswordCheck {
    pub account: AccountId,
    /// None if nobody can log in with a password.
    pub password_hash: Option<String>,
    /// Somebody has logged in to this account before in this browser or this app.
    pub is_known_device: bool,
}

/// Why a password was not changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordRefusal {
    /// The login that asks has ended meanwhile.
    LoginEnded,
    /// The password is not the one any more that was checked.
    OutOfDate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountRefusal {
    Unknown,
    /// Another account has this address, or a name that looks the same.
    Taken,
    Stopped,
}

type AccountRow = (String, String, String, bool);

fn account((id, email, display_name, is_admin): AccountRow) -> Account {
    Account {
        id: AccountId(id),
        email,
        display_name,
        is_admin,
    }
}

type ManagedRow = (String, String, String, bool, bool, bool);

fn managed(row: ManagedRow) -> ManagedAccount {
    let (id, email, display_name, is_admin, disabled, has_password) = row;
    ManagedAccount {
        id: AccountId(id),
        email,
        display_name,
        is_admin,
        disabled,
        has_password,
    }
}

/// Logins of one account come and go one after the other. Whatever makes one looks behind this lock whether
/// there is still a reason for it. Returns the hash of the password, and whether the account is stopped.
///
/// Not `for update`: every new row that points to the account would have to wait for that.
async fn lock_account(
    change: &mut PgConnection,
    account: &AccountId,
) -> sqlx::Result<Option<(Option<String>, bool)>> {
    sqlx::query_as("select password_hash, disabled from accounts where id = $1 for no key update")
        .bind(&account.0)
        .fetch_optional(change)
        .await
}

async fn account_of(
    connection: &mut PgConnection,
    login: &LoginToken,
) -> sqlx::Result<Option<AccountId>> {
    let id: Option<String> =
        sqlx::query_scalar("select account_id from working_logins where token_hash = $1")
            .bind(hash(&login.0))
            .fetch_optional(connection)
            .await?;
    Ok(id.map(AccountId))
}

/// Only behind `lock_account`.
async fn add_login(
    change: &mut PgConnection,
    id: &AccountId,
    device: &Device,
    ttl: Duration,
) -> sqlx::Result<Entered> {
    let token = new_token();
    let browser = remember_device(change, id, device.browser.as_ref()).await?;
    sqlx::query(
        "insert into logins (token_hash, id, account_id, kind, label, expires_at, mark)
         values ($1, $2, $3, $4, $5, now() + $6, $7)",
    )
    .bind(hash(&token))
    .bind(new_id())
    .bind(&id.0)
    .bind(to_text(&device.kind))
    .bind(&device.label)
    .bind(ttl)
    .bind(hash(&browser.0))
    .execute(&mut *change)
    .await?;
    // The one that the device says it has, and any that never arrived there because the answer got lost. No others with
    // its mark: a computer that was set up as a copy of another one has the same mark, and both are used.
    let old: Vec<Vec<u8>> = sqlx::query_scalar(
        "select token_hash from logins
         where token_hash <> $1
             and (token_hash = $2 or (mark = $3 and last_used_at = created_at))",
    )
    .bind(hash(&token))
    .bind(device.replaces.as_ref().map(|old| hash(&old.0)))
    .bind(hash(&browser.0))
    .fetch_all(&mut *change)
    .await?;
    if !old.is_empty() {
        for query in [
            "update participants set login = $1 where login = any($2)",
            "update entry_requests set login = $1 where login = any($2)",
        ] {
            sqlx::query(query)
                .bind(hash(&token))
                .bind(&old)
                .execute(&mut *change)
                .await?;
        }
        sqlx::query("delete from logins where token_hash = any($1)")
            .bind(&old)
            .execute(&mut *change)
            .await?;
    }
    let row =
        sqlx::query_as("select id, email, display_name, is_admin from accounts where id = $1")
            .bind(&id.0)
            .fetch_one(change)
            .await?;
    Ok(Entered {
        account: account(row),
        login: LoginToken(token),
        browser,
    })
}

/// A browser or an app keeps the mark that it has, so that several accounts can know it. The table is called after
/// the browsers, because they were there first. The apps are in it too. Behind `lock_account`.
async fn remember_device(
    change: &mut PgConnection,
    account: &AccountId,
    sent: Option<&DeviceMark>,
) -> sqlx::Result<DeviceMark> {
    let is_ours: bool =
        sqlx::query_scalar("select exists (select from known_browsers where token_hash = $1)")
            .bind(sent.map(|mark| hash(&mark.0)))
            .fetch_one(&mut *change)
            .await?;
    let mark = match sent {
        Some(mark) if is_ours => mark.clone(),
        _ => DeviceMark(new_token()),
    };
    // Not `now()`, which is when the transaction began. It may have waited for the account since.
    sqlx::query(
        "insert into known_browsers (token_hash, account_id, last_used_at)
         values ($1, $2, clock_timestamp())
         on conflict (token_hash, account_id) do update set last_used_at = excluded.last_used_at",
    )
    .bind(hash(&mark.0))
    .bind(&account.0)
    .execute(&mut *change)
    .await?;
    sqlx::query(
        "delete from known_browsers where account_id = $1 and token_hash not in (
             select token_hash from known_browsers where account_id = $1
             order by last_used_at desc, token_hash limit $2)",
    )
    .bind(&account.0)
    .bind(MAX_KNOWN_DEVICES)
    .execute(change)
    .await?;
    Ok(mark)
}

/// Whoever had the old password could have made many marks with it, to guess the new one with each of them.
async fn forget_devices(
    change: &mut PgConnection,
    account: &AccountId,
    keep: Option<&DeviceMark>,
) -> sqlx::Result<()> {
    sqlx::query(
        "delete from known_browsers where account_id = $1 and token_hash is distinct from $2",
    )
    .bind(&account.0)
    .bind(keep.map(|mark| hash(&mark.0)))
    .execute(change)
    .await?;
    Ok(())
}

async fn end_logins(
    change: &mut PgConnection,
    account: &AccountId,
    keep: Option<&LoginToken>,
) -> sqlx::Result<()> {
    sqlx::query("delete from logins where account_id = $1 and token_hash is distinct from $2")
        .bind(&account.0)
        .bind(keep.map(|login| hash(&login.0)))
        .execute(change)
        .await?;
    Ok(())
}

async fn end_password_link(change: &mut PgConnection, account: &AccountId) -> sqlx::Result<()> {
    sqlx::query("delete from password_links where account_id = $1")
        .bind(&account.0)
        .execute(change)
        .await?;
    Ok(())
}

/// Replaces the one that the account may have. Good for three days.
async fn add_password_link(
    change: &mut PgConnection,
    account: &AccountId,
) -> sqlx::Result<PasswordLinkToken> {
    let token = new_token();
    sqlx::query(
        "insert into password_links (account_id, token_hash, expires_at)
         values ($1, $2, now() + interval '3 days')
         on conflict (account_id) do update
         set token_hash = excluded.token_hash, expires_at = excluded.expires_at",
    )
    .bind(&account.0)
    .bind(hash(&token))
    .execute(change)
    .await?;
    Ok(PasswordLinkToken(token))
}

/// Shuts everybody out of the account. From then on the link is the only way in, or somebody else who is in it
/// could replace the link before it is used. Behind `lock_account`.
async fn leave_only_a_link(
    change: &mut PgConnection,
    account: &AccountId,
) -> sqlx::Result<PasswordLinkToken> {
    sqlx::query("update accounts set password_hash = null where id = $1")
        .bind(&account.0)
        .execute(&mut *change)
        .await?;
    end_logins(change, account, None).await?;
    forget_devices(change, account, None).await?;
    add_password_link(change, account).await
}

fn taken<T>(result: sqlx::Result<T>) -> sqlx::Result<Result<T, AccountRefusal>> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(error) if is_taken(&error) => Ok(Err(AccountRefusal::Taken)),
        Err(error) => Err(error),
    }
}

/// Logging in, and what somebody can do with their own account.
impl Store {
    pub async fn has_accounts(&self) -> sqlx::Result<bool> {
        sqlx::query_scalar("select exists (select from accounts)")
            .fetch_one(&self.0)
            .await
    }

    /// The account of a login that works, and where that login was made. Notes that it is used, the first time and
    /// then at most every 5 minutes.
    pub async fn account(&self, login: &LoginToken) -> sqlx::Result<Option<(Account, LoginKind)>> {
        let row: Option<(String, String, String, bool, String, bool)> = sqlx::query_as(
            "select accounts.id, email, display_name, is_admin, kind,
                 last_used_at = logins.created_at or last_used_at < now() - interval '5 minutes'
             from working_logins
             join logins using (token_hash)
             join accounts on accounts.id = working_logins.account_id
             where token_hash = $1",
        )
        .bind(hash(&login.0))
        .fetch_optional(&self.0)
        .await?;
        let Some((id, email, display_name, is_admin, kind, is_old_news)) = row else {
            return Ok(None);
        };
        if is_old_news {
            sqlx::query("update logins set last_used_at = now() where token_hash = $1")
                .bind(hash(&login.0))
                .execute(&self.0)
                .await?;
        }
        let account = account((id, email, display_name, is_admin));
        Ok(Some((account, from_text(kind)?)))
    }

    /// Somebody comes into a call with this login, so it lasts for another 12 hours at least. But 31 days
    /// after logging in it ends in any case.
    pub async fn extend_login(&self, login: &LoginToken) -> sqlx::Result<()> {
        sqlx::query(
            "update logins
             set expires_at = least(
                     greatest(expires_at, now() + interval '12 hours'),
                     created_at + interval '31 days'),
                 last_used_at = case
                     when last_used_at = created_at or last_used_at < now() - interval '5 minutes'
                     then now()
                     else last_used_at end
             where token_hash = $1 and expires_at > now()",
        )
        .bind(hash(&login.0))
        .execute(&self.0)
        .await?;
        Ok(())
    }

    /// None if there is no account with this address.
    pub async fn password_check(
        &self,
        email: &str,
        mark: Option<&DeviceMark>,
    ) -> sqlx::Result<Option<PasswordCheck>> {
        let row: Option<(String, Option<String>, bool)> = sqlx::query_as(
            "select id, case when not disabled then password_hash end,
                 exists (select from known_browsers where token_hash = $2 and account_id = id)
             from accounts where email = $1",
        )
        .bind(email)
        .bind(mark.map(|mark| hash(&mark.0)))
        .fetch_optional(&self.0)
        .await?;
        Ok(
            row.map(|(id, password_hash, is_known_device)| PasswordCheck {
                account: AccountId(id),
                password_hash,
                is_known_device,
            }),
        )
    }

    /// After the password was found right. `verified` is the hash that it was compared with. None if that is
    /// no longer the one of the account, or if the account was stopped meanwhile.
    pub async fn log_in(
        &self,
        account: &AccountId,
        verified: &str,
        device: &Device,
        ttl: Duration,
    ) -> sqlx::Result<Option<Entered>> {
        again(async || {
            let mut change = self.0.begin().await?;
            match lock_account(&mut change, account).await? {
                Some((Some(now), false)) if now == verified => {}
                _ => return Ok(None),
            }
            let entered = add_login(&mut change, account, device, ttl).await?;
            change.commit().await?;
            Ok(Some(entered))
        })
        .await
    }

    /// A login of the desktop app's own. None if the one in the browser that has approved it no longer works.
    pub async fn log_in_app(
        &self,
        approved_by: &LoginToken,
        device: &Device,
        ttl: Duration,
    ) -> sqlx::Result<Option<Entered>> {
        again(async || {
            let mut change = self.0.begin().await?;
            let Some(account) = account_of(&mut change, approved_by).await? else {
                return Ok(None);
            };
            lock_account(&mut change, &account).await?;
            if account_of(&mut change, approved_by).await? != Some(account.clone()) {
                return Ok(None);
            }
            let entered = add_login(&mut change, &account, device, ttl).await?;
            change.commit().await?;
            Ok(Some(entered))
        })
        .await
    }

    /// Whoever takes part under this login becomes a guest.
    pub async fn log_out(&self, login: &LoginToken) -> sqlx::Result<()> {
        again(|| {
            sqlx::query("delete from logins where token_hash = $1")
                .bind(hash(&login.0))
                .execute(&self.0)
        })
        .await?;
        Ok(())
    }

    /// The last used first.
    pub async fn logins(
        &self,
        account: &AccountId,
        current: &LoginToken,
    ) -> sqlx::Result<Vec<LoginEntry>> {
        let rows: Vec<(String, String, String, i64, i64, bool)> = sqlx::query_as(
            "select id, kind, label, (extract(epoch from created_at) * 1000)::bigint,
                 (extract(epoch from last_used_at) * 1000)::bigint, token_hash = $2
             from logins where account_id = $1 and expires_at > now()
             order by last_used_at desc, created_at desc, id",
        )
        .bind(&account.0)
        .bind(hash(&current.0))
        .fetch_all(&self.0)
        .await?;
        rows.into_iter()
            .map(|(id, kind, label, created_at, last_used_at, current)| {
                Ok(LoginEntry {
                    id: LoginId(id),
                    kind: from_text(kind)?,
                    label,
                    created_at: UnixMillis(created_at as u64),
                    last_used_at: UnixMillis(last_used_at as u64),
                    current,
                })
            })
            .collect()
    }

    /// False if the account has no such login.
    pub async fn end_login(&self, account: &AccountId, login: &LoginId) -> sqlx::Result<bool> {
        let ended = again(|| {
            sqlx::query("delete from logins where account_id = $1 and id = $2")
                .bind(&account.0)
                .bind(&login.0)
                .execute(&self.0)
        })
        .await?;
        Ok(ended.rows_affected() > 0)
    }

    pub async fn end_other_logins(
        &self,
        account: &AccountId,
        keep: &LoginToken,
    ) -> sqlx::Result<()> {
        again(async || {
            let mut change = self.0.begin().await?;
            lock_account(&mut change, account).await?;
            end_logins(&mut change, account, Some(keep)).await?;
            change.commit().await
        })
        .await
    }

    pub async fn set_own_name(
        &self,
        account: &AccountId,
        display_name: &str,
    ) -> sqlx::Result<Result<(), AccountRefusal>> {
        let changed =
            sqlx::query("update accounts set display_name = $2, name_key = $3 where id = $1")
                .bind(&account.0)
                .bind(display_name)
                .bind(name_key(display_name))
                .execute(&self.0)
                .await;
        Ok(taken(changed)?.map(|_| ()))
    }

    /// `verified` is the hash with which the present password was compared. All other logins end, and so does a
    /// link that sets the password. The one that asks gets a new secret. No other device is known any more.
    pub async fn change_password(
        &self,
        login: &LoginToken,
        verified: &str,
        password_hash: &str,
        device: &Device,
        ttl: Duration,
    ) -> sqlx::Result<Result<Entered, PasswordRefusal>> {
        again(async || {
            let mut change = self.0.begin().await?;
            let Some(account) = account_of(&mut change, login).await? else {
                return Ok(Err(PasswordRefusal::LoginEnded));
            };
            let locked = lock_account(&mut change, &account).await?;
            if account_of(&mut change, login).await? != Some(account.clone()) {
                return Ok(Err(PasswordRefusal::LoginEnded));
            }
            if locked.is_none_or(|(now, _)| now.as_deref() != Some(verified)) {
                return Ok(Err(PasswordRefusal::OutOfDate));
            }
            let entered = set_password(&mut change, &account, password_hash, device, ttl).await?;
            end_password_link(&mut change, &account).await?;
            change.commit().await?;
            Ok(Ok(entered))
        })
        .await
    }
}

/// Sets the password, logs the device in, ends all other logins of the account and forgets all other devices. Behind
/// `lock_account`.
async fn set_password(
    change: &mut PgConnection,
    account: &AccountId,
    password_hash: &str,
    device: &Device,
    ttl: Duration,
) -> sqlx::Result<Entered> {
    sqlx::query("update accounts set password_hash = $2 where id = $1")
        .bind(&account.0)
        .bind(password_hash)
        .execute(&mut *change)
        .await?;
    let entered = add_login(change, account, device, ttl).await?;
    end_logins(change, account, Some(&entered.login)).await?;
    forget_devices(change, account, Some(&entered.browser)).await?;
    Ok(entered)
}

/// Links that set a password, and what the administrator does.
impl Store {
    /// None if the link does not work any more.
    pub async fn password_link(
        &self,
        token: &PasswordLinkToken,
    ) -> sqlx::Result<Option<PasswordLinkInfo>> {
        let row: Option<(String, String)> = sqlx::query_as(
            "select email, display_name
             from password_links join accounts on accounts.id = account_id
             where token_hash = $1 and expires_at > now() and not disabled",
        )
        .bind(hash(&token.0))
        .fetch_optional(&self.0)
        .await?;
        Ok(row.map(|(email, display_name)| PasswordLinkInfo {
            email,
            display_name,
        }))
    }

    /// Sets the password, once, and logs the browser in. All other logins of the account end, and no other device is
    /// known any more. None if the link does not work any more.
    pub async fn use_password_link(
        &self,
        token: &PasswordLinkToken,
        password_hash: &str,
        device: &Device,
        ttl: Duration,
    ) -> sqlx::Result<Option<Entered>> {
        again(async || {
            let mut change = self.0.begin().await?;
            let account: Option<String> =
                sqlx::query_scalar("select account_id from password_links where token_hash = $1")
                    .bind(hash(&token.0))
                    .fetch_optional(&mut *change)
                    .await?;
            let Some(account) = account.map(AccountId) else {
                return Ok(None);
            };
            let locked = lock_account(&mut change, &account).await?;
            if locked.is_none_or(|(_, is_stopped)| is_stopped) {
                return Ok(None);
            }
            let used = sqlx::query(
                "delete from password_links where token_hash = $1 and expires_at > now()",
            )
            .bind(hash(&token.0))
            .execute(&mut *change)
            .await?;
            if used.rows_affected() == 0 {
                return Ok(None);
            }
            let entered = set_password(&mut change, &account, password_hash, device, ttl).await?;
            change.commit().await?;
            Ok(Some(entered))
        })
        .await
    }

    /// The first one first.
    pub async fn accounts(&self) -> sqlx::Result<Vec<ManagedAccount>> {
        let rows: Vec<ManagedRow> = sqlx::query_as(
            "select id, email, display_name, is_admin, disabled, password_hash is not null
             from accounts order by created_at, id",
        )
        .fetch_all(&self.0)
        .await?;
        Ok(rows.into_iter().map(managed).collect())
    }

    pub async fn create_account(
        &self,
        email: &str,
        display_name: &str,
    ) -> sqlx::Result<Result<(ManagedAccount, PasswordLinkToken), AccountRefusal>> {
        let mut change = self.0.begin().await?;
        let added = sqlx::query_as(
            "insert into accounts (id, email, display_name, name_key) values ($1, $2, $3, $4)
             returning id, email, display_name, is_admin, disabled, password_hash is not null",
        )
        .bind(new_id())
        .bind(email)
        .bind(display_name)
        .bind(name_key(display_name))
        .fetch_one(&mut *change)
        .await;
        let account = match taken(added)? {
            Ok(row) => managed(row),
            Err(refusal) => return Ok(Err(refusal)),
        };
        let link = add_password_link(&mut change, &account.id).await?;
        change.commit().await?;
        Ok(Ok((account, link)))
    }

    /// Stopping an account ends its logins and its link for setting a password. Neither works when it is
    /// resumed.
    pub async fn update_account(
        &self,
        account: &AccountId,
        email: &str,
        display_name: &str,
        disabled: bool,
    ) -> sqlx::Result<Result<ManagedAccount, AccountRefusal>> {
        again(async || {
            let mut change = self.0.begin().await?;
            if lock_account(&mut change, account).await?.is_none() {
                return Ok(Err(AccountRefusal::Unknown));
            }
            let updated = sqlx::query_as(
                "update accounts set email = $2, display_name = $3, name_key = $4, disabled = $5
                 where id = $1
                 returning id, email, display_name, is_admin, disabled, password_hash is not null",
            )
            .bind(&account.0)
            .bind(email)
            .bind(display_name)
            .bind(name_key(display_name))
            .bind(disabled)
            .fetch_one(&mut *change)
            .await;
            let updated = match taken(updated)? {
                Ok(row) => managed(row),
                Err(refusal) => return Ok(Err(refusal)),
            };
            if disabled {
                end_logins(&mut change, account, None).await?;
                end_password_link(&mut change, account).await?;
            }
            change.commit().await?;
            Ok(Ok(updated))
        })
        .await
    }

    /// Ends the link before it, the password and all logins of the account. It knows no device any more.
    pub async fn make_password_link(
        &self,
        account: &AccountId,
    ) -> sqlx::Result<Result<PasswordLinkToken, AccountRefusal>> {
        again(async || {
            let mut change = self.0.begin().await?;
            // None is left over from before if the account is being stopped at this moment.
            match lock_account(&mut change, account).await? {
                None => return Ok(Err(AccountRefusal::Unknown)),
                Some((_, true)) => return Ok(Err(AccountRefusal::Stopped)),
                Some((_, false)) => {}
            }
            let link = leave_only_a_link(&mut change, account).await?;
            change.commit().await?;
            Ok(Ok(link))
        })
        .await
    }

    /// Everybody whom `asking` can invite.
    pub async fn people(&self, asking: &AccountId) -> sqlx::Result<Vec<Person>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "select id, display_name from accounts where not disabled and id <> $1
             order by display_name, id",
        )
        .bind(&asking.0)
        .fetch_all(&self.0)
        .await?;
        let person = |(id, display_name)| Person {
            id: AccountId(id),
            display_name,
        };
        Ok(rows.into_iter().map(person).collect())
    }

    /// The way in for the first administrator, and for one who has lost theirs. From then on the link is the
    /// only way into the account. Rooms from before there were accounts go to it. `name` is for an account that is
    /// new.
    pub async fn admin_link(&self, email: &str, name: &str) -> sqlx::Result<PasswordLinkToken> {
        again(|| self.try_to_make_admin_link(email, name)).await
    }

    async fn try_to_make_admin_link(
        &self,
        email: &str,
        name: &str,
    ) -> sqlx::Result<PasswordLinkToken> {
        let mut change = self.0.begin().await?;
        let mut tried = 0;
        let account = loop {
            let id: Option<String> =
                sqlx::query_scalar("select id from accounts where email = $1 for no key update")
                    .bind(email)
                    .fetch_optional(&mut *change)
                    .await?;
            if let Some(id) = id {
                break AccountId(id);
            }
            tried += 1;
            let number = if tried == 1 {
                String::new()
            } else {
                format!(" {tried}")
            };
            let short: String = name.chars().take(MAX_NAME_CHARS - number.len()).collect();
            let name = short + &number;
            // Somebody else may have the name.
            sqlx::query(
                "insert into accounts (id, email, display_name, name_key) values ($1, $2, $3, $4)
                 on conflict do nothing",
            )
            .bind(new_id())
            .bind(email)
            .bind(&name)
            .bind(name_key(&name))
            .execute(&mut *change)
            .await?;
        };
        sqlx::query("update accounts set is_admin = true, disabled = false where id = $1")
            .bind(&account.0)
            .execute(&mut *change)
            .await?;
        sqlx::query("update rooms set owner_id = $1 where owner_id is null")
            .bind(&account.0)
            .execute(&mut *change)
            .await?;
        let link = leave_only_a_link(&mut change, &account).await?;
        change.commit().await?;
        Ok(link)
    }
}
