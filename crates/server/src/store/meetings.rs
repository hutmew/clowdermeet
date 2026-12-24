use std::time::Duration;

use clowdermeet_protocol::{
    InviteToken, ParticipantId, RecordingAccess, Role, RoomId, SessionToken,
};

use super::{Store, from_text, hash, new_id, new_token, to_text};

#[derive(Clone, Debug)]
pub struct Room {
    pub id: RoomId,
    pub title: String,
    pub recording_access: RecordingAccess,
}

#[derive(Clone, Debug)]
pub struct Invitation {
    pub room: Room,
    pub role: Role,
}

/// Who a session token belongs to.
#[derive(Clone, Debug)]
pub struct Member {
    pub session: SessionToken,
    pub participant_id: ParticipantId,
    pub display_name: String,
    pub role: Role,
    pub room: Room,
}

impl Store {
    pub async fn create_room(&self, room: &Room) -> sqlx::Result<()> {
        sqlx::query("insert into rooms (id, title, recording_access) values ($1, $2, $3)")
            .bind(&room.id.0)
            .bind(&room.title)
            .bind(to_text(&room.recording_access))
            .execute(&self.0)
            .await?;
        Ok(())
    }

    /// `name` is for whom it is, if it is not for everybody.
    pub async fn add_invite(
        &self,
        room: &RoomId,
        role: Role,
        name: Option<&str>,
        ttl: Duration,
    ) -> sqlx::Result<InviteToken> {
        let token = new_token();
        sqlx::query(
            "insert into invites (token_hash, room_id, role, name, expires_at)
             values ($1, $2, $3, $4, now() + $5)",
        )
        .bind(hash(&token))
        .bind(&room.0)
        .bind(to_text(&role))
        .bind(name)
        .bind(ttl)
        .execute(&self.0)
        .await?;
        Ok(InviteToken(token))
    }

    pub async fn invite(&self, token: &InviteToken) -> sqlx::Result<Option<Invitation>> {
        let row: Option<(String, String, String, String)> = sqlx::query_as(
            "select rooms.id, title, recording_access, role
             from invites join rooms on rooms.id = room_id
             where token_hash = $1 and expires_at > now()",
        )
        .bind(hash(&token.0))
        .fetch_optional(&self.0)
        .await?;
        let Some((id, title, recording_access, role)) = row else {
            return Ok(None);
        };
        Ok(Some(Invitation {
            room: Room {
                id: RoomId(id),
                title,
                recording_access: from_text(recording_access)?,
            },
            role: from_text(role)?,
        }))
    }

    pub async fn add_participant(
        &self,
        Invitation { room, role }: Invitation,
        display_name: String,
        ttl: Duration,
    ) -> sqlx::Result<Member> {
        let (id, token) = (new_id(), new_token());
        sqlx::query(
            "with participant as (
                 insert into participants (id, room_id, role, display_name) values ($1, $2, $3, $4)
             )
             insert into sessions (participant_id, token_hash, expires_at) values ($1, $5, now() + $6)",
        )
        .bind(&id)
        .bind(&room.id.0)
        .bind(to_text(&role))
        .bind(&display_name)
        .bind(hash(&token))
        .bind(ttl)
        .execute(&self.0)
        .await?;
        Ok(Member {
            session: SessionToken(token),
            participant_id: ParticipantId(id),
            display_name,
            role,
            room,
        })
    }

    pub async fn member(&self, session: SessionToken) -> sqlx::Result<Option<Member>> {
        let row: Option<(String, String, String, String, String, String)> = sqlx::query_as(
            "select participants.id, display_name, role, rooms.id, title, recording_access
             from sessions
             join participants on participants.id = participant_id
             join rooms on rooms.id = room_id
             where token_hash = $1 and expires_at > now()",
        )
        .bind(hash(&session.0))
        .fetch_optional(&self.0)
        .await?;
        let Some((id, display_name, role, room, title, recording_access)) = row else {
            return Ok(None);
        };
        Ok(Some(Member {
            session,
            participant_id: ParticipantId(id),
            display_name,
            role: from_text(role)?,
            room: Room {
                id: RoomId(room),
                title,
                recording_access: from_text(recording_access)?,
            },
        }))
    }

    pub async fn renew_session(&self, session: &SessionToken, ttl: Duration) -> sqlx::Result<()> {
        sqlx::query("update sessions set expires_at = now() + $2 where token_hash = $1")
            .bind(hash(&session.0))
            .bind(ttl)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    /// Removes the links and sessions that have expired, whoever cannot come back any more, and rooms that
    /// nobody can enter and that have no recordings.
    pub async fn remove_expired(&self) -> sqlx::Result<()> {
        for query in [
            "delete from invites where expires_at <= now()",
            "delete from sessions where expires_at <= now()",
            "delete from participants
             where not exists (select from sessions where participant_id = participants.id)",
            // Not a room that is just being made and has no links yet.
            "delete from rooms
             where created_at < now() - interval '1 day'
                 and not exists (select from invites where room_id = rooms.id)
                 and not exists (select from participants where room_id = rooms.id)
                 and not exists (select from recordings where room_id = rooms.id)",
        ] {
            sqlx::query(query).execute(&self.0).await?;
        }
        Ok(())
    }

    /// None if there is no such room.
    pub async fn recording_access(&self, room: &RoomId) -> sqlx::Result<Option<RecordingAccess>> {
        let access: Option<String> =
            sqlx::query_scalar("select recording_access from rooms where id = $1")
                .bind(&room.0)
                .fetch_optional(&self.0)
                .await?;
        access.map(from_text).transpose()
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
