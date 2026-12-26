//! Coming in: who may, who has to ask, and what host and co-hosts answer.

use std::sync::Arc;

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::{
    EntryAnswer, EntryDecision, EntryRequestCreated, EntryRequestForm, EntryRequestList,
    EntryRequestProof, ErrorCode, GuestEntry, GuestEntrySetting, Meeting, Role, RoomId,
};

use crate::App;
use crate::accounts::MAX_NAME_CHARS;
use crate::api::{InvitePath, invite_token, meeting, unknown_invite};
use crate::http::{Credentials, Failure, LoggedIn, Path, body, text};
use crate::store::{AskRefusal, Refusal, RequestState};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/invites/{invite}/requests", post(ask))
        .route("/api/invites/{invite}/requests/check", post(check))
        .route("/api/invites/{invite}/requests/withdraw", post(withdraw))
        .route("/api/rooms/{room_id}/requests", get(requests))
        .route("/api/rooms/{room_id}/requests/answer", post(answer))
        .route("/api/rooms/{room_id}/guest-entry", put(set_guest_entry))
}

/// What it takes to come in with this role: guest entry is for guests only.
pub fn entry_for(role: Role, guest_entry: GuestEntry) -> GuestEntry {
    match role {
        Role::Host | Role::CoHost | Role::Invited => GuestEntry::Open,
        Role::Guest => guest_entry,
    }
}

/// Who may come in. `was_let_in` is for somebody whose request was.
pub fn may_come_in(role: Role, guest_entry: GuestEntry, was_let_in: bool) -> Result<(), Refusal> {
    match entry_for(role, guest_entry) {
        GuestEntry::Open => Ok(()),
        GuestEntry::Ask if was_let_in => Ok(()),
        GuestEntry::Ask => Err(Refusal::MustAsk),
        GuestEntry::Closed => Err(Refusal::Closed),
    }
}

fn entry_closed() -> Failure {
    Failure::new(ErrorCode::EntryClosed, "guests cannot come in")
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Unknown => unknown_invite(),
            Refusal::MustAsk => Self::new(ErrorCode::MustAsk, "ask to come in first"),
            Refusal::Closed => entry_closed(),
        }
    }
}

impl From<AskRefusal> for Failure {
    fn from(refusal: AskRefusal) -> Self {
        match refusal {
            AskRefusal::UnknownLink => unknown_invite(),
            AskRefusal::NotNeeded => Self::new(ErrorCode::Conflict, "joining works without asking"),
            AskRefusal::Closed => entry_closed(),
            AskRefusal::Full => Self::new(ErrorCode::WaitingFull, "too many wait already"),
        }
    }
}

async fn ask(
    State(app): State<Arc<App>>,
    invite: InvitePath,
    who: Credentials,
    request: Result<Json<EntryRequestForm>, JsonRejection>,
) -> Result<Json<EntryRequestCreated>, Failure> {
    let invite = invite_token(invite)?;
    let name = text(&body(request)?.display_name, "display_name", MAX_NAME_CHARS)?;
    let request = app.store.ask(&invite, who.login.as_ref(), &name).await??;
    Ok(Json(EntryRequestCreated { request }))
}

async fn check(
    State(app): State<Arc<App>>,
    invite: InvitePath,
    who: Credentials,
    request: Result<Json<EntryRequestProof>, JsonRejection>,
) -> Result<Json<EntryAnswer>, Failure> {
    let invite = invite_token(invite)?;
    let request = body(request)?.request;
    let checked = app
        .store
        .check_request(&invite, who.login.as_ref(), &request)
        .await?;
    let checked = checked.ok_or_else(unknown_invite)?;
    let let_in = || EntryAnswer::LetIn {
        recording_active: app.control.state(&checked.room).is_active(),
    };
    Ok(Json(match (checked.entry, checked.request) {
        (GuestEntry::Open, _) => let_in(),
        (GuestEntry::Closed, _) => EntryAnswer::Closed,
        (GuestEntry::Ask, None) => EntryAnswer::Ended,
        (GuestEntry::Ask, Some(RequestState::Waiting)) => EntryAnswer::Waiting,
        (GuestEntry::Ask, Some(RequestState::LetIn)) => let_in(),
        (GuestEntry::Ask, Some(RequestState::Refused)) => EntryAnswer::Refused,
    }))
}

async fn withdraw(
    State(app): State<Arc<App>>,
    invite: InvitePath,
    request: Result<Json<EntryRequestProof>, JsonRejection>,
) -> Result<StatusCode, Failure> {
    let invite = invite_token(invite)?;
    let request = body(request)?.request;
    if !app.store.withdraw_request(&invite, &request).await? {
        return Err(unknown_invite());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The host and the co-hosts.
pub async fn require_entry(app: &App, who: &LoggedIn, room: &RoomId) -> Result<Role, Failure> {
    who.require(
        app,
        room,
        Role::can_manage_entry,
        "only for the host and co-hosts",
    )
    .await
}

async fn requests(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
) -> Result<Json<EntryRequestList>, Failure> {
    let room = RoomId(room_id);
    require_entry(&app, &who, &room).await?;
    let requests = app.store.requests(&room).await?;
    Ok(Json(EntryRequestList { requests }))
}

async fn answer(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
    request: Result<Json<EntryDecision>, JsonRejection>,
) -> Result<Json<EntryRequestList>, Failure> {
    let room = RoomId(room_id);
    require_entry(&app, &who, &room).await?;
    let decision = body(request)?;
    app.store
        .answer_requests(&room, &decision.requests, decision.let_in)
        .await?;
    let requests = app.store.requests(&room).await?;
    Ok(Json(EntryRequestList { requests }))
}

async fn set_guest_entry(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
    request: Result<Json<GuestEntrySetting>, JsonRejection>,
) -> Result<Json<Meeting>, Failure> {
    let room = RoomId(room_id);
    require_entry(&app, &who, &room).await?;
    let setting = body(request)?;
    app.store
        .set_guest_entry(&room, setting.guest_entry)
        .await?;
    app.control.announce_in_any_case(&room).await;
    Ok(Json(meeting(&app, &who, &room).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_entry_decides_about_guests_only() {
        use GuestEntry::{Ask, Closed, Open};
        for role in [Role::Host, Role::CoHost, Role::Invited] {
            for guest_entry in [Open, Ask, Closed] {
                assert_eq!(entry_for(role, guest_entry), Open);
                assert_eq!(may_come_in(role, guest_entry, false), Ok(()));
            }
        }
        for (guest_entry, was_let_in, expected) in [
            (Open, false, Ok(())),
            (Open, true, Ok(())),
            (Ask, false, Err(Refusal::MustAsk)),
            (Ask, true, Ok(())),
            (Closed, false, Err(Refusal::Closed)),
            (Closed, true, Err(Refusal::Closed)),
        ] {
            assert_eq!(entry_for(Role::Guest, guest_entry), guest_entry);
            assert_eq!(may_come_in(Role::Guest, guest_entry, was_let_in), expected);
        }
    }
}
