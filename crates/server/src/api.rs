//! The HTTP routes about rooms and the people in them. Those about recordings are in `media`.

use std::sync::Arc;

use ai_meet_protocol::{
    CreateRoomRequest, CreateRoomResponse, ErrorCode, Invite, InviteInfo, InviteToken, JoinRequest,
    JoinResponse, NamedInvite, ParticipantAttributes, RecordingAccessSetting, Role, RoomId,
    RoomInvites,
};
use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{any, get, post, put};
use axum::{Json, Router};

use crate::App;
use crate::http::{Failure, body, require_control, require_room};
use crate::media;
use crate::store::{Invitation, Member, Room, new_id};
use crate::web;

const MAX_NAME_CHARS: usize = 64;
const MAX_TITLE_CHARS: usize = 200;
const MAX_CO_HOSTS: usize = 10;

/// Who may use which route is written down in crates/protocol/src/lib.rs.
pub fn router(app: Arc<App>) -> Router {
    let unknown = any(async || Failure::new(ErrorCode::NotFound, "no such address"));
    Router::new()
        .route("/api/rooms", post(create_room))
        .route("/api/invites/{invite}", get(invite_info))
        .route("/api/invites/{invite}/join", post(join))
        .route("/api/rooms/{room_id}/rejoin", post(rejoin))
        .route("/api/rooms/{room_id}/guest-invites", post(invite_guests))
        .route(
            "/api/rooms/{room_id}/recording-access",
            put(set_recording_access),
        )
        .route("/api/livekit/webhook", post(webhook))
        .merge(media::routes())
        .route("/api/{*unknown}", unknown)
        .merge(web::pages(&app.config.web_dir))
        .with_state(app)
}

fn text(value: &str, what: &str, max_chars: usize) -> Result<String, Failure> {
    let value = value.trim();
    let count = value.chars().count();
    if count == 0 || count > max_chars || value.chars().any(char::is_control) {
        return Err(Failure::new(
            ErrorCode::InvalidRequest,
            format!("{what} needs 1 to {max_chars} characters"),
        ));
    }
    Ok(value.to_owned())
}

/// `name` is for whom the link is, if it is not for everybody.
async fn new_invite(
    app: &App,
    room: &RoomId,
    role: Role,
    name: Option<&str>,
) -> Result<Invite, Failure> {
    let ttl = app.config.invite_ttl;
    let token = app.store.add_invite(room, role, name, ttl).await?;
    let origin = app.config.web_origin.trim_end_matches('/');
    let url = format!("{origin}/join/{}", token.0);
    Ok(Invite { token, url })
}

async fn create_room(
    State(app): State<Arc<App>>,
    request: Result<Json<CreateRoomRequest>, JsonRejection>,
) -> Result<Json<CreateRoomResponse>, Failure> {
    let request = body(request)?;
    let title = text(&request.title, "title", MAX_TITLE_CHARS)?;
    let host_name = text(&request.host_name, "host_name", MAX_NAME_CHARS)?;
    if request.co_host_names.len() > MAX_CO_HOSTS {
        return Err(Failure::new(ErrorCode::InvalidRequest, "too many co-hosts"));
    }
    let co_host_names = request
        .co_host_names
        .iter()
        .map(|name| text(name, "a co-host name", MAX_NAME_CHARS))
        .collect::<Result<Vec<_>, _>>()?;

    let room = Room {
        id: RoomId(new_id()),
        title,
        recording_access: request.recording_access,
    };
    app.store.create_room(&room).await?;
    let named = async |name: String, role| {
        let Invite { token, url } = new_invite(&app, &room.id, role, Some(&name)).await?;
        Ok::<_, Failure>(NamedInvite { name, token, url })
    };
    let host = named(host_name, Role::Host).await?;
    let mut co_hosts = Vec::new();
    for name in co_host_names {
        co_hosts.push(named(name, Role::CoHost).await?);
    }
    let guest = new_invite(&app, &room.id, Role::Guest, None).await?;
    Ok(Json(CreateRoomResponse {
        room_id: room.id,
        invites: RoomInvites {
            host,
            co_hosts,
            guest,
        },
    }))
}

/// What is in the address where the token should be. A broken link may not even be text there.
type InvitePath = Result<Path<String>, PathRejection>;

async fn invitation(app: &App, invite: InvitePath) -> Result<Invitation, Failure> {
    let missing = || Failure::new(ErrorCode::NotFound, "this invite does not work");
    let Path(invite) = invite.map_err(|_| missing())?;
    let invitation = app.store.invite(&InviteToken(invite)).await?;
    invitation.ok_or_else(missing)
}

async fn invite_info(
    State(app): State<Arc<App>>,
    invite: InvitePath,
) -> Result<Json<InviteInfo>, Failure> {
    let Invitation { room, role } = invitation(&app, invite).await?;
    Ok(Json(InviteInfo {
        recording_active: app.control.state(&room.id).is_active(),
        room_title: room.title,
        role,
    }))
}

async fn join(
    State(app): State<Arc<App>>,
    invite: InvitePath,
    request: Result<Json<JoinRequest>, JsonRejection>,
) -> Result<impl IntoResponse, Failure> {
    let invitation = invitation(&app, invite).await?;
    let name = text(&body(request)?.display_name, "display_name", MAX_NAME_CHARS)?;
    prepare_room(&app, &invitation.room.id).await?;
    let ttl = app.config.session_ttl;
    let member = app.store.add_participant(invitation, name, ttl).await?;
    admit(&app, member)
}

async fn rejoin(
    State(app): State<Arc<App>>,
    member: Member,
    Path(room_id): Path<String>,
) -> Result<impl IntoResponse, Failure> {
    require_room(&member, &RoomId(room_id))?;
    prepare_room(&app, &member.room.id).await?;
    let ttl = app.config.session_ttl;
    app.store.renew_session(&member.session, ttl).await?;
    admit(&app, member)
}

async fn prepare_room(app: &App, room: &RoomId) -> Result<(), Failure> {
    app.control.prepare_room(room).await.map_err(|error| {
        tracing::warn!(%error, "cannot prepare the room");
        Failure::new(ErrorCode::Unavailable, "the media server does not answer")
    })
}

/// Lets somebody into the media room.
fn admit(app: &App, member: Member) -> Result<impl IntoResponse + use<>, Failure> {
    let cookie = media::file_cookie(&member, &app.config);
    let Member {
        session,
        participant_id,
        display_name,
        role,
        room,
    } = member;
    let attributes = ParticipantAttributes { role };
    let livekit_token = app
        .media
        .join_token(&room.id, &participant_id, &display_name, &attributes)
        .map_err(Failure::internal)?;
    let response = JoinResponse {
        recording: app.control.state(&room.id),
        recording_access: room.recording_access,
        room_id: room.id,
        room_title: room.title,
        participant_id,
        role,
        session_token: session,
        livekit_url: app.config.livekit_url.clone(),
        livekit_token,
    };
    Ok(([(header::SET_COOKIE, cookie)], Json(response)))
}

async fn invite_guests(
    State(app): State<Arc<App>>,
    member: Member,
    Path(room_id): Path<String>,
) -> Result<Json<Invite>, Failure> {
    let room_id = RoomId(room_id);
    require_control(&member, &room_id)?;
    let invite = new_invite(&app, &room_id, Role::Guest, None).await?;
    Ok(Json(invite))
}

async fn set_recording_access(
    State(app): State<Arc<App>>,
    member: Member,
    Path(room_id): Path<String>,
    request: Result<Json<RecordingAccessSetting>, JsonRejection>,
) -> Result<Json<RecordingAccessSetting>, Failure> {
    let room_id = RoomId(room_id);
    require_room(&member, &room_id)?;
    if !member.role.can_change_recording_access() {
        return Err(Failure::new(ErrorCode::Forbidden, "only for the host"));
    }
    let setting = body(request)?;
    app.store
        .set_recording_access(&room_id, setting.recording_access)
        .await?;
    // The server obeys it already. Asking again tells the room again.
    app.control.announce(&room_id).await.map_err(|_| {
        Failure::new(
            ErrorCode::Unavailable,
            "saved, but the media server does not answer, so the room was not told",
        )
    })?;
    Ok(Json(setting))
}

async fn webhook(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    body: String,
) -> Result<StatusCode, Failure> {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let event = app
        .media
        .read_webhook(&body, authorization)
        .map_err(|error| Failure::new(ErrorCode::Unauthorized, error.to_string()))?;
    if let Some(event) = event {
        app.control.on_room_event(event);
    }
    Ok(StatusCode::OK)
}
