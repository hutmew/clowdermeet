//! Proofs of an address, who may register, and the links with which people do.
//!
//! The order of the locks is in `mod.rs`. The address comes first here, with `lock_addresses`, then the account, then the
//! link, then the proof. In any other order two of these run into each other, and PostgreSQL ends one of them.
//!
//! - A proof is found by the hash of its token **and** by its purpose, in every statement.
//! - A try at a code is a statement of its own, before the code is compared. So it stays, whatever comes after it.
//! - A proof is used up by one `delete` that has all its conditions, and a link is counted by one `update` that has all
//!   of them. If no row was changed it did not work, and the transaction is given up.
//! - Whoever makes an account, or gives one another address, calls `bind_invitations` in the same transaction.

use std::time::Duration;

use clowdermeet_protocol::{
    Account, AccountId, LoginToken, MAX_REGISTRATION_LINKS, MailCode, Person, ProofToken,
    RegistrationLinkEntry, RegistrationLinkId, RegistrationLinkToken, UnixMillis, WhoMayRegister,
};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use super::accounts::{
    Device, Entered, account_with_id, is_administrator, lock_account, set_password,
};
use super::meetings::{bind_invitations, lock_addresses};
use super::{Store, again, from_text, hash, new_id, new_token, to_text};
use crate::mail::texts::Letter;

/// How often somebody can try to hit one code.
const MAX_TRIES: i32 = 5;

/// What a proof can be used for, and for nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// An account of one's own.
    Register,
    /// A new password.
    Reset,
    /// Another address for an account, or that its own is proven.
    Change,
}

/// What somebody begins to prove an address for.
#[derive(Clone, Copy, Debug)]
pub enum Wanted<'a> {
    /// An account of their own, with this link or without one.
    Account(Option<&'a RegistrationLinkId>),
    Password,
    /// The address, for this account. Whoever asks has typed its password.
    Address(&'a AccountId),
    /// That the address which this account has is theirs. No password was asked for that.
    OwnAddress(&'a AccountId),
}

/// A proof that is not over.
#[derive(Clone, Debug)]
pub struct Proof {
    pub purpose: Purpose,
    pub email: String,
    /// The one that wants the address, or the one that had it when a new password was asked for.
    pub account: Option<AccountId>,
    /// The one with which somebody registers. None if it does not work any more.
    pub link: Option<WorkingLink>,
    pub needs_code: bool,
    pub is_proven: bool,
    /// It began with `Wanted::OwnAddress`.
    pub only_own_address: bool,
}

/// A link with which somebody can register now.
#[derive(Clone, Debug)]
pub struct WorkingLink {
    pub id: RegistrationLinkId,
    pub max_uses: u32,
}

/// Of a proof and its link.
type ProofRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<i32>,
    bool,
    bool,
    bool,
);

/// A proof has a new code.
#[derive(Clone, Debug)]
pub struct AnotherMail {
    pub email: String,
    /// None if there is nobody to write to.
    pub letter: Option<Letter>,
    /// How long the code is good.
    pub good_for: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeRefusal {
    /// There is no such proof, or it is over, or it needs no code.
    Unknown,
    Wrong,
    /// Too many wrong ones.
    Over,
}

/// Why somebody cannot register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterRefusal {
    /// The proof is over, or it was none for this.
    Unknown,
    /// Nobody can, not even with a link.
    Closed,
    LinkNeeded,
    /// Only addresses of some domains can do without a link.
    AddressNotAllowed,
    AddressTaken,
}

/// Why an account does not get an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressRefusal {
    /// The proof is over, or it was none for this.
    Unknown,
    Taken,
}

/// Why there is no new link for registering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkRefusal {
    /// Whoever asks is no administrator any more, or their login has ended.
    NoAdministrator,
    TooMany,
}

/// An account has a new address, or its own one is proven now.
#[derive(Clone, Debug)]
pub struct Changed {
    pub account: Account,
    /// The address that it had before, if that was another one.
    pub before: Option<String>,
}

/// Somebody who may set a new password.
#[derive(Clone, Debug)]
pub struct Resetting {
    pub email: String,
    pub display_name: String,
}

/// Who may register.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registering {
    pub who: WhoMayRegister,
    /// In the form of `accounts::address`.
    pub domains: Vec<String>,
}

impl Registering {
    /// Whether this address can do without a link. `has_code`: a mail has proven it, or will. Without that anybody could
    /// type an address of the right domain, so then everybody needs a link.
    fn without_link(&self, email: &str, has_code: bool) -> Result<(), RegisterRefusal> {
        match self.who {
            WhoMayRegister::Nobody => Err(RegisterRefusal::Closed),
            WhoMayRegister::Anybody if has_code => Ok(()),
            WhoMayRegister::Domains if has_code => {
                let domain = email.split_once('@').map(|(_, domain)| domain);
                match self.domains.iter().any(|known| Some(&**known) == domain) {
                    true => Ok(()),
                    false => Err(RegisterRefusal::AddressNotAllowed),
                }
            }
            WhoMayRegister::Link | WhoMayRegister::Domains | WhoMayRegister::Anybody => {
                Err(RegisterRefusal::LinkNeeded)
            }
        }
    }

    /// The link that somebody with this address uses up by registering, out of the one that they have. None if they
    /// can do without.
    pub fn uses_up<T>(
        &self,
        email: &str,
        has_code: bool,
        link: Option<T>,
    ) -> Result<Option<T>, RegisterRefusal> {
        match (self.without_link(email, has_code), link) {
            (Ok(()), _) => Ok(None),
            (Err(RegisterRefusal::Closed), _) => Err(RegisterRefusal::Closed),
            (Err(_), Some(link)) => Ok(Some(link)),
            (Err(refusal), None) => Err(refusal),
        }
    }
}

/// Digits from the random source of the system, also with zeros in front.
fn new_code() -> MailCode {
    MailCode(format!("{:08}", rand::random_range(0..100_000_000_u32)))
}

/// The codes are so few that somebody who reads the database could try them all, if the token were not in front.
fn hash_of_code(token: &ProofToken, code: &str) -> [u8; 32] {
    hash(&format!("{}:{code}", token.0))
}

fn code_in(letter: &Letter) -> Option<&MailCode> {
    match letter {
        Letter::RegisterCode(code) | Letter::ResetCode(code) | Letter::NewEmailCode(code) => {
            Some(code)
        }
        _ => None,
    }
}

/// What the mail for this address says, and the account that the proof is about. Nobody but the mail tells the
/// difference, so this does the same for every address. `asks` is the account that wants the address.
async fn reply(
    change: &mut PgConnection,
    purpose: Purpose,
    asks: Option<AccountId>,
    email: &str,
) -> sqlx::Result<(Option<AccountId>, Option<Letter>)> {
    let found: Option<(String, bool, bool)> = sqlx::query_as(
        "select id, disabled, email_proven_at is not null from accounts where email = $1",
    )
    .bind(email)
    .fetch_optional(change)
    .await?;
    let has_it = found.map(|(id, is_stopped, is_proven)| (AccountId(id), is_stopped, is_proven));
    let code = new_code();
    Ok(match purpose {
        Purpose::Register => match has_it {
            None => (None, Some(Letter::RegisterCode(code))),
            Some(_) => (None, Some(Letter::AccountExists)),
        },
        Purpose::Reset => match has_it {
            None => (None, None),
            Some((id, true, _)) => (Some(id), Some(Letter::AccountStopped)),
            Some((id, false, false)) => (Some(id), Some(Letter::NotByMail)),
            Some((id, false, true)) => (Some(id), Some(Letter::ResetCode(code))),
        },
        Purpose::Change => match has_it {
            Some((id, ..)) if Some(&id) != asks.as_ref() => (asks, Some(Letter::AccountExists)),
            _ => (asks, Some(Letter::NewEmailCode(code))),
        },
    })
}

fn working_link((id, max_uses): (String, i32)) -> WorkingLink {
    WorkingLink {
        id: RegistrationLinkId(id),
        max_uses: max_uses as u32,
    }
}

/// Without a code in the mail nothing can hit this.
fn hash_for(token: &ProofToken, letter: Option<&Letter>) -> [u8; 32] {
    match letter.and_then(code_in) {
        Some(code) => hash_of_code(token, &code.0),
        None => rand::random(),
    }
}

/// Ends every proof of this account, so that none does anything for it any more. Behind `lock_account`.
pub(super) async fn end_proofs(change: &mut PgConnection, account: &AccountId) -> sqlx::Result<()> {
    sqlx::query("delete from proofs where account_id = $1 and purpose <> 'reset'")
        .bind(&account.0)
        .execute(&mut *change)
        .await?;
    end_resets(change, account).await
}

/// The same for those with which somebody would set a new password. Whoever logs in needs none any more, and whoever
/// logs out must not leave one behind for the next person at that computer. Behind `lock_account`.
///
/// They stay, as proofs of an address without an account: anybody can begin one, and whoever did would see from a proof
/// that is gone that there is an account, and when something has happened to it.
pub(super) async fn end_resets(change: &mut PgConnection, account: &AccountId) -> sqlx::Result<()> {
    // Nobody knows a code for this.
    let no_code: [u8; 32] = rand::random();
    sqlx::query(
        "update proofs set account_id = null, proven_at = null, code_hash = $2
         where account_id = $1 and purpose = 'reset'",
    )
    .bind(&account.0)
    .bind(no_code)
    .execute(change)
    .await?;
    Ok(())
}

/// Deletes the links for registering that this account has made, so that they never work again. Behind
/// `lock_account`.
pub(super) async fn end_registration_links(
    change: &mut PgConnection,
    account: &AccountId,
) -> sqlx::Result<()> {
    sqlx::query("delete from registration_links where made_by = $1")
        .bind(&account.0)
        .execute(change)
        .await?;
    Ok(())
}

/// Whether an account has this address, other than `but`. Behind `lock_addresses` it stays like that.
pub(super) async fn is_taken(
    connection: &mut PgConnection,
    email: &str,
    but: Option<&AccountId>,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "select exists (select from accounts where email = $1 and id is distinct from $2)",
    )
    .bind(email)
    .bind(but.map(|account| &account.0))
    .fetch_one(connection)
    .await
}

/// Gives the account another address. The one that it has stays with it for 30 days as a former one. Behind
/// `lock_addresses` for both, and `lock_account`.
pub(super) async fn give_address(
    change: &mut PgConnection,
    account: &AccountId,
    email: &str,
    is_proven: bool,
) -> sqlx::Result<()> {
    sqlx::query(
        "insert into former_addresses (account_id, email, proven_at)
         select id, email, email_proven_at from accounts where id = $1",
    )
    .bind(&account.0)
    .execute(&mut *change)
    .await?;
    sqlx::query(
        "update accounts set email = $2, email_proven_at = case when $3 then now() end
         where id = $1",
    )
    .bind(&account.0)
    .bind(email)
    .bind(is_proven)
    .execute(&mut *change)
    .await?;
    bind_invitations(change, email, account, is_proven).await
}

async fn registering(connection: &mut PgConnection) -> sqlx::Result<Registering> {
    let (who, domains): (String, Vec<String>) =
        sqlx::query_as("select registering, domains from server_settings")
            .fetch_one(connection)
            .await?;
    let who = from_text(who)?;
    Ok(Registering { who, domains })
}

/// What a proof for registering is good for: address, link, and whether a code has proven the address. None if it is
/// over or not proven.
async fn registration(
    connection: &mut PgConnection,
    token: &ProofToken,
) -> sqlx::Result<Option<(String, Option<String>, bool)>> {
    sqlx::query_as(
        "select email, link_id, needs_code from proofs
         where token_hash = $1 and purpose = 'register' and expires_at > now()
             and (proven_at is not null or not needs_code)",
    )
    .bind(hash(&token.0))
    .fetch_optional(connection)
    .await
}

/// Proofs of an address.
impl Store {
    /// The same work for every address. `needs_code`: this server sends mail. The letter goes to the address, and is None
    /// if there is nothing to send.
    pub async fn begin_proof(
        &self,
        wanted: Wanted<'_>,
        email: &str,
        needs_code: bool,
    ) -> sqlx::Result<(ProofToken, Option<Letter>)> {
        let (purpose, link, asks) = match wanted {
            Wanted::Account(link) => (Purpose::Register, link, None),
            Wanted::Password => (Purpose::Reset, None, None),
            Wanted::Address(account) | Wanted::OwnAddress(account) => {
                (Purpose::Change, None, Some(account))
            }
        };
        let token = ProofToken(new_token());
        let letter = again(async || {
            let mut change = self.0.begin().await?;
            let (account, letter) = reply(&mut change, purpose, asks.cloned(), email).await?;
            let letter = letter.filter(|_| needs_code);
            // A link that is taken back at this moment is not there any more.
            sqlx::query(
                "insert into proofs
                     (token_hash, purpose, email, account_id, link_id, needs_code, code_hash,
                      only_own_address, expires_at)
                 values ($1, $2, $3, $4, (select id from registration_links where id = $5), $6, $7,
                     $8, now() + interval '30 minutes')",
            )
            .bind(hash(&token.0))
            .bind(to_text(&purpose))
            .bind(email)
            .bind(account.map(|account| account.0))
            .bind(link.map(|link| &link.0))
            .bind(needs_code)
            .bind(needs_code.then(|| hash_for(&token, letter.as_ref())))
            .bind(matches!(wanted, Wanted::OwnAddress(_)))
            .execute(&mut *change)
            .await?;
            change.commit().await?;
            Ok(letter)
        })
        .await?;
        Ok((token, letter))
    }

    /// None if there is no such proof, or if it is over.
    pub async fn proof(&self, token: &ProofToken) -> sqlx::Result<Option<Proof>> {
        let row: Option<ProofRow> = sqlx::query_as(
            "select purpose, email, account_id, links.id, max_uses, needs_code,
                 proven_at is not null, only_own_address
             from proofs left join working_registration_links as links on links.id = link_id
             where proofs.token_hash = $1 and proofs.expires_at > now()",
        )
        .bind(hash(&token.0))
        .fetch_optional(&self.0)
        .await?;
        row.map(
            |(purpose, email, account, link, max_uses, needs_code, is_proven, only_own_address)| {
                Ok(Proof {
                    purpose: from_text(purpose)?,
                    email,
                    account: account.map(AccountId),
                    link: link.zip(max_uses).map(working_link),
                    needs_code,
                    is_proven,
                    only_own_address,
                })
            },
        )
        .transpose()
    }

    /// Gives a proof another code in place of the one before, with all its tries. None if it is over, needs no code or
    /// is proven.
    pub async fn renew_proof(&self, token: &ProofToken) -> sqlx::Result<Option<AnotherMail>> {
        again(async || {
            let mut change = self.0.begin().await?;
            let row: Option<(String, String, Option<String>)> = sqlx::query_as(
                "select purpose, email, account_id from proofs
                 where token_hash = $1 and needs_code and proven_at is null and expires_at > now()",
            )
            .bind(hash(&token.0))
            .fetch_optional(&mut *change)
            .await?;
            let Some((purpose, email, account)) = row else {
                return Ok(None);
            };
            // Much can have happened to the address since the last mail.
            let account = account.map(AccountId);
            let (account, letter) =
                reply(&mut change, from_text(purpose)?, account, &email).await?;
            let good_for: Option<f64> = sqlx::query_scalar(
                "update proofs
                 set code_hash = $2, tries = 0, account_id = $3,
                     expires_at = least(now() + interval '30 minutes', created_at + interval '3 hours')
                 where token_hash = $1 and needs_code and proven_at is null and expires_at > now()
                 returning extract(epoch from expires_at - now())::float8",
            )
            .bind(hash(&token.0))
            .bind(hash_for(token, letter.as_ref()))
            .bind(account.map(|account| account.0))
            .fetch_optional(&mut *change)
            .await?;
            let Some(good_for) = good_for else {
                return Ok(None);
            };
            change.commit().await?;
            Ok(Some(AnotherMail {
                email,
                letter,
                good_for: Duration::from_secs_f64(good_for.max(0.0)),
            }))
        })
        .await
    }

    /// Compares a code with the one of the proof, and proves the address if it is right. Only for a proof with one of
    /// these purposes, and of `account` if that is there. A code that was right is right again.
    pub async fn try_code(
        &self,
        token: &ProofToken,
        purposes: &[Purpose],
        account: Option<&AccountId>,
        code: &MailCode,
    ) -> sqlx::Result<Result<(), CodeRefusal>> {
        let sent = hash_of_code(token, &code.digits());
        let purposes: Vec<String> = purposes.iter().map(to_text).collect();
        // On its own and before anything is compared, so that two at the same moment both count.
        let counted: Option<(Vec<u8>, i32)> = sqlx::query_as(
            "update proofs set tries = tries + 1
             where token_hash = $1 and purpose = any($2) and ($3::text is null or account_id = $3)
                 and needs_code and proven_at is null and tries < $4 and expires_at > now()
             returning code_hash, tries",
        )
        .bind(hash(&token.0))
        .bind(&purposes)
        .bind(account.map(|account| &account.0))
        .bind(MAX_TRIES)
        .fetch_optional(&self.0)
        .await?;
        let Some((expected, tries)) = counted else {
            return self.why_no_try(token, &purposes, account, &sent).await;
        };
        if expected != sent {
            // After the last one no other can be right, so nobody is told to look at the mail once more.
            return Ok(Err(match tries < MAX_TRIES {
                true => CodeRefusal::Wrong,
                false => CodeRefusal::Over,
            }));
        }
        // With the code in it, because another mail may have replaced that one meanwhile.
        let proven = sqlx::query(
            "update proofs
             set proven_at = coalesce(proven_at, now()),
                 expires_at = case when proven_at is null
                     then least(now() + interval '30 minutes', created_at + interval '3 hours')
                     else expires_at end
             where token_hash = $1 and code_hash = $2 and expires_at > now()",
        )
        .bind(hash(&token.0))
        .bind(sent)
        .execute(&self.0)
        .await?;
        Ok(match proven.rows_affected() {
            0 => Err(CodeRefusal::Wrong),
            _ => Ok(()),
        })
    }

    /// There was nothing to count.
    async fn why_no_try(
        &self,
        token: &ProofToken,
        purposes: &[String],
        account: Option<&AccountId>,
        sent: &[u8],
    ) -> sqlx::Result<Result<(), CodeRefusal>> {
        let row: Option<(bool, bool, bool)> = sqlx::query_as(
            "select proven_at is not null, code_hash = $4, tries >= $5 from proofs
             where token_hash = $1 and purpose = any($2) and ($3::text is null or account_id = $3)
                 and needs_code and expires_at > now()",
        )
        .bind(hash(&token.0))
        .bind(purposes)
        .bind(account.map(|account| &account.0))
        .bind(sent)
        .bind(MAX_TRIES)
        .fetch_optional(&self.0)
        .await?;
        Ok(match row {
            None => Err(CodeRefusal::Unknown),
            Some((true, true, _)) => Ok(()),
            Some((false, _, true)) => Err(CodeRefusal::Over),
            // Either proven with another code, or another mail has just replaced the one that was meant.
            Some(_) => Err(CodeRefusal::Wrong),
        })
    }

    /// The address with which somebody can register now, or why they cannot. `has_mail`: this server sends mail. This only
    /// looks, so that nobody makes the server work out a hash for nothing.
    pub async fn may_register(
        &self,
        token: &ProofToken,
        has_mail: bool,
    ) -> sqlx::Result<Result<String, RegisterRefusal>> {
        let mut connection = self.0.acquire().await?;
        let Some((email, link, has_code)) = registration(&mut connection, token).await? else {
            return Ok(Err(RegisterRefusal::Unknown));
        };
        let setting = registering(&mut connection).await?;
        let link = match setting.uses_up(&email, has_mail && has_code, link) {
            Ok(link) => link,
            Err(refusal) => return Ok(Err(refusal)),
        };
        if let Some(link) = link {
            let works: bool = sqlx::query_scalar(
                "select exists (select from working_registration_links where id = $1)",
            )
            .bind(link)
            .fetch_one(&mut *connection)
            .await?;
            if !works {
                return Ok(Err(RegisterRefusal::LinkNeeded));
            }
        }
        if is_taken(&mut connection, &email, None).await? {
            return Ok(Err(RegisterRefusal::AddressTaken));
        }
        Ok(Ok(email))
    }

    /// Makes the account and logs the device in. A refusal leaves everything as it was, the link too.
    pub async fn register(
        &self,
        token: &ProofToken,
        has_mail: bool,
        display_name: &str,
        password_hash: &str,
        device: &Device,
        ttl: Duration,
    ) -> sqlx::Result<Result<Entered, RegisterRefusal>> {
        again(async || {
            let mut change = self.0.begin().await?;
            let Some((email, link, has_code)) = registration(&mut change, token).await? else {
                return Ok(Err(RegisterRefusal::Unknown));
            };
            lock_addresses(&mut change, &[&email]).await?;
            if is_taken(&mut change, &email, None).await? {
                return Ok(Err(RegisterRefusal::AddressTaken));
            }
            let setting = registering(&mut change).await?;
            let link = match setting.uses_up(&email, has_mail && has_code, link) {
                Ok(link) => link,
                Err(refusal) => return Ok(Err(refusal)),
            };
            if let Some(link) = link {
                // Not through the view: two at the same moment would both find the link there, and run into the check
                // of the table.
                let counted = sqlx::query(
                    "update registration_links set uses = uses + 1
                     where id = $1 and expires_at > now() and uses < max_uses",
                )
                .bind(link)
                .execute(&mut *change)
                .await?;
                if counted.rows_affected() == 0 {
                    return Ok(Err(RegisterRefusal::LinkNeeded));
                }
            }
            let used = sqlx::query(
                "delete from proofs
                 where token_hash = $1 and purpose = 'register' and expires_at > now()
                     and (proven_at is not null or not needs_code)",
            )
            .bind(hash(&token.0))
            .execute(&mut *change)
            .await?;
            if used.rows_affected() == 0 {
                return Ok(Err(RegisterRefusal::Unknown));
            }
            let account = AccountId(new_id());
            sqlx::query(
                "insert into accounts (id, email, display_name, email_proven_at)
                 values ($1, $2, $3, case when $4 then now() end)",
            )
            .bind(&account.0)
            .bind(&email)
            .bind(display_name)
            .bind(has_code)
            .execute(&mut *change)
            .await?;
            bind_invitations(&mut change, &email, &account, has_code).await?;
            let entered = set_password(&mut change, &account, password_hash, device, ttl).await?;
            change.commit().await?;
            Ok(Ok(entered))
        })
        .await
    }

    /// Whose password this proof can set now. None if it can set none. This only looks, like `may_register`.
    pub async fn may_reset(&self, token: &ProofToken) -> sqlx::Result<Option<Resetting>> {
        let row: Option<(String, String)> = sqlx::query_as(
            "select accounts.email, display_name
             from proofs join accounts on accounts.id = account_id
             where token_hash = $1 and purpose = 'reset' and expires_at > now()
                 and proven_at is not null and not disabled
                 and proofs.email = accounts.email and email_proven_at is not null",
        )
        .bind(hash(&token.0))
        .fetch_optional(&self.0)
        .await?;
        Ok(row.map(|(email, display_name)| Resetting {
            email,
            display_name,
        }))
    }

    /// Sets the password, once, and logs the device in. See `set_password` for what ends. None if the proof cannot do
    /// that any more.
    pub async fn reset_password(
        &self,
        token: &ProofToken,
        password_hash: &str,
        device: &Device,
        ttl: Duration,
    ) -> sqlx::Result<Option<Entered>> {
        again(async || {
            let mut change = self.0.begin().await?;
            let account: Option<Option<String>> = sqlx::query_scalar(
                "select account_id from proofs where token_hash = $1 and purpose = 'reset'",
            )
            .bind(hash(&token.0))
            .fetch_optional(&mut *change)
            .await?;
            let Some(account) = account.flatten().map(AccountId) else {
                return Ok(None);
            };
            lock_account(&mut change, &account).await?;
            // `set_password` does it too, but the links come before the proofs, see `mod.rs`.
            end_registration_links(&mut change, &account).await?;
            // Asks everything again. Meanwhile the account may have been stopped, or have another address or password,
            // and somebody else may have used the proof up.
            let used = sqlx::query(
                "delete from proofs using accounts
                 where token_hash = $1 and purpose = 'reset' and expires_at > now()
                     and proven_at is not null and account_id = $2
                     and accounts.id = account_id and not disabled
                     and proofs.email = accounts.email and email_proven_at is not null",
            )
            .bind(hash(&token.0))
            .bind(&account.0)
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

    /// Gives the account the address of the proof, proven if there was a code. All other proofs of the account end: a
    /// code for a new password that went to the old address must not work any more. Its logins stay.
    pub async fn change_address(
        &self,
        account: &AccountId,
        token: &ProofToken,
    ) -> sqlx::Result<Result<Changed, AddressRefusal>> {
        loop {
            // None if the account got another address before its row was locked. The next run finds the lock for that.
            let changed = again(|| self.try_to_change_address(account, token)).await?;
            if let Some(changed) = changed {
                return Ok(changed);
            }
        }
    }

    async fn try_to_change_address(
        &self,
        account: &AccountId,
        token: &ProofToken,
    ) -> sqlx::Result<Option<Result<Changed, AddressRefusal>>> {
        let mut change = self.0.begin().await?;
        let emails: Option<(String, String)> = sqlx::query_as(
            "select accounts.email, proofs.email
             from proofs join accounts on accounts.id = account_id
             where token_hash = $1 and purpose = 'change' and account_id = $2",
        )
        .bind(hash(&token.0))
        .bind(&account.0)
        .fetch_optional(&mut *change)
        .await?;
        let Some((before, email)) = emails else {
            return Ok(Some(Err(AddressRefusal::Unknown)));
        };
        lock_addresses(&mut change, &[&before, &email]).await?;
        lock_account(&mut change, account).await?;
        if account_with_id(&mut change, account).await?.email != before {
            return Ok(None);
        }
        if is_taken(&mut change, &email, Some(account)).await? {
            return Ok(Some(Err(AddressRefusal::Taken)));
        }
        // Without the password it is only good for the address that the account has. That may have been another one when
        // it began.
        let has_code: Option<bool> = sqlx::query_scalar(
            "delete from proofs
             where token_hash = $1 and purpose = 'change' and account_id = $2
                 and expires_at > now() and (proven_at is not null or not needs_code)
                 and (not only_own_address or email = $3)
             returning needs_code",
        )
        .bind(hash(&token.0))
        .bind(&account.0)
        .bind(&before)
        .fetch_optional(&mut *change)
        .await?;
        let Some(has_code) = has_code else {
            return Ok(Some(Err(AddressRefusal::Unknown)));
        };
        end_proofs(&mut change, account).await?;
        if email != before {
            give_address(&mut change, account, &email, has_code).await?;
        } else if has_code {
            sqlx::query("update accounts set email_proven_at = now() where id = $1")
                .bind(&account.0)
                .execute(&mut *change)
                .await?;
            bind_invitations(&mut change, &email, account, true).await?;
        }
        let changed = Changed {
            account: account_with_id(&mut change, account).await?,
            before: Some(before).filter(|before| *before != email),
        };
        change.commit().await?;
        Ok(Some(Ok(changed)))
    }
}

type LinkRow = (String, String, String, i64, i64, i32, i32, String);

/// What `LinkRow` needs, of `links` and its maker.
macro_rules! link_columns {
    () => {
        "links.id, made_by, display_name, (extract(epoch from links.created_at) * 1000)::bigint,
             (extract(epoch from expires_at) * 1000)::bigint, max_uses, uses, ending"
    };
}

fn entry(row: LinkRow) -> RegistrationLinkEntry {
    let (id, made_by, display_name, created_at, expires_at, max_uses, uses, ending) = row;
    RegistrationLinkEntry {
        id: RegistrationLinkId(id),
        made_by: Person {
            id: AccountId(made_by),
            display_name,
        },
        created_at: UnixMillis(created_at as u64),
        expires_at: UnixMillis(expires_at as u64),
        max_uses: max_uses as u32,
        uses: uses as u32,
        ending,
    }
}

/// Who may register, and the links for it.
impl Store {
    pub async fn registering(&self) -> sqlx::Result<Registering> {
        let mut connection = self.0.acquire().await?;
        registering(&mut connection).await
    }

    pub async fn set_registering(&self, setting: &Registering) -> sqlx::Result<()> {
        sqlx::query("update server_settings set registering = $1, domains = $2")
            .bind(to_text(&setting.who))
            .bind(&setting.domains)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    /// None if the link does not work.
    pub async fn registration_link(
        &self,
        token: &RegistrationLinkToken,
    ) -> sqlx::Result<Option<WorkingLink>> {
        let row: Option<(String, i32)> = sqlx::query_as(
            "select id, max_uses from working_registration_links where token_hash = $1",
        )
        .bind(hash(&token.0))
        .fetch_optional(&self.0)
        .await?;
        Ok(row.map(working_link))
    }

    /// Those that work, the newest first.
    pub async fn registration_links(&self) -> sqlx::Result<Vec<RegistrationLinkEntry>> {
        let rows: Vec<LinkRow> = sqlx::query_as(concat!(
            "select ",
            link_columns!(),
            " from working_registration_links as links join accounts on accounts.id = made_by
             order by links.created_at desc, links.id"
        ))
        .fetch_all(&self.0)
        .await?;
        Ok(rows.into_iter().map(entry).collect())
    }

    /// Good for 7 days. `made_by` is the account of whoever asks, and `asked_by` their login.
    pub async fn make_registration_link(
        &self,
        asked_by: &LoginToken,
        made_by: &AccountId,
        max_uses: u32,
    ) -> sqlx::Result<Result<(RegistrationLinkToken, RegistrationLinkEntry), LinkRefusal>> {
        let token = new_token();
        let made = again(async || {
            let mut change = self.0.begin().await?;
            // Otherwise one could come into being beside the statement that deletes all links of somebody who is shut
            // out, and outlive it.
            lock_account(&mut change, made_by).await?;
            if !is_administrator(&mut change, asked_by).await? {
                return Ok(Err(LinkRefusal::NoAdministrator));
            }
            // One after the other, or two would both find room for the last one.
            sqlx::query("select from server_settings for no key update")
                .execute(&mut *change)
                .await?;
            let count: i64 = sqlx::query_scalar("select count(*) from working_registration_links")
                .fetch_one(&mut *change)
                .await?;
            if count >= MAX_REGISTRATION_LINKS as i64 {
                return Ok(Err(LinkRefusal::TooMany));
            }
            let row: LinkRow = sqlx::query_as(concat!(
                "with links as (
                     insert into registration_links
                         (id, token_hash, ending, made_by, expires_at, max_uses)
                     values ($1, $2, $3, $4, now() + interval '7 days', $5) returning *)
                 select ",
                link_columns!(),
                " from links join accounts on accounts.id = made_by"
            ))
            .bind(new_id())
            .bind(hash(&token))
            .bind(&token[token.len() - 4..])
            .bind(&made_by.0)
            .bind(max_uses as i32)
            .fetch_one(&mut *change)
            .await?;
            change.commit().await?;
            Ok(Ok(entry(row)))
        })
        .await?;
        Ok(made.map(|entry| (RegistrationLinkToken(token), entry)))
    }

    /// Also if there is none any more.
    pub async fn end_registration_link(&self, link: &RegistrationLinkId) -> sqlx::Result<()> {
        again(|| {
            sqlx::query("delete from registration_links where id = $1")
                .bind(&link.0)
                .execute(&self.0)
        })
        .await?;
        Ok(())
    }
}
