//! The HTTP routes about rooms and the people in them. Those about recordings are in `media` and `transcripts`, those
//! about accounts in `accounts` and `registering`, and those for guests who ask to come in in `entry`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::rejection::{JsonRejection, QueryRejection, StringRejection};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::{any, get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::{
    AccountId, CreateRoomRequest, ErrorCode, GuestEntry, InviteInfo, InviteToken, InvitedAddress,
    InvitedId, InvitedSetting, JoinRequest, JoinResponse, Meeting, MeetingList,
    ParticipantAttributes, PeopleList, RecordingAccessSetting, RejoinRequest, RemovalRequest, Role,
    RoomId,
};
use serde::Deserialize;
use tower_http::csrf::{CsrfLayer, ProtectionError};

use crate::App;
use crate::accounts::{self, MAX_NAME_CHARS};
use crate::entry::{self, entry_for, may_come_in, require_entry};
use crate::http::{Credentials, Failure, LoggedIn, Path, body, text};
use crate::media;
use crate::registering;
use crate::roles::turn_away;
use crate::store::{
    Arrival, Inviting, ListRefusal, MeetingRow, Member, NewRoom, Refusal, RemovalRefusal,
};
use crate::transcripts;
use crate::web;

const MAX_TITLE_CHARS: usize = 200;
/// How many meetings `GET /api/rooms` returns if it is not said, and at most.
const MEETINGS: usize = 20;
const MAX_MEETINGS: usize = 500;

/// Who may use which route is written down in crates/protocol/src/lib.rs.
pub fn router(app: Arc<App>) -> Router {
    let unknown = any(async || Failure::new(ErrorCode::NotFound, "no such address"));
    let api = Router::new()
        .route("/api/rooms", get(meetings).post(create_room))
        .route("/api/rooms/{room_id}", get(one_meeting))
        .route("/api/people", get(people))
        .route("/api/rooms/{room_id}/invited", post(invite))
        .route(
            "/api/rooms/{room_id}/invited/{invited_id}",
            put(set_invited).delete(remove_invited),
        )
        .route("/api/rooms/{room_id}/invite", post(replace_invite))
        .route("/api/rooms/{room_id}/removals", post(remove_person))
        .route(
            "/api/rooms/{room_id}/recording-access",
            put(set_recording_access),
        )
        .route("/api/rooms/{room_id}/rejoin", post(rejoin))
        .route("/api/invites/{invite}", get(invite_info))
        .route("/api/invites/{invite}/join", post(join))
        .route("/api/livekit/webhook", post(webhook))
        .merge(accounts::routes())
        .merge(registering::routes())
        .merge(entry::routes())
        .merge(media::routes())
        .merge(transcripts::routes())
        .merge(transcripts::choosing_routes())
        .route("/api/{*unknown}", unknown)
        .method_not_allowed_fallback(wrong_method)
        .layer(only_our_pages(&app));
    api.merge(web::pages(&app.config.web_dir)).with_state(app)
}

/// The header `allow`, which the router adds, has the methods that work.
async fn wrong_method() -> impl IntoResponse {
    let refused = Failure::invalid("this address is not for this method");
    (StatusCode::METHOD_NOT_ALLOWED, refused)
}

/// Refuses changes that a foreign web page asks for. A browser sends the cookies of whoever is logged in along
/// with those too, if the page is on another port of the same computer. Requests that are not from a browser,
/// like those of the desktop app and of the media server, do not say where they come from and pass.
fn only_our_pages(
    app: &App,
) -> CsrfLayer<impl Fn(ProtectionError) -> axum::response::Response + Clone + use<>> {
    CsrfLayer::new()
        .add_trusted_origin(&app.config.web_origin)
        .expect("Config::web_origin is in the form that browsers send")
        .with_rejection_response(|_| {
            Failure::new(ErrorCode::Forbidden, "not for other web pages").into_response()
        })
}

/// What is in the address where the token should be. A broken link may not even be text there.
pub type InvitePath = Result<Path<String>, Failure>;

pub fn unknown_invite() -> Failure {
    Failure::new(ErrorCode::NotFound, "this invite does not work")
}

pub fn invite_token(invite: InvitePath) -> Result<InviteToken, Failure> {
    match invite {
        Ok(Path(invite)) if !invite.contains('\0') => Ok(InviteToken(invite)),
        _ => Err(unknown_invite()),
    }
}

/// The host alone.
async fn require_host(app: &App, who: &LoggedIn, room: &RoomId) -> Result<(), Failure> {
    let may = Role::can_change_recording_access;
    who.require(app, room, may, "only for the host").await?;
    Ok(())
}

/// A meeting as whoever asks sees it now. Refused if they have no place in it.
pub async fn meeting(app: &App, who: &LoggedIn, room: &RoomId) -> Result<Meeting, Failure> {
    let row = app.store.meeting(&who.account.id, room).await?;
    let row = row.ok_or_else(Failure::not_your_room)?;
    let chosen = app.sources.of_host(&row.host.id).await?;
    Ok(with_link(app, row, chosen.speech.is_some()))
}

/// `makes_texts`: whether its host has services for that now.
fn with_link(app: &App, row: MeetingRow, makes_texts: bool) -> Meeting {
    let people_inside = app.inside().get(&row.room.id).copied().unwrap_or_default();
    Meeting {
        url: format!("{}/join/{}", app.config.web_origin, row.room.invite.0),
        room_id: row.room.id,
        title: row.room.title,
        created_at: row.created_at,
        last_used_at: row.last_used_at,
        role: row.role,
        host: row.host,
        recording_access: row.room.recording_access,
        people_inside: people_inside as u32,
        texts: makes_texts || row.has_texts,
        control: row.control,
    }
}

#[derive(Deserialize)]
struct HowMany {
    count: Option<usize>,
}

async fn meetings(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    query: Result<Query<HowMany>, QueryRejection>,
) -> Result<Json<MeetingList>, Failure> {
    let Query(query) = query.map_err(|error| Failure::invalid(error.body_text()))?;
    let count = query.count.unwrap_or(MEETINGS);
    if !(1..=MAX_MEETINGS).contains(&count) {
        return Err(Failure::invalid(format!("count is 1 to {MAX_MEETINGS}")));
    }
    let mut rows = app.store.meetings(&who.account.id, count + 1).await?;
    let more = rows.len() > count;
    rows.truncate(count);
    // Most of them have the same host.
    let mut hosts: HashMap<AccountId, bool> = HashMap::new();
    let mut meetings = Vec::with_capacity(rows.len());
    for row in rows {
        let makes_texts = match hosts.get(&row.host.id) {
            Some(makes_texts) => *makes_texts,
            None => app.sources.of_host(&row.host.id).await?.speech.is_some(),
        };
        hosts.insert(row.host.id.clone(), makes_texts);
        meetings.push(with_link(&app, row, makes_texts));
    }
    Ok(Json(MeetingList { meetings, more }))
}

async fn one_meeting(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
) -> Result<Json<Meeting>, Failure> {
    Ok(Json(meeting(&app, &who, &RoomId(room_id)).await?))
}

/// `is_full` is the code for a list with too many people.
fn why_not(refusal: ListRefusal, is_full: ErrorCode) -> Failure {
    match refusal {
        ListRefusal::NotThere => {
            Failure::new(ErrorCode::NotFound, "nobody on the list has this id")
        }
        ListRefusal::NobodyHas(email) => Failure::address_unknown(accounts::readable(&email)),
        ListRefusal::IsHost => Failure::invalid("the host has a place already"),
        ListRefusal::Twice => Failure::invalid("somebody is on the list twice"),
        ListRefusal::TooMany => Failure::new(is_full, "too many invited people"),
        ListRefusal::TooManyCoHosts => Failure::new(is_full, "too many co-hosts"),
    }
}

/// Also with an address that no mail reaches. People from before can have one, and if only theirs were taken, the
/// answer would tell who has an account. One that nobody has waits and does no harm.
fn person_to_invite(person: &InvitedAddress) -> Result<InvitedAddress, Failure> {
    let email = accounts::address(&person.email);
    Ok(InvitedAddress {
        email: email.ok_or_else(|| Failure::invalid("email is no address"))?,
        co_host: person.co_host,
    })
}

/// Whom an address can mean on this server.
fn inviting(app: &App) -> Inviting {
    if app.has_mail() {
        Inviting::Anybody
    } else {
        Inviting::PeopleWithAccounts
    }
}

/// Without mail the answer to an invitation says whether an address has an account, because nobody can prove one
/// later there. So those that are refused for that are counted.
async fn counted<T>(
    app: &App,
    who: &LoggedIn,
    people: &[InvitedAddress],
    invite: impl AsyncFnOnce(Inviting) -> sqlx::Result<Result<T, ListRefusal>>,
) -> Result<Result<T, ListRefusal>, Failure> {
    let inviting = inviting(app);
    if inviting == Inviting::Anybody || people.is_empty() {
        return Ok(invite(inviting).await?);
    }
    app.limits.invite(&who.account.id, Instant::now())?;
    let invited = invite(inviting).await;
    // Whatever else goes wrong says nothing about an address.
    if !matches!(invited, Ok(Err(ListRefusal::NobodyHas(_)))) {
        app.limits.everybody_was_there(&who.account.id);
    }
    Ok(invited?)
}

async fn create_room(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    request: Result<Json<CreateRoomRequest>, JsonRejection>,
) -> Result<Json<Meeting>, Failure> {
    let request = body(request)?;
    let title = text(&request.title, "title", MAX_TITLE_CHARS)?;
    let invited = request.invited.iter();
    let invited: Vec<_> = invited.map(person_to_invite).collect::<Result<_, _>>()?;
    let new = NewRoom {
        title: &title,
        invited: &invited,
        guest_entry: request.guest_entry,
        recording_access: request.recording_access,
    };
    let created = counted(&app, &who, &invited, async |inviting| {
        app.store.create_room(&who.account.id, new, inviting).await
    });
    let room = (created.await?).map_err(|why| why_not(why, ErrorCode::InvalidRequest))?;
    Ok(Json(meeting(&app, &who, &room).await?))
}

async fn people(State(app): State<Arc<App>>, who: LoggedIn) -> Result<Json<PeopleList>, Failure> {
    let people = app.store.people(&who.account.id, inviting(&app)).await?;
    Ok(Json(PeopleList { people }))
}

async fn invite(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
    request: Result<Json<InvitedAddress>, JsonRejection>,
) -> Result<Json<Meeting>, Failure> {
    let room = RoomId(room_id);
    require_host(&app, &who, &room).await?;
    let person = person_to_invite(&body(request)?)?;
    let people = std::slice::from_ref(&person);
    let invited = counted(&app, &who, people, async |inviting| {
        app.store
            .invite(&room, &who.account.id, &person, inviting)
            .await
    });
    (invited.await?).map_err(|why| why_not(why, ErrorCode::Conflict))?;
    app.roles_changed.notify_one();
    Ok(Json(meeting(&app, &who, &room).await?))
}

async fn set_invited(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path((room_id, invited_id)): Path<(String, String)>,
    request: Result<Json<InvitedSetting>, JsonRejection>,
) -> Result<Json<Meeting>, Failure> {
    let (room, invited) = (RoomId(room_id), InvitedId(invited_id));
    require_host(&app, &who, &room).await?;
    let InvitedSetting { co_host } = body(request)?;
    let set = app.store.set_invited(&room, &invited, co_host).await?;
    set.map_err(|why| why_not(why, ErrorCode::Conflict))?;
    app.roles_changed.notify_one();
    Ok(Json(meeting(&app, &who, &room).await?))
}

/// Whoever is in the call stays there as a guest. Taking them out is `remove_person`.
async fn remove_invited(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path((room_id, invited_id)): Path<(String, String)>,
) -> Result<Json<Meeting>, Failure> {
    let (room, invited) = (RoomId(room_id), InvitedId(invited_id));
    require_host(&app, &who, &room).await?;
    let removed = app.store.remove_invited(&room, &invited).await?;
    removed.map_err(|why| why_not(why, ErrorCode::Conflict))?;
    app.roles_changed.notify_one();
    Ok(Json(meeting(&app, &who, &room).await?))
}

/// The old link and what it gave end at once, but not for the people who are in the call.
async fn replace_invite(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
) -> Result<Json<Meeting>, Failure> {
    let room = RoomId(room_id);
    require_entry(&app, &who, &room).await?;
    let occupants = app.within_patience(app.media.occupants(&room)).await;
    let occupants = occupants.map_err(|error| {
        tracing::warn!(%room, error = %format!("{error:#}"), "cannot see who is in the call");
        Failure::new(
            ErrorCode::Unavailable,
            "the media server does not answer, nothing was changed",
        )
    })?;
    let inside: Vec<_> = occupants.people.into_keys().collect();
    let guests = app
        .store
        .replace_invite(&room, &who.account.id, &inside)
        .await?;
    turn_away(&app, &room, guests);
    Ok(Json(meeting(&app, &who, &room).await?))
}

async fn remove_person(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
    request: Result<Json<RemovalRequest>, JsonRejection>,
) -> Result<Json<Meeting>, Failure> {
    let room = RoomId(room_id);
    let asked_by = require_entry(&app, &who, &room).await?;
    let RemovalRequest {
        participant_id,
        guest_entry,
    } = body(request)?;
    let removed = app
        .store
        .remove_person(&room, &participant_id, asked_by, guest_entry)
        .await?;
    let gone = removed.map_err(|refusal| match refusal {
        RemovalRefusal::Unknown => {
            Failure::new(ErrorCode::NotFound, "nobody with this id has come in")
        }
        RemovalRefusal::OutOfReach => {
            Failure::new(ErrorCode::Forbidden, "you cannot take this person out")
        }
    })?;
    app.roles_changed.notify_one();
    turn_away(&app, &room, gone);
    if guest_entry.is_some() {
        app.control.announce_in_any_case(&room).await;
    }
    Ok(Json(meeting(&app, &who, &room).await?))
}

async fn set_recording_access(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(room_id): Path<String>,
    request: Result<Json<RecordingAccessSetting>, JsonRejection>,
) -> Result<Json<RecordingAccessSetting>, Failure> {
    let room = RoomId(room_id);
    require_host(&app, &who, &room).await?;
    let setting = body(request)?;
    app.store
        .set_recording_access(&room, setting.recording_access)
        .await?;
    app.control.announce_in_any_case(&room).await;
    Ok(Json(setting))
}

async fn invite_info(
    State(app): State<Arc<App>>,
    invite: InvitePath,
    who: Credentials,
) -> Result<Json<InviteInfo>, Failure> {
    let invite = invite_token(invite)?;
    let invitation = app.store.invitation(&invite, who.login.as_ref(), None);
    let invitation = invitation.await?.ok_or_else(unknown_invite)?;
    let entry = entry_for(invitation.role, invitation.room.guest_entry);
    // Whoever cannot come in does not learn whether something is going on.
    let recording_active =
        (entry == GuestEntry::Open).then(|| app.control.state(&invitation.room.id).is_active());
    let chosen = app.sources.of_room(&invitation.room.id).await?;
    Ok(Json(InviteInfo {
        room_title: invitation.room.title,
        role: invitation.role,
        entry,
        recording_active,
        logged_in_as: invitation.logged_in_as,
        // Also for whoever has to ask first: they decide by it whether they want to come in.
        text_services: chosen.offered(),
    }))
}

async fn join(
    State(app): State<Arc<App>>,
    invite: InvitePath,
    who: Credentials,
    request: Result<Json<JoinRequest>, JsonRejection>,
) -> Result<impl IntoResponse, Failure> {
    let invite = invite_token(invite)?;
    let request = body(request)?;
    let (login, asked) = (who.login.as_ref(), request.request.as_ref());
    let invitation = app.store.invitation(&invite, login, asked).await?;
    let invitation = invitation.ok_or_else(unknown_invite)?;
    let name = text(&request.display_name, "display_name", MAX_NAME_CHARS)?;
    // Only so that nobody who has to ask makes the media server open a room. `add_participant` decides.
    may_come_in(
        invitation.role,
        invitation.room.guest_entry,
        invitation.was_let_in,
    )?;
    prepare_room(&app, &invitation.room.id).await?;
    let ttl = app.config.session_ttl;
    let arrival = app
        .store
        .add_participant(&invite, &name, login, asked, request.names_services, ttl)
        .await??;
    admit(&app, &who, arrival).await
}

/// Also for somebody who logs in during a call: the role follows, and they go on with the connection that they
/// have.
async fn rejoin(
    State(app): State<Arc<App>>,
    member: Member,
    who: Credentials,
    Path(room_id): Path<String>,
    request: Result<Option<Json<RejoinRequest>>, JsonRejection>,
) -> Result<impl IntoResponse, Failure> {
    if member.room.id != RoomId(room_id) {
        return Err(Failure::not_your_room());
    }
    // An app from before sends none.
    let request = request.map_err(|error| Failure::invalid(error.body_text()))?;
    let RejoinRequest { names_services } = request.map(|Json(request)| request).unwrap_or_default();
    let login = who.login.as_ref();
    let back = app.store.come_back(&member, login, names_services).await?;
    let arrival = back.map_err(|refusal| match refusal {
        // The session has ended a moment ago.
        Refusal::Unknown => Failure::no_session(),
        refusal => refusal.into(),
    })?;
    app.roles_changed.notify_one();
    prepare_room(&app, &arrival.member.room.id).await?;
    admit(&app, &who, arrival).await
}

async fn prepare_room(app: &App, room: &RoomId) -> Result<(), Failure> {
    app.control.prepare_room(room).await.map_err(|error| {
        tracing::warn!(%error, "cannot prepare the room");
        Failure::new(ErrorCode::Unavailable, "the media server does not answer")
    })
}

/// Lets somebody into the media room.
async fn admit(
    app: &App,
    who: &Credentials,
    arrival: Arrival,
) -> Result<([(header::HeaderName, HeaderValue); 1], Json<JoinResponse>), Failure> {
    if let Some(login) = &who.login {
        // Otherwise one from a month ago could end while its host is on air.
        app.store.extend_login(login).await?;
    }
    let Arrival {
        member,
        role,
        logged_in_as,
    } = arrival;
    let cookie = media::file_cookie(&member, &app.config);
    let Member {
        session,
        participant_id,
        display_name,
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
        guest_entry: room.guest_entry,
        room_id: room.id,
        room_title: room.title,
        participant_id,
        role,
        logged_in_as,
        session_token: session,
        livekit_url: app.config.livekit_url.clone(),
        livekit_token,
    };
    Ok(([(header::SET_COOKIE, cookie)], Json(response)))
}

async fn webhook(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    body: Result<String, StringRejection>,
) -> Result<StatusCode, Failure> {
    let body = body.map_err(|error| Failure::invalid(error.body_text()))?;
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let event = app
        .media
        .read_webhook(&body, authorization)
        .map_err(|error| Failure::new(ErrorCode::Unauthorized, error.to_string()))?;
    if let Some(event) = event {
        if event.someone_joined {
            app.roles_changed.notify_one();
        }
        app.control.on_room_event(event);
    }
    Ok(StatusCode::OK)
}
