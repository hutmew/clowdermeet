//! Meetings, the people in them and the pages, with a fake media server.

use std::collections::BTreeSet;
use std::io::{Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

use base64::Engine;
use clowdermeet_protocol::*;
use clowdermeet_server::limits::TrustedProxies;
use livekit_api::access_token::{AccessToken, TokenVerifier};
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

mod support;
use support::database::{Relay, Way, new_database};
use support::devices::{PASSWORD, with_password};
use support::fakes::*;

type Answer<'a> = (u16, &'a str);
const OK: Answer<'_> = (200, "");
/// The login is missing.
const LOGIN: Answer<'_> = (401, "login_required");
const NOBODY: Answer<'_> = (401, "unauthorized");
const NO: Answer<'_> = (403, "forbidden");
const MUST_ASK: Answer<'_> = (403, "must_ask");
const CLOSED: Answer<'_> = (403, "entry_closed");
const CONFLICT: Answer<'_> = (409, "conflict");
const INVALID: Answer<'_> = (400, "invalid_request");
const NOT_FOUND: Answer<'_> = (404, "not_found");
const UNAVAILABLE: Answer<'_> = (503, "unavailable");
/// Nobody registers without a link, unless an administrator allows it.
const LINK_NEEDED: Answer<'_> = (403, "link_needed");

/// What an answer says. 204 counts as 200.
fn said((status, value): &(StatusCode, Value)) -> Answer<'_> {
    if status.is_success() {
        return OK;
    }
    (status.as_u16(), value["code"].as_str().unwrap_or(""))
}

fn joined(answer: (StatusCode, Value)) -> JoinResponse {
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    serde_json::from_value(answer.1).unwrap()
}

fn invite_of(meeting: &Meeting) -> InviteToken {
    InviteToken::from_link(&meeting.url).unwrap()
}

async fn new_link(server: &Server, room: &Room, who: &InCall) -> InviteToken {
    invite_of(
        &server
            .ask(Method::POST, &room.path("invite"), who, None)
            .await,
    )
}

async fn take_out(
    server: &Server,
    room: &Room,
    who: &InCall,
    person: &JoinResponse,
    guest_entry: Option<&str>,
) -> (StatusCode, Value) {
    let body = json!({"participant_id": person.participant_id, "guest_entry": guest_entry});
    let path = room.path("removals");
    server.call(Method::POST, &path, who, Some(body)).await
}

/// Puts somebody on the list. As the host.
async fn invite(server: &Server, room: &Room, person: &Somebody, co_host: bool) -> Meeting {
    let email = &person.account.email;
    let answer = server.invite(&room.host, &room.id, email, co_host).await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    serde_json::from_value(answer.1).unwrap()
}

/// Changes the mark of somebody on the list. As the host.
async fn mark(server: &Server, room: &Room, person: &Somebody, co_host: bool) -> Meeting {
    let row = row_of(server, room, person).await;
    let path = room.path(&format!("invited/{}", row.id));
    let mark = Some(json!({ "co_host": co_host }));
    server.ask(Method::PUT, &path, &room.host, mark).await
}

/// The list of invited people as the host sees it.
async fn invited(server: &Server, room: &Room) -> Vec<InvitedPerson> {
    let meeting = server.meeting(&room.host, &room.id).await;
    meeting.control.unwrap().invited
}

/// The row of somebody on the list. As the host.
async fn row_of(server: &Server, room: &Room, person: &Somebody) -> InvitedPerson {
    let email = Some(&person.account.email);
    let mut rows = invited(server, room).await.into_iter();
    let row = rows.find(|row| row.email.as_ref() == email);
    row.expect("they are on the list")
}

async fn take_off(server: &Server, room: &Room, person: &Somebody) -> Meeting {
    let row = row_of(server, room, person).await;
    let path = room.path(&format!("invited/{}", row.id));
    server.ask(Method::DELETE, &path, &room.host, None).await
}

async fn meetings(server: &Server, who: &Somebody) -> Vec<Meeting> {
    let list: MeetingList = server.ask(Method::GET, "/api/rooms", who, None).await;
    assert!(!list.more);
    list.meetings
}

/// Much more than fits between the server and somebody who reads slowly.
const LARGE: u64 = 200_000_000;

/// Records something, and returns the address of a file that takes a while.
async fn large_file(server: &Server, room: &Room) -> String {
    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let recording = server.recordings(&room.host).await.remove(0).id;
    let path = server.dir.path().join(&recording.0).join("mixed.wav");
    std::fs::File::create(path).unwrap().set_len(LARGE).unwrap();
    format!("/api/recordings/{recording}/files/mixed.wav")
}

async fn begin_download(server: &Server, file: &str, who: impl Into<Caller>) -> reqwest::Response {
    let mut answer = server.request(Method::GET, file, who).send().await.unwrap();
    assert_eq!(answer.content_length(), Some(LARGE));
    answer.chunk().await.unwrap().unwrap();
    answer
}

/// Whether a download is broken off before its end. Waits first until the server has looked again.
async fn breaks_off(mut download: reqwest::Response) -> bool {
    tokio::time::sleep(FILE_CHECK * 2).await;
    loop {
        match download.chunk().await {
            Ok(Some(_)) => {}
            Ok(None) => return false,
            Err(_) => return true,
        }
    }
}

/// The webhook of the media server for somebody who came into the call.
async fn somebody_joined(server: &Server, room: &RoomId, secret: &str) -> StatusCode {
    let body = json!({"event": "participant_joined", "room": {"name": room}}).to_string();
    let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(&body));
    let signature = AccessToken::with_api_key(KEY, secret).with_sha256(&hash);
    let request = server.request(Method::POST, "/api/livekit/webhook", ());
    let request = request
        .header("authorization", signature.to_jwt().unwrap())
        .header("content-type", "application/webhook+json");
    request.body(body).send().await.unwrap().status()
}

// Who may do what.

/// Whoever can ask, in the order of the columns of `TABLE`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Host,
    CoHost,
    Invited,
    /// Was a co-host and has been taken off the list.
    Former,
    /// Logged in, without a place in the meeting.
    Stranger,
    /// The same, and an administrator.
    Admin,
    /// Only the room session of a guest.
    Guest,
    /// The host's login together with a guest's session, as in a browser in the call.
    HostInCall,
    /// The room session of a guest of another meeting.
    Elsewhere,
    /// Nothing that works.
    Nobody,
}

struct Who {
    kind: Kind,
    name: &'static str,
    caller: Caller,
    account: Option<Account>,
}

type Row = (&'static str, &'static str, [Answer<'static>; 10]);

const EVERYBODY: [Answer<'_>; 10] = [OK; 10];
const LOGGED_IN: [Answer<'_>; 10] = [OK, OK, OK, OK, OK, OK, LOGIN, OK, LOGIN, LOGIN];
const ADMIN: [Answer<'_>; 10] = [NO, NO, NO, NO, NO, OK, LOGIN, NO, LOGIN, LOGIN];
const HOST: [Answer<'_>; 10] = [OK, NO, NO, NO, NO, NO, LOGIN, OK, LOGIN, LOGIN];
const HOSTS: [Answer<'_>; 10] = [OK, OK, NO, NO, NO, NO, LOGIN, OK, LOGIN, LOGIN];
const NO_ONE: [Answer<'_>; 10] = [NO, NO, NO, NO, NO, NO, LOGIN, NO, LOGIN, LOGIN];
const OF_ANOTHER: [Answer<'_>; 10] = {
    const N: Answer<'_> = NOT_FOUND;
    [N, N, N, N, N, N, LOGIN, N, LOGIN, LOGIN]
};
/// They get past the question who they are, and then the present password is wrong.
const WITH_PASSWORD: [Answer<'_>; 10] = {
    const P: Answer<'_> = (401, "login_failed");
    [P, P, P, P, P, P, LOGIN, P, LOGIN, LOGIN]
};
const ADMIN_WITH_PASSWORD: [Answer<'_>; 10] = {
    const P: Answer<'_> = (401, "login_failed");
    [NO, NO, NO, NO, NO, P, LOGIN, NO, LOGIN, LOGIN]
};
const ADMIN_WITHOUT_KEY: [Answer<'_>; 10] =
    [NO, NO, NO, NO, NO, NOT_FOUND, LOGIN, NO, LOGIN, LOGIN];
const RECORDING: [Answer<'_>; 10] = [OK, OK, NO, NO, NO, NO, NO, OK, NO, NOBODY];
const RECORDING_OPEN: [Answer<'_>; 10] = [OK, OK, OK, NO, NO, NO, OK, OK, NO, NOBODY];

/// Route as in the contract, what is special about this call, and the answers.
const TABLE: &[Row] = &[
    ("GET /account", "", LOGGED_IN),
    ("PUT /account", "", LOGGED_IN),
    ("GET /account/logins", "", LOGGED_IN),
    ("DELETE /account/logins", "", LOGGED_IN),
    ("DELETE /account/logins/{login_id}", "own", LOGGED_IN),
    (
        "DELETE /account/logins/{login_id}",
        "of another account",
        OF_ANOTHER,
    ),
    ("POST /account/email", "another address", WITH_PASSWORD),
    ("PUT /account/email", "", OF_ANOTHER),
    ("GET /account/text-services", "", LOGGED_IN),
    // Here `.env` sets both kinds. What somebody has saved they can remove all the same.
    ("PUT /account/text-services/speech", "setting", {
        const C: Answer<'_> = CONFLICT;
        [C, C, C, C, C, C, LOGIN, C, LOGIN, LOGIN]
    }),
    (
        "PUT /account/text-services/speech",
        "removing",
        WITH_PASSWORD,
    ),
    (
        "PUT /account/text-services/summary",
        "removing",
        WITH_PASSWORD,
    ),
    ("POST /account/text-services/speech/test", "", OF_ANOTHER),
    ("POST /account/text-services/summary/test", "", OF_ANOTHER),
    ("GET /people", "", LOGGED_IN),
    ("GET /rooms", "", LOGGED_IN),
    ("POST /rooms", "", LOGGED_IN),
    ("GET /accounts", "", ADMIN),
    ("PUT /accounts/{account_id}", "stopping", ADMIN),
    ("PUT /accounts/{account_id}", "taking the role", ADMIN),
    (
        "PUT /accounts/{account_id}",
        "giving the role with a wrong password",
        ADMIN_WITH_PASSWORD,
    ),
    ("GET /text-services", "", ADMIN),
    ("PUT /text-services/speech", "setting", {
        const C: Answer<'_> = CONFLICT;
        [NO, NO, NO, NO, NO, C, LOGIN, NO, LOGIN, LOGIN]
    }),
    ("PUT /text-services/speech", "removing", ADMIN_WITH_PASSWORD),
    (
        "PUT /text-services/summary",
        "removing",
        ADMIN_WITH_PASSWORD,
    ),
    ("POST /text-services/speech/test", "", ADMIN_WITHOUT_KEY),
    ("POST /text-services/summary/test", "", ADMIN_WITHOUT_KEY),
    ("GET /registering", "", ADMIN),
    ("PUT /registering", "", ADMIN),
    ("GET /registration-links", "", ADMIN),
    ("POST /registration-links", "", ADMIN),
    ("DELETE /registration-links/{id}", "", ADMIN),
    ("POST /app-logins", "", LOGGED_IN),
    ("PUT /account/password", "", WITH_PASSWORD),
    ("PUT /app-logins/password", "", WITH_PASSWORD),
    (
        "GET /rooms/{room_id}",
        "",
        [OK, OK, OK, NO, NO, NO, LOGIN, OK, LOGIN, LOGIN],
    ),
    ("POST /rooms/{room_id}/invited", "", HOST),
    ("PUT /rooms/{room_id}/invited/{invited_id}", "", HOST),
    ("DELETE /rooms/{room_id}/invited/{invited_id}", "", HOST),
    ("PUT /rooms/{room_id}/recording-access", "", HOST),
    ("PUT /rooms/{room_id}/guest-entry", "", HOSTS),
    ("GET /rooms/{room_id}/requests", "", HOSTS),
    ("POST /rooms/{room_id}/requests/answer", "", HOSTS),
    ("POST /rooms/{room_id}/removals", "guest", HOSTS),
    ("POST /rooms/{room_id}/removals", "invited", HOST),
    ("POST /rooms/{room_id}/removals", "co_host", HOST),
    ("POST /rooms/{room_id}/removals", "host", NO_ONE),
    (
        "POST /rooms/{room_id}/rejoin",
        "",
        [
            NOBODY, NOBODY, NOBODY, NOBODY, NOBODY, NOBODY, OK, OK, NO, NOBODY,
        ],
    ),
    ("PUT /rooms/{room_id}/recording", "", RECORDING),
    ("DELETE /rooms/{room_id}/recording", "", RECORDING),
    ("GET /rooms/{room_id}/recordings", "hosts", RECORDING),
    (
        "GET /rooms/{room_id}/recordings",
        "everyone",
        RECORDING_OPEN,
    ),
    ("GET /recordings/{id}/files/{name}", "hosts", RECORDING),
    (
        "GET /recordings/{id}/files/{name}",
        "everyone",
        RECORDING_OPEN,
    ),
    (
        "GET /rooms/{room_id}/recordings/{recording_id}/transcript",
        "hosts",
        RECORDING,
    ),
    (
        "GET /rooms/{room_id}/recordings/{recording_id}/transcript",
        "everyone",
        RECORDING_OPEN,
    ),
    (
        "POST /rooms/{room_id}/recordings/{recording_id}/transcript",
        "hosts",
        RECORDING,
    ),
    (
        "POST /rooms/{room_id}/recordings/{recording_id}/transcript",
        "everyone",
        RECORDING,
    ),
    (
        "POST /rooms/{room_id}/recordings/{recording_id}/transcript/retry",
        "hosts",
        RECORDING,
    ),
    (
        "POST /rooms/{room_id}/recordings/{recording_id}/transcript/retry",
        "everyone",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/transcript/making",
        "hosts",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/transcript/making",
        "everyone",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/transcript",
        "hosts",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/transcript",
        "everyone",
        RECORDING,
    ),
    (
        "PUT /rooms/{room_id}/recordings/{recording_id}/transcript/lines",
        "hosts",
        RECORDING,
    ),
    (
        "PUT /rooms/{room_id}/recordings/{recording_id}/transcript/lines",
        "everyone",
        RECORDING,
    ),
    (
        "POST /rooms/{room_id}/recordings/{recording_id}/summary",
        "hosts",
        RECORDING,
    ),
    (
        "POST /rooms/{room_id}/recordings/{recording_id}/summary",
        "everyone",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/summary/making",
        "hosts",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/summary/making",
        "everyone",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/summary",
        "hosts",
        RECORDING,
    ),
    (
        "DELETE /rooms/{room_id}/recordings/{recording_id}/summary",
        "everyone",
        RECORDING,
    ),
    (
        "GET /recordings/{recording_id}/transcript.txt",
        "hosts",
        RECORDING,
    ),
    (
        "GET /recordings/{recording_id}/transcript.txt",
        "everyone",
        RECORDING_OPEN,
    ),
    ("GET /invites/{invite}", "", EVERYBODY),
    ("POST /invites/{invite}/join", "open", EVERYBODY),
    (
        "POST /invites/{invite}/join",
        "ask",
        [
            OK, OK, OK, MUST_ASK, MUST_ASK, MUST_ASK, MUST_ASK, OK, MUST_ASK, MUST_ASK,
        ],
    ),
    (
        "POST /invites/{invite}/join",
        "closed",
        [
            OK, OK, OK, CLOSED, CLOSED, CLOSED, CLOSED, OK, CLOSED, CLOSED,
        ],
    ),
    (
        "POST /invites/{invite}/requests",
        "ask",
        [
            CONFLICT, CONFLICT, CONFLICT, OK, OK, OK, OK, CONFLICT, OK, OK,
        ],
    ),
    (
        "POST /invites/{invite}/requests",
        "closed",
        [
            CONFLICT, CONFLICT, CONFLICT, CLOSED, CLOSED, CLOSED, CLOSED, CONFLICT, CLOSED, CLOSED,
        ],
    ),
    ("POST /invites/{invite}/requests/check", "ask", EVERYBODY),
    ("POST /invites/{invite}/requests/withdraw", "", EVERYBODY),
    ("GET /login", "", EVERYBODY),
    ("POST /registration-links/read", "", [NOT_FOUND; 10]),
    ("POST /registrations", "without a link", [LINK_NEEDED; 10]),
    ("POST /registrations", "with a link", EVERYBODY),
    ("POST /registrations/finish", "", [NOT_FOUND; 10]),
    ("POST /app-logins/registration", "", [NOT_FOUND; 10]),
    ("POST /password-resets", "", EVERYBODY),
    ("POST /password-resets/finish", "", [NOT_FOUND; 10]),
    ("POST /app-logins/password-reset", "", [NOT_FOUND; 10]),
    ("POST /proofs/code", "", [NOT_FOUND; 10]),
    ("POST /proofs/mail", "", [NOT_FOUND; 10]),
    ("POST /login", "", [(401, "login_failed"); 10]),
    ("POST /app-logins/password", "", [(401, "login_failed"); 10]),
    ("POST /logout", "", EVERYBODY),
    ("POST /password-links/read", "", [NOT_FOUND; 10]),
    ("POST /password-links/use", "", [NOT_FOUND; 10]),
    ("GET /web-address", "", EVERYBODY),
    ("POST /app-logins/token", "", [NOT_FOUND; 10]),
    ("POST /livekit/webhook", "", [NOBODY; 10]),
    ("POST /egress/clock", "", [NOBODY; 10]),
    // The last one, because it changes the link.
    ("POST /rooms/{room_id}/invite", "", HOSTS),
];

/// These want a login of a browser as the cookie,
const IN_A_BROWSER: &[&str] = &["POST /app-logins", "PUT /account/password"];
/// and these take nothing that comes with a login cookie.
const IN_THE_APP: &[&str] = &[
    "POST /app-logins/password",
    "PUT /app-logins/password",
    "POST /app-logins/registration",
    "POST /app-logins/password-reset",
];

/// The routes in the documentation of the contract.
fn routes_of_the_contract() -> BTreeSet<&'static str> {
    let contract = include_str!("../../protocol/src/lib.rs");
    let routes = contract.lines().filter_map(|line| {
        let (route, _) = line.strip_prefix("//! | `")?.split_once('`')?;
        let is_route = ["GET /", "POST /", "PUT /", "DELETE /"]
            .iter()
            .any(|method| route.starts_with(method));
        is_route.then_some(route)
    });
    routes.collect()
}

/// The part after # of a link for registering that works. Nobody has it but `TABLE`.
const LINK: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// A meeting for the table, and people whom nobody misses.
struct Stage {
    server: Server,
    room: Room,
    recording: RecordingId,
    /// Has nothing to do with the meeting.
    spare: Somebody,
}

impl Stage {
    async fn new() -> Self {
        // Each request says that it comes from somewhere else, so that not all of them count together.
        let server = server_with(|config| {
            config.trusted_proxies = TrustedProxies::read("127.0.0.1").unwrap();
            config.texts = Some(text_settings("elevenlabs", true));
        });
        let server = server.await;
        // What somebody orders stays as it is until the next row.
        server.speech.gate.hold();
        server.summarizer.gate.hold();
        let room = server.room().await;
        server.put(&room.host, "audio").await;
        server.delete(&room.host).await;
        let recording = server.recordings(&room.host).await.remove(0).id;
        let spare = server.account().await;
        let link = "insert into registration_links
            (id, token_hash, ending, made_by, expires_at, max_uses)
            values ('link', sha256($1::bytea), $2, $3, now() + interval '7 days', 100)";
        let link = sqlx::query(link).bind(LINK.as_bytes()).bind(&LINK[60..]);
        let link = link.bind(&room.host.somebody().id().0);
        link.execute(&server.pool).await.unwrap();
        Self {
            server,
            room,
            recording,
            spare,
        }
    }

    async fn callers(&self) -> Vec<Who> {
        let Self { server, room, .. } = self;
        let logged_in = |kind, name, somebody: &Somebody| Who {
            kind,
            name,
            caller: somebody.into(),
            account: Some(somebody.account.clone()),
        };
        let former = server.account().await;
        invite(server, room, &former, true).await;
        take_off(server, room, &former).await;
        let (stranger, admin) = (server.account().await, server.account().await);
        let make = format!(
            "update accounts set is_admin = true where id = '{}'",
            admin.id()
        );
        server.sql(&make).await;
        let host = room.host.somebody();
        let beside = server.come_in(&room.invite, None).await;
        let elsewhere = server.room().await.guest;
        let mut callers = vec![
            logged_in(Kind::Host, "host", host),
            logged_in(Kind::CoHost, "co-host", room.co_host.somebody()),
            logged_in(Kind::Invited, "invited", room.invited.somebody()),
            logged_in(Kind::Former, "former co-host", &former),
            logged_in(Kind::Stranger, "stranger", &stranger),
            logged_in(Kind::Admin, "administrator", &admin),
            Who {
                kind: Kind::HostInCall,
                name: "host in the call",
                caller: Caller {
                    login: Some(host.login.clone()),
                    ..beside.session()
                },
                account: Some(host.account.clone()),
            },
        ];
        let mut without = |kind, name, caller| {
            callers.push(Who {
                kind,
                name,
                caller,
                account: None,
            });
        };
        without(Kind::Guest, "guest", room.guest.session());
        without(
            Kind::Elsewhere,
            "guest of another meeting",
            elsewhere.session(),
        );

        let expired = server.account().await;
        let logged_out = server.account().await;
        let stopped = server.account().await;
        let change = format!(
            "update logins set expires_at = now() where account_id = '{}'",
            expired.id()
        );
        server.sql(&change).await;
        server
            .call(Method::POST, "/api/logout", &logged_out, None)
            .await;
        let change = format!(
            "update accounts set disabled = true where id = '{}'",
            stopped.id()
        );
        server.sql(&change).await;
        let over = server.join(&room.invite, ()).await;
        let change = format!(
            "update sessions set expires_at = now() where participant_id = '{}'",
            over.participant_id
        );
        server.sql(&change).await;
        server.sql("update rooms set guest_entry = 'ask'").await;
        let path = format!("/api/invites/{}/requests", room.invite.0);
        let name = Some(json!({"display_name": "N"}));
        let asked: EntryRequestCreated = server.ask(Method::POST, &path, (), name).await;

        let made_up = "0123456789abcdef".repeat(4);
        for (name, caller) in [
            ("nobody", Caller::default()),
            ("made-up login", Caller::login(&made_up)),
            ("made-up session", Caller::session(&made_up)),
            ("expired login", (&expired).into()),
            ("login after logging out", (&logged_out).into()),
            ("login of a stopped account", (&stopped).into()),
            ("expired session", (&over).into()),
            ("link as session", Caller::session(&room.invite.0)),
            ("request as session", Caller::session(&asked.request.0)),
            (
                "session as login",
                Caller::login(&room.guest.session_token.0),
            ),
            ("login as session", Caller::session(&host.login.0)),
            ("mark as login", Caller::login(&host.mark.0)),
            ("mark as session", Caller::session(&host.mark.0)),
        ] {
            without(Kind::Nobody, name, caller);
        }
        callers
    }

    /// The id of a new login of this account.
    async fn login_id(&self, account: &AccountId) -> String {
        let login = self.server.log_in(account).await.login;
        let query = "select id from logins where token_hash = sha256($1::bytea)";
        let query = sqlx::query_scalar(query).bind(login.0.into_bytes());
        query.fetch_one(&self.server.pool).await.unwrap()
    }

    /// Somebody new in the call, with this role.
    async fn victim(&self, role: &str) -> ParticipantId {
        let Self { server, room, .. } = self;
        let spare = match role {
            "guest" => return server.join(&room.invite, ()).await.participant_id,
            "host" => return room.host.participant_id.clone(),
            _ => &self.spare,
        };
        // Not through the route, because the meeting may have no host who could do it.
        let add = format!(
            "insert into invited (room_id, id, email, account_id, co_host)
             values ('{}', 'victim', '{}', '{}', {})
             on conflict (id) do update set co_host = excluded.co_host",
            room.id,
            spare.account.email,
            spare.id(),
            role == "co_host"
        );
        server.sql(&add).await;
        server.join(&room.invite, spare).await.participant_id
    }

    /// What there is of the recording as text before a row that asks for it.
    async fn write_transcript(&self, route: &str) {
        let Self {
            server, recording, ..
        } = self;
        let of_recording = format!("where recording_id = '{recording}'");
        server
            .sql(&format!("delete from transcripts {of_recording}"))
            .await;
        // Only what is not there can be ordered, and only what has failed can be tried again.
        let state = match route.rsplit_once("/{recording_id}/") {
            Some((_, "transcript")) if route.starts_with("POST") => return,
            Some((_, "transcript/retry")) => "'failed', 'service_unavailable', false",
            _ => "'done', null, true",
        };
        let add = format!(
            "with made as (
                 insert into transcripts (id, recording_id, state, failure, readable, speech, terms, lines, next_line)
                 values ('t1', '{recording}', {state}, 'elevenlabs', '[]', 1, 2) returning id),
             speaker as (
                 insert into transcript_speakers (transcript_id, participant_id, display_name, file)
                 select id, 'p1', '参加者A', 'p1.wav' from made returning transcript_id)
             insert into transcript_lines (transcript_id, id, participant_id, start_ms, end_ms, text)
             select transcript_id, 1, 'p1', 0, 1000, 'こんばんは。' from speaker"
        );
        server.sql(&add).await;
    }

    /// Sends one request of the table.
    async fn send(&self, (route, case, _): &Row, who: &Who) -> (StatusCode, Value) {
        static REQUESTS: AtomicUsize = AtomicUsize::new(0);
        let Self { server, room, .. } = self;
        let n = REQUESTS.fetch_add(1, SeqCst);
        let origin = format!("10.0.{}.{}", n / 256, n % 256);
        let mut caller = who.caller.clone().behind_proxy(&origin);
        let own = who.account.as_ref();
        let (guest_entry, access) = match *case {
            entry @ ("ask" | "closed") => (entry, "hosts"),
            "everyone" => ("open", "everyone"),
            _ => ("open", "hosts"),
        };
        let settings = format!(
            "update rooms set guest_entry = '{guest_entry}', recording_access = '{access}'"
        );
        server.sql(&settings).await;
        server.sql("delete from entry_requests").await;
        let (method, path) = route.split_once(' ').unwrap();
        // Stopping ends the logins of an account, so it is never somebody who is still needed.
        let account = match *route {
            "PUT /accounts/{account_id}" => &server.account().await,
            _ => &self.spare,
        };
        let mut path = path
            .replace("{room_id}", &room.id.0)
            .replace("{invite}", &room.invite.0)
            .replace("{account_id}", &account.id().0)
            .replace("{invited_id}", "somebody")
            .replace("{id}", &self.recording.0)
            .replace("{recording_id}", &self.recording.0)
            .replace("{name}", "mixed.wav");
        if route.contains("/{recording_id}/") {
            self.write_transcript(route).await;
        }
        // Nobody has registered with it, or asked for a new password.
        let email = format!("new{n}@example.com");
        let password = "correct horse battery staple";
        let proof = json!("0123456789abcdef".repeat(4));
        let body = match *route {
            "PUT /account" => {
                let name = own.map_or("N", |account| &account.display_name);
                Some(json!({ "display_name": name }))
            }
            "DELETE /account/logins/{login_id}" => {
                let account = own.filter(|_| *case == "own").map(|account| &account.id);
                let id = self.login_id(account.unwrap_or(self.spare.id())).await;
                path = path.replace("{login_id}", &id);
                None
            }
            "POST /rooms" => Some(json!({
                "title": "T", "invited": [], "guest_entry": "ask", "recording_access": "hosts",
            })),
            "PUT /accounts/{account_id}" => Some(match *case {
                "stopping" => json!({"disabled": true}),
                "taking the role" => json!({"is_admin": false}),
                _ => json!({"is_admin": true, "current_password": "none"}),
            }),
            "PUT /account/text-services/speech"
            | "PUT /account/text-services/summary"
            | "PUT /text-services/speech"
            | "PUT /text-services/summary" => {
                let setting = match *case {
                    "setting" => json!({
                        "service": "elevenlabs", "resource": null, "key": "0123456789abcdef", "hours_per_day": null,
                    }),
                    _ => json!(null),
                };
                Some(json!({"setting": setting, "current_password": "none"}))
            }
            "GET /login" => None,
            "POST /registration-links/read" => Some(json!({"link": "made up"})),
            "POST /registrations" => Some(match *case {
                "with a link" => json!({"email": email, "link": LINK}),
                _ => json!({"email": email}),
            }),
            "POST /password-resets" => Some(json!({"email": email})),
            "POST /proofs/code" => Some(json!({"proof": proof, "code": "12345678"})),
            "POST /proofs/mail" => Some(json!({"proof": proof})),
            "POST /registrations/finish" | "POST /app-logins/registration" => Some(json!({
                "proof": proof, "display_name": "N", "password": password,
            })),
            "POST /password-resets/finish" | "POST /app-logins/password-reset" => {
                Some(json!({"proof": proof, "password": password}))
            }
            "POST /account/email" => Some(json!({"email": email, "current_password": "none"})),
            "PUT /account/email" => Some(json!({"proof": proof, "code": "12345678"})),
            "PUT /registering" => Some(json!({"who": "link", "domains": []})),
            // There can be no more than 50.
            "POST /registration-links" => {
                server
                    .sql("delete from registration_links where id <> 'link'")
                    .await;
                Some(json!({"max_uses": 1}))
            }
            "POST /app-logins" => Some(json!({ "challenge": "0".repeat(64) })),
            "PUT /account/password" | "PUT /app-logins/password" => {
                Some(json!({"current": "none", "new": "none"}))
            }
            "POST /rooms/{room_id}/invited" => {
                Some(json!({"email": "anybody@example.com", "co_host": false}))
            }
            "PUT /rooms/{room_id}/invited/{invited_id}"
            | "DELETE /rooms/{room_id}/invited/{invited_id}" => {
                let add = format!(
                    "insert into invited (room_id, id, email, co_host)
                     values ('{}', 'somebody', 'somebody@example.com', false)
                     on conflict do nothing",
                    room.id
                );
                server.sql(&add).await;
                (method == "PUT").then(|| json!({"co_host": false}))
            }
            "PUT /rooms/{room_id}/recording-access" => Some(json!({"recording_access": "hosts"})),
            "PUT /rooms/{room_id}/guest-entry" => Some(json!({"guest_entry": "open"})),
            "POST /rooms/{room_id}/requests/answer" => {
                Some(json!({"requests": [], "let_in": true}))
            }
            "POST /rooms/{room_id}/removals" => {
                let person = self.victim(case).await;
                Some(json!({"participant_id": person, "guest_entry": null}))
            }
            "PUT /rooms/{room_id}/recording" => Some(json!({"mode": "audio"})),
            "POST /invites/{invite}/join" => Some(json!({"display_name": "N", "request": null})),
            "POST /invites/{invite}/requests" => Some(json!({"display_name": "N"})),
            "POST /invites/{invite}/requests/check"
            | "POST /invites/{invite}/requests/withdraw" => Some(json!({"request": "made up"})),
            // An address of its own, so that nobody has to wait.
            "POST /login" | "POST /app-logins/password" => Some(json!({
                "email": format!("{}@example.com", who.name.replace(' ', "")),
                "password": "nobody ever had this password",
            })),
            "POST /logout" => {
                if let Some(account) = own {
                    caller.login = Some(server.log_in(&account.id).await.login);
                }
                None
            }
            "POST /password-links/read" => Some(json!({"token": "made up"})),
            "POST /password-links/use" => Some(json!({"token": "made up", "password": password})),
            "POST /app-logins/token" => Some(json!({"code": "made up", "verifier": "abc"})),
            "POST /rooms/{room_id}/recordings/{recording_id}/transcript" => {
                Some(json!({"terms": [], "summary": true, "replace": false, "shown": shown()}))
            }
            "POST /rooms/{room_id}/recordings/{recording_id}/transcript/retry"
            | "POST /rooms/{room_id}/recordings/{recording_id}/summary" => {
                Some(json!({ "shown": shown() }))
            }
            "PUT /rooms/{room_id}/recordings/{recording_id}/transcript/lines" => Some(json!({
                "lines": [{"id": 1, "text": "こんにちは。", "was": "こんばんは。"}],
            })),
            _ => None,
        };
        let method: Method = method.parse().unwrap();
        server
            .call(method, &format!("/api{path}"), caller, body)
            .await
    }
}

/// The services of the stage.
fn shown() -> Value {
    json!({
        "speech": {"name": "ElevenLabs", "outside": true},
        "summary": {"name": "Anthropic", "outside": true},
    })
}

/// What the answer says about the caller, beyond that it is one.
fn check_role(route: &str, who: &Who, value: &Value) {
    let role = match who.kind {
        Kind::Host | Kind::HostInCall => "host",
        Kind::CoHost => "co_host",
        Kind::Invited => "invited",
        _ => "guest",
    };
    match route {
        "GET /rooms/{room_id}" => {
            assert_eq!(value["role"], role, "{}", who.name);
            assert_eq!(
                value["control"].is_null(),
                role == "invited",
                "{}",
                who.name
            );
        }
        "GET /invites/{invite}"
        | "POST /invites/{invite}/join"
        | "POST /rooms/{room_id}/rejoin" => {
            assert_eq!(value["role"], role, "{route} by {}", who.name);
            let name = who.account.as_ref().map(|account| &account.display_name);
            assert_eq!(
                value["logged_in_as"],
                json!(name),
                "{route} by {}",
                who.name
            );
        }
        "POST /invites/{invite}/requests/check" => {
            let expected = if role == "guest" { "ended" } else { "let_in" };
            assert_eq!(value["status"], expected, "{}", who.name);
        }
        _ => {}
    }
}

#[tokio::test]
async fn every_route_for_every_caller() {
    let table: BTreeSet<_> = TABLE.iter().map(|(route, ..)| *route).collect();
    assert_eq!(table, routes_of_the_contract());

    let run = async |in_browser: bool| {
        let stage = Stage::new().await;
        let mut callers = stage.callers().await;
        if in_browser {
            for who in &mut callers {
                who.caller = stage.server.in_browser(who.caller.clone()).await;
            }
        }
        let only_for_others = if in_browser { IN_THE_APP } else { IN_A_BROWSER };
        for row in TABLE {
            let (route, case, answers) = row;
            let is_wrong = only_for_others.contains(route);
            for who in &callers {
                let answer = stage.send(row, who).await;
                let expected = match answers[who.kind as usize] {
                    _ if is_wrong && who.caller.login.is_some() => LOGIN,
                    expected => expected,
                };
                let what = format!("{route} ({case}) by {}, browser: {in_browser}", who.name);
                assert_eq!(said(&answer), expected, "{what}: {}", answer.1);
                if expected == OK {
                    check_role(route, who, &answer.1);
                }
            }
        }
    };
    tokio::join!(run(true), run(false));
}

#[tokio::test]
async fn one_link_for_all_and_the_role_comes_from_the_login() {
    let server = server().await;
    let room = server.room().await;
    let roles = room.everybody().map(|who| who.role);
    assert_eq!(
        roles,
        [Role::Host, Role::CoHost, Role::Invited, Role::Guest]
    );
    let ids: BTreeSet<_> = room
        .everybody()
        .map(|who| who.participant_id.0.clone())
        .into();
    assert_eq!(ids.len(), 4);

    // Everybody in the media room is told the role too.
    let key = TokenVerifier::with_api_key(KEY, SECRET);
    for (who, role) in room
        .everybody()
        .into_iter()
        .zip(["host", "co_host", "invited", "guest"])
    {
        let claims = key.verify(&who.livekit_token.0).unwrap();
        assert!(!claims.video.can_update_own_metadata());
        let attributes = serde_json::to_value(claims.attributes).unwrap();
        assert_eq!(attributes, json!({ "role": role }));
    }
    let meeting = server.meeting(&room.host, &room.id).await;
    assert_eq!(
        meeting.url,
        format!("http://web.test/join/{}", room.invite.0)
    );
    assert_eq!(room.invite.0.len(), 64);
}

#[tokio::test]
async fn the_link_never_gives_more_than_a_guest() {
    let server = server().await;
    let host = server.account().await;
    let meeting = server.create(&host, json!({})).await;
    let link = invite_of(&meeting);
    // The host has not come yet, is there, and has gone.
    assert_eq!(server.join(&link, ()).await.role, Role::Guest);
    let joined = server.come_in(&link, Some(&host)).await;
    assert_eq!(joined.role, Role::Host);
    assert_eq!(server.join(&link, ()).await.role, Role::Guest);
    server.media.everybody_leaves();
    assert_eq!(server.join(&link, ()).await.role, Role::Guest);
    // What the host's session gives without the login is no more than that.
    let path = format!("/api/rooms/{}/recording", meeting.room_id);
    let answer = server
        .call(Method::DELETE, &path, joined.session(), None)
        .await;
    assert_eq!(said(&answer), NO);
}

/// So many accounts that nobody logs in to. Returns their addresses.
async fn many_accounts(server: &Server, count: usize) -> Vec<String> {
    let add = format!(
        "insert into accounts (id, email, display_name)
         select 'many' || n, 'many' || n || '@example.com', 'Many'
         from generate_series(1, {count}) as n"
    );
    server.sql(&add).await;
    let email = |n| format!("many{n}@example.com");
    (1..=count).map(email).collect()
}

#[tokio::test]
async fn creating_a_meeting() {
    let server = server().await;
    let host = server.account().await;
    // Every other one has no account.
    many_accounts(&server, 50).await;
    let emails: Vec<String> = (1..=101).map(|n| format!("many{n}@example.com")).collect();
    let list = |people: usize, co_hosts: usize| -> Value {
        let person = |(n, email)| json!({"email": email, "co_host": n < co_hosts});
        emails[..people].iter().enumerate().map(person).collect()
    };
    let twice = json!([
        {"email": "a@example.com", "co_host": false}, {"email": "A@Example.com.", "co_host": true},
    ]);
    let own = host.account.email.to_uppercase();
    let create = async |title: &str, invited: Value, guest_entry: &str| {
        let body = json!({
            "title": title, "invited": invited, "guest_entry": guest_entry,
            "recording_access": "everyone",
        });
        server
            .call(Method::POST, "/api/rooms", &host, Some(body))
            .await
    };
    let long = "あ".repeat(201);
    for (title, invited, guest_entry) in [
        ("T", list(101, 0), "ask"),
        ("T", list(20, 11), "ask"),
        ("T", twice, "ask"),
        ("T", json!([{"email": "nobody", "co_host": false}]), "ask"),
        (
            "T",
            json!([{"email": "a@@example.com", "co_host": false}]),
            "ask",
        ),
        ("T", json!([{"email": own, "co_host": false}]), "ask"),
        (" ", json!([]), "ask"),
        (&long, json!([]), "ask"),
        ("a\nb", json!([]), "ask"),
        ("\u{200B}\u{3164}", json!([]), "ask"),
        ("T", json!([]), "sometimes"),
    ] {
        let answer = create(title, invited, guest_entry).await;
        assert_eq!(said(&answer), INVALID, "{}", answer.1);
    }
    assert_eq!(server.count("select count(*) from rooms").await, 0);

    for guest_entry in ["open", "ask", "closed"] {
        let (status, value) = create(" 公開収録 ", list(100, 10), guest_entry).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let meeting: Meeting = serde_json::from_value(value).unwrap();
        assert_eq!((&*meeting.title, meeting.role), ("公開収録", Role::Host));
        assert_eq!(meeting.recording_access, RecordingAccess::Everyone);
        assert_eq!(meeting.last_used_at, meeting.created_at);
        assert_eq!((meeting.people_inside, &meeting.host.id), (0, host.id()));
        let control = meeting.control.unwrap();
        assert_eq!(json!(control.guest_entry), guest_entry);
        // In the order in which they were typed, and nothing says who has an account.
        let shown = control.invited.iter().enumerate().map(|(n, person)| {
            assert_eq!((&person.display_name, person.co_host), (&None, n < 10));
            person.email.as_ref().unwrap()
        });
        assert!(shown.eq(&emails[..100]));
        assert_eq!((control.link_replaced, control.waiting), (None, 0));
    }
    assert_eq!(GuestEntry::default(), GuestEntry::Ask);
    // Nothing was asked of the media server for that.
    assert_eq!(server.media.calls(), 0);
}

#[tokio::test]
async fn bad_requests_are_answered_with_an_api_error() {
    let server = server().await;
    let room = server.room().await;
    let join = format!("/api/invites/{}/join", room.invite.0);
    let long = "x".repeat(65);
    for (path, body) in [
        ("/api/rooms".to_owned(), json!({"title": "T"})),
        (join.clone(), json!({"display_name": long})),
        (join.clone(), json!({"display_name": "\0"})),
        (join.clone(), json!({"display_name": "\u{202E}\u{200B}"})),
        (join, json!({})),
        (
            room.path("removals"),
            json!({"participant_id": "a\0b", "guest_entry": null}),
        ),
        (room.path("removals"), json!({"guest_entry": null})),
        (room.path("requests/answer"), json!({"requests": "all"})),
    ] {
        let answer = server
            .call(Method::POST, &path, &room.host, Some(body))
            .await;
        assert_eq!(said(&answer), INVALID, "{path}: {}", answer.1);
    }
    let answer = server.put(&room.host, "hologram").await;
    assert_eq!(said(&answer), INVALID);
    for count in ["0", "501", "-1", "many"] {
        let path = format!("/api/rooms?count={count}");
        let answer = server.call(Method::GET, &path, &room.host, None).await;
        assert_eq!(said(&answer), INVALID, "{count}");
    }
    let answer = server
        .call(Method::GET, "/api/invites/nope", (), None)
        .await;
    assert_eq!(said(&answer), NOT_FOUND);
}

/// Also what the router answers before a route of ours is asked.
#[tokio::test]
async fn an_address_that_does_not_fit_is_answered_with_an_api_error() {
    let server = server().await;
    let room = server.room().await;
    server.sql("update accounts set is_admin = true").await;
    for route in routes_of_the_contract() {
        let (method, path) = route.split_once(' ').unwrap();
        let path = format!("/api{path}");
        let request = server.request(Method::PATCH, &path, &room.host);
        let answer = request.send().await.unwrap();
        let allowed = answer.headers()[header::ALLOW].to_str().unwrap();
        assert!(allowed.split(',').any(|other| other == method), "{route}");
        let answer = answer_of(answer).await;
        assert_eq!(said(&answer), (405, "invalid_request"), "{route}");

        if !path.contains('{') {
            continue;
        }
        let parts = path.split('/').map(|part| match part.starts_with('{') {
            true => "%FF",
            false => part,
        });
        let path = parts.collect::<Vec<_>>().join("/");
        let expected = if path.starts_with("/api/invites/") {
            NOT_FOUND
        } else {
            INVALID
        };
        let method: Method = method.parse().unwrap();
        let answer = server.call(method, &path, &room.host, None).await;
        assert_eq!(said(&answer), expected, "{route}: {}", answer.1);
    }
    let webhook = server.request(Method::POST, "/api/livekit/webhook", ());
    let answer = webhook.body(vec![0xFF]).send().await.unwrap();
    assert_eq!(said(&answer_of(answer).await), INVALID);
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

#[tokio::test]
async fn whoever_comes_back_is_the_same_participant() {
    let server = server().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    for before in room.everybody() {
        let again = joined(server.rejoin(before, &room.id).await);
        assert_eq!(again.participant_id, before.participant_id);
        assert_eq!(again.role, before.role);
        assert_eq!(again.session_token, before.session_token);
        assert_eq!(again.logged_in_as, before.logged_in_as);
        assert!(again.recording.is_active());
        let key = TokenVerifier::with_api_key(KEY, SECRET);
        let claims = |joined: &JoinResponse| key.verify(&joined.livekit_token.0).unwrap();
        assert_eq!(claims(&again).sub, claims(before).sub);
        assert_eq!(claims(&again).name, "Someone");
    }
}

#[tokio::test]
async fn nobody_comes_back_as_somebody_else() {
    let server = server().await;
    let room = server.room().await;
    let second = server.join(&room.invite, ()).await;
    assert_ne!(second.participant_id, room.guest.participant_id);
    let path = room.path("rejoin");
    // Everybody in the call sees the identity of the others, but only the session says who comes back.
    let claimed = json!({
        "participant_id": room.host.participant_id,
        "role": "host",
        "display_name": "参加者A",
    });
    let again = joined(
        server
            .call(Method::POST, &path, &second, Some(claimed))
            .await,
    );
    assert_eq!(again.participant_id, second.participant_id);
    assert_eq!(again.role, Role::Guest);
    let key = TokenVerifier::with_api_key(KEY, SECRET);
    let claims = key.verify(&again.livekit_token.0).unwrap();
    assert_eq!(claims.sub, second.participant_id.0);
    // Neither the identity nor the media token opens anything.
    for guess in [&*room.host.participant_id.0, &*room.host.livekit_token.0] {
        for guess in [Caller::session(guess), Caller::login(guess)] {
            let answer = server.call(Method::POST, &path, guess, None).await;
            assert_eq!(said(&answer), NOBODY);
        }
    }
}

#[tokio::test]
async fn everybody_is_told_who_sees_the_recordings() {
    use RecordingAccess::{Everyone, Hosts};
    let server = server().await;
    let room = server.room().await;
    assert_eq!(room.guest.recording_access, Hosts);
    assert_eq!(server.metadata().recording_access, Hosts);

    server.put(&room.host, "audio").await;
    let (status, value) = server.allow(&room.host, Everyone).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value, json!({"recording_access": "everyone"}));
    let told = server.metadata();
    assert_eq!(told.recording_access, Everyone);
    // The three are one text, and none may overwrite the others.
    assert!(told.recording.is_active());
    server.set_guest_entry(&room, "ask").await;
    server.delete(&room.host).await;
    let told = server.metadata();
    let settings = (told.recording_access, told.guest_entry);
    assert_eq!(settings, (Everyone, GuestEntry::Ask));
    let again = joined(server.rejoin(&room.guest, &room.id).await);
    assert_eq!((again.recording_access, again.guest_entry), settings);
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
    let again = server.join(&room.invite, room.co_host.login()).await;
    assert_eq!(again.role, Role::CoHost);
    let again = joined(server.rejoin(&room.guest, &room.id).await);
    assert_eq!(again.participant_id, room.guest.participant_id);
    assert_eq!(again.room_title, "Radio");
    assert_eq!(server.put(&room.host, "audio").await.0, StatusCode::OK);
    server.some_rounds().await;
    for who in room.everybody() {
        assert_eq!(server.media.shown(who), Some(who.role));
    }
}

#[tokio::test]
async fn a_room_session_ends_a_day_after_coming_in() {
    let server = server_with(|config| config.session_ttl = HOUR).await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    for _ in 0..5 {
        joined(server.rejoin(&room.guest, &room.id).await);
    }
    let on_time = "select count(*) from sessions
        join participants on participants.id = participant_id
        where expires_at = joined_at + interval '1 hour'";
    assert_eq!(
        server.count(on_time).await,
        4,
        "coming back does not make it longer"
    );
    let over = server.sql("update sessions set expires_at = now()").await;
    assert_eq!(over, 4);
    server.until_gone(&room.guest).await;
    for who in room.everybody() {
        assert_eq!(said(&server.rejoin(who, &room.id).await), NOBODY);
    }
    // Everybody else has a login.
    server.some_rounds().await;
    for who in [&room.host, &room.co_host, &room.invited] {
        assert_eq!(server.media.shown(who), Some(who.role));
    }
    assert_eq!(said(&server.delete(&room.host).await), OK);
}

#[tokio::test]
async fn broken_and_old_links_get_an_answer_that_says_so() {
    let server = server().await;
    let room = server.room().await;
    let token = &room.invite.0;
    let old = server.room().await;
    new_link(&server, &old, &old.host).await;
    for (what, invite) in [
        ("cut off", token[..40].to_owned()),
        ("something added", format!("{token}%29")),
        ("not text", "%FF%FE".to_owned()),
        ("character 0", "%00".to_owned()),
        ("nothing left", String::new()),
        ("replaced", old.invite.0.clone()),
    ] {
        let of = |rest: &str| format!("/api/invites/{invite}{rest}");
        let name = json!({"display_name": "N"});
        let request = json!({"request": "made up"});
        for (method, path, body) in [
            (Method::GET, of(""), None),
            (Method::POST, of("/join"), Some(name.clone())),
            (Method::POST, of("/requests"), Some(name)),
            (Method::POST, of("/requests/check"), Some(request.clone())),
            (Method::POST, of("/requests/withdraw"), Some(request)),
        ] {
            // Without a token the address of the second is that of the first link.
            if invite.is_empty() && method == Method::POST {
                continue;
            }
            let answer = server.call(method, &path, (), body).await;
            assert_eq!(said(&answer), NOT_FOUND, "{what}, {path}: {}", answer.1);
        }
    }
}

#[tokio::test]
async fn the_list_of_meetings() {
    let server = server().await;
    let (host, other, admin) = tokio::join!(server.account(), server.account(), server.account());
    let make = format!(
        "update accounts set is_admin = true where id = '{}'",
        admin.id()
    );
    server.sql(&make).await;
    let mut made = Vec::new();
    for title in ["1", "2", "3"] {
        let invited = json!([
            {"email": other.account.email, "co_host": false},
            {"email": admin.account.email, "co_host": true},
        ]);
        let invited = if title == "2" { invited } else { json!([]) };
        let settings = json!({"title": title, "invited": invited});
        made.push(server.create(&host, settings).await);
    }
    server.create(&admin, json!({"title": "4"})).await;
    let titles = async |who: &Somebody| -> Vec<String> {
        let list = meetings(&server, who).await;
        list.into_iter().map(|meeting| meeting.title).collect()
    };
    assert_eq!(titles(&host).await, ["3", "2", "1"]);
    assert_eq!(titles(&other).await, ["2"]);
    // An administrator sees no more than anybody else.
    assert_eq!(titles(&admin).await, ["4", "2"]);

    let first = invite_of(&made[0]);
    let guest = server.come_in(&first, None).await;
    assert_eq!(titles(&host).await, ["1", "3", "2"]);
    // Coming back is no use of it.
    let used = meetings(&server, &host).await[0].last_used_at;
    assert!(used > made[0].last_used_at);
    joined(server.rejoin(&guest, &made[0].room_id).await);
    assert_eq!(meetings(&server, &host).await[0].last_used_at, used);
    let some = async |count: usize| -> (Vec<String>, bool) {
        let path = format!("/api/rooms?count={count}");
        let list: MeetingList = server.ask(Method::GET, &path, &host, None).await;
        let titles = list.meetings.into_iter().map(|meeting| meeting.title);
        (titles.collect(), list.more)
    };
    assert_eq!(some(2).await, (vec!["1".into(), "3".into()], true));
    assert_eq!(
        some(3).await,
        (vec!["1".into(), "3".into(), "2".into()], false)
    );

    let inside = async || meetings(&server, &host).await[0].people_inside;
    server
        .until("one inside", async || inside().await == 1)
        .await;
    server.media.leave(&guest);
    server
        .until("nobody inside", async || inside().await == 0)
        .await;

    // Whoever is only invited does not learn who else is, or who waits.
    let second = invite_of(&made[1]);
    let path = format!("/api/rooms/{}/guest-entry", made[1].room_id);
    let body = json!({"guest_entry": "ask"});
    let _: Meeting = server.ask(Method::PUT, &path, &admin, Some(body)).await;
    let path = format!("/api/invites/{}/requests", second.0);
    let body = json!({"display_name": "参加者F"});
    let _: EntryRequestCreated = server.ask(Method::POST, &path, (), Some(body)).await;
    let for_co_host = server.meeting(&admin, &made[1].room_id).await;
    let control = for_co_host.control.unwrap();
    assert_eq!((control.waiting, control.invited.len()), (1, 2));
    let list = server.call(Method::GET, "/api/rooms", &other, None).await.1;
    assert_eq!(list["meetings"][0]["control"], Value::Null);
    let text = list.to_string();
    let Account {
        id,
        email,
        display_name,
        ..
    } = &admin.account;
    for private in [&id.0, email, display_name] {
        assert!(!text.contains(private.as_str()), "{private}");
    }
}

#[tokio::test]
async fn a_new_link_ends_what_the_old_one_gave() {
    let server = server().await;
    let room = server.room().await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let file = large_file(&server, &room).await;
    let gone = server.come_in(&room.invite, None).await;
    let host_elsewhere = server
        .come_in(&room.invite, Some(room.host.somebody()))
        .await;
    let mut never_connected = Vec::new();
    for _ in 0..50 {
        never_connected.push(server.join(&room.invite, ()).await);
    }
    let _ = server.join(&room.invite, room.invited.login()).await;
    server.media.leave(&gone);
    server.media.leave(&host_elsewhere);
    server.media.leave(&room.co_host);
    let replaced = async |who: &InCall| {
        let meeting = server.meeting(who, &room.id).await;
        meeting.control.unwrap().link_replaced
    };
    assert_eq!(replaced(&room.host).await, None);
    let (theirs, own) = (
        begin_download(&server, &file, &gone).await,
        begin_download(&server, &file, &room.guest).await,
    );

    let new = new_link(&server, &room, &room.co_host).await;
    let (theirs, own) = tokio::join!(breaks_off(theirs), breaks_off(own));
    assert_eq!((theirs, own), (true, false));
    assert_ne!(new, room.invite);
    let answer = server
        .try_to_join(&room.invite, room.host.login(), None)
        .await;
    assert_eq!(said(&answer), NOT_FOUND);
    let by = Person {
        id: room.co_host.somebody().id().clone(),
        display_name: room.co_host.somebody().account.display_name.clone(),
    };
    for who in [&room.host, &room.co_host] {
        let replaced = replaced(who).await.unwrap();
        assert_eq!(replaced.by, by);
        assert_eq!(invite_of(&server.meeting(who, &room.id).await), new);
    }

    // Whoever is in the call stays, and can come back.
    for who in [&room.host, &room.invited, &room.guest] {
        joined(server.rejoin(who, &room.id).await);
    }
    let absent = InCall {
        account: None,
        joined: never_connected[7].clone(),
    };
    for who in [&gone, &absent] {
        assert_eq!(said(&server.rejoin(who, &room.id).await), NOBODY);
        assert_eq!(said(&server.list(who).await), NOBODY);
    }
    assert_eq!(said(&server.rejoin(&room.co_host, &room.id).await), NOBODY);
    assert_eq!(
        server.join(&new, room.co_host.login()).await.role,
        Role::CoHost
    );
    assert_eq!(server.join(&new, ()).await.role, Role::Guest);

    // The media server is told of the guests who are not there, and only of them.
    let expected: BTreeSet<_> = never_connected
        .iter()
        .chain([&gone.joined])
        .map(|who| who.participant_id.0.clone())
        .collect();
    let removed = || -> BTreeSet<String> {
        let removed = server.media.removed.lock().unwrap();
        removed.iter().map(|person| person.0.clone()).collect()
    };
    server
        .until("turned away", async || removed().len() >= 51)
        .await;
    server.some_rounds().await;
    assert_eq!(removed(), expected);

    // The next one names whoever made that.
    new_link(&server, &room, &room.host).await;
    let by = replaced(&room.co_host).await.unwrap().by;
    assert_eq!(&by.id, room.host.somebody().id());
}

#[tokio::test]
async fn without_the_media_server_the_link_stays() {
    let server = server().await;
    let room = server.room().await;
    server.set_guest_entry(&room, "ask").await;
    let ask = format!("/api/invites/{}/requests", room.invite.0);
    let name = Some(json!({"display_name": "参加者E"}));
    let asked: EntryRequestCreated = server.ask(Method::POST, &ask, (), name).await;
    let path = room.path("invite");
    for is_stuck in [false, true] {
        server.media.down.store(!is_stuck, SeqCst);
        if is_stuck {
            server.media.stuck.lock().unwrap().insert(room.id.clone());
        }
        let answer = server.call(Method::POST, &path, &room.host, None).await;
        assert_eq!(said(&answer), UNAVAILABLE);
    }
    server.media.stuck.lock().unwrap().clear();
    let check = Some(json!({ "request": asked.request }));
    let check: EntryAnswer = server
        .ask(Method::POST, &format!("{ask}/check"), (), check)
        .await;
    assert_eq!(check, EntryAnswer::Waiting);
    for who in room.everybody() {
        joined(server.rejoin(who, &room.id).await);
    }
    assert_eq!(
        server.join(&room.invite, room.host.login()).await.role,
        Role::Host
    );
}

#[tokio::test]
async fn whoever_could_not_be_turned_away_is_taken_out_later() {
    let server = server().await;
    let room = server.room().await;
    let late = server.join(&room.invite, ()).await;
    server.media.fail_remove.store(true, SeqCst);
    new_link(&server, &room, &room.host).await;
    server.some_rounds().await;
    // With the token of before.
    server.media.connect(&late);
    server.some_rounds().await;
    assert!(server.media.is_there(&late));
    server.media.fail_remove.store(false, SeqCst);
    server.until_gone(&late).await;
    assert!(server.media.is_there(&room.guest));
}

#[tokio::test]
async fn joining_at_the_moment_of_the_new_link() {
    let server = server().await;
    let mut room = server.room().await;
    let (mut inside, mut outside) = (0, 0);
    for n in 0..40 {
        let old = room.invite.clone();
        let (answer, new) = at_the_same_moment(
            n,
            server.try_to_join(&old, (), None),
            new_link(&server, &room, &room.host),
        )
        .await;
        if said(&answer) == NOT_FOUND {
            outside += 1;
        } else {
            let guest = joined(answer);
            assert_eq!(
                said(&server.rejoin(&guest, &room.id).await),
                NOBODY,
                "round {n}"
            );
            inside += 1;
        }
        room.invite = new;
    }
    assert!(
        inside > 0 && outside > 0,
        "{inside} came in, {outside} did not"
    );
}

#[tokio::test]
async fn taking_a_guest_out() {
    let server = server().await;
    let room = server.room().await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let file = large_file(&server, &room).await;
    server.put(&room.host, "audio").await;
    let second = server.come_in(&room.invite, None).await;
    let (theirs, own) = (
        begin_download(&server, &file, &room.guest).await,
        begin_download(&server, &file, &second).await,
    );
    let answer = take_out(&server, &room, &room.host, &room.guest, None).await;
    assert_eq!(said(&answer), OK, "{}", answer.1);
    server.until_gone(&room.guest).await;
    let (theirs, own) = tokio::join!(breaks_off(theirs), breaks_off(own));
    assert_eq!((theirs, own), (true, false));
    assert_eq!(said(&server.rejoin(&room.guest, &room.id).await), NOBODY);
    assert_eq!(said(&server.list(&room.guest).await), NOBODY);
    // With the token of before.
    server.media.connect(&room.guest);
    server.until_gone(&room.guest).await;
    let answer = take_out(&server, &room, &room.host, &room.guest, None).await;
    assert_eq!(said(&answer), OK, "a second time");

    // The co-host does it too, also alone, and also for somebody who has just lost the connection.
    server.media.leave(&room.host);
    let absent = server.come_in(&room.invite, None).await;
    server.media.leave(&absent);
    for guest in [&second, &absent] {
        let answer = take_out(&server, &room, &room.co_host, guest, None).await;
        assert_eq!(said(&answer), OK);
        let what = "the media server was told";
        server
            .until(what, async || server.media.was_removed(guest))
            .await;
    }

    for who in [&room.co_host, &room.invited] {
        assert!(server.media.is_there(who));
    }
    assert!(
        server.state(&room).await.is_active(),
        "the recording goes on"
    );
    let other = server.room().await;
    let made_up = JoinResponse {
        participant_id: ParticipantId("made up".into()),
        ..other.guest.joined.clone()
    };
    for person in [&other.guest.joined, &made_up] {
        let answer = take_out(&server, &room, &room.host, person, None).await;
        assert_eq!(said(&answer), NOT_FOUND);
    }
    server.some_rounds().await;
    assert!(server.media.is_there(&other.guest));
}

#[tokio::test]
async fn a_guest_who_turns_out_to_be_a_co_host_is_out_of_reach_for_another() {
    let server = server().await;
    let room = server.room().await;
    let second = server.account().await;
    invite(&server, &room, &second, true).await;
    let who = Caller {
        login: Some(second.login.clone()),
        ..room.guest.session()
    };
    assert_eq!(
        joined(server.rejoin(who, &room.id).await).role,
        Role::CoHost
    );
    let answer = take_out(&server, &room, &room.co_host, &room.guest, Some("closed")).await;
    assert_eq!(said(&answer), NO);
    server.some_rounds().await;
    assert!(server.media.is_there(&room.guest));
    let control = server.meeting(&room.host, &room.id).await.control.unwrap();
    assert_eq!(
        (control.guest_entry, control.invited.len()),
        (GuestEntry::Open, 3)
    );
}

#[tokio::test]
async fn taking_somebody_out_while_the_media_server_is_away() {
    let server = server().await;
    let room = server.room().await;
    server.media.down.store(true, SeqCst);
    let answer = take_out(&server, &room, &room.host, &room.guest, None).await;
    assert_eq!(said(&answer), OK);
    assert_eq!(said(&server.rejoin(&room.guest, &room.id).await), NOBODY);
    server.some_rounds().await;
    assert!(server.media.is_there(&room.guest));
    server.media.down.store(false, SeqCst);
    server.until_gone(&room.guest).await;
}

#[tokio::test]
async fn taking_an_invited_person_out_takes_all_their_devices() {
    let server = server().await;
    let room = server.room().await;
    let other = server.room().await;
    server.set_guest_entry(&room, "ask").await;
    for co_host in [false, true] {
        let person = server.account().await;
        // They were waiting on one device when they were put on the list.
        let waits = server.log_in(person.id()).await;
        let ask = format!("/api/invites/{}/requests", room.invite.0);
        let name = Some(json!({"display_name": "参加者E"}));
        let asked: EntryRequestCreated = server.ask(Method::POST, &ask, &waits, name).await;
        invite(&server, &room, &person, co_host).await;
        invite(&server, &other, &person, co_host).await;
        let second = server.log_in(person.id()).await;
        let first_device = server.come_in(&room.invite, Some(&person)).await;
        let second_device = server.come_in(&room.invite, Some(&second)).await;
        let elsewhere = server.come_in(&other.invite, Some(&person)).await;
        assert_eq!(meetings(&server, &person).await.len(), 2);

        let answer = take_out(&server, &room, &room.co_host, &first_device, None).await;
        assert_eq!(said(&answer), NO, "only the host");
        let answer = take_out(&server, &room, &room.host, &first_device, None).await;
        assert_eq!(said(&answer), OK);
        let meeting: Meeting = serde_json::from_value(answer.1).unwrap();
        let control = meeting.control.unwrap();
        assert_eq!((control.invited.len(), control.waiting), (2, 0));
        for device in [&first_device, &second_device] {
            server.until_gone(device).await;
            assert_eq!(said(&server.rejoin(device, &room.id).await), NOBODY);
        }
        let check = Some(json!({ "request": asked.request }));
        let path = format!("{ask}/check");
        let check: EntryAnswer = server.ask(Method::POST, &path, &waits, check).await;
        assert_eq!(check, EntryAnswer::Ended);
        let answer = server.try_to_join(&room.invite, &person, None).await;
        assert_eq!(said(&answer), MUST_ASK);

        // Nothing else of theirs is touched.
        let left = meetings(&server, &person).await;
        assert!(matches!(&left[..], [meeting] if meeting.room_id == other.id));
        assert!(server.media.is_there(&elsewhere));
        joined(server.rejoin(&elsewhere, &other.id).await);
        let answer = server
            .call(Method::GET, "/api/account", &second, None)
            .await;
        assert_eq!(said(&answer), OK);
    }
    for who in room.everybody() {
        assert!(server.media.is_there(who));
    }
}

#[tokio::test]
async fn taking_somebody_out_and_closing_the_door_is_one_step() {
    let server = server().await;
    let room = server.room().await;
    let (mut inside, mut outside) = (0, 0);
    for n in 0..40 {
        server.set_guest_entry(&room, "open").await;
        let guest = server.come_in(&room.invite, None).await;
        let (again, answer) = at_the_same_moment(
            n,
            server.try_to_join(&room.invite, (), None),
            take_out(&server, &room, &room.host, &guest, Some("ask")),
        )
        .await;
        assert_eq!(said(&answer), OK);
        assert_eq!(answer.1["control"]["guest_entry"], "ask");
        if said(&again) == MUST_ASK {
            outside += 1;
        } else {
            // In before that, so everybody sees them and they can be taken out too.
            let again = joined(again);
            let answer = take_out(&server, &room, &room.host, &again, None).await;
            assert_eq!(
                (said(&answer), &answer.1["control"]["guest_entry"]),
                (OK, &json!("ask"))
            );
            inside += 1;
        }
        let answer = server.try_to_join(&room.invite, (), None).await;
        assert_eq!(said(&answer), MUST_ASK);
    }
    assert!(
        inside > 0 && outside > 0,
        "{inside} came in, {outside} did not"
    );
    for who in room.everybody() {
        assert!(server.media.is_there(who));
    }
    assert_eq!(server.metadata().guest_entry, GuestEntry::Ask);
}

#[tokio::test]
async fn several_sessions_made_beforehand() {
    let server = server().await;
    let room = server.room().await;
    let first = server.come_in(&room.invite, None).await;
    let others = [
        server.join(&room.invite, ()).await,
        server.join(&room.invite, ()).await,
    ];
    take_out(&server, &room, &room.host, &first, Some("ask")).await;
    assert_eq!(said(&server.rejoin(&first, &room.id).await), NOBODY);
    // Nobody can tell that these are the same person.
    for other in &others {
        joined(server.rejoin(other, &room.id).await);
    }
    server
        .sql("update participants set seen_at = now() - interval '11 minutes'")
        .await;
    for other in &others {
        assert_eq!(said(&server.rejoin(other, &room.id).await), MUST_ASK);
    }
    new_link(&server, &room, &room.host).await;
    for other in &others {
        assert_eq!(said(&server.rejoin(other, &room.id).await), NOBODY);
    }
}

#[tokio::test]
async fn a_room_without_an_owner() {
    let server = server().await;
    let add = "insert into rooms (id, title, invite, guest_entry, recording_access)
        values ('old', '1回目', 'old-link', 'open', 'hosts')";
    server.sql(add).await;
    let link = InviteToken("old-link".into());
    let stranger = server.account().await;
    let guest = server.come_in(&link, None).await;
    let with_login = server.come_in(&link, Some(&stranger)).await;
    assert_eq!((guest.role, with_login.role), (Role::Guest, Role::Guest));
    for (route, for_stranger, for_guest, for_nobody) in [
        ("GET ", NO, LOGIN, LOGIN),
        ("POST /invite", NO, LOGIN, LOGIN),
        ("GET /requests", NO, LOGIN, LOGIN),
        ("DELETE /invited/x", NO, LOGIN, LOGIN),
        ("DELETE /recording", NO, NO, NOBODY),
        ("GET /recordings", NO, NO, NOBODY),
    ] {
        let (method, rest) = route.split_once(' ').unwrap();
        let path = format!("/api/rooms/old{rest}");
        for (who, expected) in [
            (Caller::from(&stranger), for_stranger),
            (guest.session(), for_guest),
            (Caller::default(), for_nobody),
        ] {
            let answer = server
                .call(method.parse().unwrap(), &path, &who, None)
                .await;
            assert_eq!(said(&answer), expected, "{route} by {who:?}");
        }
    }
    assert_eq!(meetings(&server, &stranger).await, []);
    server.some_rounds().await;
    assert_eq!(server.media.shown(&with_login), Some(Role::Guest));
}

#[tokio::test]
async fn in_a_room_without_an_owner_nobody_gets_more_than_elsewhere() {
    let stage = Stage::new().await;
    let mut callers = stage.callers().await;
    // Whoever made it is a stranger there now.
    stage.server.sql("update rooms set owner_id = null").await;
    for who in &mut callers {
        if who.kind == Kind::Host {
            who.kind = Kind::Stranger;
        }
    }
    let kinds = [Kind::Stranger, Kind::Admin, Kind::Guest, Kind::Nobody];
    let mut asked = BTreeSet::new();
    for row in TABLE {
        let (route, case, answers) = row;
        let is_about_the_room = ["{room_id}", "{invite}", "{id}", "{recording_id}"]
            .iter()
            .any(|part| route.contains(part));
        if !is_about_the_room {
            continue;
        }
        for who in callers.iter().filter(|who| kinds.contains(&who.kind)) {
            let answer = stage.send(row, who).await;
            let expected = answers[who.kind as usize];
            let what = format!("{route} ({case}) by {}", who.name);
            assert_eq!(said(&answer), expected, "{what}: {}", answer.1);
            if expected == OK {
                check_role(route, who, &answer.1);
            }
        }
        asked.insert(route);
    }
    assert!(asked.len() > 15, "{asked:?}");
}

#[tokio::test]
async fn the_list_of_invited_people() {
    let server = server().await;
    let room = server.room().await;
    let set = async |email: &str, co_host: bool| {
        let answer = server.invite(&room.host, &room.id, email, co_host);
        answer.await
    };
    let own = &room.host.somebody().account.email;
    for email in ["nobody", "", "a@", "a@@example.com", "a b@example.com", own] {
        assert_eq!(said(&set(email, false).await), INVALID, "{email}");
    }
    let row = room.path("invited/nobody");
    let mark = Some(json!({"co_host": true}));
    let answer = server.call(Method::PUT, &row, &room.host, mark.clone());
    assert_eq!(said(&answer.await), NOT_FOUND);
    let answer = server.call(Method::DELETE, &row, &room.host, None).await;
    assert_eq!(said(&answer), NOT_FOUND);
    // A row of another meeting is none of this one.
    let other = server.room().await;
    let theirs = &invited(&server, &other).await[0];
    let row = room.path(&format!("invited/{}", theirs.id));
    let answer = server.call(Method::PUT, &row, &room.host, mark).await;
    assert_eq!(said(&answer), NOT_FOUND);
    let answer = server.call(Method::DELETE, &row, &room.host, None).await;
    assert_eq!(said(&answer), NOT_FOUND);
    assert_eq!(invited(&server, &other).await[0], *theirs);

    let stopped = server.account().await;
    let stop = format!(
        "update accounts set disabled = true where id = '{}'",
        stopped.id()
    );
    server.sql(&stop).await;
    let meeting = invite(&server, &room, &stopped, true).await;
    assert_eq!(meeting.control.unwrap().invited.len(), 3);
    assert_eq!(server.join(&room.invite, &stopped).await.role, Role::Guest);
    take_off(&server, &room, &stopped).await;

    // Two are there already, one of them a co-host. The last places go to one of two at the same moment.
    many_accounts(&server, 40).await;
    let many = |n: usize| format!("many{n}@example.com");
    for n in 1..=8 {
        assert_eq!(said(&set(&many(n), true).await), OK);
    }
    let both = async |a: (usize, bool), b: (usize, bool)| {
        let (first, second) = (many(a.0), many(b.0));
        let (first, second) = tokio::join!(set(&first, a.1), set(&second, b.1));
        let mut answers = [said(&first), said(&second)];
        answers.sort_unstable();
        assert_eq!(answers, [OK, CONFLICT]);
    };
    both((9, true), (10, true)).await;
    let last = invited(&server, &room).await.pop().unwrap();
    let last = room.path(&format!("invited/{}", last.id));
    let _: Meeting = server.ask(Method::DELETE, &last, &room.host, None).await;
    for n in 9..=97 {
        assert_eq!(said(&set(&many(n), n == 9).await), OK, "{n}");
    }
    // One co-host more has no place, whether they are new or on the list.
    assert_eq!(said(&set(&many(98), true).await), CONFLICT);
    let list = invited(&server, &room).await;
    let tenth = list.iter().find(|row| row.email == Some(many(10)));
    let tenth = room.path(&format!("invited/{}", tenth.unwrap().id));
    let mark = Some(json!({"co_host": true}));
    let answer = server.call(Method::PUT, &tenth, &room.host, mark).await;
    assert_eq!(said(&answer), CONFLICT);
    assert!(invited(&server, &room).await == list);
    both((98, false), (99, false)).await;
    let list = invited(&server, &room).await;
    let co_hosts = list.iter().filter(|person| person.co_host).count();
    assert_eq!((list.len(), co_hosts), (100, 10));
    // Whoever is there needs no new place, however they are typed, and nothing about them changes. The mark has a route of
    // its own.
    let co_host = list.iter().find(|row| row.email == Some(many(9)));
    let co_host = co_host.unwrap().clone();
    assert!(co_host.co_host);
    for (typed, co_host) in [
        (" Many9@Example.com. ", false),
        ("MANY11@example.com", true),
    ] {
        assert_eq!(said(&set(typed, co_host).await), OK, "{typed}");
        assert!(invited(&server, &room).await == list, "{typed}");
    }
    let row = room.path(&format!("invited/{}", co_host.id));
    let mark = Some(json!({"co_host": false}));
    let meeting: Meeting = server.ask(Method::PUT, &row, &room.host, mark).await;
    let expected = InvitedPerson {
        co_host: false,
        ..co_host
    };
    let after = meeting.control.unwrap().invited;
    assert_eq!((after.len(), after.contains(&expected)), (100, true));
}

/// Addresses that no mail reaches. Nobody registers with one, but people from before can have one.
const FROM_BEFORE: [&str; 4] = [
    "kanri@127.0.0.1",
    "a.b@example.com:25",
    "a..b@example.com",
    "参加者@example.com",
];

#[tokio::test]
async fn people_from_before_can_be_invited_by_the_address_that_they_have() {
    for has_mail in [true, false] {
        let server = match has_mail {
            true => server().await,
            false => server_with(|config| config.mail = None).await,
        };
        let (host, person) = tokio::join!(server.account(), server.account());
        for email in FROM_BEFORE {
            let change = format!(
                "update accounts set email = '{email}' where id = '{}'",
                person.id()
            );
            server.sql(&change).await;
            let list = json!({
                "guest_entry": "ask", "invited": [{"email": email, "co_host": true}],
            });
            let created = server.create(&host, list).await;
            let later = server.create(&host, json!({"guest_entry": "ask"})).await;
            let answer = server
                .invite(&host, &later.room_id, &email.to_uppercase(), false)
                .await;
            assert_eq!(said(&answer), OK, "{email}: {}", answer.1);
            for (meeting, role) in [(&created, Role::CoHost), (&later, Role::Invited)] {
                let joined = server.join(&invite_of(meeting), &person).await;
                assert_eq!(joined.role, role, "{email}");
            }
            // Whoever is there to choose from can be chosen.
            assert_eq!(people(&server, &host).await[0].0, email);
        }
        assert_eq!(people(&server, &host).await.len(), FROM_BEFORE.len());
    }
}

/// Puts an address on the list for which nobody is there, as a server with mail does it.
async fn let_wait(server: &Server, room: &RoomId, email: &str, co_host: bool) {
    let waits = format!(
        "insert into invited (room_id, id, email, co_host)
         values ('{room}', 'waits', '{email}', {co_host})"
    );
    server.sql(&waits).await;
}

/// Proves an address with the code from the mail to it, for whatever this proof is good for.
async fn code_for(server: &Server, email: &str, started: (StatusCode, Value)) -> (Value, MailCode) {
    assert_eq!(started.0, StatusCode::ACCEPTED, "{}", started.1);
    assert_eq!(started.1["needs_code"], true);
    let code = server.mail.code_for(email, 1).await;
    (started.1["proof"].clone(), code)
}

/// Somebody new, who makes their account in the app.
async fn register(server: &Server, email: &str, name: &str) -> Somebody {
    server
        .sql("update server_settings set registering = 'anybody'")
        .await;
    let call = async |path: &str, body: Value| {
        let answer = server.call(Method::POST, path, (), Some(body)).await;
        assert!(answer.0.is_success(), "{path}: {}", answer.1);
        answer
    };
    let started = call("/api/registrations", json!({ "email": email })).await;
    let (proof, code) = code_for(server, email, started).await;
    call("/api/proofs/code", json!({"proof": proof, "code": code})).await;
    let body = json!({
        "proof": proof, "display_name": name, "password": "correct horse battery staple",
    });
    let (_, value) = call("/api/app-logins/registration", body).await;
    let entered: AppLoginResponse = serde_json::from_value(value).unwrap();
    Somebody {
        account: entered.account,
        login: entered.login_token,
        mark: entered.mark,
    }
}

/// 確認する in the settings.
async fn prove_own_address(server: &Server, email: &str, who: impl Into<Caller>) {
    let (path, who) = ("/api/account/email", who.into());
    let body = Some(json!({ "email": email }));
    let started = server.call(Method::POST, path, &who, body).await;
    let (proof, code) = code_for(server, email, started).await;
    let body = Some(json!({"proof": proof, "code": code}));
    let account: Account = server.ask(Method::PUT, path, &who, body).await;
    assert!(account.email_proven);
}

/// Somebody can be invited before they have an account.
#[tokio::test]
async fn whoever_registers_finds_the_meetings_that_wait_for_them() {
    let server = server().await;
    let (host, other) = tokio::join!(server.account(), server.account());
    let email = "sanka.f@example.com";
    let list = json!({"guest_entry": "ask", "invited": [{"email": email, "co_host": true}]});
    let first = server.create(&host, list).await;
    let second = server
        .create(&other, json!({"guest_entry": "closed"}))
        .await;
    let answer = server.invite(&other, &second.room_id, "Sanka.F@Example.com", false);
    assert_eq!(said(&answer.await), OK);
    let third = server.create(&host, json!({"guest_entry": "ask"})).await;

    let person = register(&server, email, "参加者F").await;
    let mut found: Vec<_> = (meetings(&server, &person).await.into_iter())
        .map(|meeting| (meeting.room_id, meeting.role))
        .collect();
    let mut expected = vec![
        (first.room_id.clone(), Role::CoHost),
        (second.room_id.clone(), Role::Invited),
    ];
    found.sort_by(|a, b| a.0.0.cmp(&b.0.0));
    expected.sort_by(|a, b| a.0.0.cmp(&b.0.0));
    assert_eq!(found, expected);
    // The host does not see that they are there now, but that they have come.
    let shown = async || list_of(&server, &host, &first.room_id).await.remove(0);
    let row = shown().await;
    assert_eq!(
        (row.email.as_deref(), row.display_name),
        (Some(email), None)
    );
    for (meeting, role) in [(&first, Role::CoHost), (&second, Role::Invited)] {
        let answer = server.try_to_join(&invite_of(meeting), &person, None).await;
        assert_eq!(joined(answer).role, role);
    }
    assert_eq!(shown().await.display_name.as_deref(), Some("参加者F"));
    let answer = server.try_to_join(&invite_of(&third), &person, None).await;
    assert_eq!(said(&answer), MUST_ASK);
}

/// Whichever of the two is first, the invitation finds them. So does one for the address that they give up, which the
/// same host has invited before.
#[tokio::test]
async fn an_address_is_invited_at_the_moment_at_which_it_is_proven() {
    let server = server().await;
    let (host, person) = tokio::join!(server.account(), server.account());
    let mut old = person.account.email.clone();
    let list = json!({"invited": [{"email": old, "co_host": false}]});
    let first = server.create(&host, list).await.room_id;
    let mut waited = 0;
    for n in 0..40 {
        // Now the old one comes first in the alphabet, now the new one.
        let new = format!("{}{n}@example.com", if n % 4 < 2 { "a" } else { "z" });
        let begin = format!(
            "insert into proofs (token_hash, purpose, email, account_id, needs_code, code_hash,
                 expires_at)
             values (sha256('proof {n}'), 'change', '{new}', '{}', true,
                 sha256('proof {n}:12345678'), now() + interval '1 hour')",
            person.id()
        );
        server.sql(&begin).await;
        let finish = json!({"proof": format!("proof {n}"), "code": "12345678"});
        let prove = server.call(Method::PUT, "/api/account/email", &person, Some(finish));
        let invite = async {
            if n % 2 == 0 {
                let list = [&new, &old].map(|email| json!({"email": email, "co_host": false}));
                return server
                    .create(&host, json!({ "invited": list }))
                    .await
                    .room_id;
            }
            let answer = server.invite(&host, &first, &new, false).await;
            assert_eq!(said(&answer), OK, "{}", answer.1);
            first.clone()
        };
        let (proven, room) = at_the_same_moment(n, prove, invite).await;
        assert_eq!(said(&proven), OK, "round {n}: {}", proven.1);
        let theirs = format!(
            "select count(*) from invited
             where room_id = '{room}' and email in ('{new}', '{old}') and account_id = '{}'",
            person.id()
        );
        let expected = if n % 2 == 0 { 2 } else { 1 };
        assert_eq!(server.count(&theirs).await, expected, "round {n}");
        // The proof has written this row too, so it was there before.
        let did_wait = format!(
            "select count(*) from invited join accounts on accounts.id = account_id
             where room_id = '{room}' and invited.email = '{new}' and invited.xmin = accounts.xmin"
        );
        waited += server.count(&did_wait).await;
        old = new;
    }
    assert!(waited > 0 && waited < 40, "{waited} of 40 waited");
}

/// Without mail an address is only a name to log in with. Whoever takes one that waits in a meeting from the time with
/// mail is not in there by that.
#[tokio::test]
async fn an_address_that_nobody_has_proven_finds_no_invitation() {
    let database = new_database().await;
    let server = start(|config| config.mail = None, database.clone()).await;
    let host = server.account().await;
    let meeting = server.create(&host, json!({"guest_entry": "ask"})).await;
    let_wait(&server, &meeting.room_id, "waits@example.com", true).await;
    let (_, browser) = with_password(&server, "sanka.f@example.com", "参加者F").await;
    let person = browser.login().by_cookie();
    let path = "/api/account/email";
    let body = json!({"email": "waits@example.com", "current_password": PASSWORD});
    let started: ProofStarted = server.ask(Method::POST, path, &person, Some(body)).await;
    let body = Some(json!({ "proof": started.proof }));
    let account: Account = server.ask(Method::PUT, path, &person, body).await;
    assert_eq!(
        (&*account.email, account.email_proven),
        ("waits@example.com", false)
    );
    let link = invite_of(&meeting);
    let answer = server.try_to_join(&link, &person, None).await;
    assert_eq!(said(&answer), MUST_ASK);
    // But they have it, so whoever is invited with it from now on is this account.
    let list = json!({"invited": [{"email": "waits@example.com", "co_host": false}]});
    let next = server.create(&host, list).await;
    assert_eq!(
        server.join(&invite_of(&next), &person).await.role,
        Role::Invited
    );
    drop(server);

    let server = start(|_| {}, database).await;
    let answer = server.try_to_join(&link, &person, None).await;
    assert_eq!(said(&answer), MUST_ASK);
    prove_own_address(&server, "waits@example.com", &person).await;
    assert_eq!(server.join(&link, &person).await.role, Role::CoHost);
}

/// However the host has typed it, and whether they are asked for in the beginning or later.
#[tokio::test]
async fn whoever_is_invited_by_address_comes_in_without_asking() {
    let server = server().await;
    let (host, first, second) = tokio::join!(server.account(), server.account(), server.account());
    let change = "update accounts set email = 'sanka@xn--r8jz45g.test' where id = $1";
    let change = sqlx::query(change).bind(&second.id().0);
    change.execute(&server.pool).await.unwrap();
    let list = json!({
        "guest_entry": "ask",
        "invited": [{"email": format!(" {}. ", first.account.email.to_uppercase()), "co_host": true}],
    });
    let meeting = server.create(&host, list).await;
    let link = invite_of(&meeting);
    let answer = server.try_to_join(&link, &second, None).await;
    assert_eq!(said(&answer), MUST_ASK);
    let answer = server
        .invite(&host, &meeting.room_id, "Sanka@例え.test", false)
        .await;
    assert_eq!(said(&answer), OK);
    for (person, role) in [(&first, Role::CoHost), (&second, Role::Invited)] {
        assert_eq!(meetings(&server, person).await[0].role, role);
        assert_eq!(server.join(&link, person).await.role, role);
    }
}

/// The host looks for what they have typed, not for the form in which a domain travels.
#[tokio::test]
async fn an_invited_address_is_shown_as_people_write_it() {
    let database = new_database().await;
    let server = start(|_| {}, database.clone()).await;
    let host = server.account().await;
    let list = json!({"invited": [{"email": "Sanka@例え.test", "co_host": true}]});
    let meeting = server.create(&host, list).await;
    let shown = |meeting: Meeting| {
        let invited = meeting.control.unwrap().invited.into_iter();
        invited.map(|one| one.email.unwrap()).collect::<Vec<_>>()
    };
    let room = meeting.room_id.clone();
    assert_eq!(shown(meeting), ["sanka@例え.test"]);
    let path = format!("/api/rooms/{room}");
    let again: Meeting = server.ask(Method::GET, &path, &host, None).await;
    assert_eq!(shown(again), ["sanka@例え.test"]);
    let people: PeopleList = server.ask(Method::GET, "/api/people", &host, None).await;
    assert_eq!(people.people[0].email, "sanka@例え.test");
    let stored = "select count(*) from invited where email = 'sanka@xn--r8jz45g.test'";
    assert_eq!(server.count(stored).await, 1);
    // As it is shown, it means the same person.
    let answer = server.invite(&host, &room, "sanka@例え.test", false).await;
    let answer: Meeting = serde_json::from_value(answer.1).unwrap();
    assert_eq!(shown(answer), ["sanka@例え.test"]);
    drop(server);

    let server = start(|config| config.mail = None, database).await;
    let refused = server.invite(&host, &room, "nobody@例え.test", false).await;
    assert_eq!(refused.1["email"], "nobody@例え.test");
}

/// Otherwise everybody with an account could find out who else has one.
#[tokio::test]
async fn inviting_does_not_tell_who_has_an_account() {
    let server = server().await;
    let (host, somebody, from_before) =
        tokio::join!(server.account(), server.account(), server.account());
    let change = format!(
        "update accounts set email = 'kanri@127.0.0.1' where id = '{}'",
        from_before.id()
    );
    server.sql(&change).await;
    let of = async |email: &str| {
        let list = json!({"invited": [{"email": email, "co_host": false}]});
        let created = server.create(&host, list).await;
        let empty = server.create(&host, json!({})).await;
        let answer = server.invite(&host, &empty.room_id, email, false).await;
        assert_eq!(answer.0, StatusCode::OK);
        let later: Meeting = serde_json::from_value(answer.1).unwrap();
        [created, later].map(|meeting| {
            let mut row = meeting.control.unwrap().invited.remove(0);
            assert_eq!(row.email.take().as_deref(), Some(email));
            row.id = InvitedId(String::new());
            row
        })
    };
    let nobodys = of("nobody@example.com").await;
    assert_eq!(of(&somebody.account.email).await, nobodys);
    // Nor of an address that nobody can register with, or whoever is taken has an account from before.
    assert_eq!(of("kanri@127.0.0.1").await, nobodys);
    assert_eq!(of("nobody@127.0.0.1").await, nobodys);
    assert_eq!(of("だれか@example.com").await, nobodys);
}

/// An address waits, and an account gets it without a proof. The host invites it again: in this meeting that says the same
/// as in a new one.
#[tokio::test]
async fn an_address_that_waits_can_be_invited_again() {
    let server = server().await;
    let host = server.account().await;
    let email = "waits@example.com";
    let list = json!({"guest_entry": "ask", "invited": [{"email": email, "co_host": true}]});
    let first = server.create(&host, list.clone()).await;
    let second = server.create(&host, list).await;
    let shown = async |meeting: &Meeting| {
        let meeting = server.meeting(&host, &meeting.room_id).await;
        meeting.control.unwrap().invited
    };
    let before = shown(&first).await;
    let again = async |meeting: &Meeting| {
        let answer = server
            .invite(&host, &meeting.room_id, "Waits@Example.com.", false)
            .await;
        assert_eq!(said(&answer), OK, "{}", answer.1);
    };
    // Nobody has it, so it goes on waiting.
    again(&first).await;
    assert_eq!(shown(&first).await, before);

    let link = server.store.admin_link(email, "参加者F").await.unwrap();
    let device = device();
    let entered = server
        .store
        .use_password_link(&link, "of no password", &device, HOUR);
    let person = Somebody::from(entered.await.unwrap().unwrap());
    let role = async |meeting: &Meeting| {
        let answer = server.try_to_join(&invite_of(meeting), &person, None).await;
        match said(&answer) {
            OK => Some(joined(answer).role),
            refused => {
                assert_eq!(refused, MUST_ASK);
                None
            }
        }
    };
    assert_eq!(role(&first).await, None);
    again(&first).await;
    // The host does not learn that somebody has it by now.
    assert_eq!(shown(&first).await, before);
    assert_eq!(role(&first).await, Some(Role::CoHost));
    assert_eq!(role(&second).await, None);
    // Here the host knows already who comes with this address.
    again(&second).await;
    let name = Some(person.account.display_name.clone());
    assert_eq!(shown(&second).await[0].display_name, name);
    assert_eq!(role(&second).await, Some(Role::CoHost));
}

/// There an address that nobody has can never be proven, and whoever takes it later would be let in.
#[tokio::test]
async fn without_mail_only_people_with_an_account_can_be_invited() {
    let server = server_with(|config| config.mail = None).await;
    let (host, somebody) = tokio::join!(server.account(), server.account());
    let list = json!([
        {"email": somebody.account.email, "co_host": false},
        {"email": "First@Example.com", "co_host": false},
        {"email": "second@example.com", "co_host": false},
    ]);
    let body = json!({
        "title": "T", "invited": list, "guest_entry": "open", "recording_access": "hosts",
    });
    let refused = server
        .call(Method::POST, "/api/rooms", &host, Some(body))
        .await;
    assert_eq!(said(&refused), (404, "address_unknown"));
    assert_eq!(refused.1["email"], "first@example.com");
    assert_eq!(server.count("select count(*) from rooms").await, 0);

    let meeting = server.create(&host, json!({})).await;
    let invite = async |email: &str| server.invite(&host, &meeting.room_id, email, false).await;
    let refused = invite("second@example.com").await;
    assert_eq!(said(&refused), (404, "address_unknown"));
    assert_eq!(refused.1["email"], "second@example.com");
    assert_eq!(said(&invite(&somebody.account.email).await), OK);
    assert_eq!(server.count("select count(*) from invited").await, 1);
    let joined = server.join(&invite_of(&meeting), &somebody).await;
    assert_eq!(joined.role, Role::Invited);

    // One that waits from the time with mail is no exception, and nobody is offered it again.
    let_wait(&server, &meeting.room_id, "waits@example.com", false).await;
    let mark = server.invite(&host, &meeting.room_id, "waits@example.com", true);
    let refused = mark.await;
    assert_eq!(said(&refused), (404, "address_unknown"));
    assert_eq!(refused.1["email"], "waits@example.com");
    let marked = "select count(*) from invited where co_host";
    assert_eq!(server.count(marked).await, 0);
    let known = async || -> Vec<String> {
        let people = people(&server, &host).await.into_iter();
        people.map(|(email, _)| email).collect()
    };
    assert_eq!(known().await, [&*somebody.account.email]);
    // Until somebody has it.
    let person = server.account().await;
    let change = format!(
        "update accounts set email = 'waits@example.com' where id = '{}'",
        person.id()
    );
    server.sql(&change).await;
    let link = invite_of(&meeting);
    assert_eq!(server.join(&link, &person).await.role, Role::Guest);
    assert_eq!(said(&invite("waits@example.com").await), OK);
    assert_eq!(server.join(&link, &person).await.role, Role::Invited);
    assert_eq!(
        known().await,
        ["waits@example.com", &*somebody.account.email]
    );
}

/// Otherwise somebody with an account could go through a list of addresses, and hear of each whether it has one.
#[tokio::test]
async fn without_mail_nobody_can_ask_about_many_addresses() {
    let server = server_with(|config| config.mail = None).await;
    let (host, other, somebody) =
        tokio::join!(server.account(), server.account(), server.account());
    let there = &*somebody.account.email;
    let meeting = server.create(&host, json!({})).await;
    let invite = async |email: &str| server.invite(&host, &meeting.room_id, email, false).await;
    let create = async |who: &Somebody, email: &str| {
        let list = [there, email].map(|email| json!({"email": email, "co_host": false}));
        let body = json!({
            "title": "T", "invited": list, "guest_entry": "open", "recording_access": "hosts",
        });
        let body = Some(body);
        server.call(Method::POST, "/api/rooms", who, body).await
    };
    let unknown = (404, "address_unknown");
    let_wait(&server, &meeting.room_id, "waits@example.com", false).await;
    for n in 0..15 {
        // Whoever is there costs nothing, and neither does what is refused before anybody looks.
        assert_eq!(said(&invite(there).await), OK);
        assert_eq!(said(&invite("nobody").await), INVALID);
        // One that waits on the list of the meeting costs as much as any other.
        let asked = match n % 2 {
            0 => format!("a{n}@example.com"),
            _ => "waits@example.com".to_owned(),
        };
        assert_eq!(said(&invite(&asked).await), unknown);
        let answer = create(&host, &format!("b{n}@example.com")).await;
        assert_eq!(said(&answer), unknown);
    }
    // Then the answer is the same for everybody, wherever they ask.
    for answer in [
        invite("c@example.com").await,
        invite(there).await,
        create(&host, "c@example.com").await,
        create(&host, &other.account.email).await,
    ] {
        assert_eq!(said(&answer), (429, "too_often"));
        let wait = answer.1["wait_seconds"].as_u64().unwrap();
        assert!((3500..=3600).contains(&wait), "{wait}");
        assert_eq!(answer.1["email"], Value::Null);
    }
    assert_eq!(said(&create(&other, "c@example.com").await), unknown);
    // A meeting without invited people asks about nobody.
    server.create(&host, json!({})).await;
}

#[tokio::test]
async fn an_address_changes_hands() {
    let server = server().await;
    let (room, other) = tokio::join!(server.room(), server.room());
    let person = room.invited.somebody();
    let old = &*person.account.email;
    let change = format!(
        "update accounts set email = 'new@example.com' where id = '{}'",
        person.id()
    );
    server.sql(&change).await;
    // They stay where they were. The next meeting of the same host reaches them by the old address too, and that of
    // another host does not.
    let role =
        async |meeting: &Meeting, who: &Somebody| server.join(&invite_of(meeting), who).await.role;
    let list = json!({"invited": [{"email": old, "co_host": true}]});
    let next = server.create(room.host.somebody(), list.clone()).await;
    let elsewhere = server.create(other.host.somebody(), list).await;
    let first = server.meeting(&room.host, &room.id).await;
    assert_eq!(role(&first, person).await, Role::Invited);
    assert_eq!(role(&next, person).await, Role::CoHost);
    assert_eq!(role(&elsewhere, person).await, Role::Guest);

    // Somebody else has it now, without a proof. Nothing that waits is for them, and the list does not show their
    // address beside another person.
    let link = server.store.admin_link(old, "参加者F").await.unwrap();
    let device = device();
    let entered = server
        .store
        .use_password_link(&link, "of no password", &device, HOUR);
    let new = Somebody::from(entered.await.unwrap().unwrap());
    for meeting in [&first, &next, &elsewhere] {
        assert_eq!(role(meeting, &new).await, Role::Guest);
    }
    assert_eq!(role(&next, person).await, Role::CoHost);
    let list = async |meeting: &Meeting, host: &InCall| -> Vec<Option<String>> {
        let meeting = server.meeting(host, &meeting.room_id).await;
        let list = meeting.control.unwrap().invited.into_iter();
        list.map(|row| row.email).collect()
    };
    assert_eq!(list(&next, &room.host).await, [None]);
    assert_eq!(list(&elsewhere, &other.host).await, [Some(old.to_owned())]);

    // Now the address means them, in the same meeting too.
    let answer = server.invite(&room.host, &next.room_id, old, false).await;
    assert_eq!(said(&answer), OK, "{}", answer.1);
    assert_eq!(list(&next, &room.host).await, [None, Some(old.to_owned())]);
    assert_eq!(role(&next, &new).await, Role::Invited);
    assert_eq!(role(&next, person).await, Role::CoHost);

    // What has waited for the address is theirs once a mail has shown that they own it, and nothing else is.
    prove_own_address(&server, old, &new).await;
    assert_eq!(role(&elsewhere, &new).await, Role::CoHost);
    assert_eq!(role(&first, &new).await, Role::Guest);
    assert_eq!(role(&first, person).await, Role::Invited);
}

/// Makes a change while `asking` waits for this address, as somebody does who gives it to an account, or invites it.
async fn while_it_waits_for<T>(
    server: &Server,
    email: &str,
    change: &str,
    asking: impl Future<Output = T>,
) -> T {
    let mut first = server.pool.begin().await.unwrap();
    let lock = "select pg_advisory_xact_lock(hashtextextended($1, 0))";
    let lock = sqlx::query(lock).bind(email);
    lock.execute(&mut *first).await.unwrap();
    let change = async {
        let waits = "select count(*) from pg_stat_activity
            where datname = current_database() and wait_event = 'advisory'";
        let somebody_waits = async || server.count(waits).await > 0;
        server.until("somebody waits", somebody_waits).await;
        let change = sqlx::raw_sql(sqlx::AssertSqlSafe(change.to_owned()));
        change.execute(&mut *first).await.unwrap();
        first.commit().await.unwrap();
    };
    tokio::join!(asking, change).0
}

/// Neither of the two would see what the other one writes. The invitation would wait for somebody who is there already,
/// or an address would stand beside somebody who does not have it any more.
#[tokio::test]
async fn an_address_gets_an_account_while_it_is_invited() {
    let server = server().await;
    let (host, before) = tokio::join!(server.account(), server.account());
    let meeting = server.create(&host, json!({})).await;
    for (id, is_new_meeting) in [("first", true), ("second", false)] {
        let email = format!("{id}@example.com");
        let make = format!(
            "insert into accounts (id, email, display_name, password_hash)
             values ('{id}', '{email}', '参加者F', 'of no password')"
        );
        let list = json!({"invited": [{"email": email, "co_host": false}]});
        let asking = async {
            if is_new_meeting {
                return server.create(&host, list).await;
            }
            let answer = server.invite(&host, &meeting.room_id, &email, false).await;
            assert_eq!(said(&answer), OK, "{}", answer.1);
            serde_json::from_value(answer.1).unwrap()
        };
        let meeting: Meeting = while_it_waits_for(&server, &email, &make, asking).await;
        let person = server.log_in(&AccountId(id.into())).await;
        let role = server.join(&invite_of(&meeting), &person).await.role;
        assert_eq!(role, Role::Invited, "{id}");
    }

    // The host knows somebody by the address who has given it up, and picks them at this moment.
    let email = "third@example.com";
    let pick = format!(
        "insert into invited (room_id, id, email, account_id, co_host)
         values ('{}', 'third', '{email}', '{}', false)",
        meeting.room_id,
        before.id()
    );
    let link = server.store.admin_link(email, "参加者F");
    let link = while_it_waits_for(&server, email, &pick, link).await;
    link.unwrap();
    let row = "select count(*) from invited where id = 'third' and email is null";
    assert_eq!(server.count(row).await, 1);
    let role = server.join(&invite_of(&meeting), &before).await.role;
    assert_eq!(role, Role::Invited);
}

/// By their old address and by the new one. The stronger mark counts, and they go with both rows.
#[tokio::test]
async fn one_person_can_be_invited_twice() {
    let server = server().await;
    let room = server.room().await;
    let person = room.co_host.somebody();
    let change = format!(
        "update accounts set email = 'new@example.com' where id = '{}'",
        person.id()
    );
    server.sql(&change).await;
    let answer = server
        .invite(&room.host, &room.id, "new@example.com", false)
        .await;
    assert_eq!(said(&answer), OK);
    assert_eq!(invited(&server, &room).await.len(), 3);
    let again = server.come_in(&room.invite, Some(person)).await;
    assert_eq!(again.role, Role::CoHost);
    assert_eq!(meetings(&server, person).await.len(), 1);
    let answer = take_out(&server, &room, &room.host, &again, Some("ask")).await;
    assert_eq!(said(&answer), OK);
    assert_eq!(invited(&server, &room).await.len(), 1);
    let answer = server.try_to_join(&room.invite, person, None).await;
    assert_eq!(said(&answer), MUST_ASK);
}

/// Whatever the host can see of the people on the list, without what is different for each row.
async fn list_of(server: &Server, host: &Somebody, room: &RoomId) -> Vec<InvitedPerson> {
    let meeting = server.meeting(host, room).await;
    let mut list = meeting.control.unwrap().invited;
    for row in &mut list {
        row.id = InvitedId(String::new());
    }
    list
}

async fn people(server: &Server, who: &Somebody) -> Vec<(String, Option<String>)> {
    let list: PeopleList = server.ask(Method::GET, "/api/people", who, None).await;
    let people = list.people.into_iter();
    people
        .map(|person| (person.email, person.display_name))
        .collect()
}

/// The host is not told the new address of somebody, also not by the name that would stand beside it at once.
#[tokio::test]
async fn a_name_does_not_tell_whose_address_it_is() {
    let server = server().await;
    let (host, person) = tokio::join!(server.account(), server.account());
    let (old, new) = (&*person.account.email, "new@example.com");
    let name = Some(person.account.display_name.clone());
    let create = async |emails: &[&str]| {
        let person = |email: &&str| json!({"email": email, "co_host": false});
        let list: Vec<Value> = emails.iter().map(person).collect();
        server.create(&host, json!({ "invited": list })).await
    };
    let first = create(&[old]).await;
    server.join(&invite_of(&first), &person).await;
    let change = format!(
        "update accounts set email = '{new}' where id = '{}'",
        person.id()
    );
    server.sql(&change).await;

    let row = |email: &str, display_name: &Option<String>| InvitedPerson {
        id: InvitedId(String::new()),
        email: Some(email.to_owned()),
        display_name: display_name.clone(),
        co_host: false,
    };
    // Beside the address that the host knows them by the name stands at once.
    let next = create(&[old, new, "nobody@example.com"]).await;
    let expected = [
        row(old, &name),
        row(new, &None),
        row("nobody@example.com", &None),
    ];
    assert_eq!(list_of(&server, &host, &next.room_id).await, expected);
    let later = create(&[]).await;
    for row in &expected {
        let email = row.email.as_ref().unwrap();
        let answer = server.invite(&host, &later.room_id, email, false).await;
        assert_eq!(said(&answer), OK);
    }
    assert_eq!(list_of(&server, &host, &later.room_id).await, expected);
    let unknown = |email: &str| (email.to_owned(), None);
    let expected = [
        unknown("nobody@example.com"),
        unknown(new),
        (old.to_owned(), name.clone()),
    ];
    assert_eq!(people(&server, &host).await, expected);
    // They are who comes with the new one, and then the host sees it.
    assert_eq!(
        server.join(&invite_of(&later), &person).await.role,
        Role::Invited
    );
    let list = list_of(&server, &host, &next.room_id).await;
    assert_eq!(list[1], row(new, &name));
    assert_eq!(people(&server, &host).await[1], (new.to_owned(), name));
}

/// Otherwise the host would learn the name behind an address just by inviting it.
#[tokio::test]
async fn a_name_appears_once_they_have_been_there() {
    let server = server().await;
    let host = server.account().await;
    let (first, second) = tokio::join!(server.account(), server.account());
    let list = json!({"invited": [
        {"email": first.account.email, "co_host": false},
        {"email": second.account.email, "co_host": false},
        {"email": "nobody@example.com", "co_host": false},
    ]});
    let meeting = server.create(&host, list).await;
    let names = async || -> Vec<Option<String>> {
        let meeting = server.meeting(&host, &meeting.room_id).await;
        let list = meeting.control.unwrap().invited.into_iter();
        list.map(|row| row.display_name).collect()
    };
    assert_eq!(names().await, [None, None, None]);
    let link = invite_of(&meeting);
    server.join(&link, &first).await;
    let name = |person: &Somebody| Some(person.account.display_name.clone());
    assert_eq!(names().await, [name(&first), None, None]);
    // As a guest at first, and with the login during the call.
    let guest = server.come_in(&link, None).await;
    let who = Caller {
        login: Some(second.login.clone()),
        ..guest.session()
    };
    assert_eq!(names().await, [name(&first), None, None]);
    joined(server.rejoin(who, &meeting.room_id).await);
    assert_eq!(names().await, [name(&first), name(&second), None]);
    // It is the one that they have now.
    let rename = Some(json!({"display_name": "参加者F"}));
    let _: Account = server
        .ask(Method::PUT, "/api/account", &second, rename)
        .await;
    assert_eq!(names().await, [name(&first), Some("参加者F".into()), None]);
}

/// The host has met them then, but nobody else has.
#[tokio::test]
async fn whoever_came_once_is_known_in_every_meeting_of_this_host() {
    let server = server().await;
    let (host, other, person) = tokio::join!(server.account(), server.account(), server.account());
    let name = Some(person.account.display_name.clone());
    let list = json!({"invited": [{"email": person.account.email, "co_host": false}]});
    let (first, second) = (
        server.create(&host, list.clone()).await,
        server.create(&host, list.clone()).await,
    );
    let before = server.create(&other, list.clone()).await;
    let shown = async |host: &Somebody, meeting: &Meeting| {
        let list = list_of(&server, host, &meeting.room_id).await;
        list[0].display_name.clone()
    };
    // Without the login nobody knows who it is.
    let guest = server.join(&invite_of(&first), ()).await;
    for meeting in [&first, &second] {
        assert_eq!(shown(&host, meeting).await, None);
    }
    let who = Caller {
        login: Some(person.login.clone()),
        ..Caller::from(&guest)
    };
    joined(server.rejoin(&who, &first.room_id).await);
    let third = server.create(&host, list.clone()).await;
    for meeting in [&first, &second, &third] {
        assert_eq!(shown(&host, meeting).await, name);
    }
    let after = server.create(&other, list).await;
    for meeting in [&before, &after] {
        assert_eq!(shown(&other, meeting).await, None);
    }
    assert_eq!(people(&server, &other).await[0].1, None);

    // It is not forgotten with the meeting in which they were.
    let row = server.meeting(&host, &first.room_id).await;
    let row = row.control.unwrap().invited.remove(0).id;
    let path = format!("/api/rooms/{}/invited/{row}", first.room_id);
    let _: Meeting = server.ask(Method::DELETE, &path, &host, None).await;
    assert_eq!(shown(&host, &second).await, name);
    assert_eq!(people(&server, &host).await[0].1, name);
}

/// They have not typed them.
#[tokio::test]
async fn co_hosts_see_names_and_no_addresses() {
    let server = server().await;
    let room = server.room().await;
    let seen = async |who: &InCall| {
        let one = server.meeting(who, &room.id).await.control.unwrap();
        let list = meetings(&server, who.somebody()).await.remove(0);
        assert_eq!(list.control.unwrap().invited, one.invited);
        one.invited
    };
    let mut expected = seen(&room.host).await;
    assert_eq!(expected.len(), 2);
    for row in &mut expected {
        assert!(row.email.take().is_some() && row.display_name.is_some());
    }
    assert_eq!(seen(&room.co_host).await, expected);

    // Not even that somebody is there who has not come yet, but that there is one.
    let waits = server.invite(&room.host, &room.id, "nobody@example.com", false);
    assert_eq!(said(&waits.await), OK);
    let list = seen(&room.co_host).await;
    assert_eq!((&list[2].email, &list[2].display_name), (&None, &None));
    // Whatever they do, the answer has none in it. The host gets them with the same requests.
    let guest = server.join(&room.invite, ()).await.participant_id;
    let requests = [
        (Method::GET, "/api/rooms".to_owned(), None),
        (Method::GET, format!("/api/rooms/{}", room.id), None),
        (
            Method::PUT,
            room.path("guest-entry"),
            Some(json!({"guest_entry": "ask"})),
        ),
        (
            Method::POST,
            room.path("removals"),
            Some(json!({"participant_id": guest, "guest_entry": null})),
        ),
        (Method::POST, room.path("invite"), None),
    ];
    for (method, path, body) in requests {
        for (who, sees_them) in [(&room.co_host, false), (&room.host, true)] {
            let answer = server.call(method.clone(), &path, who, body.clone()).await;
            assert_eq!(said(&answer), OK, "{path}: {}", answer.1);
            assert_eq!(answer.1.to_string().contains('@'), sees_them, "{path}");
        }
    }
}

/// Otherwise they would be one of those who have not been there yet, and count themselves.
#[tokio::test]
async fn a_co_host_finds_their_own_name_before_they_have_come() {
    let server = server().await;
    let (host, person, other) = tokio::join!(server.account(), server.account(), server.account());
    let list = json!({"invited": [
        {"email": person.account.email, "co_host": true},
        {"email": other.account.email, "co_host": true},
        {"email": "nobody@example.com", "co_host": false},
    ]});
    let meeting = server.create(&host, list).await.room_id;
    let names = async |who: &Somebody| -> Vec<Option<String>> {
        let one = list_of(&server, who, &meeting).await;
        assert_eq!(
            one.iter().any(|row| row.email.is_some()),
            who.id() == host.id()
        );
        let all = meetings(&server, who).await.remove(0).control.unwrap();
        let names = |list: Vec<InvitedPerson>| list.into_iter().map(|row| row.display_name);
        let one: Vec<_> = names(one).collect();
        assert!(names(all.invited).eq(one.iter().cloned()));
        one
    };
    let name = |who: &Somebody| Some(who.account.display_name.clone());
    assert_eq!(names(&person).await, [name(&person), None, None]);
    assert_eq!(names(&other).await, [None, name(&other), None]);
    // That they have looked tells the host nothing.
    assert_eq!(names(&host).await, [None, None, None]);
    assert_eq!(people(&server, &host).await[2].1, None);
}

/// Every address once, and never somebody whom the asker has not typed.
#[tokio::test]
async fn the_people_to_choose_from_are_those_who_were_invited_before() {
    let server = server().await;
    let (host, person) = tokio::join!(server.account(), server.account());
    let people = async |who: &Somebody| people(&server, who).await;
    assert_eq!(people(&host).await, []);
    let theirs = &*person.account.email;
    let create = async |emails: &[&str]| {
        let person = |email: &&str| json!({"email": email, "co_host": false});
        let list: Vec<Value> = emails.iter().map(person).collect();
        server.create(&host, json!({ "invited": list })).await
    };
    let first = create(&[theirs, "a@example.com"]).await;
    create(&["b@example.com", "a@example.com"]).await;
    let nobody = |email: &str| (email.to_owned(), None);
    let expected = [
        nobody("a@example.com"),
        nobody("b@example.com"),
        nobody(theirs),
    ];
    assert_eq!(people(&host).await, expected);
    server.join(&invite_of(&first), &person).await;
    let name = Some(person.account.display_name.clone());
    let expected = [
        nobody("a@example.com"),
        nobody("b@example.com"),
        (theirs.to_owned(), name),
    ];
    assert_eq!(people(&host).await, expected);
    // Whoever is invited has invited nobody by that, and what others do is nothing to the host.
    assert_eq!(people(&person).await, []);
    let list = json!({"invited": [{"email": "c@example.com", "co_host": false}]});
    server.create(&person, list).await;
    assert_eq!(people(&host).await, expected);

    // Whoever is invited again comes first, and an address goes with the last meeting that has it.
    create(&[theirs]).await;
    let emails = async || -> Vec<String> {
        let people = people(&host).await.into_iter();
        people.map(|(email, _)| email).collect()
    };
    assert_eq!(emails().await, [theirs, "a@example.com", "b@example.com"]);
    let list = server.meeting(&host, &first.room_id).await;
    for row in list.control.unwrap().invited {
        let path = format!("/api/rooms/{}/invited/{}", first.room_id, row.id);
        let _: Meeting = server.ask(Method::DELETE, &path, &host, None).await;
    }
    assert_eq!(emails().await, [theirs, "a@example.com", "b@example.com"]);
    server
        .sql("delete from invited where email = 'b@example.com'")
        .await;
    assert_eq!(emails().await, [theirs, "a@example.com"]);

    // A row without an address is nobody to choose, and the host is no guest of their own.
    server
        .sql("update invited set email = null where account_id is not null")
        .await;
    let own = format!(
        "update invited set account_id = '{}' where email = 'a@example.com'",
        host.id()
    );
    server.sql(&own).await;
    assert!(emails().await.is_empty());
}

#[tokio::test]
async fn only_the_last_five_hundred_are_there_to_choose_from() {
    let server = server().await;
    let host = server.account().await;
    let meeting = server.create(&host, json!({})).await;
    let add = format!(
        "insert into invited (room_id, id, email, co_host, added_at)
         select '{}', n, 'many' || n || '@example.com', false, now() + n * interval '1 second'
         from generate_series(1, 501) as n",
        meeting.room_id
    );
    server.sql(&add).await;
    let people = people(&server, &host).await;
    let ends = (&*people[0].0, &*people.last().unwrap().0);
    assert_eq!(ends, ("many501@example.com", "many2@example.com"));
    assert_eq!(people.len(), 500);
}

#[tokio::test]
async fn the_mark_and_the_list_during_a_call() {
    let server = server().await;
    let room = server.room().await;
    let file = large_file(&server, &room).await;
    let (person, account) = (&room.invited, room.invited.somebody());
    assert_eq!(said(&server.put(person, "audio").await), NO);
    let mark = async |co_host: bool| {
        let row = row_of(&server, &room, account).await;
        let path = room.path(&format!("invited/{}", row.id));
        let mark = Some(json!({ "co_host": co_host }));
        let answer = server.call(Method::PUT, &path, &room.host, mark).await;
        assert_eq!(said(&answer), OK, "{}", answer.1);
    };
    mark(true).await;
    assert_eq!(said(&server.put(person, "audio").await), OK);
    server.until_shown(person, Role::CoHost).await;
    let (theirs, own) = (
        begin_download(&server, &file, person).await,
        begin_download(&server, &file, &room.host).await,
    );

    mark(false).await;
    assert_eq!(said(&server.delete(person).await), NO);
    server.until_shown(person, Role::Invited).await;
    let (theirs, own) = tokio::join!(breaks_off(theirs), breaks_off(own));
    assert_eq!((theirs, own), (true, false));
    assert!(
        server.state(&room).await.is_active(),
        "what they started goes on"
    );

    take_off(&server, &room, account).await;
    server.until_shown(person, Role::Guest).await;
    server.some_rounds().await;
    assert!(server.media.is_there(person));
    let again = joined(server.rejoin(person, &room.id).await);
    assert_eq!(
        (again.role, &again.participant_id),
        (Role::Guest, &person.participant_id)
    );
    assert_eq!(meetings(&server, person.somebody()).await, []);
    // Each change is told once.
    let labelled = server.media.labelled.lock().unwrap().clone();
    let roles: Vec<_> = labelled.into_iter().map(|(_, role)| role).collect();
    assert_eq!(roles, [Role::CoHost, Role::Invited, Role::Guest]);
}

#[tokio::test]
async fn logging_in_during_the_call() {
    for (is_co_host, role) in [(true, Role::CoHost), (false, Role::Invited)] {
        let server = server().await;
        let room = server.room().await;
        let list = if is_co_host {
            &room.co_host
        } else {
            &room.invited
        };
        let device = server.log_in(list.somebody().id()).await;
        let who = Caller {
            login: Some(device.login.clone()),
            ..room.guest.session()
        };
        // Already before the page says so, because every request has both.
        let expected = if is_co_host { OK } else { NO };
        let path = room.path("recording");
        let stop = async |who: Caller| server.call(Method::DELETE, &path, who, None).await;
        assert_eq!(said(&stop(who.clone()).await), expected);

        let again = joined(server.rejoin(&who, &room.id).await);
        assert_eq!(
            (again.role, &again.participant_id),
            (role, &room.guest.participant_id)
        );
        assert_eq!(again.logged_in_as, Some(device.account.display_name));
        assert_eq!(again.session_token, room.guest.session_token);
        server.until_shown(&room.guest, role).await;
        server.some_rounds().await;
        let labelled = server.media.labelled.lock().unwrap().clone();
        assert_eq!(labelled, [(room.guest.participant_id.clone(), role)]);
        assert_eq!(
            said(&stop(room.guest.session()).await),
            NO,
            "the session alone"
        );
    }
}

#[tokio::test]
async fn a_media_server_that_does_not_answer_hears_of_it_later() {
    let server = server().await;
    let (room, broken, stuck) = tokio::join!(server.room(), server.room(), server.room());
    server.media.down.store(true, SeqCst);
    mark(&server, &room, room.invited.somebody(), true).await;
    // The right counts at once.
    assert_eq!(said(&server.delete(&room.invited).await), OK);
    server.some_rounds().await;
    assert_eq!(server.media.shown(&room.invited), Some(Role::Invited));
    server.media.down.store(false, SeqCst);
    server.until_shown(&room.invited, Role::CoHost).await;

    // One room with an error, and one that never answers, do not keep the others waiting for ever.
    server
        .media
        .broken
        .lock()
        .unwrap()
        .insert(broken.id.clone());
    server.media.stuck.lock().unwrap().insert(stuck.id.clone());
    for room in [&broken, &stuck] {
        mark(&server, room, room.invited.somebody(), true).await;
    }
    for co_host in [false, true] {
        mark(&server, &room, room.invited.somebody(), co_host).await;
        let role = if co_host { Role::CoHost } else { Role::Invited };
        server.until_shown(&room.invited, role).await;
    }
    assert_eq!(server.media.shown(&broken.invited), Some(Role::Invited));
    server.media.broken.lock().unwrap().clear();
    server.media.stuck.lock().unwrap().clear();
    server.until_shown(&broken.invited, Role::CoHost).await;
    server.until_shown(&stuck.invited, Role::CoHost).await;
}

#[tokio::test]
async fn a_token_from_before_a_change() {
    // Without a webhook the next round finds it, and with one it is found at once.
    for with_webhook in [false, true] {
        let server = server_with(|config| {
            if with_webhook {
                config.timing.roles = HOUR;
            }
        })
        .await;
        let room = server.room().await;
        server.media.leave(&room.co_host);
        take_off(&server, &room, room.co_host.somebody()).await;
        server.some_rounds().await;
        server.media.connect(&room.co_host);
        assert_eq!(server.media.shown(&room.co_host), Some(Role::CoHost));
        if with_webhook {
            server.some_rounds().await;
            assert_eq!(server.media.shown(&room.co_host), Some(Role::CoHost));
            somebody_joined(&server, &room.id, SECRET).await;
        }
        server.until_shown(&room.co_host, Role::Guest).await;
    }
}

#[tokio::test]
async fn whoever_has_no_right_to_be_in_a_call_is_taken_out() {
    let relay = Relay::to(&new_database().await).await;
    let server = start(|_| {}, relay.url.clone()).await;
    let room = server.room().await;
    server.record_video(&room).await;
    let (other, unknown) = (RoomId("not ours".into()), ParticipantId("unknown".into()));
    let is_there = |room: &RoomId| {
        let connected = server.media.connected.lock().unwrap();
        connected[room].contains_key(&unknown)
    };
    server.media.connect_as(&other, &unknown, None);
    server
        .media
        .connect_as(&room.id, &unknown, Some(Role::Host));
    server
        .until("taken out", async || !is_there(&room.id))
        .await;
    server.some_rounds().await;
    assert!(is_there(&other), "that room is not ours");
    assert!(
        server.last_told().is_active(),
        "the recorder was left alone"
    );

    // Without the database nobody can say who has a right to be there.
    relay.set(Way::Down);
    server.media.connect_as(&room.id, &unknown, None);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(is_there(&room.id));
    assert_eq!(server.media.removed.lock().unwrap().len(), 1);
    relay.set(Way::Open);
    server
        .until("taken out", async || !is_there(&room.id))
        .await;
    for who in room.everybody() {
        assert_eq!(server.media.shown(who), Some(who.role));
    }
}

#[tokio::test]
async fn what_has_expired_is_removed() {
    let server = server().await;
    let (kept, old) = (server.room().await, server.room().await);
    server.media.everybody_leaves();
    let late = server.account().await;
    for account in [late.id(), server.account().await.id()] {
        server
            .store
            .make_password_link(account)
            .await
            .unwrap()
            .unwrap();
    }
    let ask = async |name: &str, change: &str| {
        let add = format!(
            "insert into entry_requests (id, room_id, token_hash, display_name)
             values ('{name}', '{}', sha256('{name}'), '{name}')",
            kept.id
        );
        server.sql(&add).await;
        let change = format!("update entry_requests set {change} where id = '{name}'");
        server.sql(&change).await;
    };
    for state in ["waiting", "let_in", "refused", "taken_back"] {
        let decided = "asked_at = now() - interval '121 minutes', decided_at = now()";
        ask(state, &format!("state = '{state}', {decided}")).await;
    }
    ask("recent", "asked_at = now() - interval '1 hour'").await;
    let id = late.id();
    let add = format!(
        "insert into registration_links
             (id, token_hash, ending, made_by, expires_at, max_uses, uses) values
             ('works', 'a', 'abcd', '{id}', now() + interval '1 hour', 10, 9),
             ('is used up', 'b', 'abcd', '{id}', now() + interval '1 hour', 10, 10),
             ('is old', 'c', 'abcd', '{id}', now(), 10, 0)"
    );
    server.sql(&add).await;
    let add =
        "insert into proofs (token_hash, purpose, email, link_id, needs_code, expires_at) values
        ('a', 'register', 'works', 'is old', true, now() + interval '1 hour'),
        ('b', 'register', 'is old', 'works', true, now())";
    server.sql(add).await;
    let add = format!(
        "insert into former_addresses (account_id, email, left_at) values
             ('{id}', 'recent', now() - interval '29 days'),
             ('{id}', 'is old', now() - interval '31 days')"
    );
    server.sql(&add).await;
    let marks = server.count("select count(*) from known_browsers").await;
    for change in [
        // Of one room everything is over, of the other the guest's session, one login, one mark and one link.
        format!(
            "update sessions set expires_at = now() where participant_id in (
                 select id from participants where room_id = '{}' or id = '{}')",
            old.id, kept.guest.participant_id
        ),
        format!(
            "update logins set expires_at = now() where account_id = '{}'",
            kept.invited.somebody().id()
        ),
        format!(
            "update known_browsers set last_used_at = now() - interval '401 days' where account_id = '{}'",
            kept.invited.somebody().id()
        ),
        format!(
            "update password_links set expires_at = now() where account_id = '{}'",
            late.id()
        ),
        format!(
            "update participants set joined_at = now() - interval '8 days' where room_id = '{}'",
            old.id
        ),
        "update rooms set created_at = now() - interval '1 year', last_used_at = created_at".into(),
    ] {
        assert!(server.sql(&change).await > 0, "{change}");
    }

    // A server removes them when it starts.
    let server = server.restart().await;
    let count = async |what: &str| server.count(&format!("select count(*) from {what}")).await;
    let gone = async || count("participants").await == 4;
    server.until("removed", gone).await;
    assert_eq!(count("sessions").await, 3);
    assert_eq!(count("password_links").await, 1);
    assert_eq!(count("logins where expires_at <= now()").await, 0);
    assert_eq!(count("known_browsers").await, marks - 1);
    assert_eq!(count("entry_requests").await, 1);
    assert_eq!(count("entry_requests where id = 'recent'").await, 1);
    for left in [
        "registration_links where id = 'works'",
        "proofs where email = 'works' and link_id is null",
        "former_addresses where email = 'recent'",
    ] {
        let table = left.split(' ').next().unwrap();
        assert_eq!((count(left).await, count(table).await), (1, 1), "{left}");
    }
    // The host expects to find these.
    assert_eq!(count("rooms").await, 2);
    joined(server.rejoin(&kept.host, &kept.id).await);
    // Whose login has ended is still the same participant, as a guest.
    assert_eq!(
        joined(server.rejoin(&kept.invited, &kept.id).await).role,
        Role::Guest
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
    let file = format!("/api/recordings/{recording}/files/mixed.wav");
    let get = async |range: &str| {
        let request = server.request(Method::GET, &file, &room.host);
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
    let relay = Relay::to(&new_database().await).await;
    let server = start(|_| {}, relay.url.clone()).await;
    (server, relay)
}

#[tokio::test]
async fn without_the_database_requests_are_refused_and_the_recording_goes_on() {
    let (server, relay) = server_behind_a_relay().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    let invite = format!("/api/invites/{}", room.invite.0);
    let recordings = room.path("recordings");
    for way in [Way::Down, Way::Stalled] {
        relay.set(way);
        // All at once, because each of them waits a while for the database.
        let answers = tokio::join!(
            server.call(Method::GET, &invite, (), None),
            server.call(Method::GET, &recordings, &room.host, None),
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
    let pool = &server.pool;
    let mut lock = pool.begin().await.unwrap();
    let query = sqlx::query("lock table entry_requests");
    query.execute(&mut *lock).await.unwrap();
    // Only looking at the link needs that table and nothing else that others wait for.
    let invite = format!("/api/invites/{}", room.invite.0);
    // What a database that is being stopped does to the query that waits.
    let stop = async {
        let end = "select count(pg_terminate_backend(pid)) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'";
        loop {
            let ended: i64 = sqlx::query_scalar(end).fetch_one(pool).await.unwrap();
            if ended > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let ((status, value), ()) = tokio::join!(server.call(Method::GET, &invite, (), None), stop);
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{value}");
    assert_eq!(value["code"], "unavailable");
}

#[tokio::test]
async fn a_recording_that_ends_without_the_database_is_listed_when_it_is_back() {
    let (server, relay) = server_behind_a_relay().await;
    let room = server.room().await;
    server.put(&room.host, "audio").await;
    relay.set(Way::Down);
    // It ends by itself then.
    server.media.everybody_leaves();
    // Longer than the server waits for the database.
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(server.audio.stops.load(SeqCst), 1);
    relay.set(Way::Open);
    let is_listed = async || !server.recordings(&room.host).await.is_empty();
    server.until("listed", is_listed).await;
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
        let answer = server.request(Method::GET, path, ());
        let answer = answer.send().await.unwrap();
        if answer.status().is_success() {
            assert_eq!(
                answer.headers()[header::CACHE_CONTROL],
                "no-cache",
                "{path}"
            );
        }
        // No other page can show ours in a frame, and lead somebody to press something in it.
        for (name, value) in [
            (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ] {
            assert_eq!(answer.headers()[&name], value, "{name} of {path}");
        }
        (answer.status(), answer.text().await.unwrap())
    };
    let ok = |text: &str| (StatusCode::OK, text.to_owned());
    for page in [
        "/",
        "/new",
        "/meetings/0123",
        "/meetings/0123/recordings",
        "/meetings/0123/recordings/4567",
        "/settings",
        "/accounts",
        "/password",
        "/register",
        "/forgot",
        "/app-login",
        "/join",
        "/join/0123abcd",
    ] {
        assert_eq!(get(page).await, ok("the client"), "{page}");
    }
    assert_eq!(get("/assets/app.js").await, ok("the script"));
    assert_eq!(get("/egress/").await, ok("the page for egress"));
    assert_eq!(get("/assets/old.js").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        get("/..%2F..%2Fetc%2Fpasswd").await.0,
        StatusCode::NOT_FOUND
    );

    let answer = server.call(Method::GET, "/api/nope", (), None).await;
    assert_eq!(said(&answer), NOT_FOUND);
}

#[tokio::test]
async fn works_without_a_built_web_client() {
    let server = server().await;
    let (status, _) = server.call(Method::GET, "/", (), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    server.create(&server.account().await, json!({})).await;
}
