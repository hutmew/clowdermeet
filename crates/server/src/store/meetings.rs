use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use clowdermeet_protocol::{
    AccountId, GuestEntry, InviteToken, InvitedAddress, InvitedId, InvitedPerson, KnownPerson,
    LinkReplaced, LoginToken, MAX_CO_HOSTS, MAX_INVITED, MeetingControl, ParticipantId, Person,
    RecordingAccess, RequestToken, Role, RoomId, SessionToken, UnixMillis,
};
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgConnection, Row};

use super::{Store, again, from_text, hash, new_id, new_token, to_text, word};
use crate::accounts::readable;
use crate::entry::may_come_in;

/// How many of those whom a host has invited before are there to choose from.
const MAX_PEOPLE: i64 = 500;

#[derive(Clone, Debug)]
pub struct Room {
    pub id: RoomId,
    pub title: String,
    pub invite: InviteToken,
    pub recording_access: RecordingAccess,
    pub guest_entry: GuestEntry,
}

/// What `Room` needs of `rooms`.
macro_rules! room_columns {
    () => {
        "rooms.id as room_id, rooms.title, rooms.invite, rooms.recording_access, rooms.guest_entry"
    };
}

fn room(row: &PgRow) -> sqlx::Result<Room> {
    Ok(Room {
        id: RoomId(row.try_get("room_id")?),
        title: row.try_get("title")?,
        invite: InviteToken(row.try_get("invite")?),
        recording_access: word(row, "recording_access")?,
        guest_entry: word(row, "guest_entry")?,
    })
}

/// Who a room session belongs to. What they may do is not here but in `Standing`.
#[derive(Clone, Debug)]
pub struct Member {
    pub session: SessionToken,
    pub participant_id: ParticipantId,
    pub display_name: String,
    pub room: Room,
}

/// What somebody finds behind a link.
#[derive(Clone, Debug)]
pub struct Invitation {
    pub room: Room,
    /// The one that joining would give now.
    pub role: Role,
    pub logged_in_as: Option<String>,
    /// The request that came along was let in and is still good for joining.
    pub was_let_in: bool,
}

/// Somebody who has just come in, or back.
#[derive(Clone, Debug)]
pub struct Arrival {
    pub member: Member,
    pub role: Role,
    pub logged_in_as: Option<String>,
}

/// Why somebody does not come in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No meeting has this link, or the session does not work.
    Unknown,
    MustAsk,
    Closed,
}

/// What a caller is in a room.
#[derive(Clone, Copy, Debug)]
pub struct Standing {
    /// The login or the session works, here or elsewhere.
    pub is_known: bool,
    /// None if neither gives a place in this room, or if there is no such room.
    pub place: Option<(Role, RecordingAccess)>,
}

pub struct NewRoom<'a> {
    pub title: &'a str,
    /// With addresses in the form of `accounts::address`.
    pub invited: &'a [InvitedAddress],
    pub guest_entry: GuestEntry,
    pub recording_access: RecordingAccess,
}

/// What an address can mean when somebody is invited with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inviting {
    /// Also somebody who proves the address later. The answer never says whether it has an account.
    Anybody,
    /// Only somebody who is there. On a server without mail nobody can prove an address later.
    PeopleWithAccounts,
}

/// Why the list of invited people cannot be like this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListRefusal {
    /// Nobody on the list has this id.
    NotThere,
    /// This address, see `Inviting::PeopleWithAccounts`.
    NobodyHas(String),
    /// The host has a place already.
    IsHost,
    Twice,
    TooMany,
    TooManyCoHosts,
}

/// What the database knows about a meeting. The rest of `Meeting` comes from elsewhere.
#[derive(Clone, Debug)]
pub struct MeetingRow {
    pub room: Room,
    pub created_at: UnixMillis,
    pub last_used_at: UnixMillis,
    /// Of the account that asks.
    pub role: Role,
    pub host: Person,
    /// Whether there is a transcript of one of its recordings to read.
    pub has_texts: bool,
    pub control: Option<MeetingControl>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalRefusal {
    /// Nobody with this id has come into this meeting.
    Unknown,
    /// Whoever asks may not take out somebody with this role.
    OutOfReach,
}

/// Waits for whoever changes the room or comes into it at this moment. False if there is no such room.
pub(super) async fn lock_room(connection: &mut PgConnection, room: &RoomId) -> sqlx::Result<bool> {
    let found = sqlx::query("select from rooms where id = $1 for no key update")
        .bind(&room.0)
        .execute(connection)
        .await?;
    Ok(found.rows_affected() > 0)
}

/// The same with the link. One that was replaced meanwhile finds nothing.
pub(super) async fn lock_room_of(
    connection: &mut PgConnection,
    invite: &InviteToken,
) -> sqlx::Result<Option<Room>> {
    let row = sqlx::query(concat!(
        "select ",
        room_columns!(),
        " from rooms where invite = $1 for no key update"
    ))
    .bind(&invite.0)
    .fetch_optional(connection)
    .await?;
    row.as_ref().map(room).transpose()
}

/// Waits for whoever looks who has one of these addresses, or gives one to an account, at this moment. In the order of
/// the alphabet, so that no two wait for each other. See `mod.rs` for when to call it.
pub(super) async fn lock_addresses(change: &mut PgConnection, emails: &[&str]) -> sqlx::Result<()> {
    let emails: BTreeSet<&str> = emails.iter().copied().collect();
    for email in emails {
        sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(email)
            .execute(&mut *change)
            .await?;
    }
    Ok(())
}

/// The accounts that these addresses mean when `host` invites them: the one that has the address now, proven or not,
/// and otherwise the one that the same host has invited with it before. That one has another address by now. None
/// if nobody is known by it. Or why they cannot be invited. Behind `lock_addresses`.
async fn meant(
    change: &mut PgConnection,
    host: &str,
    emails: &[&str],
    inviting: Inviting,
) -> sqlx::Result<Result<Vec<Option<String>>, ListRefusal>> {
    let accounts: Vec<Option<String>> = sqlx::query_scalar(
        "select coalesce(
             (select id from accounts where email = sent),
             (select account_id from invited join rooms on rooms.id = room_id
              where owner_id = $1 and email = sent and account_id is not null
              order by added_at desc, invited.id limit 1))
         from unnest($2::text[]) with ordinality as sent(sent, n) order by n",
    )
    .bind(host)
    .bind(emails)
    .fetch_all(change)
    .await?;
    if accounts.iter().flatten().any(|account| account == host) {
        return Ok(Err(ListRefusal::IsHost));
    }
    if inviting == Inviting::PeopleWithAccounts
        && let Some(unknown) = accounts.iter().position(Option::is_none)
    {
        return Ok(Err(ListRefusal::NobodyHas(emails[unknown].to_owned())));
    }
    Ok(Ok(accounts))
}

/// Whenever an address gets a new account, in the same transaction and behind `lock_addresses`. Whoever has had the
/// address before keeps the place in the meeting, but the address does not stand beside them any more. The invitations
/// that wait for the address find the account only if it has proven it. Otherwise anybody could take an address for a
/// moment and be in every meeting that waits for its owner.
pub(super) async fn bind_invitations(
    change: &mut PgConnection,
    email: &str,
    account: &AccountId,
    is_proven: bool,
) -> sqlx::Result<()> {
    sqlx::query(
        "update invited set email = null
         where email = $1 and account_id is not null and account_id <> $2",
    )
    .bind(email)
    .bind(&account.0)
    .execute(&mut *change)
    .await?;
    if is_proven {
        sqlx::query("update invited set account_id = $2 where email = $1 and account_id is null")
            .bind(email)
            .bind(&account.0)
            .execute(change)
            .await?;
    }
    Ok(())
}

/// Refuses a list that has become too long. Behind `lock_room`.
async fn is_full(change: &mut PgConnection, room: &RoomId) -> sqlx::Result<Option<ListRefusal>> {
    let (people, co_hosts): (i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where co_host) from invited where room_id = $1",
    )
    .bind(&room.0)
    .fetch_one(change)
    .await?;
    Ok(if people > MAX_INVITED as i64 {
        Some(ListRefusal::TooMany)
    } else if co_hosts > MAX_CO_HOSTS as i64 {
        Some(ListRefusal::TooManyCoHosts)
    } else {
        None
    })
}

/// Puts these on the list of a meeting of `host`, in this order. Behind `lock_addresses`, with what `meant` says. An
/// address that is there already keeps its mark and goes on meaning the same person. If it has waited for one, it means
/// from now on what a new one would.
///
/// A name stands there at once only if the host has seen it beside this very address before. With another address of
/// the same person it does not, or the answer would tell whose address it is.
async fn add_to_list(
    change: &mut PgConnection,
    host: &str,
    room: &str,
    people: &[InvitedAddress],
    accounts: &[Option<String>],
) -> sqlx::Result<()> {
    let ids: Vec<String> = people.iter().map(|_| new_id()).collect();
    let emails: Vec<&str> = people.iter().map(|person| &*person.email).collect();
    let marks: Vec<bool> = people.iter().map(|person| person.co_host).collect();
    // The times keep the order. Not from `now()`, which is when the transaction began. It may have waited since.
    sqlx::query(
        "insert into invited (room_id, id, email, account_id, co_host, added_at, came_at)
         select $2, id, person.email, person.account_id, person.co_host,
             clock_timestamp() + n * interval '1 microsecond',
             (select min(before.came_at) from invited as before join rooms on rooms.id = before.room_id
              where owner_id = $1 and before.email = person.email)
         from unnest($3::text[], $4::text[], $5::text[], $6::boolean[]) with ordinality
             as person(id, email, account_id, co_host, n)
         on conflict (room_id, email) do update
         set account_id = excluded.account_id, came_at = excluded.came_at
         where invited.account_id is null",
    )
    .bind(host)
    .bind(room)
    .bind(&ids)
    .bind(&emails)
    .bind(accounts)
    .bind(&marks)
    .execute(change)
    .await?;
    Ok(())
}

/// Somebody comes into a meeting with this login. Now its host has met them, so their name stands on every list of
/// this host that they are on.
async fn has_come(
    change: &mut PgConnection,
    room: &RoomId,
    login: Option<&LoginToken>,
) -> sqlx::Result<()> {
    // In other meetings too, and those are not locked. Nothing there depends on it.
    sqlx::query(
        "update invited set came_at = now()
         from rooms, working_logins
         where rooms.id = room_id and working_logins.account_id = invited.account_id
             and token_hash = $1 and came_at is null
             and owner_id = (select owner_id from rooms where id = $2)",
    )
    .bind(login.map(|login| hash(&login.0)))
    .bind(&room.0)
    .execute(change)
    .await?;
    Ok(())
}

/// The role that a login gives in a room, and the name of its account.
pub(super) async fn role_with(
    connection: &mut PgConnection,
    login: Option<&LoginToken>,
    room: &RoomId,
) -> sqlx::Result<(Role, Option<String>)> {
    let (role, name): (String, Option<String>) = sqlx::query_as(
        "select role_of(account_id, $2), display_name
         from (select $1::bytea as token_hash) as sent
         left join working_logins using (token_hash)
         left join accounts on accounts.id = account_id",
    )
    .bind(login.map(|login| hash(&login.0)))
    .bind(&room.0)
    .fetch_one(connection)
    .await?;
    Ok((from_text(role)?, name))
}

impl Store {
    /// The host is `owner`. Nothing is left behind if the list of invited people is refused.
    pub async fn create_room(
        &self,
        owner: &AccountId,
        new: NewRoom<'_>,
        inviting: Inviting,
    ) -> sqlx::Result<Result<RoomId, ListRefusal>> {
        let NewRoom { invited, .. } = new;
        if invited.len() > MAX_INVITED {
            return Ok(Err(ListRefusal::TooMany));
        }
        if invited.iter().filter(|person| person.co_host).count() > MAX_CO_HOSTS {
            return Ok(Err(ListRefusal::TooManyCoHosts));
        }
        let emails: Vec<&str> = invited.iter().map(|person| &*person.email).collect();
        let mut seen = HashSet::new();
        if !emails.iter().all(|email| seen.insert(email)) {
            return Ok(Err(ListRefusal::Twice));
        }
        again(|| self.try_to_create_room(owner, &new, &emails, inviting)).await
    }

    async fn try_to_create_room(
        &self,
        owner: &AccountId,
        new: &NewRoom<'_>,
        emails: &[&str],
        inviting: Inviting,
    ) -> sqlx::Result<Result<RoomId, ListRefusal>> {
        let mut change = self.0.begin().await?;
        lock_addresses(&mut change, emails).await?;
        let accounts = match meant(&mut change, &owner.0, emails, inviting).await? {
            Ok(accounts) => accounts,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let id = new_id();
        sqlx::query(
            "insert into rooms (id, owner_id, title, invite, guest_entry, recording_access)
             values ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&id)
        .bind(&owner.0)
        .bind(new.title)
        .bind(new_token())
        .bind(to_text(&new.guest_entry))
        .bind(to_text(&new.recording_access))
        .execute(&mut *change)
        .await?;
        add_to_list(&mut change, &owner.0, &id, new.invited, &accounts).await?;
        change.commit().await?;
        Ok(Ok(RoomId(id)))
    }

    /// The meetings of an account, the last used first: its own, and those it is invited to.
    pub async fn meetings(
        &self,
        account: &AccountId,
        count: usize,
    ) -> sqlx::Result<Vec<MeetingRow>> {
        self.find_meetings(account, None, count).await
    }

    /// None if the account has no place in this meeting, or if there is none.
    pub async fn meeting(
        &self,
        account: &AccountId,
        room: &RoomId,
    ) -> sqlx::Result<Option<MeetingRow>> {
        Ok(self.find_meetings(account, Some(room), 1).await?.pop())
    }

    /// Whom this account has invited to its own meetings, and could invite again: every address once, the last invited
    /// first. Not itself, if it has taken over an address that it had invited.
    pub async fn people(
        &self,
        host: &AccountId,
        inviting: Inviting,
    ) -> sqlx::Result<Vec<KnownPerson>> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "select invited.email, max(display_name) filter (where came_at is not null)
             from invited
             join rooms on rooms.id = room_id
             left join accounts on accounts.id = account_id
             where owner_id = $1 and invited.email is not null and account_id is distinct from $1
                 and (account_id is not null or $3)
             group by invited.email
             order by max(added_at) desc, invited.email
             limit $2",
        )
        .bind(&host.0)
        .bind(MAX_PEOPLE)
        .bind(inviting == Inviting::Anybody)
        .fetch_all(&self.0)
        .await?;
        let person = |(email, display_name): (String, _)| KnownPerson {
            email: readable(&email),
            display_name,
        };
        Ok(rows.into_iter().map(person).collect())
    }

    /// The host has typed the addresses. Co-hosts have not, and see none. Whoever asks always finds their own name.
    async fn find_meetings(
        &self,
        account: &AccountId,
        only: Option<&RoomId>,
        count: usize,
    ) -> sqlx::Result<Vec<MeetingRow>> {
        let rows = sqlx::query(concat!(
            "select ",
            room_columns!(),
            ", (extract(epoch from rooms.created_at) * 1000)::bigint as created_at,
                (extract(epoch from last_used_at) * 1000)::bigint as last_used_at,
                role_of($1, rooms.id) as role,
                host.id as host_id, host.display_name as host_name,
                replacer.id as replacer_id, replacer.display_name as replacer_name,
                (extract(epoch from invite_replaced_at) * 1000)::bigint as replaced_at,
                (select count(*) from waiting_requests where room_id = rooms.id) as waiting,
                exists (
                    select from recordings join transcripts on recording_id = recordings.id
                    where room_id = rooms.id and readable) as has_texts,
                (select coalesce(
                    jsonb_agg(
                        jsonb_build_object(
                            'id', invited.id,
                            'email', case when owner_id = $1 then invited.email end,
                            'display_name',
                                case when came_at is not null or account_id = $1 then display_name end,
                            'co_host', co_host)
                        order by added_at, invited.id),
                    '[]')
                 from invited left join accounts on accounts.id = account_id
                 where room_id = rooms.id) as invited
             from rooms
             join accounts as host on host.id = owner_id
             left join accounts as replacer on replacer.id = invite_replaced_by
             where ($2::text is null or rooms.id = $2)
                 and (owner_id = $1 or exists (
                     select from invited where room_id = rooms.id and account_id = $1))
             order by rooms.last_used_at desc, rooms.created_at desc, rooms.id
             limit $3"
        ))
        .bind(&account.0)
        .bind(only.map(|room| &room.0))
        .bind(count as i64)
        .fetch_all(&self.0)
        .await?;
        rows.iter().map(meeting_row).collect()
    }

    /// `request` is that of somebody who has asked to come in.
    pub async fn invitation(
        &self,
        invite: &InviteToken,
        login: Option<&LoginToken>,
        request: Option<&RequestToken>,
    ) -> sqlx::Result<Option<Invitation>> {
        let row = sqlx::query(concat!(
            "select ",
            room_columns!(),
            ", role_of(account_id, rooms.id) as role, display_name,
                exists (
                    select from entry_requests
                    where token_hash = $3 and room_id = rooms.id and state = 'let_in'
                        and decided_at > now() - interval '10 minutes') as was_let_in
             from rooms
             left join working_logins on working_logins.token_hash = $2
             left join accounts on accounts.id = account_id
             where invite = $1"
        ))
        .bind(&invite.0)
        .bind(login.map(|login| hash(&login.0)))
        .bind(request.map(|request| hash(&request.0)))
        .fetch_optional(&self.0)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(Invitation {
            room: room(&row)?,
            role: word(&row, "role")?,
            logged_in_as: row.try_get("display_name")?,
            was_let_in: row.try_get("was_let_in")?,
        }))
    }

    /// Lets somebody in as a new participant, if they may come in at this moment. Uses their request up. If it
    /// was let in, its name counts, because the host has decided by it. `names_services` is whether their client says
    /// to whom their voice may go.
    pub async fn add_participant(
        &self,
        invite: &InviteToken,
        display_name: &str,
        login: Option<&LoginToken>,
        request: Option<&RequestToken>,
        names_services: bool,
        ttl: Duration,
    ) -> sqlx::Result<Result<Arrival, Refusal>> {
        let add = || {
            self.try_to_add_participant(invite, display_name, login, request, names_services, ttl)
        };
        again(add).await
    }

    async fn try_to_add_participant(
        &self,
        invite: &InviteToken,
        display_name: &str,
        login: Option<&LoginToken>,
        request: Option<&RequestToken>,
        names_services: bool,
        ttl: Duration,
    ) -> sqlx::Result<Result<Arrival, Refusal>> {
        let mut change = self.0.begin().await?;
        let Some(room) = lock_room_of(&mut change, invite).await? else {
            return Ok(Err(Refusal::Unknown));
        };
        let (role, logged_in_as) = role_with(&mut change, login, &room.id).await?;
        let used: Option<(String, bool)> = sqlx::query_as(
            "delete from entry_requests where token_hash = $1 and room_id = $2
             returning display_name,
                 state = 'let_in' and decided_at > now() - interval '10 minutes'",
        )
        .bind(request.map(|request| hash(&request.0)))
        .bind(&room.id.0)
        .fetch_optional(&mut *change)
        .await?;
        let let_in = used.and_then(|(name, was_let_in)| was_let_in.then_some(name));
        if let Err(refusal) = may_come_in(role, room.guest_entry, let_in.is_some()) {
            return Ok(Err(refusal));
        }
        let display_name = let_in.unwrap_or_else(|| display_name.to_owned());
        has_come(&mut change, &room.id, login).await?;

        let (id, session) = (new_id(), new_token());
        sqlx::query(
            "insert into participants (id, room_id, display_name, login, names_services)
             values ($1, $2, $3, (select token_hash from working_logins where token_hash = $4), $5)",
        )
        .bind(&id)
        .bind(&room.id.0)
        .bind(&display_name)
        .bind(login.map(|login| hash(&login.0)))
        .bind(names_services)
        .execute(&mut *change)
        .await?;
        sqlx::query(
            "insert into sessions (participant_id, token_hash, expires_at)
             values ($1, $2, now() + $3)",
        )
        .bind(&id)
        .bind(hash(&session))
        .bind(ttl)
        .execute(&mut *change)
        .await?;
        sqlx::query("update rooms set last_used_at = now() where id = $1")
            .bind(&room.id.0)
            .execute(&mut *change)
            .await?;
        change.commit().await?;
        let member = Member {
            session: SessionToken(session),
            participant_id: ParticipantId(id),
            display_name,
            room,
        };
        Ok(Ok(Arrival {
            member,
            role,
            logged_in_as,
        }))
    }

    pub async fn member(&self, session: SessionToken) -> sqlx::Result<Option<Member>> {
        let row = sqlx::query(concat!(
            "select ",
            room_columns!(),
            ", participants.id as participant_id, display_name
             from sessions
             join participants on participants.id = participant_id
             join rooms on rooms.id = room_id
             where token_hash = $1 and expires_at > now()"
        ))
        .bind(hash(&session.0))
        .fetch_optional(&self.0)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(Member {
            session,
            participant_id: ParticipantId(row.try_get("participant_id")?),
            display_name: row.try_get("display_name")?,
            room: room(&row)?,
        }))
    }

    /// Somebody comes back as the same participant, from now on under the login that came along. Whoever is a
    /// guest and was away for more than 10 minutes needs guest entry like somebody new. A refusal changes
    /// nothing. `names_services` as in `add_participant`, for the client that they have now.
    pub async fn come_back(
        &self,
        member: &Member,
        login: Option<&LoginToken>,
        names_services: bool,
    ) -> sqlx::Result<Result<Arrival, Refusal>> {
        again(|| self.try_to_come_back(member, login, names_services)).await
    }

    async fn try_to_come_back(
        &self,
        member: &Member,
        login: Option<&LoginToken>,
        names_services: bool,
    ) -> sqlx::Result<Result<Arrival, Refusal>> {
        let mut change = self.0.begin().await?;
        lock_room(&mut change, &member.room.id).await?;
        let row = sqlx::query(concat!(
            "select ",
            room_columns!(),
            ", seen_at > now() - interval '10 minutes' as was_here
             from sessions
             join participants on participants.id = participant_id
             join rooms on rooms.id = room_id
             where token_hash = $1 and expires_at > now()"
        ))
        .bind(hash(&member.session.0))
        .fetch_optional(&mut *change)
        .await?;
        let Some(row) = row else {
            return Ok(Err(Refusal::Unknown));
        };
        let room = room(&row)?;
        let (role, logged_in_as) = role_with(&mut change, login, &room.id).await?;
        let was_here: bool = row.try_get("was_here")?;
        if !was_here && let Err(refusal) = may_come_in(role, room.guest_entry, false) {
            return Ok(Err(refusal));
        }
        has_come(&mut change, &room.id, login).await?;
        if names_services {
            // Their client did not say it until now, and a recording that is running may have their voice from before.
            sqlx::query(
                "update recordings set told_speech = null, told_summary = null
                 where room_id = $1 and ended_at is null
                     and exists (select from participants where id = $2 and not names_services)",
            )
            .bind(&room.id.0)
            .bind(&member.participant_id.0)
            .execute(&mut *change)
            .await?;
        }
        sqlx::query(
            "update participants
             set login = (select token_hash from working_logins where token_hash = $2), names_services = $3
             where id = $1",
        )
        .bind(&member.participant_id.0)
        .bind(login.map(|login| hash(&login.0)))
        .bind(names_services)
        .execute(&mut *change)
        .await?;
        change.commit().await?;
        let member = Member {
            room,
            ..member.clone()
        };
        Ok(Ok(Arrival {
            member,
            role,
            logged_in_as,
        }))
    }

    /// What a request with these credentials may do in a room.
    pub async fn standing(
        &self,
        login: Option<&LoginToken>,
        session: Option<&SessionToken>,
        room: &RoomId,
    ) -> sqlx::Result<Standing> {
        let (role, is_inside, is_known, access): (String, bool, bool, Option<String>) =
            sqlx::query_as(
                "with
                     login as (select account_id from working_logins where token_hash = $1),
                     inside as (
                         select room_id
                         from sessions join participants on participants.id = participant_id
                         where token_hash = $2 and expires_at > now())
                 select
                     coalesce((select role_of(account_id, $3) from login), 'guest'),
                     exists (select from inside where room_id = $3),
                     exists (select from login) or exists (select from inside),
                     (select recording_access from rooms where id = $3)",
            )
            .bind(login.map(|login| hash(&login.0)))
            .bind(session.map(|session| hash(&session.0)))
            .bind(&room.0)
            .fetch_one(&self.0)
            .await?;
        let role: Role = from_text(role)?;
        let access: Option<RecordingAccess> = access.map(from_text).transpose()?;
        let has_place = is_inside || role != Role::Guest;
        Ok(Standing {
            is_known,
            place: access.filter(|_| has_place).map(|access| (role, access)),
        })
    }

    /// What the media room should show next to these people. None for whoever has no right to be there any
    /// more: neither a role from a login nor a session. Nothing for a room that is not ours.
    pub async fn roles_in(
        &self,
        room: &RoomId,
        people: &[ParticipantId],
    ) -> sqlx::Result<HashMap<ParticipantId, Option<Role>>> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "select person.id,
                 case when role <> 'guest' or exists (
                     select from sessions
                     where participant_id = participants.id and expires_at > now()) then role end
             from unnest($2::text[]) as person(id)
             left join participants on participants.id = person.id and participants.room_id = $1
             left join working_logins on token_hash = login
             cross join lateral role_of(account_id, $1) as role
             where exists (select from rooms where id = $1)",
        )
        .bind(&room.0)
        .bind(ids(people))
        .fetch_all(&self.0)
        .await?;
        rows.into_iter()
            .map(|(id, role)| Ok((ParticipantId(id), role.map(from_text).transpose()?)))
            .collect()
    }

    /// These are in the media room now.
    pub async fn seen(&self, people: &[ParticipantId]) -> sqlx::Result<()> {
        let ids = ids(people);
        again(|| {
            sqlx::query(
                "update participants set seen_at = now()
                 where id = any($1) and seen_at < now() - interval '1 minute'",
            )
            .bind(&ids)
            .execute(&self.0)
        })
        .await?;
        Ok(())
    }

    /// Puts an address on the list of a meeting of `host`, in the form of `accounts::address`. See `add_to_list` for
    /// one that is there already.
    pub async fn invite(
        &self,
        room: &RoomId,
        host: &AccountId,
        person: &InvitedAddress,
        inviting: Inviting,
    ) -> sqlx::Result<Result<(), ListRefusal>> {
        again(|| self.try_to_invite(room, host, person, inviting)).await
    }

    async fn try_to_invite(
        &self,
        room: &RoomId,
        host: &AccountId,
        person: &InvitedAddress,
        inviting: Inviting,
    ) -> sqlx::Result<Result<(), ListRefusal>> {
        let emails = [&*person.email];
        let mut change = self.0.begin().await?;
        lock_room(&mut change, room).await?;
        lock_addresses(&mut change, &emails).await?;
        let accounts = match meant(&mut change, &host.0, &emails, inviting).await? {
            Ok(accounts) => accounts,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let person = std::slice::from_ref(person);
        add_to_list(&mut change, &host.0, &room.0, person, &accounts).await?;
        if let Some(refusal) = is_full(&mut change, room).await? {
            return Ok(Err(refusal));
        }
        change.commit().await?;
        Ok(Ok(()))
    }

    /// Changes the mark of somebody on the list.
    pub async fn set_invited(
        &self,
        room: &RoomId,
        invited: &InvitedId,
        co_host: bool,
    ) -> sqlx::Result<Result<(), ListRefusal>> {
        let mut change = self.0.begin().await?;
        lock_room(&mut change, room).await?;
        let marked = sqlx::query("update invited set co_host = $3 where room_id = $1 and id = $2")
            .bind(&room.0)
            .bind(&invited.0)
            .bind(co_host)
            .execute(&mut *change)
            .await?;
        if marked.rows_affected() == 0 {
            return Ok(Err(ListRefusal::NotThere));
        }
        if let Some(refusal) = is_full(&mut change, room).await? {
            return Ok(Err(refusal));
        }
        change.commit().await?;
        Ok(Ok(()))
    }

    pub async fn remove_invited(
        &self,
        room: &RoomId,
        invited: &InvitedId,
    ) -> sqlx::Result<Result<(), ListRefusal>> {
        let mut change = self.0.begin().await?;
        lock_room(&mut change, room).await?;
        let removed = sqlx::query("delete from invited where room_id = $1 and id = $2")
            .bind(&room.0)
            .bind(&invited.0)
            .execute(&mut *change)
            .await?;
        change.commit().await?;
        Ok(match removed.rows_affected() {
            0 => Err(ListRefusal::NotThere),
            _ => Ok(()),
        })
    }

    /// Gives the room a new link. What the old one gave ends: all requests to come in, and the sessions of
    /// everybody who is not `inside`. Returns the guests among those.
    pub async fn replace_invite(
        &self,
        room: &RoomId,
        by: &AccountId,
        inside: &[ParticipantId],
    ) -> sqlx::Result<Vec<ParticipantId>> {
        again(|| self.try_to_replace_invite(room, by, inside)).await
    }

    async fn try_to_replace_invite(
        &self,
        room: &RoomId,
        by: &AccountId,
        inside: &[ParticipantId],
    ) -> sqlx::Result<Vec<ParticipantId>> {
        let mut change = self.0.begin().await?;
        // Otherwise a request that is just being made would survive.
        lock_room(&mut change, room).await?;
        sqlx::query("delete from entry_requests where room_id = $1")
            .bind(&room.0)
            .execute(&mut *change)
            .await?;
        sqlx::query(
            "update rooms set invite = $2, invite_replaced_by = $3, invite_replaced_at = now()
             where id = $1",
        )
        .bind(&room.0)
        .bind(new_token())
        .bind(&by.0)
        .execute(&mut *change)
        .await?;
        let guests: Vec<String> = sqlx::query_scalar(
            "with ended as (
                 delete from sessions using participants
                 where participant_id = participants.id and room_id = $1
                     and participant_id <> all($2)
                 returning participants.id, login
             )
             select ended.id from ended left join working_logins on token_hash = login
             where role_of(account_id, $1) = 'guest'",
        )
        .bind(&room.0)
        .bind(ids(inside))
        .fetch_all(&mut *change)
        .await?;
        change.commit().await?;
        Ok(guests.into_iter().map(ParticipantId).collect())
    }

    /// Ends the session of a participant. Somebody who came in under a login goes with all devices of the
    /// account, and leaves the list of invited people. Returns everybody who has to leave the media room.
    pub async fn remove_person(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        asked_by: Role,
        guest_entry: Option<GuestEntry>,
    ) -> sqlx::Result<Result<Vec<ParticipantId>, RemovalRefusal>> {
        again(|| self.try_to_remove_person(room, participant, asked_by, guest_entry)).await
    }

    async fn try_to_remove_person(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        asked_by: Role,
        guest_entry: Option<GuestEntry>,
    ) -> sqlx::Result<Result<Vec<ParticipantId>, RemovalRefusal>> {
        let mut change = self.0.begin().await?;
        lock_room(&mut change, room).await?;
        let person: Option<(Option<String>, String)> = sqlx::query_as(
            "select account_id, role_of(account_id, $1)
             from participants left join working_logins on token_hash = login
             where participants.id = $2 and room_id = $1",
        )
        .bind(&room.0)
        .bind(&participant.0)
        .fetch_optional(&mut *change)
        .await?;
        let Some((account, role)) = person else {
            return Ok(Err(RemovalRefusal::Unknown));
        };
        if !asked_by.can_remove(from_text(role)?) {
            return Ok(Err(RemovalRefusal::OutOfReach));
        }
        sqlx::query("delete from invited where room_id = $1 and account_id = $2")
            .bind(&room.0)
            .bind(&account)
            .execute(&mut *change)
            .await?;
        sqlx::query(
            "delete from entry_requests using logins
             where login = logins.token_hash and room_id = $1 and logins.account_id = $2",
        )
        .bind(&room.0)
        .bind(&account)
        .execute(&mut *change)
        .await?;
        let gone: Vec<String> = sqlx::query_scalar(
            "with gone as (
                 select participants.id
                 from participants left join logins on logins.token_hash = login
                 where room_id = $1 and (participants.id = $2 or logins.account_id = $3)
             ), ended as (
                 delete from sessions using gone where participant_id = gone.id
             )
             select id from gone",
        )
        .bind(&room.0)
        .bind(&participant.0)
        .bind(&account)
        .fetch_all(&mut *change)
        .await?;
        if let Some(guest_entry) = guest_entry {
            super::entry::change_guest_entry(&mut change, room, guest_entry).await?;
        }
        change.commit().await?;
        Ok(Ok(gone.into_iter().map(ParticipantId).collect()))
    }

    /// What everybody in the room is told. None if there is no such room.
    pub async fn settings(
        &self,
        room: &RoomId,
    ) -> sqlx::Result<Option<(RecordingAccess, GuestEntry)>> {
        let row: Option<(String, String)> =
            sqlx::query_as("select recording_access, guest_entry from rooms where id = $1")
                .bind(&room.0)
                .fetch_optional(&self.0)
                .await?;
        row.map(|(access, entry)| Ok((from_text(access)?, from_text(entry)?)))
            .transpose()
    }

    pub async fn set_recording_access(
        &self,
        room: &RoomId,
        access: RecordingAccess,
    ) -> sqlx::Result<()> {
        sqlx::query("update rooms set recording_access = $2 where id = $1")
            .bind(&room.0)
            .bind(to_text(&access))
            .execute(&self.0)
            .await?;
        Ok(())
    }
}

fn ids(people: &[ParticipantId]) -> Vec<&str> {
    people.iter().map(|person| &*person.0).collect()
}

fn meeting_row(row: &PgRow) -> sqlx::Result<MeetingRow> {
    let millis = |column| Ok::<_, sqlx::Error>(UnixMillis(row.try_get::<i64, _>(column)? as u64));
    let role: Role = word(row, "role")?;
    let room = room(row)?;
    let control = if role.can_manage_entry() {
        let Json(mut invited): Json<Vec<InvitedPerson>> = row.try_get("invited")?;
        for email in invited.iter_mut().filter_map(|one| one.email.as_mut()) {
            *email = readable(email);
        }
        let replacer: Option<String> = row.try_get("replacer_id")?;
        let link_replaced = match replacer {
            None => None,
            Some(id) => Some(LinkReplaced {
                by: Person {
                    id: AccountId(id),
                    display_name: row.try_get("replacer_name")?,
                },
                at: millis("replaced_at")?,
            }),
        };
        Some(MeetingControl {
            guest_entry: room.guest_entry,
            invited,
            link_replaced,
            waiting: row.try_get::<i64, _>("waiting")? as u32,
        })
    } else {
        None
    };
    Ok(MeetingRow {
        created_at: millis("created_at")?,
        last_used_at: millis("last_used_at")?,
        role,
        host: Person {
            id: AccountId(row.try_get("host_id")?),
            display_name: row.try_get("host_name")?,
        },
        has_texts: row.try_get("has_texts")?,
        control,
        room,
    })
}
