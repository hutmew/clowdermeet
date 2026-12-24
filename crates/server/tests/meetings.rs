//! Rooms, links, people and pages, with a fake media server.

use std::io::{Seek, SeekFrom, Write};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

use base64::Engine;
use clowdermeet_protocol::*;
use livekit_api::access_token::{AccessToken, TokenVerifier};
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

mod support;
use support::database::{Relay, Way, new_database};
use support::fakes::*;

#[tokio::test]
async fn the_role_comes_from_the_invite() {
    let server = server().await;
    let room = server.room().await;
    assert_eq!(room.host.role, Role::Host);
    assert_eq!(room.co_host.role, Role::CoHost);
    assert_eq!(room.guest.role, Role::Guest);
    assert_ne!(room.host.participant_id, room.co_host.participant_id);

    // Everybody in the media room is told the role too.
    let key = TokenVerifier::with_api_key(KEY, SECRET);
    let attributes = |joined: &JoinResponse| {
        let claims = key.verify(&joined.livekit_token.0).unwrap();
        assert!(!claims.video.can_update_own_metadata());
        serde_json::to_value(claims.attributes).unwrap()
    };
    assert_eq!(attributes(&room.host), json!({"role": "host"}));
    assert_eq!(attributes(&room.co_host), json!({"role": "co_host"}));
    assert_eq!(attributes(&room.guest), json!({"role": "guest"}));

    let url = &room.invites.guest.url;
    assert_eq!(
        *url,
        format!("http://web.test/join/{}", room.invites.guest.token.0)
    );
    assert_eq!(
        InviteToken::from_link(url),
        Some(room.invites.guest.token.clone())
    );
    assert_eq!(room.invites.guest.token.0.len(), 64);
}

#[tokio::test]
async fn tokens_expire() {
    let server = server_with(Duration::from_secs(3600), Duration::ZERO).await;
    let room = server.room().await;
    assert_eq!(
        server.put(&room.host, "audio").await.0,
        StatusCode::UNAUTHORIZED
    );

    let server = server_with(Duration::ZERO, Duration::from_secs(3600)).await;
    let created = server.create().await;
    let path = format!("/api/invites/{}", created.invites.host.token.0);
    let (status, _) = server.call(Method::GET, &path, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn bad_requests_are_answered_with_an_api_error() {
    let server = server().await;
    let room = server.room().await;
    let cases = [
        (
            json!({"title": " ", "host_name": "H", "co_host_names": []}),
            "/api/rooms".to_owned(),
        ),
        (
            json!({"title": "T", "co_host_names": []}),
            "/api/rooms".to_owned(),
        ),
        (
            json!({"display_name": "x".repeat(65)}),
            format!("/api/invites/{}/join", room.invites.guest.token.0),
        ),
    ];
    for (body, path) in cases {
        let (status, value) = server.call(Method::POST, &path, None, Some(body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert_eq!(value["code"], "invalid_request");
    }
    let (status, value) = server.put(&room.host, "hologram").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
    let (status, value) = server
        .call(Method::GET, "/api/invites/nope", None, None)
        .await;
    assert_eq!(
        (status, &value["code"]),
        (StatusCode::NOT_FOUND, &json!("not_found"))
    );
}

/// The webhook of the media server for somebody who came into the call.
async fn somebody_joined(server: &Server, room: &RoomId, secret: &str) -> StatusCode {
    let body = json!({"event": "participant_joined", "room": {"name": room}}).to_string();
    let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(&body));
    let signature = AccessToken::with_api_key(KEY, secret).with_sha256(&hash);
    server
        .http
        .post(format!("{}/api/livekit/webhook", server.base))
        .header("authorization", signature.to_jwt().unwrap())
        .header("content-type", "application/webhook+json")
        .body(body)
        .send()
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn only_signed_webhooks_are_accepted() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    let told = server.media.told.lock().unwrap().len();
    let forged = "some-other-secret-that-is-long-enough";
    let status = somebody_joined(&server, &room.id, forged).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let status = somebody_joined(&server, &room.id, SECRET).await;
    assert_eq!(status, StatusCode::OK);
    server.wait_until_told_after(told).await;
    // Somebody joined: the room is told the state again. The forged one would have come first.
    assert_eq!(server.media.told.lock().unwrap().len(), told + 1);
}

#[tokio::test]
async fn a_request_that_never_ends_does_not_hold_up_the_shutdown() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    let address = server.base.trim_start_matches("http://");
    let mut half_sent = tokio::net::TcpStream::connect(address).await.unwrap();
    half_sent
        .write_all(b"GET /api/invites/x HTTP/1.1\r\nHost: x\r\n")
        .await
        .unwrap();
    // Sent before the shutdown for certain.
    server.recordings(&room.host).await;

    server.shutdown.notify_one();
    tokio::time::timeout(Duration::from_secs(5), server.ended)
        .await
        .expect("still waiting for the request")
        .unwrap();
    assert_eq!(server.audio.stops.load(SeqCst), 1);
}

async fn rejoin(server: &Server, who: &JoinResponse, room: &RoomId) -> (StatusCode, Value) {
    let path = format!("/api/rooms/{room}/rejoin");
    let session = Some(&*who.session_token.0);
    server.call(Method::POST, &path, session, None).await
}

#[tokio::test]
async fn whoever_comes_back_is_the_same_participant() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    for before in [&room.host, &room.guest] {
        let (status, value) = rejoin(&server, before, &room.id).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let again: JoinResponse = serde_json::from_value(value).unwrap();
        assert_eq!(again.participant_id, before.participant_id);
        assert_eq!(again.role, before.role);
        assert_eq!(again.session_token, before.session_token);
        assert!(again.recording.is_active());
        let key = TokenVerifier::with_api_key(KEY, SECRET);
        let claims = |joined: &JoinResponse| key.verify(&joined.livekit_token.0).unwrap();
        assert_eq!(claims(&again).sub, claims(before).sub);
        assert_eq!(claims(&again).name, "Someone");
    }

    let other = server.room().await;
    let (status, _) = rejoin(&server, &other.host, &room.id).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let path = format!("/api/rooms/{}/rejoin", room.id);
    let (status, _) = server.call(Method::POST, &path, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn hosts_can_make_the_link_for_guests_again() {
    let server = server().await;
    let room = server.room().await;
    let path = format!("/api/rooms/{}/guest-invites", room.id);
    let ask = async |who: &JoinResponse| {
        let session = Some(&*who.session_token.0);
        server.call(Method::POST, &path, session, None).await
    };
    for who in [&room.host, &room.co_host] {
        let (status, value) = ask(who).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let invite: Invite = serde_json::from_value(value).unwrap();
        assert!(invite.url.ends_with(&invite.token.0));
        let guest = server.join(&invite.token).await;
        assert_eq!((guest.role, guest.room_id), (Role::Guest, room.id.clone()));
    }
    // The first one still works.
    server.join(&room.invites.guest.token).await;
    assert_eq!(ask(&room.guest).await.0, StatusCode::FORBIDDEN);
    let stranger = server.room().await.host;
    assert_eq!(ask(&stranger).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn only_the_host_changes_who_sees_the_recordings_and_all_are_told() {
    use RecordingAccess::{Everyone, Hosts};
    let server = server().await;
    let room = server.room().await;
    assert_eq!(room.guest.recording_access, Hosts);
    assert_eq!(server.metadata().recording_access, Hosts);
    let stranger = server.room().await.host;
    for who in [&room.co_host, &room.guest] {
        assert_eq!(server.allow(who, Everyone).await.0, StatusCode::FORBIDDEN);
    }
    let path = format!("/api/rooms/{}/recording-access", room.id);
    let body = json!({"recording_access": "everyone"});
    let session = Some(&*stranger.session_token.0);
    let (status, _) = server.call(Method::PUT, &path, session, Some(body)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(server.metadata().recording_access, Hosts);

    server.put(&room.host, "audio").await;
    let (status, value) = server.allow(&room.host, Everyone).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value, json!({"recording_access": "everyone"}));
    let told = server.metadata();
    assert_eq!(told.recording_access, Everyone);
    // The two are one text, and neither may overwrite the other.
    assert!(told.recording.is_active());
    server.delete(&room.host).await;
    assert_eq!(server.metadata().recording_access, Everyone);
    let late = server.join(&room.invites.guest.token).await;
    assert_eq!(late.recording_access, Everyone);

    let open = server.create_for(Everyone).await;
    let guest = server.join(&open.invites.guest.token).await;
    assert_eq!(guest.recording_access, Everyone);
}

#[tokio::test]
async fn a_silent_media_server_does_not_keep_the_setting_from_working() {
    let server = server().await;
    let room = server.room().await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    server.media.down.store(true, SeqCst);
    let (status, _) = server.allow(&room.host, RecordingAccess::Hosts).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(server.list(&room.guest).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        server.metadata().recording_access,
        RecordingAccess::Everyone
    );

    let told = server.media.told.lock().unwrap().len();
    server.media.down.store(false, SeqCst);
    server.wait_until_told_after(told).await;
    assert_eq!(server.metadata().recording_access, RecordingAccess::Hosts);
}

#[tokio::test]
async fn a_restart_forgets_nothing() {
    let server = server().await;
    let room = server.room().await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    server.record_video(&room).await;
    server.delete(&room.host).await;
    server.finished_recordings(&room.host).await;
    let before = server.list(&room.host).await;

    let server = server.restart().await;
    assert_eq!(server.list(&room.guest).await, before);
    let recording = server.recordings(&room.guest).await.remove(0);
    assert_eq!(recording.files.len(), 4);
    assert_eq!(
        server.join(&room.invites.co_hosts[0].token).await.role,
        Role::CoHost
    );
    let (_, value) = rejoin(&server, &room.guest, &room.id).await;
    assert_eq!(value["participant_id"], json!(room.guest.participant_id));
    assert_eq!(value["room_title"], "Radio");
    assert_eq!(server.put(&room.host, "audio").await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_database_has_no_token_that_works() {
    let server = server().await;
    let room = server.room().await;
    let pool = sqlx::PgPool::connect(&server.database).await.unwrap();
    let mut everything = String::new();
    for query in [
        "select coalesce(string_agg(t::text, ''), '') from invites t",
        "select coalesce(string_agg(t::text, ''), '') from sessions t",
        "select coalesce(string_agg(t::text, ''), '') from participants t",
        "select coalesce(string_agg(t::text, ''), '') from rooms t",
    ] {
        let text: String = sqlx::query_scalar(query).fetch_one(&pool).await.unwrap();
        assert!(!text.is_empty(), "{query}");
        everything += &text;
    }
    assert!(!everything.contains(&room.invites.host.token.0));
    assert!(!everything.contains(&room.host.session_token.0));
}

/// What a caller of a route sends along.
fn bearer(who: &JoinResponse) -> Option<&str> {
    Some(&who.session_token.0)
}

#[tokio::test]
async fn every_route_for_every_caller() {
    use RecordingAccess::{Everyone, Hosts};
    let server = server().await;
    let room = server.room().await;
    let other = server.room().await;
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let recording = server.recordings(&room.host).await.remove(0).id;
    let callers = [
        ("host", bearer(&room.host)),
        ("co-host", bearer(&room.co_host)),
        ("guest", bearer(&room.guest)),
        ("host of another room", bearer(&other.host)),
        ("nobody", None),
        ("made up", Some("0123456789abcdef")),
        ("invite token", Some(&*room.invites.host.token.0)),
    ];
    let of_room = |rest: &str| format!("/api/rooms/{}/{rest}", room.id);
    let file = format!("/api/recordings/{recording}/files/mixed.wav");
    let (ok, no, who) = (200, 403, 401);
    // For the callers in the order above, without the last three who are all nobody.
    let routes = [
        (Method::POST, of_room("rejoin"), None, [ok, ok, ok, no]),
        (
            Method::POST,
            of_room("guest-invites"),
            None,
            [ok, ok, no, no],
        ),
        (
            Method::PUT,
            of_room("recording-access"),
            Some(json!({"recording_access": "hosts"})),
            [ok, no, no, no],
        ),
        (
            Method::PUT,
            of_room("recording"),
            Some(json!({"mode": "audio"})),
            [ok, ok, no, no],
        ),
        (Method::DELETE, of_room("recording"), None, [ok, ok, no, no]),
        (Method::GET, of_room("recordings"), None, [ok, ok, no, no]),
        (Method::GET, file.clone(), None, [ok, ok, no, no]),
    ];
    // The setting opens the list and the files to guests of the room, and changes nothing else.
    for access in [Hosts, Everyone] {
        for (method, path, body, expected) in &routes {
            for (index, (caller, session)) in callers.iter().enumerate() {
                server.allow(&room.host, access).await;
                let body = match (path.ends_with("recording-access"), body) {
                    (true, _) => Some(json!({ "recording_access": access })),
                    (false, body) => body.clone(),
                };
                let (status, value) = server.call(method.clone(), path, *session, body).await;
                let opened = *method == Method::GET && *caller == "guest" && access == Everyone;
                let expected = match expected.get(index) {
                    _ if opened => ok,
                    Some(expected) => *expected,
                    None => who,
                };
                assert_eq!(
                    status, expected,
                    "{method} {path} by {caller} with {access:?}: {value}"
                );
                if expected != ok {
                    let error: ApiError = serde_json::from_value(value).unwrap();
                    let code = match expected {
                        401 => ErrorCode::Unauthorized,
                        _ => ErrorCode::Forbidden,
                    };
                    assert_eq!(error.code, code, "{method} {path} by {caller}");
                }
            }
        }
    }

    // The rest needs no session, and one does not stand in its way.
    let invite = format!("/api/invites/{}", room.invites.guest.token.0);
    let new_room = json!({
        "title": "T", "host_name": "H", "co_host_names": [], "recording_access": "hosts",
    });
    for (caller, session) in callers {
        for (method, path, body) in [
            (
                Method::POST,
                "/api/rooms".to_owned(),
                Some(new_room.clone()),
            ),
            (Method::GET, invite.clone(), None),
            (
                Method::POST,
                format!("{invite}/join"),
                Some(json!({"display_name": "N"})),
            ),
        ] {
            let (status, value) = server.call(method, &path, session, body).await;
            assert_eq!(status, StatusCode::OK, "{path} by {caller}: {value}");
        }
        // Only the media server's signature counts here.
        let (status, _) = server
            .call(
                Method::POST,
                "/api/livekit/webhook",
                session,
                Some(json!({})),
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{caller}");
    }
}

#[tokio::test]
async fn coming_back_makes_the_session_last_longer() {
    let hour = Duration::from_secs(3600);
    let server = server_with(hour, Duration::from_secs(3)).await;
    let room = server.room().await;
    for _ in 0..2 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let (status, value) = rejoin(&server, &room.host, &room.id).await;
        assert_eq!(status, StatusCode::OK, "{value}");
    }
    assert_eq!(server.list(&room.host).await.0, StatusCode::OK);
}

#[tokio::test]
async fn an_expired_session_is_worth_nothing() {
    let server = server_with(Duration::from_secs(3600), Duration::ZERO).await;
    let room = server.room().await;
    let of_room = |rest: &str| format!("/api/rooms/{}/{rest}", room.id);
    for who in [&room.host, &room.co_host, &room.guest] {
        for (method, path) in [
            (Method::POST, of_room("rejoin")),
            (Method::POST, of_room("guest-invites")),
            (Method::PUT, of_room("recording-access")),
            (Method::PUT, of_room("recording")),
            (Method::DELETE, of_room("recording")),
            (Method::GET, of_room("recordings")),
        ] {
            let (status, value) = server.call(method, &path, bearer(who), None).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {value}");
        }
    }
}

#[tokio::test]
async fn nobody_comes_back_as_somebody_else() {
    let server = server().await;
    let room = server.room().await;
    let second = server.join(&room.invites.guest.token).await;
    assert_ne!(second.participant_id, room.guest.participant_id);
    let path = format!("/api/rooms/{}/rejoin", room.id);
    // Everybody in the call sees the identity of the others, but only the session says who comes back.
    let claimed = json!({
        "participant_id": room.host.participant_id,
        "role": "host",
        "display_name": "Hana",
    });
    let (status, value) = server
        .call(Method::POST, &path, bearer(&second), Some(claimed))
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let again: JoinResponse = serde_json::from_value(value).unwrap();
    assert_eq!(again.participant_id, second.participant_id);
    assert_eq!(again.role, Role::Guest);
    let key = TokenVerifier::with_api_key(KEY, SECRET);
    let claims = key.verify(&again.livekit_token.0).unwrap();
    assert_eq!(claims.sub, second.participant_id.0);
    // Neither the identity nor the media token opens anything.
    for guess in [&*room.host.participant_id.0, &*room.host.livekit_token.0] {
        let (status, _) = server.call(Method::POST, &path, Some(guess), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn broken_and_old_links_get_an_answer_that_says_so() {
    let server = server().await;
    let room = server.room().await;
    let token = &room.invites.guest.token.0;
    let expired = server_with(Duration::ZERO, Duration::from_secs(3600)).await;
    let old = expired.create().await.invites.guest.token.0;
    let cases = [
        (&server, "cut off", token[..40].to_owned()),
        (&server, "something added", format!("{token}%29")),
        (&server, "not text", "%FF%FE".to_owned()),
        (&server, "nothing left", String::new()),
        (&expired, "expired", old),
    ];
    for (server, what, invite) in cases {
        for (method, path, body) in [
            (Method::GET, format!("/api/invites/{invite}"), None),
            (
                Method::POST,
                format!("/api/invites/{invite}/join"),
                Some(json!({"display_name": "N"})),
            ),
        ] {
            // Without a token the address of the second is that of the first link.
            if invite.is_empty() && method == Method::POST {
                continue;
            }
            let (status, value) = server.call(method, &path, None, body).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{what}: {value}");
            assert_eq!(value["code"], "not_found", "{what}");
        }
    }
}

#[tokio::test]
async fn what_has_expired_is_removed() {
    let server = server().await;
    let kept = server.room().await;
    let recorded = server.room().await;
    server.put(&recorded.host, "audio").await;
    server.delete(&recorded.host).await;
    let abandoned = server.room().await;
    let just_made = server.room().await;
    let pool = sqlx::PgPool::connect(&server.database).await.unwrap();
    let run = async |query: &str, value: &str| {
        let query = sqlx::query(sqlx::AssertSqlSafe(query.to_owned()));
        query.bind(value.to_owned()).execute(&pool).await.unwrap();
    };
    let count = async |table: &str, room: &RoomId| -> i64 {
        let query = match table {
            "rooms" => "select count(*) from rooms where id = $1",
            "invites" => "select count(*) from invites where room_id = $1",
            "participants" => "select count(*) from participants where room_id = $1",
            _ => {
                "select count(*) from sessions join participants on participants.id = participant_id \
                  where room_id = $1"
            }
        };
        let query = sqlx::query_scalar(query).bind(room.0.clone());
        query.fetch_one(&pool).await.unwrap()
    };
    let expire_sessions = "update sessions set expires_at = now() - interval '1 second' \
         where participant_id in (select id from participants where id = $1)";
    let expire_invites =
        "update invites set expires_at = now() - interval '1 second' where room_id = $1";
    // In the first room only the guest's session is over.
    run(expire_sessions, &kept.guest.participant_id.0).await;
    for room in [&recorded, &abandoned, &just_made] {
        run(expire_invites, &room.id.0).await;
        for who in [&room.host, &room.co_host, &room.guest] {
            run(expire_sessions, &who.participant_id.0).await;
        }
    }
    let yesterday = "update rooms set created_at = now() - interval '2 days' where id = $1";
    for room in [&recorded, &abandoned] {
        run(yesterday, &room.id.0).await;
    }

    // A server removes them when it starts.
    let server = server.restart().await;
    for _ in 0..200 {
        if count("rooms", &abandoned.id).await == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let left = async |room: &RoomId| {
        let mut left = Vec::new();
        for table in ["rooms", "invites", "participants", "sessions"] {
            left.push(count(table, room).await);
        }
        left
    };
    assert_eq!(left(&kept.id).await, [1, 3, 2, 2]);
    assert_eq!(left(&recorded.id).await, [1, 0, 0, 0]);
    assert_eq!(left(&abandoned.id).await, [0, 0, 0, 0]);
    assert_eq!(left(&just_made.id).await, [1, 0, 0, 0]);
    assert_eq!(
        rejoin(&server, &kept.host, &kept.id).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn a_player_can_jump_anywhere_in_a_large_file() {
    const SIZE: u64 = 1 << 30;
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let recording = server.recordings(&room.host).await.remove(0).id;
    let path = server.dir.path().join(&recording.0).join("mixed.wav");
    // Zeros that take no room on the disk, with something to find near the end.
    let mut large = std::fs::File::create(path).unwrap();
    large.set_len(SIZE).unwrap();
    large.seek(SeekFrom::Start(SIZE - 100)).unwrap();
    large.write_all(b"here").unwrap();
    let url = format!("{}/api/recordings/{recording}/files/mixed.wav", server.base);
    let get = async |range: &str| {
        let request = server
            .http
            .get(&url)
            .bearer_auth(&room.host.session_token.0);
        request.header(header::RANGE, range).send().await.unwrap()
    };
    let from = SIZE - 100;
    for range in [format!("bytes={from}-{}", from + 3), "bytes=-100".into()] {
        let answer = get(&range).await;
        assert_eq!(answer.status(), StatusCode::PARTIAL_CONTENT, "{range}");
        let total = answer.headers()[header::CONTENT_RANGE].to_str().unwrap();
        assert!(total.ends_with(&format!("/{SIZE}")), "{total}");
        assert!(answer.bytes().await.unwrap().starts_with(b"here"));
    }
    let past = get(&format!("bytes={SIZE}-")).await;
    assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);
}

/// A server whose database can be taken away, and the way to do it.
async fn server_behind_a_relay() -> (Server, Relay) {
    let hour = Duration::from_secs(3600);
    let relay = Relay::to(&new_database().await).await;
    let folder = || Arc::new(tempfile::TempDir::new().unwrap());
    let server = start(hour, hour, folder(), folder(), relay.url.clone()).await;
    (server, relay)
}

#[tokio::test]
async fn without_the_database_requests_are_refused_and_the_recording_goes_on() {
    let (server, relay) = server_behind_a_relay().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    let invite = format!("/api/invites/{}", room.invites.guest.token.0);
    let recordings = format!("/api/rooms/{}/recordings", room.id);
    for way in [Way::Down, Way::Stalled] {
        relay.set(way);
        // All at once, because each of them waits a while for the database.
        let answers = tokio::join!(
            server.call(Method::GET, &invite, None, None),
            server.call(Method::GET, &recordings, bearer(&room.host), None),
            server.delete(&room.host),
            server.allow(&room.host, RecordingAccess::Everyone),
        );
        for (status, value) in [answers.0, answers.1, answers.2, answers.3] {
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{value}");
            assert_eq!(value["code"], "unavailable");
        }
        // Whoever comes into the call still hears of the recording.
        let told = server.media.told.lock().unwrap().len();
        assert_eq!(
            somebody_joined(&server, &room.id, SECRET).await,
            StatusCode::OK
        );
        server.wait_until_told_after(told).await;
        assert_eq!(server.media.told.lock().unwrap().len(), told + 1);
        assert!(server.last_told().is_active());
        relay.set(Way::Open);
    }
    assert_eq!(server.audio.stops.load(SeqCst), 0);
    assert!(server.state(&room).await.is_active());
    assert_eq!(server.metadata().recording_access, RecordingAccess::Hosts);
    server.delete(&room.host).await;
    assert_eq!(server.recordings(&room.host).await.len(), 1);
}

#[tokio::test]
async fn a_database_that_stops_in_the_middle_of_a_request_is_no_mistake_of_the_server() {
    let server = server().await;
    let room = server.room().await;
    let pool = sqlx::PgPool::connect(&server.database).await.unwrap();
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("lock table invites")
        .execute(&mut *lock)
        .await
        .unwrap();
    let invite = format!("/api/invites/{}", room.invites.guest.token.0);
    // What a database that is being stopped does to the query that waits.
    let stop = async {
        let end = "select count(pg_terminate_backend(pid)) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'";
        loop {
            let ended: i64 = sqlx::query_scalar(end).fetch_one(&pool).await.unwrap();
            if ended > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let ((status, value), ()) = tokio::join!(server.call(Method::GET, &invite, None, None), stop);
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{value}");
    assert_eq!(value["code"], "unavailable");
}

#[tokio::test]
async fn a_recording_that_ends_without_the_database_is_listed_when_it_is_back() {
    let (server, relay) = server_behind_a_relay().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    relay.set(Way::Down);
    // Everybody leaves, so it ends by itself.
    server.media.people.store(0, SeqCst);
    // Longer than the server waits for the database.
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(server.audio.stops.load(SeqCst), 1);
    relay.set(Way::Open);
    for _ in 0..1000 {
        if !server.recordings(&room.host).await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(server.recordings(&room.host).await.len(), 1);
}

#[tokio::test]
async fn serves_the_web_client() {
    let server = server().await;
    let file = |name: &str, text: &str| {
        let path = server.web_dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    file("index.html", "the client");
    file("assets/app.js", "the script");
    file("egress/index.html", "the page for egress");
    let get = async |path: &str| {
        let answer = server.http.get(format!("{}{path}", server.base));
        let answer = answer.send().await.unwrap();
        if answer.status().is_success() {
            assert_eq!(
                answer.headers()[header::CACHE_CONTROL],
                "no-cache",
                "{path}"
            );
        }
        (answer.status(), answer.text().await.unwrap())
    };
    let ok = |text: &str| (StatusCode::OK, text.to_owned());
    assert_eq!(get("/").await, ok("the client"));
    assert_eq!(get("/join").await, ok("the client"));
    assert_eq!(get("/join/0123abcd").await, ok("the client"));
    assert_eq!(get("/assets/app.js").await, ok("the script"));
    assert_eq!(get("/egress/").await, ok("the page for egress"));
    assert_eq!(get("/assets/old.js").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        get("/..%2F..%2Fetc%2Fpasswd").await.0,
        StatusCode::NOT_FOUND
    );

    let (status, value) = server.call(Method::GET, "/api/nope", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(value["code"], "not_found");
}

#[tokio::test]
async fn works_without_a_built_web_client() {
    let server = server().await;
    let path = "/";
    let (status, _) = server.call(Method::GET, path, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    server.create().await;
}
