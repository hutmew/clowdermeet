use clowdermeet_protocol::{
    EntryRequest, EntryRequestId, GuestEntry, InviteToken, LoginToken, RequestToken, RoomId,
    UnixMillis,
};
use sqlx::{PgConnection, Row};

use super::meetings::{lock_room, lock_room_of, role_with};
use super::{Store, again, hash, new_id, new_token, to_text, word};
use crate::entry::entry_for;

/// How many requests of one meeting can have a place. One that waits has one, and for one more minute one
/// that was refused or taken back, so that nobody can fill the list faster than people can read it.
const MAX_WAITING: i64 = 20;

/// Why somebody cannot ask to come in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskRefusal {
    UnknownLink,
    /// They can come in without asking.
    NotNeeded,
    Closed,
    Full,
}

/// What has become of a request. One that has ended or was taken back is no longer there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestState {
    Waiting,
    LetIn,
    Refused,
}

#[derive(Clone, Debug)]
pub struct Checked {
    pub room: RoomId,
    /// What it takes for whoever asks.
    pub entry: GuestEntry,
    pub request: Option<RequestState>,
}

/// Those who wait get in with `open`. With `closed` all requests are gone, also those that were let in.
pub(super) async fn change_guest_entry(
    change: &mut PgConnection,
    room: &RoomId,
    guest_entry: GuestEntry,
) -> sqlx::Result<()> {
    sqlx::query("update rooms set guest_entry = $2 where id = $1")
        .bind(&room.0)
        .bind(to_text(&guest_entry))
        .execute(&mut *change)
        .await?;
    let requests = match guest_entry {
        GuestEntry::Open => {
            "update entry_requests set state = 'let_in', decided_at = now()
             where room_id = $1 and state = 'waiting'
                 and id in (select id from waiting_requests where room_id = $1)"
        }
        GuestEntry::Ask => return Ok(()),
        GuestEntry::Closed => "delete from entry_requests where room_id = $1",
    };
    sqlx::query(requests)
        .bind(&room.0)
        .execute(&mut *change)
        .await?;
    Ok(())
}

impl Store {
    /// Asks to come in. A login has one request that waits: an earlier one is taken back.
    pub async fn ask(
        &self,
        invite: &InviteToken,
        login: Option<&LoginToken>,
        display_name: &str,
    ) -> sqlx::Result<Result<RequestToken, AskRefusal>> {
        again(|| self.try_to_ask(invite, login, display_name)).await
    }

    async fn try_to_ask(
        &self,
        invite: &InviteToken,
        login: Option<&LoginToken>,
        display_name: &str,
    ) -> sqlx::Result<Result<RequestToken, AskRefusal>> {
        let mut change = self.0.begin().await?;
        let Some(room) = lock_room_of(&mut change, invite).await? else {
            return Ok(Err(AskRefusal::UnknownLink));
        };
        let (role, _) = role_with(&mut change, login, &room.id).await?;
        match entry_for(role, room.guest_entry) {
            GuestEntry::Open => return Ok(Err(AskRefusal::NotNeeded)),
            GuestEntry::Ask => {}
            GuestEntry::Closed => return Ok(Err(AskRefusal::Closed)),
        }
        let login = login.map(|login| hash(&login.0));
        sqlx::query(
            "update entry_requests set state = 'taken_back', decided_at = now()
             where room_id = $1 and state = 'waiting'
                 and login = (select token_hash from working_logins where token_hash = $2)",
        )
        .bind(&room.id.0)
        .bind(login)
        .execute(&mut *change)
        .await?;
        let places_taken: i64 = sqlx::query_scalar(
            "select (select count(*) from waiting_requests where room_id = $1)
                 + (select count(*) from entry_requests
                    where room_id = $1 and state in ('refused', 'taken_back')
                        and decided_at > now() - interval '1 minute')",
        )
        .bind(&room.id.0)
        .fetch_one(&mut *change)
        .await?;
        if places_taken >= MAX_WAITING {
            // The earlier one of this login goes on waiting.
            return Ok(Err(AskRefusal::Full));
        }
        let token = new_token();
        sqlx::query(
            "insert into entry_requests (id, room_id, token_hash, display_name, login)
             values ($1, $2, $3, $4, (select token_hash from working_logins where token_hash = $5))",
        )
        .bind(new_id())
        .bind(&room.id.0)
        .bind(hash(&token))
        .bind(display_name)
        .bind(login)
        .execute(&mut *change)
        .await?;
        change.commit().await?;
        Ok(Ok(RequestToken(token)))
    }

    /// Notes that somebody still waits, and under which login, and returns how it stands. None if no meeting
    /// has this link.
    pub async fn check_request(
        &self,
        invite: &InviteToken,
        login: Option<&LoginToken>,
        request: &RequestToken,
    ) -> sqlx::Result<Option<Checked>> {
        let login = login.map(|login| hash(&login.0));
        // Also for somebody who does not have to wait any more: then the login takes them off the list.
        again(|| {
            sqlx::query(
                "update entry_requests
                 set seen_at = now(),
                     login = (select token_hash from working_logins where token_hash = $3)
                 where token_hash = $2 and room_id = (select id from rooms where invite = $1)
                     and state = 'waiting' and seen_at > now() - interval '2 minutes'
                     and asked_at > now() - interval '1 hour'",
            )
            .bind(&invite.0)
            .bind(hash(&request.0))
            .bind(login)
            .execute(&self.0)
        })
        .await?;
        // One look at everything, so that the parts belong together.
        let row = sqlx::query(
            "select rooms.id as room_id, guest_entry, role_of(account_id, rooms.id) as role,
                 case
                     when state = 'waiting' and seen_at > now() - interval '2 minutes'
                         and asked_at > now() - interval '1 hour' then state
                     when state = 'let_in' and decided_at > now() - interval '10 minutes' then state
                     when state = 'refused' then state
                 end as state
             from rooms
             left join entry_requests
                 on entry_requests.token_hash = $2 and entry_requests.room_id = rooms.id
             left join working_logins on working_logins.token_hash = $3
             where invite = $1",
        )
        .bind(&invite.0)
        .bind(hash(&request.0))
        .bind(login)
        .fetch_optional(&self.0)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let request = match row.try_get::<Option<&str>, _>("state")? {
            Some("waiting") => Some(RequestState::Waiting),
            Some("let_in") => Some(RequestState::LetIn),
            Some("refused") => Some(RequestState::Refused),
            _ => None,
        };
        Ok(Some(Checked {
            room: RoomId(row.try_get("room_id")?),
            entry: entry_for(word(&row, "role")?, word(&row, "guest_entry")?),
            request,
        }))
    }

    /// False if no meeting has this link. Succeeds too if there is no such request.
    pub async fn withdraw_request(
        &self,
        invite: &InviteToken,
        request: &RequestToken,
    ) -> sqlx::Result<bool> {
        let room: Option<String> = sqlx::query_scalar("select id from rooms where invite = $1")
            .bind(&invite.0)
            .fetch_optional(&self.0)
            .await?;
        let Some(room) = room else {
            return Ok(false);
        };
        sqlx::query(
            "update entry_requests set state = 'taken_back', decided_at = now()
             where token_hash = $1 and room_id = $2 and state in ('waiting', 'let_in')",
        )
        .bind(hash(&request.0))
        .bind(room)
        .execute(&self.0)
        .await?;
        Ok(true)
    }

    /// Who waits, the first one first.
    pub async fn requests(&self, room: &RoomId) -> sqlx::Result<Vec<EntryRequest>> {
        let rows: Vec<(String, String, Option<String>, i64)> = sqlx::query_as(
            "select waiting_requests.id, waiting_requests.display_name, accounts.display_name,
                 (extract(epoch from asked_at) * 1000)::bigint
             from waiting_requests left join accounts on accounts.id = account_id
             where room_id = $1 order by asked_at, waiting_requests.id",
        )
        .bind(&room.0)
        .fetch_all(&self.0)
        .await?;
        let request = |(id, display_name, account_name, asked_at)| EntryRequest {
            id: EntryRequestId(id),
            display_name,
            account_name,
            asked_at: UnixMillis(asked_at as u64),
        };
        Ok(rows.into_iter().map(request).collect())
    }

    /// Skips those that nobody waits for any more, and those of other meetings.
    pub async fn answer_requests(
        &self,
        room: &RoomId,
        requests: &[EntryRequestId],
        let_in: bool,
    ) -> sqlx::Result<()> {
        let ids: Vec<&str> = requests.iter().map(|request| &*request.0).collect();
        again(async || {
            let mut change = self.0.begin().await?;
            // Of two answers at the same moment the first one counts.
            lock_room(&mut change, room).await?;
            sqlx::query(
                "update entry_requests set state = $3, decided_at = now()
                 where room_id = $1 and id = any($2) and state = 'waiting'
                     and id in (select id from waiting_requests where room_id = $1)",
            )
            .bind(&room.0)
            .bind(&ids)
            .bind(if let_in { "let_in" } else { "refused" })
            .execute(&mut *change)
            .await?;
            change.commit().await
        })
        .await
    }

    /// Touches nobody who is in the call.
    pub async fn set_guest_entry(
        &self,
        room: &RoomId,
        guest_entry: GuestEntry,
    ) -> sqlx::Result<()> {
        again(async || {
            let mut change = self.0.begin().await?;
            lock_room(&mut change, room).await?;
            change_guest_entry(&mut change, room, guest_entry).await?;
            change.commit().await
        })
        .await
    }
}
