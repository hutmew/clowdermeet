//! The HTTP client against a small server that checks what arrives.

use std::net::SocketAddr;
use std::time::{Duration, SystemTime};

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use clowdermeet_desktop::api::{Api, Failure};
use clowdermeet_protocol::{
    ApiError, ErrorCode, InviteInfo, InviteToken, JoinResponse, LivekitToken, ParticipantId,
    RecordingAccess, RecordingMode, RecordingState, Role, RoomId, SessionToken,
    StartRecordingRequest, UnixMillis,
};

async fn serve(router: Router) -> (Api, SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let api = Api::new(format!("http://{address}").parse().unwrap()).unwrap();
    (api, address)
}

fn refuse(status: StatusCode, code: ErrorCode) -> (StatusCode, Json<ApiError>) {
    let message = String::new();
    (status, Json(ApiError { code, message }))
}

#[tokio::test]
async fn whatever_was_pasted_stays_one_part_of_the_address() {
    let router = Router::new().route(
        "/api/invites/{invite}",
        get(|Path(invite): Path<String>| async move {
            Json(InviteInfo {
                room_title: invite,
                role: Role::Guest,
                recording_active: true,
            })
        }),
    );
    let (api, _) = serve(router).await;
    for pasted in ["abc_DEF-123", "a b%2Fc", "招待", "a/../../rooms"] {
        let info = api.invite(&InviteToken(pasted.into())).await.unwrap();
        assert_eq!(info.room_title, pasted);
        assert!(info.recording_active);
    }
}

#[tokio::test]
async fn recording_requests_carry_the_session_and_report_refusals() {
    let allowed = |headers: &HeaderMap| headers["authorization"] == "Bearer host-session";
    let router = Router::new().route(
        "/api/rooms/{room}/recording",
        put(
            move |headers: HeaderMap, Json(request): Json<StartRecordingRequest>| async move {
                assert_eq!(request.mode, RecordingMode::Video);
                match allowed(&headers) {
                    true => Ok(Json(RecordingState::Starting)),
                    false => Err(refuse(StatusCode::FORBIDDEN, ErrorCode::Forbidden)),
                }
            },
        )
        .delete(|| async { Json(RecordingState::Stopping) }),
    );
    let (api, _) = serve(router).await;
    let room = RoomId("room".into());
    let start = async |session: &str| {
        let session = SessionToken(session.into());
        api.start_recording(&room, &session, RecordingMode::Video)
            .await
    };
    assert_eq!(start("host-session").await, Ok(RecordingState::Starting));
    assert_eq!(
        start("guest-session").await,
        Err(Failure::Refused(ErrorCode::Forbidden))
    );
    let session = SessionToken("host-session".into());
    assert_eq!(
        api.stop_recording(&room, &session).await,
        Ok(RecordingState::Stopping)
    );
}

#[tokio::test]
async fn joining_tells_the_clock_of_the_server() {
    let router = Router::new().route(
        "/api/invites/{invite}/join",
        post(|| async {
            let joined = JoinResponse {
                room_id: RoomId("room".into()),
                room_title: "朝のラジオ".into(),
                participant_id: ParticipantId("us".into()),
                role: Role::Guest,
                session_token: SessionToken("session".into()),
                livekit_url: "ws://127.0.0.1:1".into(),
                livekit_token: LivekitToken("token".into()),
                recording: RecordingState::Idle,
                recording_access: RecordingAccess::Hosts,
            };
            let in_an_hour = SystemTime::now() + Duration::from_secs(3600);
            let date = httpdate::fmt_http_date(in_an_hour);
            ([("date", date)], Json(joined))
        }),
    );
    let (api, _) = serve(router).await;
    let (joined, clock) = api
        .join(&InviteToken("abc".into()), "花子".into())
        .await
        .unwrap();
    assert_eq!(joined.room_title, "朝のラジオ");
    let ahead = clock.now().0 as i64 - UnixMillis::from(SystemTime::now()).0 as i64;
    assert!((3_599_000..=3_601_000).contains(&ahead), "{ahead} ms");
}

#[tokio::test]
async fn a_missing_server_and_a_strange_answer_are_told_apart() {
    let (api, _) = serve(Router::new()).await;
    let invite = InviteToken("abc".into());
    assert_eq!(api.invite(&invite).await, Err(Failure::UnreadableAnswer));

    let nobody = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = nobody.local_addr().unwrap();
    drop(nobody);
    let api = Api::new(format!("http://{address}").parse().unwrap()).unwrap();
    assert_eq!(api.invite(&invite).await, Err(Failure::Unreachable));
}
