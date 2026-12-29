//! What becomes of a database from before, and the commands of the program.

use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;

use clowdermeet_protocol::*;
use clowdermeet_server::{Config, Device, OpenError, Store};
use reqwest::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

mod support;
use support::database::new_database;
use support::fakes::*;
use support::program::{program_in, starts_and_says};

static MIGRATIONS: Migrator = sqlx::migrate!();

/// The last one without accounts.
const BEFORE_ACCOUNTS: i64 = 20261223110000;
/// The last one in which a login does not say which device has it.
const BEFORE_DEVICES: i64 = 20261227090000;
/// The last one in which an administrator made all accounts, and people were invited by their account.
const BEFORE_REGISTERING: i64 = 20261227171300;
/// The last one without transcripts.
const BEFORE_TRANSCRIPTS: i64 = 20261228090000;

/// A database as the server had it then: a room with a recording, one with two of them, and an empty one.
async fn old_database() -> (String, PgPool) {
    let url = new_database().await;
    let pool = PgPool::connect(&url).await.unwrap();
    MIGRATIONS.run_to(BEFORE_ACCOUNTS, &pool).await.unwrap();
    let old = "
        insert into rooms (id, title, recording_access, created_at) values
            ('first', '1回目', 'everyone', '2026-12-01'),
            ('second', '2回目', 'hosts', '2026-12-02'),
            ('empty', 'まだ誰も来ていない', 'hosts', '2026-12-03');
        insert into invites (token_hash, room_id, role, expires_at)
            select sha256(id::bytea), id, 'guest', now() + interval '7 days' from rooms;
        insert into participants (id, room_id, display_name, role) values ('p1', 'first', '参加者A', 'host');
        insert into sessions (token_hash, participant_id, expires_at)
            values (sha256('session'), 'p1', now() + interval '1 day');
        insert into recordings (id, room_id, started_at, ended_at, interrupted, video, files) values
            ('r1', 'first', 1000, 8000, false, 'none', '[]'),
            ('r2', 'second', 2000, 9000, true, 'lost', '[]'),
            ('r3', 'second', 3000, 9500, false, 'complete', '[]')";
    sqlx::raw_sql(old).execute(&pool).await.unwrap();
    (url, pool)
}

async fn text(pool: &PgPool, query: &'static str) -> String {
    sqlx::query_scalar(query).fetch_one(pool).await.unwrap()
}

/// All that a recording had before there were transcripts.
const RECORDINGS: &str =
    "select string_agg((to_jsonb(r) - 'told_speech' - 'told_summary' - 'next_line')::text, '|' order by id)
    from recordings r";

async fn admin_link(database: &str, address: &str) -> Output {
    command(database, &["admin-link", address]).await
}

/// The real program, with nothing but these two variables.
async fn command(database: &str, arguments: &[&str]) -> Output {
    let nowhere = tempfile::tempdir().unwrap();
    program_in(nowhere.path())
        .args(arguments)
        .env_clear()
        .env("DATABASE_URL", database)
        .env("WEB_ORIGIN", "https://Meet.Example.com:443/")
        .output()
        .await
        .unwrap()
}

#[tokio::test]
async fn recordings_from_before_there_were_accounts_go_to_the_first_administrator() {
    let (url, pool) = old_database().await;
    let before = text(&pool, RECORDINGS).await;
    let server = start(|_| {}, url).await;
    assert_eq!(text(&pool, RECORDINGS).await, before);
    let rooms =
        "select string_agg(concat_ws(' ', id, guest_entry, owner_id), ', ' order by id) from rooms";
    assert_eq!(text(&pool, rooms).await, "first ask, second ask");
    let links = "select count(distinct invite) || ' ' || min(length(invite)) from rooms";
    assert_eq!(text(&pool, links).await, "2 32");
    let used = "select bool_and(last_used_at = created_at)::text from rooms";
    assert_eq!(text(&pool, used).await, "true");
    for old in ["first", "second"] {
        let path = format!("/api/invites/{old}");
        let (status, _) = server.call(Method::GET, &path, (), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let list = "/api/rooms/first/recordings";
    let (status, _) = server
        .call(Method::GET, list, Caller::session("session"), None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // An account alone changes nothing.
    let other = server.account().await;
    let (status, _) = server.call(Method::GET, list, &other, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let token = server
        .store
        .admin_link("kanri@example.com", "参加者A")
        .await
        .unwrap();
    let device = device();
    let entered = server
        .store
        .use_password_link(&token, "of no password", &device, HOUR);
    let entered = entered.await.unwrap().unwrap();
    let admin = Caller::login(&entered.login.0);
    let meetings: MeetingList = server.ask(Method::GET, "/api/rooms", &admin, None).await;
    let titles: Vec<_> = meetings
        .meetings
        .iter()
        .map(|m| (&*m.title, m.role))
        .collect();
    assert_eq!(titles, [("2回目", Role::Host), ("1回目", Role::Host)]);
    // The database made these links, and the clients take them too.
    for meeting in &meetings.meetings {
        let invite = InviteToken::from_link(&meeting.url).expect("a link that can be pasted");
        let path = format!("/api/invites/{}", invite.0);
        let info: InviteInfo = server.ask(Method::GET, &path, (), None).await;
        assert_eq!(info.room_title, meeting.title);
    }
    let list = "/api/rooms/second/recordings";
    let listed: RecordingList = server.ask(Method::GET, list, &admin, None).await;
    let ids: Vec<_> = listed.recordings.iter().map(|r| &*r.id.0).collect();
    assert_eq!(ids, ["r2", "r3"]);

    // The next administrator does not take them.
    let next = server.store.admin_link("next@example.com", "参加者B").await;
    next.unwrap();
    let meetings: MeetingList = server.ask(Method::GET, "/api/rooms", &admin, None).await;
    assert_eq!(meetings.meetings.len(), 2);
}

#[tokio::test]
async fn logins_and_marks_from_before_go_on() {
    let url = new_database().await;
    let pool = PgPool::connect(&url).await.unwrap();
    MIGRATIONS.run_to(BEFORE_DEVICES, &pool).await.unwrap();
    let old = "
        insert into accounts (id, email, display_name, name_key, password_hash)
            values ('a1', 'sanka.a@example.com', '参加者A', '参加者a', 'of no password');
        insert into logins (token_hash, id, account_id, kind, label, expires_at) values
            (sha256('first'), 'l1', 'a1', 'app', 'test', now() + interval '1 day'),
            (sha256('second'), 'l2', 'a1', 'app', 'test', now() + interval '1 day');
        insert into known_browsers (token_hash, account_id) values (sha256('mark'), 'a1')";
    sqlx::raw_sql(old).execute(&pool).await.unwrap();
    let server = start(|_| {}, url).await;
    let mark = DeviceMark("mark".into());
    let check = server
        .store
        .password_check("sanka.a@example.com", Some(&mark));
    assert!(check.await.unwrap().unwrap().is_known_device);
    // The next login in the same app ends none of them, because nobody knows whose they are.
    let device = Device {
        browser: Some(mark.clone()),
        ..device()
    };
    let id = AccountId("a1".into());
    let entered = server.store.log_in(&id, "of no password", &device, HOUR);
    assert_eq!(entered.await.unwrap().unwrap().browser, mark);
    for login in ["first", "second"] {
        let login = Caller::login(login);
        let (status, _) = server.call(Method::GET, "/api/account", login, None).await;
        assert_eq!(status, StatusCode::OK);
    }
}

/// Everything that the server from before could have written down about people.
#[tokio::test]
async fn accounts_and_invitations_from_before_go_on() {
    let url = new_database().await;
    let pool = PgPool::connect(&url).await.unwrap();
    MIGRATIONS.run_to(BEFORE_REGISTERING, &pool).await.unwrap();
    let old = "
        insert into accounts (id, email, display_name, name_key, password_hash, is_admin) values
            ('a', 'sanka.a@example.com', '参加者A', '参加者a', 'of no password', true),
            ('b', 'sanka.b@例え.test', '参加者B', '参加者b', null, false),
            ('c', 'sanka.c@example.com.', '参加者C', '参加者c', null, false),
            ('d', '参加者d@example.com', '参加者D', '参加者d', 'of no password', false),
            ('e', 'nobody@127.0.0.1', '参加者E', '参加者e', 'of no password', false);
        insert into logins (token_hash, id, account_id, kind, label, expires_at)
            select sha256(('login ' || id)::bytea), id, id, 'app', 'test', now() + interval '1 day'
            from accounts where password_hash is not null;
        insert into known_browsers (token_hash, account_id) values (sha256('mark'), 'd');
        insert into password_links (token_hash, account_id, expires_at) values
            (sha256('link b'), 'b', now() + interval '1 day'),
            (sha256('link c'), 'c', now() + interval '1 day');
        insert into rooms (id, owner_id, title, invite, guest_entry, recording_access)
            values ('r', 'a', '1回目', 'invite', 'ask', 'hosts');
        insert into invited (room_id, account_id, co_host) values
            ('r', 'b', true), ('r', 'c', false), ('r', 'd', false)";
    sqlx::raw_sql(old).execute(&pool).await.unwrap();
    let server = start(|_| {}, url.clone()).await;

    // Nobody has to log in again.
    for (id, email) in [
        ("a", "sanka.a@example.com"),
        ("d", "参加者d@example.com"),
        ("e", "nobody@127.0.0.1"),
    ] {
        let login = Caller::login(&format!("login {id}"));
        let account: Account = server.ask(Method::GET, "/api/account", login, None).await;
        assert_eq!((&*account.id.0, &*account.email), (id, email));
        assert!(!account.email_proven, "nobody has shown that yet");
    }
    let mark = DeviceMark("mark".into());
    let check = server
        .store
        .password_check("参加者d@example.com", Some(&mark));
    assert!(check.await.unwrap().unwrap().is_known_device);
    assert_eq!(
        server
            .count("select count(*) from server_settings where registering = 'link'")
            .await,
        1
    );

    // The links still work, and afterwards every spelling of the address does.
    let password = "あおいじてんしゃとあめのひのねこ";
    for (link, spellings) in [
        ("link b", ["sanka.b@例え.test", "Sanka.B@XN--R8JZ45G.test"]),
        ("link c", ["sanka.c@example.com.", "sanka.c@example.com"]),
    ] {
        let body = Some(json!({"token": link, "password": password}));
        let path = "/api/password-links/use";
        let _: Account = server.ask(Method::POST, path, (), body).await;
        for email in spellings {
            let body = Some(json!({"email": email, "password": password}));
            let (status, value) = server.call(Method::POST, "/api/login", (), body).await;
            assert_eq!(status, StatusCode::OK, "{email}: {value}");
        }
    }

    // The host sees whom they have invited, by name, because they have known them.
    let host = Caller::login("login a");
    let room = RoomId("r".into());
    let invited = server.meeting(&host, &room).await.control.unwrap().invited;
    let mut shown: Vec<_> = invited
        .iter()
        .map(|row| {
            let name = row.display_name.as_deref().unwrap();
            (row.email.as_deref().unwrap(), name, row.co_host)
        })
        .collect();
    shown.sort_unstable();
    assert_eq!(
        shown,
        [
            ("sanka.b@例え.test", "参加者B", true),
            ("sanka.c@example.com", "参加者C", false),
            ("参加者d@example.com", "参加者D", false),
        ]
    );
    let in_app = async |id: &str| server.log_in(&AccountId(id.into())).await;
    let old = InviteToken("invite".into());
    for (id, role) in [
        ("b", Role::CoHost),
        ("c", Role::Invited),
        ("d", Role::Invited),
    ] {
        assert_eq!(server.join(&old, &in_app(id).await).await.role, role);
    }
    // An invitation in the other spelling finds them too.
    let body = json!({
        "title": "2回目", "guest_entry": "ask", "recording_access": "hosts", "invited": [
            {"email": "Sanka.B@例え.test", "co_host": true},
            {"email": "sanka.c@example.com.", "co_host": false},
        ],
    });
    let next: Meeting = server
        .ask(Method::POST, "/api/rooms", &host, Some(body))
        .await;
    let link = InviteToken::from_link(&next.url).unwrap();
    for (id, role) in [("b", Role::CoHost), ("c", Role::Invited)] {
        assert_eq!(server.join(&link, &in_app(id).await).await.role, role);
    }

    // The second start finds nothing to do.
    let everything = "select (select string_agg(a::text, ' ' order by id) from accounts a)
        || (select string_agg(i::text, ' ' order by id) from invited i)
        || (select string_agg(s::text, ' ') from server_settings s)
        || (select string_agg(xmin::text, ' ' order by id) from accounts)";
    let before = text(&pool, everything).await;
    Store::open(&url).await.unwrap();
    assert_eq!(text(&pool, everything).await, before);
}

/// Nobody was told that what they say could go to a service, so nobody counts as told.
#[tokio::test]
async fn recordings_from_before_there_were_transcripts_stay_as_they_are() {
    let url = new_database().await;
    let pool = PgPool::connect(&url).await.unwrap();
    MIGRATIONS.run_to(BEFORE_TRANSCRIPTS, &pool).await.unwrap();
    let old = "
        insert into accounts (id, email, display_name, password_hash)
            values ('a', 'sanka.a@example.com', '参加者A', 'of no password');
        insert into logins (token_hash, id, account_id, kind, label, expires_at)
            values (sha256('login a'), 'l', 'a', 'app', 'test', now() + interval '1 day');
        insert into rooms (id, owner_id, title, invite, guest_entry, recording_access)
            values ('r', 'a', '1回目', 'invite', 'ask', 'everyone');
        insert into participants (id, room_id, display_name, login)
            values ('p1', 'r', '参加者A', sha256('login a'));
        insert into sessions (token_hash, participant_id, expires_at)
            values (sha256('session'), 'p1', now() + interval '1 day');
        insert into recordings (id, room_id, started_at, ended_at, interrupted, video, files) values
            ('r1', 'r', 1000, 8000, false, 'none', '[{
                \"name\": \"participant-1.wav\", \"size_bytes\": 7, \"kind\": {
                    \"type\": \"participant_audio\", \"participant_id\": \"p1\", \"display_name\": \"参加者A\"
                }
            }]'),
            ('r2', 'r', 9000, null, false, 'none', '[]')";
    sqlx::raw_sql(old).execute(&pool).await.unwrap();
    let everything = "select string_agg(t.one, '|') from (
        select to_jsonb(a)::text from accounts a
        union all select (to_jsonb(r) - 'terms')::text from rooms r
        union all select (to_jsonb(p) - 'names_services')::text from participants p
        union all select to_jsonb(s)::text from sessions s
        union all select (to_jsonb(r) - 'told_speech' - 'told_summary' - 'next_line')::text from recordings r) t (one)";
    let before = text(&pool, everything).await;
    let with_texts = |config: &mut Config| config.texts = Some(text_settings("elevenlabs", true));
    MIGRATIONS.run(&pool).await.unwrap();
    assert_eq!(text(&pool, everything).await, before);
    let new = "select concat_ws(' ',
        (select bool_or(names_services) from participants), (select string_agg(terms::text, '') from rooms),
        (select count(*) from recordings where told_speech is null and told_summary is null),
        (select count(*) from transcripts))";
    assert_eq!(text(&pool, new).await, "f [] 2 0");

    let server = start(with_texts, url.clone()).await;
    let login = Caller::login("login a");
    let list = "/api/rooms/r/recordings";
    let list: RecordingList = server.ask(Method::GET, list, login, None).await;
    assert_eq!(&*list.recordings[0].id.0, "r1");
    assert_eq!(list.recordings[0].texts, RecordingTexts::default());
    // Whoever was in the call then can come back, and nobody has told them.
    let session = Caller {
        session: Some(SessionToken("session".into())),
        ..Caller::login("login a")
    };
    let rejoin = "/api/rooms/r/rejoin";
    let _: JoinResponse = server.ask(Method::POST, rejoin, session, None).await;
    assert_eq!(text(&pool, new).await, "f [] 2 0");

    // The second start finds nothing to do.
    let everything = "select (select string_agg(r::text, '|' order by id) from recordings r)
        || (select string_agg(xmin::text, ' ' order by id) from recordings)
        || (select string_agg(xmin::text, ' ') from rooms)";
    let before = text(&pool, everything).await;
    Store::open(&url).await.unwrap();
    assert_eq!(text(&pool, everything).await, before);
}

/// The server from before left the role with an administrator whom another one had stopped. To start the account again
/// needs no password, so it must not give an administrator back.
#[tokio::test]
async fn an_administrator_who_was_stopped_before_has_no_role_any_more() {
    let url = new_database().await;
    let pool = PgPool::connect(&url).await.unwrap();
    MIGRATIONS.run_to(BEFORE_REGISTERING, &pool).await.unwrap();
    let old = "
        insert into accounts (id, email, display_name, name_key, is_admin, disabled) values
            ('a', 'sanka.a@example.com', '参加者A', 'a', true, false),
            ('b', 'sanka.b@example.com', '参加者B', 'b', true, true),
            ('c', 'sanka.c@example.com', '参加者C', 'c', false, true)";
    sqlx::raw_sql(old).execute(&pool).await.unwrap();
    Store::open(&url).await.unwrap();
    let now = "select string_agg(concat(id, ' ', is_admin, ' ', disabled), ', ' order by id) from accounts";
    assert_eq!(text(&pool, now).await, "a t f, b f t, c f t");
}

/// The server could not say who of the two is meant, and one of them could never log in again.
#[tokio::test]
async fn two_accounts_with_one_address_stop_the_start() {
    let url = new_database().await;
    let pool = PgPool::connect(&url).await.unwrap();
    MIGRATIONS.run_to(BEFORE_REGISTERING, &pool).await.unwrap();
    let old = "
        insert into accounts (id, email, display_name, name_key) values
            ('a', 'sanka@例え.test', '参加者A', 'a'), ('b', 'sanka@xn--r8jz45g.test', '参加者B', 'b'),
            ('c', 'sanka.c@例え.test', '参加者C', 'c'), ('d', 'ｓanka.d@example.com', '参加者D', 'd')";
    sqlx::raw_sql(old).execute(&pool).await.unwrap();
    let everything = "select string_agg(a::text, ' ' order by id)
        || (select max(version)::text from _sqlx_migrations) from accounts a";
    let before = text(&pool, everything).await;
    let refusal = Store::open(&url).await.err().unwrap();
    assert!(matches!(refusal, OpenError::SameAddress(_)), "{refusal}");
    let output = admin_link(&url, "sanka@例え.test").await;
    assert!(!output.status.success() && output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    let both = "sanka@例え.test and sanka@xn--r8jz45g.test";
    assert!(said.contains(both) && !said.contains("sanka.c"), "{said}");
    // The server from before still works with it, and only there one of them can be changed.
    assert_eq!(text(&pool, everything).await, before);
    sqlx::raw_sql("update accounts set email = 'other@example.com' where id = 'b'")
        .execute(&pool)
        .await
        .unwrap();
    Store::open(&url).await.unwrap();
    let emails = "select string_agg(email, ' ' order by id) from accounts";
    assert_eq!(
        text(&pool, emails).await,
        "sanka@xn--r8jz45g.test other@example.com sanka.c@xn--r8jz45g.test sanka.d@example.com"
    );
}

#[tokio::test]
async fn the_tables_change_only_while_no_server_uses_them() {
    let (url, pool) = old_database().await;
    let version = "select max(version)::text from _sqlx_migrations";
    let unchanged = async || {
        assert_eq!(
            text(&pool, version).await,
            BEFORE_ACCOUNTS.to_string(),
            "the tables were changed"
        );
        assert_eq!(text(&pool, "select count(*)::text from rooms").await, "3");
    };
    // The server of before, which still runs.
    let mut other = pool.acquire().await.unwrap();
    let claim = "select pg_advisory_lock(x'61696D656574'::bigint)";
    sqlx::query(claim).execute(&mut *other).await.unwrap();

    let (opened, printed) = tokio::join!(Store::open(&url), admin_link(&url, "kanri@example.com"));
    assert!(
        matches!(opened, Err(OpenError::InUse)),
        "{:?}",
        opened.err()
    );
    assert!(!printed.status.success());
    assert!(printed.stdout.is_empty());
    let said = String::from_utf8(printed.stderr).unwrap();
    assert!(
        said.contains("stop the other clowdermeet-server first"),
        "{said}"
    );
    unchanged().await;

    // It ends while the next one is starting.
    let end = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let release = "select pg_advisory_unlock_all()";
        sqlx::query(release).execute(&mut *other).await.unwrap();
    };
    let (opened, ()) = tokio::join!(Store::open(&url), end);
    let store = opened.unwrap();
    // Opening it does not keep the claim, and does not need it if nothing changes.
    let claim = store.claim().await.unwrap().expect("nobody has it");
    Store::open(&url).await.unwrap();
    drop(claim);
}

#[tokio::test]
async fn the_way_in_for_the_administrator_works_beside_a_running_server() {
    let server = server().await;
    let claim = server.store.claim().await.unwrap();
    assert!(claim.is_some());
    let other = server.account().await;

    let ask = async |address: &str| {
        let output = admin_link(&server.database, address).await;
        assert!(output.status.success(), "{output:?}");
        let said = String::from_utf8(output.stdout).unwrap();
        let (origin, token) = said.trim_end().split_once("/password#").unwrap();
        // Nothing but the address, in the form that browsers know.
        assert_eq!(origin, "https://meet.example.com");
        assert_eq!(said.lines().count(), 1);
        assert_eq!(token.len(), 64);
        // In a terminal people see both.
        assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
        json!({ "token": token })
    };
    let first = ask(" Kanri@Example.com").await;
    let read = "/api/password-links/read";
    let info: PasswordLinkInfo = server
        .ask(Method::POST, read, (), Some(first.clone()))
        .await;
    assert_eq!(info.email, "kanri@example.com");
    assert_eq!(info.display_name, "kanri");

    let mut set = first.clone();
    set["password"] = json!("あおいじてんしゃとあめのひのねこ");
    let used = server
        .call(Method::POST, "/api/password-links/use", (), Some(set))
        .await;
    assert_eq!(used.0, StatusCode::OK, "{}", used.1);
    let account: Account = serde_json::from_value(used.1).unwrap();
    assert!(account.is_admin);
    let login = server.log_in(&account.id).await;
    assert_eq!(
        server
            .call(Method::GET, "/api/accounts", &login, None)
            .await
            .0,
        StatusCode::OK
    );
    let stopped = format!(
        "update accounts set disabled = true where id = '{}'",
        account.id
    );
    server.sql(&stopped).await;

    // Whoever is in the account is out before the link is used, and the others are not touched.
    let second = ask("kanri@example.com").await;
    let (status, _) = server.call(Method::GET, "/api/account", &login, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let body =
        json!({"email": "kanri@example.com", "password": "あおいじてんしゃとあめのひのねこ"});
    let (status, _) = server
        .call(Method::POST, "/api/login", (), Some(body))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = server.call(Method::GET, "/api/account", &other, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(server.count("select count(*) from accounts").await, 2);
    let info: PasswordLinkInfo = server.ask(Method::POST, read, (), Some(second)).await;
    assert_eq!(info.email, "kanri@example.com");
    let (status, _) = server.call(Method::POST, read, (), Some(first)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Two people can have the same name.
    ask("kanri@example.test").await;
    let names =
        "select string_agg(display_name, ', ' order by created_at) from accounts where is_admin";
    assert_eq!(text(&server.pool, names).await, "kanri, kanri");
    // As long as the part before the @ can be.
    let long = "k".repeat(64);
    ask(&format!("{long}@example.com")).await;
    ask(&format!("{long}@example.test")).await;
    let longest =
        "select max(length(display_name)) || ' ' || count(*) from accounts where is_admin";
    assert_eq!(text(&server.pool, longest).await, "64 4");

    let accounts = server.count("select count(*) from accounts").await;
    for address in ["no address", "a..b@example.com", "kanri@127.0.0.1"] {
        let output = admin_link(&server.database, address).await;
        assert!(!output.status.success() && output.stdout.is_empty());
    }
    assert_eq!(
        server.count("select count(*) from accounts").await,
        accounts
    );
}

/// An account from before can have an address that no mail reaches. The command finds it all the same.
#[tokio::test]
async fn the_commands_find_an_account_with_an_address_from_before() {
    let server = server().await;
    let old = add_account(&server.pool, "kanri@127.0.0.1", "参加者A").await;
    for name in ["admin-link", "password-link"] {
        let output = command(&server.database, &[name, "Kanri@127.0.0.1"]).await;
        assert!(output.status.success(), "{output:?}");
        let said = String::from_utf8(output.stdout).unwrap();
        let (origin, token) = said.trim_end().split_once("/password#").unwrap();
        assert_eq!(origin, "https://meet.example.com");
        let body = Some(json!({ "token": token }));
        let path = "/api/password-links/read";
        let info: PasswordLinkInfo = server.ask(Method::POST, path, (), body).await;
        assert_eq!(info.email, "kanri@127.0.0.1");
    }
    let accounts = "select string_agg(id, ' ') from accounts";
    assert_eq!(text(&server.pool, accounts).await, old.0);
    let output = command(&server.database, &["password-link", "nobody@example.com"]).await;
    assert!(!output.status.success() && output.stdout.is_empty());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("no account has this address"), "{said}");
}

/// README.md warns of it, because no page takes it back.
#[tokio::test]
async fn an_account_that_the_command_names_becomes_an_administrator() {
    let server = server().await;
    let person = server.account().await;
    assert!(!person.account.is_admin);
    let stopped = format!(
        "update accounts set disabled = true where id = '{}'",
        person.id()
    );
    server.sql(&stopped).await;

    let output = admin_link(&server.database, &person.account.email).await;
    assert!(output.status.success(), "{output:?}");
    let account = "select concat_ws(' ', email, display_name, is_admin, disabled) from accounts";
    let expected = format!(
        "{} {} t f",
        person.account.email, person.account.display_name
    );
    assert_eq!(text(&server.pool, account).await, expected);
}

#[tokio::test]
async fn the_help_says_who_becomes_an_administrator() {
    let nowhere = tempfile::tempdir().unwrap();
    for arguments in [&["--help"][..], &["admin-link"], &["speech-tests"]] {
        let output = program_in(nowhere.path())
            .args(arguments)
            .env_clear()
            .output()
            .await
            .unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
        let said = String::from_utf8(output.stderr).unwrap();
        for part in [
            "usage: clowdermeet-server [COMMAND]",
            "admin-link ADDRESS\n",
            "The account is an administrator from then on.",
            "links for registering for everybody else, on the page /accounts (アカウント管理).",
            "password-link ADDRESS\n",
            "It makes no account and nobody an administrator.",
            "set-address PRESENT NEW\n",
            "mail-test ADDRESS\n",
            "speech-test [--settings FILE] [--terms FILE] [--no-language] WAV\n",
            "summary-test [--settings FILE] [TEXT]\n",
            "This costs money at the service.",
        ] {
            assert!(said.contains(part), "{said}");
        }
    }
}

/// The program as a server, with everything that it needs, and with these variables in addition.
fn program(folder: &Path, database: &str, variables: &[(&str, &str)]) -> Command {
    let mut program = program_in(folder);
    program
        .env_clear()
        .env("DATABASE_URL", database)
        .env("SERVER_ADDR", "127.0.0.1:0")
        .env("RECORDINGS_DIR", "recordings")
        .env("WEB_DIR", "web")
        .env("LIVEKIT_URL", "ws://127.0.0.1:1")
        .env("LIVEKIT_API_KEY", KEY)
        .env("LIVEKIT_API_SECRET", SECRET)
        .env("EGRESS_RECORDINGS_DIR", "/recordings")
        .env("EGRESS_PAGE_URL", "http://127.0.0.1:1/egress/")
        .envs(variables.iter().copied());
    program
}

/// What it says if it ends at once, which it has to.
async fn why_it_ends(mut program: Command) -> String {
    let output = tokio::time::timeout(Duration::from_secs(20), program.output()).await;
    let output = output.expect("it runs").unwrap();
    assert!(
        !output.status.success() && output.stdout.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stderr).unwrap()
}

/// All people would count as one, because all requests come from the proxy, and then a single stranger could keep
/// everybody from registering.
#[tokio::test]
async fn behind_https_the_program_starts_only_if_it_knows_the_proxy() {
    let folder = tempfile::tempdir().unwrap();
    let database = new_database().await;
    let https = ("WEB_ORIGIN", "https://meet.example.com");
    for (proxies, expected) in [
        (None, "TRUSTED_PROXIES is not set"),
        (Some(""), "TRUSTED_PROXIES is not set"),
        (Some("proxy.example.com"), "TRUSTED_PROXIES does not work"),
    ] {
        let mut variables = vec![https];
        variables.extend(proxies.map(|proxies| ("TRUSTED_PROXIES", proxies)));
        let said = why_it_ends(program(folder.path(), &database, &variables)).await;
        assert!(said.contains(expected), "{said}");
    }
    // Nothing was locked or opened before.
    assert!(!folder.path().join("recordings").exists());

    for variables in [
        vec![https, ("TRUSTED_PROXIES", "127.0.0.1,10.0.0.0/8")],
        vec![("WEB_ORIGIN", "http://localhost:5183")],
    ] {
        let mut program = program(folder.path(), &database, &variables);
        let mut running = program.stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(running.stdout.take().unwrap()).lines();
        let line = tokio::time::timeout(Duration::from_secs(20), lines.next_line()).await;
        let line = line.expect("it says nothing").unwrap();
        assert!(line.unwrap().starts_with("listening on http://"));
        running.kill().await.unwrap();
    }
}

/// Otherwise nobody would notice before the first person waits for a mail.
#[tokio::test]
async fn the_program_does_not_start_with_a_setting_for_mail_that_cannot_work() {
    let folder = tempfile::tempdir().unwrap();
    let database = new_database().await;
    let host = [
        ("WEB_ORIGIN", "http://localhost"),
        ("MAIL_HOST", "mail.test"),
    ];
    for (variable, expected) in [
        (("MAIL_FROM", ""), "MAIL_FROM is not set"),
        (
            ("MAIL_FROM", "letmein"),
            "MAIL_FROM has to be a mail address",
        ),
    ] {
        let variables = [&host[..], &[variable]].concat();
        let said = why_it_ends(program(folder.path(), &database, &variables)).await;
        assert!(
            said.contains(expected) && !said.contains("letmein"),
            "{said}"
        );
    }
    let long = "x".repeat(201);
    let variables = [("WEB_ORIGIN", "http://localhost"), ("CONTACT", &long)];
    let said = why_it_ends(program(folder.path(), &database, &variables)).await;
    assert!(said.contains("CONTACT has to be one line"), "{said}");
}

/// Otherwise nobody would notice before the first transcript fails. The value could be a key in the wrong line.
#[tokio::test]
async fn the_program_does_not_start_with_a_setting_for_transcripts_that_cannot_work() {
    let folder = tempfile::tempdir().unwrap();
    let database = new_database().await;
    let works = [
        ("WEB_ORIGIN", "http://localhost"),
        ("SPEECH_SERVICE", "elevenlabs"),
        ("SPEECH_KEY", "letmein-one"),
        ("SPEECH_URL", "http://127.0.0.1:1"),
        ("SUMMARY_KEY", "letmein-two"),
        ("SUMMARY_URL", "http://127.0.0.1:1"),
    ];
    for (variable, value) in [
        ("SPEECH_SERVICE", "letmein"),
        ("SPEECH_KEY", ""),
        ("SPEECH_KEY", "letmein letmein"),
        ("SPEECH_URL", "http://letmein.example.com"),
        ("SPEECH_HOURS_PER_DAY", "letmein"),
        ("SUMMARY_KEY", "letmein letmein"),
        ("SUMMARY_SERVICE", "letmein"),
        ("SUMMARY_MODEL", "letmein letmein"),
        ("SUMMARY_URL", "http://letmein.example.com"),
        ("SUMMARY_TOKENS_PER_DAY", "999999"),
    ] {
        let variables = [&works[..], &[(variable, value)]].concat();
        let said = why_it_ends(program(folder.path(), &database, &variables)).await;
        assert!(
            said.contains(&format!("{variable} ")) && !said.contains("letmein"),
            "{variable}={value}: {said}"
        );
    }
    // The same without speech, for what people set on a page, and for summaries alone.
    for (variable, value) in [
        ("SPEECH_URL_ELEVENLABS", "http://letmein.example.com"),
        ("SPEECH_URL_AZURE", "https://api.elevenlabs.io"),
        ("SUMMARY_URL_ANTHROPIC", "letmein"),
        ("SUMMARY_URL_OPENAI", "https://api.anthropic.com"),
        ("SUMMARY_URL_GOOGLE", "https://letmein.example.com/?a=b"),
        ("SUMMARY_KEY", "letmein letmein"),
    ] {
        let variables = [("WEB_ORIGIN", "http://localhost"), (variable, value)];
        let said = why_it_ends(program(folder.path(), &database, &variables)).await;
        assert!(
            said.contains(&format!("{variable} ")) && !said.contains("letmein"),
            "{variable}={value}: {said}"
        );
    }
    // Nothing was locked or opened before.
    assert!(!folder.path().join("recordings").exists());
}

/// The recordings are open to the container that records the pictures, and the web client is open to everybody.
#[tokio::test]
async fn the_secret_for_the_keys_is_not_where_others_can_read_it() {
    let folder = tempfile::tempdir().unwrap();
    let database = new_database().await;
    std::fs::create_dir(folder.path().join("web")).unwrap();
    std::os::unix::fs::symlink("web", folder.path().join("elsewhere")).unwrap();
    for file in [
        "recordings/keys.secret",
        "web/keys.secret",
        "web/assets/../keys.secret",
        "elsewhere/keys.secret",
    ] {
        let variables = [
            ("WEB_ORIGIN", "http://localhost"),
            ("KEYS_SECRET_FILE", file),
        ];
        let said = why_it_ends(program(folder.path(), &database, &variables)).await;
        assert!(
            said.contains("KEYS_SECRET_FILE cannot be in RECORDINGS_DIR"),
            "{file}: {said}"
        );
    }
}

#[tokio::test]
async fn the_program_says_whether_it_makes_transcripts() {
    let nothing = "this server makes no transcripts, because SPEECH_SERVICE is not set";
    // Empty as in .env, and turned off with the rest still there.
    let left = [
        ("SPEECH_SERVICE", ""),
        ("SPEECH_KEY", "letmein"),
        ("SPEECH_URL", "nowhere"),
    ];
    let speech = [
        ("SPEECH_SERVICE", "azure"),
        ("SPEECH_KEY", "letmein"),
        ("SPEECH_URL", "http://127.0.0.1:1"),
    ];
    let summary = [
        ("SUMMARY_KEY", "letmein"),
        ("SUMMARY_MODEL", "claude-sonnet-5-6"),
        ("SUMMARY_URL", "http://127.0.0.1:1"),
    ];
    let summary = [&speech[..], &summary].concat();
    let another = [
        ("SUMMARY_SERVICE", "openai"),
        ("SUMMARY_KEY", "letmein"),
        ("SUMMARY_URL", "http://127.0.0.1:1"),
    ];
    let another = [&speech[..], &another].concat();
    let only_summary = [
        ("SUMMARY_KEY", "letmein"),
        ("SUMMARY_URL", "http://127.0.0.1:1"),
    ];
    // The key is what turns the summaries of .env on, and without it the rest says nothing.
    let left_of_summary = [("SUMMARY_MODEL", "claude-sonnet-5-6")];
    tokio::join!(
        starts_and_says(
            &left_of_summary,
            "SUMMARY_MODEL is set, but SUMMARY_KEY is not. Without it .env sets no service for summaries",
        ),
        starts_and_says(
            &[],
            "An administrator can set a service on the page /server"
        ),
        starts_and_says(&only_summary, nothing),
        starts_and_says(
            &only_summary,
            "summaries by anthropic with claude-opus-5-6, up to 2500000 tokens a day, for everybody who has transcripts",
        ),
        starts_and_says(&[], nothing),
        starts_and_says(&left, nothing),
        starts_and_says(&left, "SPEECH_KEY is set, but SPEECH_SERVICE is not"),
        starts_and_says(
            &speech,
            "transcripts by azure, up to 20 hours of audio a day; no service for summaries in .env, because SUMMARY_KEY is not set",
        ),
        starts_and_says(
            &summary,
            "transcripts by azure, up to 20 hours of audio a day; summaries by anthropic with claude-sonnet-5-6, up to \
             2500000 tokens",
        ),
        starts_and_says(
            &another,
            "transcripts by azure, up to 20 hours of audio a day; summaries by openai with gpt-6.2-sol, up to 2500000 tokens",
        ),
    );
}

/// Whoever writes something wrong pays for nothing.
#[tokio::test]
async fn a_trial_of_a_service_needs_what_it_is_to_send() {
    let nowhere = tempfile::tempdir().unwrap();
    for (arguments, expected) in [
        (&["speech-test"][..], "speech-test needs a WAV file"),
        (
            &["speech-test", "--loud", "one.wav"],
            "there is no option --loud here",
        ),
        (
            &["speech-test", "one.wav", "two.wav"],
            "speech-test takes one file",
        ),
        (
            &["summary-test", "one.txt", "two.txt"],
            "summary-test takes one file",
        ),
        (&["summary-test", "--settings"], "--settings needs a file"),
    ] {
        let mut program = program_in(nowhere.path());
        program.args(arguments).env_clear();
        let said = why_it_ends(program).await;
        assert!(said.contains(expected), "{said}");
    }
}

#[tokio::test]
async fn the_program_does_not_start_with_an_origin_that_no_browser_sends() {
    let folder = tempfile::tempdir().unwrap();
    let database = new_database().await;
    for origin in [
        "meet.example.com",
        "ftp://meet.example.com",
        "https://meet.example.com/meet",
        "https://meet.example.com/?a=b",
        "https://user@meet.example.com",
    ] {
        for arguments in [&[][..], &["admin-link", "kanri@example.com"][..]] {
            let mut program = program(folder.path(), &database, &[("WEB_ORIGIN", origin)]);
            program.args(arguments);
            let said = why_it_ends(program).await;
            assert!(said.contains("WEB_ORIGIN does not work"), "{said}");
        }
    }
}
