//! What becomes of a database from before there were accounts.

use std::process::Output;
use std::time::Duration;

use clowdermeet_protocol::*;
use clowdermeet_server::{Device, OpenError, Store};
use reqwest::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use tokio::process::Command;

mod support;
use support::database::new_database;
use support::fakes::*;

static MIGRATIONS: Migrator = sqlx::migrate!();

/// The last one without accounts.
const BEFORE_ACCOUNTS: i64 = 20261223110000;
/// The last one in which a login does not say which device has it.
const BEFORE_DEVICES: i64 = 20261227090000;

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

const RECORDINGS: &str = "select string_agg(r::text, '|' order by id) from recordings r";

/// The real program, with nothing but these two variables.
async fn admin_link(database: &str, address: &str) -> Output {
    let nowhere = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_clowdermeet-server"))
        .args(["admin-link", address])
        .current_dir(nowhere.path())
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

    // A name that somebody has gets a number.
    ask("kanri@example.test").await;
    let names =
        "select string_agg(display_name, ', ' order by created_at) from accounts where is_admin";
    assert_eq!(text(&server.pool, names).await, "kanri, kanri 2");
    let long = "k".repeat(100);
    ask(&format!("{long}@example.com")).await;
    ask(&format!("{long}@example.test")).await;
    let longest =
        "select max(length(display_name)) || ' ' || count(*) from accounts where is_admin";
    assert_eq!(text(&server.pool, longest).await, "64 4");

    let output = admin_link(&server.database, "no address").await;
    assert!(!output.status.success() && output.stdout.is_empty());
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
    for arguments in [&["--help"][..], &["admin-link"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_clowdermeet-server"))
            .args(arguments)
            .current_dir(nowhere.path())
            .env_clear()
            .output()
            .await
            .unwrap();
        assert!(!output.status.success() && output.stdout.is_empty());
        let said = String::from_utf8(output.stderr).unwrap();
        for part in [
            "usage: clowdermeet-server [admin-link ADDRESS]",
            "Every account made with it is an administrator,",
            "An administrator makes all other accounts on the page /accounts (アカウント管理).",
        ] {
            assert!(said.contains(part), "{said}");
        }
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
            let program = Command::new(env!("CARGO_BIN_EXE_clowdermeet-server"))
                .args(arguments)
                .current_dir(folder.path())
                .env_clear()
                .env("DATABASE_URL", &database)
                .env("WEB_ORIGIN", origin)
                .env("SERVER_ADDR", "127.0.0.1:0")
                .env("RECORDINGS_DIR", "recordings")
                .env("WEB_DIR", "web")
                .env("LIVEKIT_URL", "ws://127.0.0.1:1")
                .env("LIVEKIT_API_KEY", KEY)
                .env("LIVEKIT_API_SECRET", SECRET)
                .env("EGRESS_RECORDINGS_DIR", "/recordings")
                .env("EGRESS_PAGE_URL", "http://127.0.0.1:1/egress/")
                .kill_on_drop(true)
                .output();
            let output = tokio::time::timeout(Duration::from_secs(20), program).await;
            let output = output.expect("it runs").unwrap();
            let said = String::from_utf8(output.stderr).unwrap();
            assert!(!output.status.success(), "{origin} {arguments:?}");
            assert!(output.stdout.is_empty(), "{origin} {arguments:?}");
            assert!(said.contains("WEB_ORIGIN does not work"), "{said}");
        }
    }
}
