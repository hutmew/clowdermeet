use std::collections::{HashMap, HashSet};
use std::time::Duration;

use clowdermeet_protocol::{
    AccountId, GuestEntry, InviteToken, InvitedAccount, InvitedPerson, LinkReplaced, LoginToken,
    MAX_CO_HOSTS, MAX_INVITED, MeetingControl, ParticipantId, Person, RecordingAccess,
    RequestToken, Role, RoomId, SessionToken, UnixMillis,
};
use sqlx::postgres::PgRow;
use sqlx::types::Json;
use sqlx::{PgConnection, Row};

use super::{Store, again, from_text, hash, new_id, new_token, to_text, word};
use crate::entry::may_come_in;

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
    pub invited: &'a [InvitedAccount],
    pub guest_entry: GuestEntry,
    pub recording_access: RecordingAccess,
}

/// Why the list of invited people cannot be like this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListRefusal {
    /// There is no such account.
    Unknown,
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
    ) -> sqlx::Result<Result<RoomId, ListRefusal>> {
        let NewRoom { invited, .. } = new;
        if invited.len() > MAX_INVITED {
            return Ok(Err(ListRefusal::TooMany));
        }
        if invited.iter().filter(|person| person.co_host).count() > MAX_CO_HOSTS {
            return Ok(Err(ListRefusal::TooManyCoHosts));
        }
        if invited.iter().any(|person| person.account_id == *owner) {
            return Ok(Err(ListRefusal::IsHost));
        }
        let mut seen = HashSet::new();
        if !invited.iter().all(|person| seen.insert(&person.account_id)) {
            return Ok(Err(ListRefusal::Twice));
        }

        let id = new_id();
        let mut change = self.0.begin().await?;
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
        let ids: Vec<&str> = invited.iter().map(|person| &*person.account_id.0).collect();
        let marks: Vec<bool> = invited.iter().map(|person| person.co_host).collect();
        let added = sqlx::query(
            "insert into invited (room_id, account_id, co_host)
             select $1, accounts.id, co_host
             from unnest($2::text[], $3::boolean[]) as person(id, co_host)
             join accounts on accounts.id = person.id",
        )
        .bind(&id)
        .bind(&ids)
        .bind(&marks)
        .execute(&mut *change)
        .await?;
        if added.rows_affected() < invited.len() as u64 {
            return Ok(Err(ListRefusal::Unknown));
        }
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
                (select coalesce(
                    jsonb_agg(
                        jsonb_build_object(
                            'person', jsonb_build_object('id', id, 'display_name', display_name),
                            'co_host', co_host)
                        order by display_name, id),
                    '[]')
                 from invited join accounts on accounts.id = account_id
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
    /// was let in, its name counts, because the host has decided by it.
    pub async fn add_participant(
        &self,
        invite: &InviteToken,
        display_name: &str,
        login: Option<&LoginToken>,
        request: Option<&RequestToken>,
        ttl: Duration,
    ) -> sqlx::Result<Result<Arrival, Refusal>> {
        again(|| self.try_to_add_participant(invite, display_name, login, request, ttl)).await
    }

    async fn try_to_add_participant(
        &self,
        invite: &InviteToken,
        display_name: &str,
        login: Option<&LoginToken>,
        request: Option<&RequestToken>,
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

        let (id, session) = (new_id(), new_token());
        sqlx::query(
            "insert into participants (id, room_id, display_name, login)
             values ($1, $2, $3, (select token_hash from working_logins where token_hash = $4))",
        )
        .bind(&id)
        .bind(&room.id.0)
        .bind(&display_name)
        .bind(login.map(|login| hash(&login.0)))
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
    /// nothing.
    pub async fn come_back(
        &self,
        member: &Member,
        login: Option<&LoginToken>,
    ) -> sqlx::Result<Result<Arrival, Refusal>> {
        again(|| self.try_to_come_back(member, login)).await
    }

    async fn try_to_come_back(
        &self,
        member: &Member,
        login: Option<&LoginToken>,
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
        sqlx::query(
            "update participants
             set login = (select token_hash from working_logins where token_hash = $2) where id = $1",
        )
        .bind(&member.participant_id.0)
        .bind(login.map(|login| hash(&login.0)))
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

    /// Puts an account on the list, or changes its mark.
    pub async fn set_invited(
        &self,
        room: &RoomId,
        account: &AccountId,
        co_host: bool,
    ) -> sqlx::Result<Result<(), ListRefusal>> {
        let mut change = self.0.begin().await?;
        lock_room(&mut change, room).await?;
        let is_host: Option<bool> = sqlx::query_scalar(
            "select exists (select from rooms where id = $1 and owner_id = accounts.id)
             from accounts where id = $2",
        )
        .bind(&room.0)
        .bind(&account.0)
        .fetch_optional(&mut *change)
        .await?;
        match is_host {
            None => return Ok(Err(ListRefusal::Unknown)),
            Some(true) => return Ok(Err(ListRefusal::IsHost)),
            Some(false) => {}
        }
        sqlx::query(
            "insert into invited (room_id, account_id, co_host) values ($1, $2, $3)
             on conflict (room_id, account_id) do update set co_host = excluded.co_host",
        )
        .bind(&room.0)
        .bind(&account.0)
        .bind(co_host)
        .execute(&mut *change)
        .await?;
        let (people, co_hosts): (i64, i64) = sqlx::query_as(
            "select count(*), count(*) filter (where co_host) from invited where room_id = $1",
        )
        .bind(&room.0)
        .fetch_one(&mut *change)
        .await?;
        if people > MAX_INVITED as i64 {
            return Ok(Err(ListRefusal::TooMany));
        }
        if co_hosts > MAX_CO_HOSTS as i64 {
            return Ok(Err(ListRefusal::TooManyCoHosts));
        }
        change.commit().await?;
        Ok(Ok(()))
    }

    pub async fn remove_invited(&self, room: &RoomId, account: &AccountId) -> sqlx::Result<()> {
        let mut change = self.0.begin().await?;
        lock_room(&mut change, room).await?;
        sqlx::query("delete from invited where room_id = $1 and account_id = $2")
            .bind(&room.0)
            .bind(&account.0)
            .execute(&mut *change)
            .await?;
        change.commit().await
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
        let Json(invited): Json<Vec<InvitedPerson>> = row.try_get("invited")?;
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
        control,
        room,
    })
}
