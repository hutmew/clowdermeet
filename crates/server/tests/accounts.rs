//! Accounts, passwords and logins, with a fake media server.

use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

use clowdermeet_protocol::*;
use clowdermeet_server::{AccountRefusal, PasswordRefusal, Place};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use reqwest::{Method, StatusCode, header};
use serde_json::{Value, json};

mod support;
use support::devices::*;
use support::fakes::*;

const OK: StatusCode = StatusCode::OK;
const NO_CONTENT: StatusCode = StatusCode::NO_CONTENT;
const UNAUTHORIZED: StatusCode = StatusCode::UNAUTHORIZED;

const LOGIN_FAILED: (u16, &str) = (401, "login_failed");
const LOGIN_REQUIRED: (u16, &str) = (401, "login_required");
const WAIT: (u16, &str) = (429, "too_many_attempts");
const NOT_FOUND: (u16, &str) = (404, "not_found");
const CONFLICT: (u16, &str) = (409, "conflict");
const INVALID: (u16, &str) = (400, "invalid_request");
const WEAK: (u16, &str) = (400, "weak_password");

const EMAIL: &str = "sanka.a@example.com";
const NAME: &str = "参加者A";
const EMAIL_B: &str = "sanka.b@example.com";
const NAME_B: &str = "参加者B";

/// A link for an account that keeps its password and its logins. Making one ends both, but a database can have some
/// from before it did.
async fn link_from_before(server: &Server, id: &AccountId) -> PasswordLinkToken {
    let token = format!("{id}{id}");
    let add = format!(
        "insert into password_links (token_hash, account_id, expires_at)
         values (sha256('{token}'), '{id}', now() + interval '3 days')"
    );
    server.sql(&add).await;
    PasswordLinkToken(token)
}

async fn invite_as_co_host(server: &Server, room: &Room, id: &AccountId) {
    let email = sqlx::query_scalar("select email from accounts where id = $1").bind(&id.0);
    let email: String = email.fetch_one(&server.pool).await.unwrap();
    let answer = server.invite(&room.host, &room.id, &email, true).await;
    assert_eq!(answer.0, OK, "{}", answer.1);
}

#[tokio::test]
async fn logging_in_and_out() {
    let server = server().await;
    let (id, first) = with_password(&server, EMAIL, NAME).await;
    let other = Browser::new(&server);
    // Capital letters and spaces around it are the same address.
    let (status, value) = other.log_in(" Sanka.A@Example.COM ", PASSWORD).await;
    assert_eq!(status, OK);
    let account = json!({
        "id": id, "email": EMAIL, "display_name": NAME, "is_admin": false, "email_proven": false,
    });
    assert_eq!(value, account);
    assert_eq!(
        other.call(Method::GET, "/api/account", None).await.1,
        account
    );

    let copy = other.copy();
    assert_eq!(
        other.call(Method::POST, "/api/logout", None).await.0,
        NO_CONTENT
    );
    assert_eq!(other.cookie("login"), None);
    assert!(other.cookie("browser").is_some());
    assert_eq!(
        code(&copy.call(Method::GET, "/api/account", None).await),
        LOGIN_REQUIRED
    );
    // Again, without a login.
    assert_eq!(
        other.call(Method::POST, "/api/logout", None).await.0,
        NO_CONTENT
    );
    assert!(first.is_in().await);
    // The same for the app.
    let app = first.login();
    let (status, _) = server.call(Method::POST, "/api/logout", app, None).await;
    assert_eq!(status, NO_CONTENT);
    assert!(!first.is_in().await);
}

#[tokio::test]
async fn cookies_have_the_strictest_rules() {
    for (web_origin, prefix, secure) in [
        ("http://web.test", "", ""),
        ("https://web.test", "__Host-", "; Secure"),
    ] {
        let server = server_with(|config| config.web_origin = web_origin.into()).await;
        let (_, _) = with_password(&server, EMAIL, NAME).await;
        let log_in = json!({"email": EMAIL, "password": PASSWORD});
        let answer = server.request(Method::POST, "/api/login", ()).json(&log_in);
        let answer = answer.send().await.unwrap();
        let cookies = answer.headers().get_all(header::SET_COOKIE).iter();
        let cookies: Vec<_> = cookies.map(|cookie| cookie.to_str().unwrap()).collect();
        let [login, browser] = cookies[..] else {
            panic!("{cookies:?}")
        };
        let expect = |cookie: &str, name: &str, days: u64| -> String {
            let (pair, rules) = cookie.split_once("; ").unwrap();
            let (found, token) = pair.split_once('=').unwrap();
            assert_eq!(found, format!("{prefix}clowdermeet-{name}"));
            assert_eq!(token.len(), 64);
            let age = days * 24 * 3600;
            let expected = format!("Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{secure}");
            assert_eq!(rules, expected);
            pair.to_owned()
        };
        let login = expect(login, "login", 31);
        let browser = expect(browser, "browser", 400);

        let get = async |cookie: &str| {
            let request = server.request(Method::GET, "/api/account", ());
            let request = request.header(header::COOKIE, cookie);
            request.send().await.unwrap().status()
        };
        assert_eq!(get(&login).await, OK);
        // The mark of the browser is no login, whatever it is called.
        assert_eq!(get(&browser).await, UNAUTHORIZED);
        let renamed = browser.replace("-browser=", "-login=");
        assert_eq!(get(&renamed).await, UNAUTHORIZED);
        if !prefix.is_empty() {
            // Another host could have set this one.
            let bare = login.trim_start_matches(prefix);
            assert_eq!(get(bare).await, UNAUTHORIZED);
        }

        let answer = server.request(Method::POST, "/api/logout", ());
        let answer = answer.header(header::COOKIE, login).send().await.unwrap();
        let gone = answer.headers()[header::SET_COOKIE].to_str().unwrap();
        assert_eq!(
            gone,
            format!(
                "{prefix}clowdermeet-login=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}"
            )
        );
        let account = server.account().await;
        let meeting = server.create(&account, json!({})).await;
        let invite = InviteToken::from_link(&meeting.url).unwrap();
        let join = format!("/api/invites/{}/join", invite.0);
        let answer = server.request(Method::POST, &join, ());
        let answer = answer.json(&json!({"display_name": "N"})).send().await;
        let answer = answer.unwrap();
        let file = answer.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(file.starts_with(&format!("clowdermeet-files-{}=", meeting.room_id)));
        assert_eq!(file.ends_with("; Secure"), !secure.is_empty());
    }
}

#[tokio::test]
async fn of_two_logins_in_one_request_the_header_counts() {
    let server = server().await;
    let room = server.room().await;
    let stranger = server.account().await;
    let cookie = format!("clowdermeet-login={}", room.host.somebody().login.0);
    let stop = async |login: Option<&str>| {
        let mut request = server.request(Method::DELETE, &room.path("recording"), ());
        request = request.header(header::COOKIE, &cookie);
        if let Some(login) = login {
            request = request.header(LOGIN_HEADER, login);
        }
        request.send().await.unwrap().status()
    };
    assert_eq!(stop(None).await, OK);
    assert_eq!(stop(Some(&stranger.login.0)).await, StatusCode::FORBIDDEN);
    assert_eq!(stop(Some("made up")).await, UNAUTHORIZED);
}

#[tokio::test]
async fn a_login_ends_30_days_after_logging_in_but_not_during_a_show() {
    const MINUTE: i64 = 60;
    let day = 24 * 60 * MINUTE;
    let server = server_with(|config| config.login_ttl = Duration::from_secs(60)).await;
    let host = server.account().await;
    let meeting = server.create(&host, json!({})).await;
    let invite = InviteToken::from_link(&meeting.url).unwrap();
    let left = async || {
        server
            .count("select extract(epoch from expires_at - now())::bigint from logins")
            .await
    };
    let about = |seconds: i64, expected: i64| (expected - 20..=expected + 1).contains(&seconds);
    assert!(about(left().await, MINUTE));

    // Looking at something does not extend it, coming in does.
    server.meeting(&host, &meeting.room_id).await;
    assert!(about(left().await, MINUTE));
    let joined = server.come_in(&invite, Some(&host)).await;
    assert!(about(left().await, 12 * 60 * MINUTE));
    let back = async || server.rejoin(&joined, &meeting.room_id).await.0;
    server
        .sql("update logins set expires_at = now() + interval '1 minute'")
        .await;
    assert_eq!(back().await, OK);
    assert!(about(left().await, 12 * 60 * MINUTE));
    // It never makes it shorter.
    server
        .sql("update logins set expires_at = now() + interval '20 days'")
        .await;
    assert_eq!(back().await, OK);
    assert!(about(left().await, 20 * day));

    // Coming back again and again does not keep it for ever.
    server
        .sql(
            "update logins set created_at = now() - interval '30 days 20 hours',
             expires_at = now() + interval '1 minute'",
        )
        .await;
    for _ in 0..3 {
        assert_eq!(back().await, OK);
        assert!(about(left().await, 4 * 60 * MINUTE));
    }
    // One that has ended is over.
    server
        .sql("update logins set expires_at = now() - interval '1 second'")
        .await;
    let (status, value) = server.rejoin(&joined, &meeting.room_id).await;
    assert_eq!((status, &value["role"]), (OK, &json!("guest")));
    assert_eq!(value["logged_in_as"], Value::Null);
    assert!(left().await < 0);
    let answer = server.call(Method::GET, "/api/account", &host, None).await;
    assert_eq!(code(&answer), LOGIN_REQUIRED);
}

#[tokio::test]
async fn everything_that_lets_somebody_in_ends_by_itself() {
    let server = server_with(|config| {
        config.login_ttl = Duration::ZERO;
        config.session_ttl = Duration::ZERO;
    })
    .await;
    let host = server.account().await;
    let answer = server.call(Method::GET, "/api/account", &host, None).await;
    assert_eq!(code(&answer), LOGIN_REQUIRED);

    let (_, link) = with_link(&server, EMAIL, NAME).await;
    let browser = Browser::new(&server);
    let read = json!({ "token": link });
    let read = async || {
        let path = "/api/password-links/read";
        browser.call(Method::POST, path, Some(read.clone())).await
    };
    let answer = read().await;
    assert_eq!(answer, (OK, json!({"email": EMAIL, "display_name": NAME})));
    let left = "select extract(epoch from expires_at - now())::bigint from password_links";
    let left = server.count(left).await;
    assert!(
        (3 * 24 * 3600 - 20..=3 * 24 * 3600).contains(&left),
        "{left}"
    );
    server
        .sql("update password_links set expires_at = now()")
        .await;
    assert_eq!(code(&read().await), NOT_FOUND);
    assert_eq!(code(&browser.use_link(&link, PASSWORD).await), NOT_FOUND);
}

#[tokio::test]
async fn a_password_link_works_once() {
    let server = server().await;
    let (id, first) = with_password(&server, EMAIL, NAME).await;
    let link = async || {
        let link = server.store.make_password_link(&id).await.unwrap();
        link.unwrap()
    };
    let (old, new) = (link().await, link().await);
    // From now on it is the only way in.
    assert!(!first.is_in().await);
    assert_eq!(code(&first.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
    let browser = Browser::new(&server);
    assert_eq!(
        code(&browser.use_link(&old, OTHER).await),
        NOT_FOUND,
        "it was replaced"
    );
    // A password that is refused does not use it up.
    assert_eq!(
        code(&browser.use_link(&new, "passwordpassword").await),
        WEAK
    );
    assert_eq!(
        code(&browser.use_link(&new, "sanka.a-clowdermeet-1").await),
        WEAK
    );
    assert_eq!(code(&browser.use_link(&new, "too short").await), INVALID);

    let answer = browser.use_link(&new, OTHER).await;
    assert_eq!((answer.0, &answer.1["email"]), (OK, &json!(EMAIL)));
    assert!(browser.is_in().await);
    assert_eq!(code(&browser.use_link(&new, OTHER).await), NOT_FOUND);
    assert_eq!(code(&first.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
    assert_eq!(first.log_in(EMAIL, OTHER).await.0, OK);

    // Two people with the same link.
    for _ in 0..5 {
        let link = link().await;
        let (a, b) = (Browser::new(&server), Browser::new(&server));
        let answers = tokio::join!(a.use_link(&link, PASSWORD), b.use_link(&link, OTHER));
        let mut found = [code(&answers.0), code(&answers.1)];
        found.sort_unstable();
        assert_eq!(found, [(200, ""), NOT_FOUND]);
        assert_ne!(a.is_in().await, b.is_in().await);
    }
}

#[tokio::test]
async fn changing_the_own_password() {
    let server = server().await;
    let room = server.room().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let elsewhere = Browser::new(&server);
    elsewhere.log_in(EMAIL, PASSWORD).await;
    invite_as_co_host(&server, &room, &id).await;
    let joined = browser.come_in(&room.invite).await;
    assert_eq!(joined.role, Role::CoHost);
    let link = link_from_before(&server, &id).await;

    let before = browser.copy();
    for (current, new, expected) in [
        (WRONG, OTHER, LOGIN_FAILED),
        ("short", OTHER, LOGIN_FAILED),
        (PASSWORD, "passwordpassword", WEAK),
        (PASSWORD, "short", INVALID),
    ] {
        let answer = browser.change_password(current, new).await;
        assert_eq!(code(&answer), expected, "{current} {new}");
    }
    assert!(elsewhere.is_in().await);
    assert_eq!(browser.cookie("login"), before.cookie("login"));

    let (status, value) = browser.change_password(PASSWORD, OTHER).await;
    assert_eq!((status, &value["id"]), (OK, &json!(id)));
    assert!(browser.is_in().await);
    assert_ne!(browser.cookie("login"), before.cookie("login"));
    assert_eq!(browser.cookie("browser"), before.cookie("browser"));
    for old in [&before, &elsewhere] {
        assert!(!old.is_in().await);
    }
    assert_eq!(code(&elsewhere.use_link(&link, PASSWORD).await), NOT_FOUND);
    assert_eq!(code(&elsewhere.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
    // The call goes on as before.
    server.some_rounds().await;
    assert_eq!(server.media.shown(&joined), Some(Role::CoHost));
    assert!(server.media.labelled.lock().unwrap().is_empty());

    // Wrong ones are counted like those of a login.
    for _ in 0..5 {
        let answer = browser.change_password(WRONG, PASSWORD).await;
        assert_eq!(code(&answer), LOGIN_FAILED);
    }
    assert_eq!(code(&browser.change_password(OTHER, PASSWORD).await), WAIT);
}

#[tokio::test]
async fn changing_the_own_name() {
    let server = server().await;
    let room = server.room().await;
    let who = room.host.somebody();
    let rename = async |name: &str| {
        let body = json!({ "display_name": name });
        server
            .call(Method::PUT, "/api/account", who, Some(body))
            .await
    };
    let long = "あ".repeat(65);
    for name in ["", " ", "\u{200B}", "\u{3164}\u{2800}", "a\nb", &long] {
        assert_eq!(code(&rename(name).await), INVALID, "{name:?}");
    }
    let (status, value) = rename("  参加者A（ホスト） ").await;
    assert_eq!(
        (status, &value["display_name"]),
        (OK, &json!("参加者A（ホスト）"))
    );
    assert_eq!(rename(&"あ".repeat(64)).await.0, OK);
    // Two people can have the same name.
    let theirs = &room.co_host.somebody().account.display_name;
    assert_eq!(rename(theirs).await.0, OK);
    rename("参加者C").await;
    let meeting = server.meeting(&room.host, &room.id).await;
    assert_eq!(meeting.host.display_name, "参加者C");
    // Whoever is in the call has the name that was typed at joining.
    let (_, value) = server.rejoin(&room.host, &room.id).await;
    assert_eq!(value["logged_in_as"], "参加者C");
    let names = "select count(*) from participants where display_name <> 'Someone'";
    assert_eq!(server.count(names).await, 0);
}

/// One of these makes the rest of a name read from right to left, so that it looks like another one.
#[tokio::test]
async fn no_account_has_a_name_that_turns_the_text_around() {
    let server = server().await;
    let who = server.account().await;
    let rename = async |name: &str| {
        let body = Some(json!({ "display_name": name }));
        server.call(Method::PUT, "/api/account", &who, body).await
    };
    for c in "\u{61C}\u{200E}\u{200F}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\
        \u{2066}\u{2067}\u{2068}\u{2069}"
        .chars()
    {
        for name in [format!("{c}B者加参"), format!("参加{c}者B")] {
            let answer = rename(&name).await;
            assert_eq!(code(&answer), INVALID, "{name:?}: {}", answer.1);
        }
    }
    let kept = "select count(*) from accounts where display_name !~ '^参加者[0-9]$'";
    assert_eq!(server.count(kept).await, 0);

    // Letters that are written that way anyway are fine, and so is what holds one picture together.
    for name in ["שלום", "👩\u{200D}👧 ❤\u{FE0F}"] {
        let (status, value) = rename(name).await;
        assert_eq!((status, &value["display_name"]), (OK, &json!(name)));
    }
}

#[tokio::test]
async fn the_list_of_logins() {
    let server = server().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let app = server.log_in(&id).await;
    let other = server.account().await;
    let expired = server.log_in(&id).await;
    let end = "update logins set expires_at = now() where token_hash = sha256($1::bytea)";
    let end = sqlx::query(end).bind(expired.login.0.as_bytes());
    end.execute(&server.pool).await.unwrap();

    let list = async |who: Caller| -> Vec<LoginEntry> {
        let path = "/api/account/logins";
        let list: LoginList = server.ask(Method::GET, path, who, None).await;
        list.logins
    };
    let words = |logins: &[LoginEntry]| -> Vec<(LoginKind, String, bool)> {
        let word = |entry: &LoginEntry| (entry.kind, entry.label.clone(), entry.current);
        logins.iter().map(word).collect()
    };
    let logins = list(browser.login()).await;
    assert_eq!(
        words(&logins),
        [
            (LoginKind::Browser, "Chrome / macOS".into(), true),
            (LoginKind::App, "test".into(), false),
        ],
        "the app was not used yet"
    );
    let now = UnixMillis::from(std::time::SystemTime::now()).0;
    for login in &logins {
        assert!(login.created_at.0.abs_diff(now) < 60_000);
        assert!(login.last_used_at >= login.created_at);
    }
    // Only words of ours come out.
    for sent in [
        "<b>参加者</b>".to_owned(),
        "Chrome/".repeat(1000),
        "x".repeat(8000),
    ] {
        let body = json!({"email": EMAIL, "password": PASSWORD});
        let request = server.request(Method::POST, "/api/login", ()).json(&body);
        let request = request.header(header::USER_AGENT, sent.as_bytes());
        assert_eq!(request.send().await.unwrap().status(), OK);
    }
    let labels = "select count(distinct label) from logins where label not in
        ('ブラウザ', 'Chrome', 'Chrome / macOS', 'test')";
    assert_eq!(server.count(labels).await, 0);

    // When it was used last is written at most every 5 minutes.
    let used = "select extract(epoch from now() - max(last_used_at))::bigint from logins
        where label = 'Chrome / macOS'";
    for (ago, expected) in [(4, 4), (6, 0)] {
        let earlier = format!("update logins set last_used_at = now() - interval '{ago} minutes'");
        server.sql(&earlier).await;
        assert!(browser.is_in().await);
        assert_eq!(server.count(used).await / 60, expected);
    }

    // Nobody ends the login of somebody else.
    let theirs = list((&other).into()).await.remove(0).id;
    let path = |id: &LoginId| format!("/api/account/logins/{id}");
    let answer = browser.call(Method::DELETE, &path(&theirs), None).await;
    assert_eq!(code(&answer), NOT_FOUND);
    assert_eq!(list((&other).into()).await.len(), 1);
    // The name of a login is not its secret.
    let answer = server.call(Method::GET, "/api/account", Caller::login(&theirs.0), None);
    assert_eq!(code(&answer.await), LOGIN_REQUIRED);

    let answer = browser
        .call(Method::DELETE, &path(&logins[1].id), None)
        .await;
    assert_eq!(answer.0, NO_CONTENT);
    let answer = server.call(Method::GET, "/api/account", &app, None).await;
    assert_eq!(code(&answer), LOGIN_REQUIRED);
    assert_eq!(list(browser.login()).await.len(), 4);
    let all = "/api/account/logins";
    assert_eq!(browser.call(Method::DELETE, all, None).await.0, NO_CONTENT);
    let left = list(browser.login()).await;
    assert!(matches!(&left[..], [login] if login.current));
    assert_eq!(list((&other).into()).await.len(), 1);
}

#[tokio::test]
async fn what_the_administrator_does() {
    let server = server().await;
    let admin = administrator(&server).await;
    let (id, _) = with_link(&server, EMAIL, NAME).await;
    let list = async || -> Vec<ManagedAccount> {
        let list: AccountList = server.ask(Method::GET, "/api/accounts", &admin, None).await;
        list.accounts
    };
    let expected = [
        ManagedAccount {
            id: admin.id().clone(),
            email: admin.account.email.clone(),
            display_name: admin.account.display_name.clone(),
            is_admin: true,
            disabled: false,
            has_password: true,
            email_proven: true,
        },
        ManagedAccount {
            id: id.clone(),
            email: EMAIL.into(),
            display_name: NAME.into(),
            is_admin: false,
            disabled: false,
            has_password: false,
            email_proven: false,
        },
    ];
    assert_eq!(list().await, expected);

    let update = async |id: &AccountId, body: Value| {
        let path = format!("/api/accounts/{id}");
        server.call(Method::PUT, &path, &admin, Some(body)).await
    };
    // Only what is sent is changed, and nobody else decides about an address or a name.
    let stopped = ManagedAccount {
        disabled: true,
        ..expected[1].clone()
    };
    let stop = json!({"disabled": true, "email": "sanka.c@example.com", "display_name": "参加者C"});
    assert_eq!(update(&id, stop).await, (OK, json!(stopped)));
    assert_eq!(update(&id, json!({})).await, (OK, json!(stopped)));
    let resume = json!({"disabled": false});
    assert_eq!(update(&id, resume.clone()).await, (OK, json!(expected[1])));
    assert_eq!(list().await, expected);
    let nobody = AccountId("none".into());
    assert_eq!(code(&update(&nobody, resume.clone()).await), NOT_FOUND);
    // Otherwise there could be no administrator left.
    let answer = update(admin.id(), json!({"disabled": true})).await;
    assert_eq!(code(&answer), CONFLICT);
    assert_eq!(update(admin.id(), resume).await.0, OK);
    assert_eq!(list().await, expected);
}

/// The address of an administrator with `PASSWORD`, and the browser in which they are logged in.
async fn administrator_with_password<'a>(
    server: &'a Server,
    email: &str,
) -> (AccountId, Browser<'a>) {
    let (id, browser) = with_password(server, email, NAME).await;
    let make = format!("update accounts set is_admin = true where id = '{id}'");
    server.sql(&make).await;
    (id, browser)
}

const FORBIDDEN: (u16, &str) = (403, "forbidden");

/// A stolen login lasts for a while. If it could make an account of the thief an administrator, that would outlast it.
#[tokio::test]
async fn giving_the_role_needs_the_password() {
    let server = server().await;
    let (id, admin) = administrator_with_password(&server, EMAIL).await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let other = server.account().await;
    let path = format!("/api/accounts/{}", other.id());
    let list = async || {
        server
            .call(Method::GET, "/api/accounts", &other, None)
            .await
    };
    let has_role = format!(
        "select count(*) from accounts where id = '{}' and is_admin",
        other.id()
    );
    for (body, expected) in [
        (json!({"is_admin": true}), INVALID),
        (json!({"is_admin": true, "current_password": null}), INVALID),
        (
            json!({"is_admin": true, "current_password": WRONG}),
            LOGIN_FAILED,
        ),
        // Nothing of it is done then.
        (
            json!({"is_admin": true, "current_password": WRONG, "disabled": true}),
            LOGIN_FAILED,
        ),
    ] {
        let answer = admin.call(Method::PUT, &path, Some(body.clone())).await;
        assert_eq!(code(&answer), expected, "{body}");
        assert_eq!(server.count(&has_role).await, 0);
        assert_eq!(code(&list().await), FORBIDDEN);
    }

    // Strangers use the count of the address up. The browser and the app have one of their own.
    let stranger = Browser::new(&server);
    while code(&stranger.log_in(EMAIL, WRONG).await) == LOGIN_FAILED {}
    let body = json!({"is_admin": true, "current_password": PASSWORD});
    let without_mark = app.call(Method::PUT, &path, Some(body.clone())).await;
    assert_eq!(code(&without_mark), WAIT);
    let mut with_mark = body.clone();
    with_mark["mark"] = json!(*app.mark.borrow());
    for what in ["in the app", "in the browser"] {
        let answer = match what {
            "in the app" => app.call(Method::PUT, &path, Some(with_mark.clone())).await,
            _ => admin.call(Method::PUT, &path, Some(body.clone())).await,
        };
        assert_eq!(
            (answer.0, &answer.1["is_admin"]),
            (OK, &json!(true)),
            "{what}"
        );
        assert_eq!(list().await.0, OK, "{what}");
        // An old list says nothing about the role.
        for body in [json!({}), json!({"disabled": false})] {
            let answer = admin.call(Method::PUT, &path, Some(body)).await;
            assert_eq!((answer.0, &answer.1["is_admin"]), (OK, &json!(true)));
        }
        // It is taken alone, or with stopping. 再開する needs no password, so it does not give the role back.
        let ways = match what {
            "in the app" => vec![json!({"is_admin": false})],
            _ => vec![json!({"disabled": true}), json!({"disabled": false})],
        };
        for body in ways {
            let answer = admin.call(Method::PUT, &path, Some(body)).await;
            assert_eq!((answer.0, &answer.1["is_admin"]), (OK, &json!(false)));
            assert_eq!(server.count(&has_role).await, 0, "{what}");
        }
        let again = format!(
            "insert into logins (token_hash, id, account_id, kind, label, expires_at)
             values (sha256('{}'), 'again {what}', '{}', 'app', 'test', now() + interval '1 day')
             on conflict do nothing",
            other.login.0,
            other.id()
        );
        server.sql(&again).await;
        // Refused at the next request, and with nothing but the login.
        assert_eq!(code(&list().await), FORBIDDEN, "{what}");
    }

    // Whoever stops somebody and gives them the role in one press has stopped them.
    let mut both = body.clone();
    both["disabled"] = json!(true);
    let answer = admin.call(Method::PUT, &path, Some(both)).await;
    let now = (&answer.1["disabled"], &answer.1["is_admin"]);
    assert_eq!(now, (&json!(true), &json!(false)));

    let own = format!("/api/accounts/{id}");
    for body in [json!({"is_admin": false}), json!({"disabled": true})] {
        let answer = admin.call(Method::PUT, &own, Some(body)).await;
        assert_eq!(code(&answer), CONFLICT);
    }
}

/// Nobody but the person decides about their address, their name and their password.
#[tokio::test]
async fn administrators_change_nothing_else_of_others() {
    let server = server().await;
    let admin = administrator(&server).await;
    let other = server.account().await;
    let new = json!({"email": "new@example.com", "display_name": NAME, "password": PASSWORD});
    let link = format!("/api/accounts/{}/password-link", other.id());
    for path in ["/api/accounts", &link] {
        let answer = server
            .call(Method::POST, path, &admin, Some(new.clone()))
            .await;
        assert!(answer.0.is_client_error(), "{path}: {}", answer.0);
    }
    let path = format!("/api/accounts/{}", other.id());
    let answer = server.call(Method::PUT, &path, &admin, Some(new)).await;
    assert_eq!(answer.0, OK);
    let account: Account = server.ask(Method::GET, "/api/account", &other, None).await;
    assert_eq!(account, other.account);
    assert_eq!(server.count("select count(*) from accounts").await, 2);
}

/// If the password stayed, whoever knew it would be in at the moment of 再開する, before the person has read a mail.
#[tokio::test]
async fn nothing_from_before_works_when_an_account_is_started_again() {
    let server = server().await;
    let admin = administrator(&server).await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let link = link_from_before(&server, &id).await;
    let path = format!("/api/accounts/{id}");
    for disabled in [true, false] {
        let body = Some(json!({ "disabled": disabled }));
        let answer = server.call(Method::PUT, &path, &admin, body).await;
        let now = (&answer.1["disabled"], &answer.1["has_password"]);
        assert_eq!(now, (&json!(disabled), &json!(false)));
    }
    assert!(!browser.is_in().await && !app.is_in().await);
    assert_eq!(code(&browser.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
    assert_eq!(code(&app.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
    assert_eq!(code(&browser.use_link(&link, OTHER).await), NOT_FOUND);
    let marks = format!("select count(*) from known_browsers where account_id = '{id}'");
    assert_eq!(server.count(&marks).await, 0);
    // The way back.
    let link = server.store.make_password_link(&id).await.unwrap().unwrap();
    assert_eq!(browser.use_link(&link, OTHER).await.0, OK);
}

/// Two administrators take the role from each other, or stop each other, at the same moment.
#[tokio::test]
async fn one_administrator_is_always_left() {
    let server = server().await;
    let two = [administrator(&server).await, administrator(&server).await];
    for body in [
        json!({"is_admin": false}),
        json!({"disabled": true}),
        json!({"disabled": true, "is_admin": false}),
    ] {
        let mut first = 0;
        for n in 0..40 {
            let as_before =
                "update accounts set password_hash = 'none', is_admin = true, disabled = false";
            server.sql(as_before).await;
            let a = server.log_in(two[0].id()).await;
            let b = server.log_in(two[1].id()).await;
            let end = async |who: &Somebody, whom: &Somebody| {
                let path = format!("/api/accounts/{}", whom.id());
                let answer = server
                    .call(Method::PUT, &path, who, Some(body.clone()))
                    .await;
                (code(&answer).0, code(&answer).1.to_owned())
            };
            let answers = at_the_same_moment(n, end(&a, &b), end(&b, &a)).await;
            let mut found = [answers.0.0, answers.1.0];
            found.sort_unstable();
            // Whoever was stopped before the request came in is not even logged in any more.
            assert!(
                [[200, 403], [200, 401]].contains(&found),
                "{body} {n}: {answers:?}"
            );
            let left = "select count(*) from accounts where is_admin and not disabled";
            assert_eq!(server.count(left).await, 1, "{body} {n}");
            first += u32::from(answers.0.0 == 200);
        }
        assert!(first > 0 && first < 40, "{first} of 40");
    }
}

/// The rescue and what the intruder still has under way.
#[tokio::test]
async fn an_administrator_who_is_shut_out_meanwhile_changes_nothing() {
    let server = server().await;
    let admin = administrator(&server).await;
    let other = server.account().await;
    let path = format!("/api/accounts/{}", other.id());
    let is_changed = format!(
        "select count(*) from accounts where id = '{}' and disabled",
        other.id()
    );
    for change in [
        "delete from logins".to_owned(),
        format!(
            "update accounts set disabled = true where id = '{}'",
            admin.id()
        ),
        format!(
            "update accounts set is_admin = false where id = '{}'",
            admin.id()
        ),
    ] {
        let stop = Some(json!({"disabled": true}));
        let stop = server.call(Method::PUT, &path, &admin, stop);
        let answer = server
            .overtake(("accounts", &admin.id().0), &change, stop)
            .await;
        assert_eq!(code(&answer), FORBIDDEN, "{change}");
        assert_eq!(server.count(&is_changed).await, 0);
        server
            .sql("update accounts set disabled = false, is_admin = true")
            .await;
        let login = format!(
            "insert into logins (token_hash, id, account_id, kind, label, expires_at)
             values (sha256('{}'), 'again', '{}', 'app', 'test', now() + interval '1 day')
             on conflict do nothing",
            admin.login.0,
            admin.id()
        );
        server.sql(&login).await;
    }
}

/// For somebody who has forgotten the password and gets no mail. The page `/password` takes what it prints.
#[tokio::test]
async fn the_command_for_a_password_link() {
    let server = server().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let command = async |email: &str| {
        let made = clowdermeet_server::password_link(&server.store, "http://web.test", email);
        made.await.map_err(|error| error.to_string())
    };
    let nobody = command("nobody@example.com").await.unwrap_err();
    assert!(nobody.contains("no account has this address"), "{nobody}");
    assert!(command("nobody").await.is_err());
    assert_eq!(server.count("select count(*) from accounts").await, 1);
    let stop = async |disabled: bool| {
        let change = format!("update accounts set disabled = {disabled} where id = '{id}'");
        server.sql(&change).await;
    };
    stop(true).await;
    let stopped = command(EMAIL).await.unwrap_err();
    assert!(stopped.contains("stopped"), "{stopped}");
    stop(false).await;
    // Neither of them has changed anything.
    assert!(browser.is_in().await);

    let link = command(" Sanka.A@Example.com. ").await.unwrap();
    let token = link.strip_prefix("http://web.test/password#").unwrap();
    assert!(!browser.is_in().await);
    let link = PasswordLinkToken(token.to_owned());
    let (status, value) = browser.use_link(&link, OTHER).await;
    assert_eq!((status, &value["is_admin"]), (OK, &json!(false)));
}

/// Somebody has taken an account and changed its address too. The person has the mail to the old one, and shows it to
/// whoever runs the server.
#[tokio::test]
async fn an_account_whose_address_was_changed_comes_back() {
    let server = server().await;
    let (id, thief) = with_password(&server, EMAIL, NAME).await;
    let new = "thief@example.com";
    // The mail reaches an address too that nobody has proven.
    for is_proven in [false, true] {
        let set = format!(
            "update accounts set email_proven_at = case when {is_proven} then now() end;
             delete from former_addresses;
             insert into proofs (token_hash, purpose, email, account_id, needs_code, code_hash, expires_at)
             values (sha256('change'), 'change', '{new}', '{id}', true, sha256('change:12345678'),
                 now() + interval '1 hour')"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(set))
            .execute(&server.pool)
            .await
            .unwrap();
        server.mail.kept.lock().unwrap().clear();
        let body = Some(json!({"proof": "change", "code": "12345678"}));
        let changed = thief.call(Method::PUT, "/api/account/email", body).await;
        assert_eq!(changed.0, OK, "{}", changed.1);
        let mail = server.mail.wait_for(EMAIL, 1).await;
        assert!(mail.subject.contains("メールアドレスが変更されました"));

        // The command for a link knows who has had the address.
        let origin = "http://web.test";
        let link = async |email: &str| {
            let made = clowdermeet_server::password_link(&server.store, origin, email).await;
            made.map_err(|error| error.to_string())
        };
        let refused = link(EMAIL).await.unwrap_err();
        assert!(
            refused.contains(new) && refused.contains("set-address"),
            "{refused}"
        );
        assert!(thief.is_in().await, "nothing has changed");

        let set = clowdermeet_server::set_address(&server.store, new, EMAIL, true).await;
        let next = set.unwrap();
        assert!(!thief.is_in().await);
        assert_eq!(code(&thief.log_in(new, PASSWORD).await), LOGIN_FAILED);
        assert_eq!(code(&thief.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
        let proven = "select count(*) from accounts where email_proven_at is not null";
        assert_eq!(server.count(proven).await, i64::from(is_proven));
        // What the person does depends on whether a mail can bring the code.
        assert_eq!(
            next.contains("パスワードを忘れた方はこちら"),
            is_proven,
            "{next}"
        );
        assert_eq!(next.contains("password-link"), !is_proven, "{next}");
        let link = link(EMAIL).await.unwrap();
        let link = link.strip_prefix("http://web.test/password#").unwrap();
        let link = PasswordLinkToken(link.to_owned());
        assert_eq!(thief.use_link(&link, PASSWORD).await.0, OK);
    }

    // Only for 30 days, and only for the account that has had it.
    let gone = "update former_addresses set left_at = now() - interval '30 days'";
    server.sql(gone).await;
    let refused = clowdermeet_server::password_link(&server.store, "http://web.test", new).await;
    let refused = refused.unwrap_err().to_string();
    assert!(
        refused.contains("no account has this address,"),
        "{refused}"
    );
}

#[tokio::test]
async fn the_command_for_another_address() {
    let server = server().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, other) = with_password(&server, EMAIL_B, NAME_B).await;
    let set = async |present: &str, new: &str, has_mail: bool| {
        let set = clowdermeet_server::set_address(&server.store, present, new, has_mail).await;
        set.map_err(|error| error.to_string())
    };
    for (present, new, reason) in [
        (
            "nobody@example.com",
            "new@example.com",
            "no account has this address",
        ),
        ("nobody", "new@example.com", "no mail address"),
        (EMAIL, "new@127.0.0.1", "no mail could reach"),
        (EMAIL, "さとう@example.com", "no mail could reach"),
        (EMAIL, " Sanka.B@Example.com. ", "another account"),
        (EMAIL, " Sanka.A@Example.com. ", "the same"),
    ] {
        let refused = set(present, new, true).await.unwrap_err();
        assert!(refused.contains(reason), "{present} {new}: {refused}");
        assert!(refused.contains("nothing was changed") || reason.starts_with("no mail"));
    }
    assert!(browser.is_in().await, "nothing has changed");

    let proven = "select count(*) from accounts where email_proven_at is not null";
    let next = set(EMAIL, " New@Example.com ", true).await.unwrap();
    assert!(
        next.contains("new@example.com") && next.contains("password-link"),
        "{next}"
    );
    assert!(!browser.is_in().await && other.is_in().await);
    assert_eq!(
        code(&browser.log_in("new@example.com", PASSWORD).await),
        LOGIN_FAILED
    );
    assert_eq!(
        server.count(proven).await,
        0,
        "nobody has shown that it is theirs"
    );

    // One that another account has had and proven says nothing about this one.
    let had = "insert into former_addresses (account_id, email, proven_at)
        select id, 'other@example.com', now() from accounts where email = $1";
    sqlx::query(had)
        .bind(EMAIL_B)
        .execute(&server.pool)
        .await
        .unwrap();
    let theirs = |days: u32| {
        format!(
            "insert into former_addresses (account_id, email, proven_at, left_at)
             values ('{id}', 'before{days}@example.com', now(), now() - interval '{days} days')"
        )
    };
    for days in [29, 30] {
        server.sql(&theirs(days)).await;
    }
    // A stopped account stays stopped.
    server
        .sql(&format!(
            "update accounts set disabled = true where id = '{id}'"
        ))
        .await;
    let mut present = "new@example.com";
    for (new, has_mail, is_proven) in [
        ("other@example.com", true, false),
        ("before30@example.com", true, false),
        ("before29@example.com", true, true),
        // It is proven, but there is no mail that could bring a code.
        ("before29@example.com", false, true),
    ] {
        if new == present {
            set(present, "between@example.com", true).await.unwrap();
            present = "between@example.com";
        }
        let next = set(present, new, has_mail).await.unwrap();
        assert!(next.contains("stopped"), "{next}");
        assert_eq!(
            next.contains("password-link"),
            !(is_proven && has_mail),
            "{next}"
        );
        assert_eq!(server.count(proven).await, i64::from(is_proven), "{new}");
        present = new;
    }
    let stopped = "select count(*) from accounts where disabled";
    assert_eq!(server.count(stopped).await, 1);
}

/// Also those who should not be in it: whoever has lost the account to somebody else gets it back this way.
#[tokio::test]
async fn a_link_for_an_account_with_a_password_shuts_everybody_out_of_it() {
    let server = server().await;
    let room = server.room().await;
    let admin = administrator(&server).await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    invite_as_co_host(&server, &room, &id).await;
    let joined = browser.come_in(&room.invite).await;
    assert_eq!(joined.role, Role::CoHost);

    let link = server.store.make_password_link(&id).await.unwrap().unwrap();
    assert!(!browser.is_in().await && !app.is_in().await);
    // In the call too, where they stay as a guest.
    server.until_shown(&joined, Role::Guest).await;
    assert!(server.media.is_there(&joined));
    let accounts: AccountList = server.ask(Method::GET, "/api/accounts", &admin, None).await;
    let account = accounts.accounts.iter().find(|account| account.id == id);
    assert!(!account.unwrap().has_password);
    assert_eq!(code(&browser.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
    assert_eq!(code(&app.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);

    assert_eq!(browser.use_link(&link, OTHER).await.0, OK);
    let (status, value) = browser
        .call_as(
            &joined,
            Method::POST,
            &format!("/api/rooms/{}/rejoin", room.id),
            None,
        )
        .await;
    assert_eq!((status, &value["role"]), (OK, &json!("co_host")));
    server.until_shown(&joined, Role::CoHost).await;
}

#[tokio::test]
async fn stopping_an_account_ends_everything_that_it_had() {
    let server = server().await;
    let room = server.room().await;
    let admin = administrator(&server).await;
    server.put(&room.host, "audio").await;
    let host = &room.host.somebody().account;
    let link = link_from_before(&server, &host.id).await;
    let path = format!("/api/accounts/{}", host.id);
    let set = async |disabled: bool| {
        let body = json!({ "disabled": disabled });
        let account: ManagedAccount = server.ask(Method::PUT, &path, &admin, Some(body)).await;
        assert_eq!(account.disabled, disabled);
    };
    set(true).await;
    let own = "/api/account";
    let answer = server.call(Method::GET, own, room.host.login(), None).await;
    assert_eq!(code(&answer), LOGIN_REQUIRED);
    assert_eq!(server.delete(&room.host).await.0, StatusCode::FORBIDDEN);
    server.until_shown(&room.host, Role::Guest).await;
    let browser = Browser::new(&server);
    assert_eq!(code(&browser.use_link(&link, PASSWORD).await), NOT_FOUND);
    let store = server.store.make_password_link(&host.id).await.unwrap();
    assert_eq!(store.unwrap_err(), AccountRefusal::Stopped);

    // The meeting is still there, for those who are in it and for new guests.
    assert_eq!(server.join(&room.invite, ()).await.role, Role::Guest);
    assert!(server.delete(&room.co_host).await.0.is_success());
    assert_eq!(server.recordings(&room.co_host).await.len(), 1);

    set(false).await;
    let answer = server.call(Method::GET, own, room.host.login(), None).await;
    assert_eq!(code(&answer), LOGIN_REQUIRED);
    assert_eq!(code(&browser.use_link(&link, PASSWORD).await), NOT_FOUND);
    // The host finds the meeting again, with a new password.
    let link = server.store.make_password_link(&host.id).await.unwrap();
    assert_eq!(browser.use_link(&link.unwrap(), PASSWORD).await.0, OK);
    let again = server.meeting(browser.login(), &room.id).await;
    assert_eq!(again.role, Role::Host);
}

#[tokio::test]
async fn a_login_of_a_stopped_account_gives_nothing_however_it_got_there() {
    let server = server().await;
    let room = server.room().await;
    let host = room.host.somebody();
    // Without what the server does when it stops an account.
    let stop = format!(
        "update accounts set disabled = true where id = '{}'",
        host.id()
    );
    server.sql(&stop).await;
    for path in [
        "/api/account",
        "/api/account/logins",
        "/api/rooms",
        "/api/people",
    ] {
        let answer = server
            .call(Method::GET, path, room.host.login(), None)
            .await;
        assert_eq!(code(&answer), LOGIN_REQUIRED, "{path}");
    }
    let path = room.path("recordings");
    let answer = server
        .call(Method::GET, &path, room.host.login(), None)
        .await;
    assert_eq!(code(&answer), (401, "unauthorized"));
    assert_eq!(
        server.put(&room.host, "audio").await.0,
        StatusCode::FORBIDDEN
    );
    server.until_shown(&room.host, Role::Guest).await;
    let joined = server.join(&room.invite, room.host.login()).await;
    assert_eq!((joined.role, joined.logged_in_as), (Role::Guest, None));
}

#[tokio::test]
async fn everybody_who_cannot_log_in_gets_the_same_answer() {
    let server = server().await;
    with_password(&server, EMAIL, NAME).await;
    let (stopped, _) = with_password(&server, "sanka.b@example.com", "参加者B").await;
    let stop = format!("update accounts set disabled = true where id = '{stopped}'");
    server.sql(&stop).await;
    with_link(&server, "sanka.c@example.com", "参加者C").await;

    let mut answers = Vec::new();
    for (email, password) in [
        (EMAIL, WRONG),
        ("sanka.b@example.com", PASSWORD),
        ("sanka.c@example.com", PASSWORD),
        ("nobody@example.com", PASSWORD),
        ("no address", PASSWORD),
        ("with\0nothing@example.com", PASSWORD),
    ] {
        let before = server.app.passwords.hashes();
        let browser = Browser::new(&server);
        answers.push(browser.log_in(email, password).await);
        assert_eq!(server.app.passwords.hashes() - before, 1, "{email:?}");
        assert!(browser.cookies.borrow().is_empty(), "{email:?}");
        // The same in the app.
        let app = DesktopApp::new(&server);
        answers.push(app.log_in(email, password).await);
        assert_eq!(server.app.passwords.hashes() - before, 2, "{email:?}");
    }
    assert_eq!(code(&answers[0]), LOGIN_FAILED);
    answers.dedup();
    assert_eq!(answers.len(), 1, "{answers:?}");

    // One that cannot be a password is not even looked at, whoever it is for.
    let before = server.app.passwords.hashes();
    for email in [EMAIL, "nobody@example.com"] {
        let answer = Browser::new(&server).log_in(email, "short").await;
        assert_eq!(answer, answers[0]);
        let answer = DesktopApp::new(&server).log_in(email, "short").await;
        assert_eq!(answer, answers[0]);
    }
    assert_eq!(server.app.passwords.hashes(), before);
    let browser = Browser::new(&server);
    for path in ["/api/login", APP_PASSWORD] {
        let answer = browser.call(Method::POST, path, Some(json!({})));
        assert_eq!(code(&answer.await), INVALID, "{path}");
    }
}

#[tokio::test]
async fn the_same_password_can_be_typed_in_several_ways() {
    let server = server().await;
    let (_, link) = with_link(&server, EMAIL, NAME).await;
    let browser = Browser::new(&server);
    let set = browser
        .use_link(&link, "ガッコウノ カエリミチ abc123")
        .await;
    assert_eq!(set.0, OK, "{}", set.1);
    for typed in [
        "ｶﾞｯｺｳﾉ\u{3000}ｶｴﾘﾐﾁ ａｂｃ１２３",
        "カ\u{3099}ッコウノ カエリミチ abc123",
    ] {
        let answer = Browser::new(&server).log_in(EMAIL, typed).await;
        assert_eq!(answer.0, OK, "{typed}");
    }
    let answer = Browser::new(&server)
        .log_in(EMAIL, "ガッコウノ カエリミチ ABC123")
        .await;
    assert_eq!(code(&answer), LOGIN_FAILED);
}

#[tokio::test]
async fn after_five_wrong_passwords_there_is_a_wait() {
    let server = server().await;
    let (id, known) = with_password(&server, EMAIL, NAME).await;
    for (email, password) in [(EMAIL, PASSWORD), ("nobody@example.com", PASSWORD)] {
        let stranger = Browser::new(&server);
        for _ in 0..5 {
            assert_eq!(code(&stranger.log_in(email, WRONG).await), LOGIN_FAILED);
        }
        let before = server.app.passwords.hashes();
        for password in [password, WRONG] {
            assert_eq!(code(&stranger.log_in(email, password).await), WAIT);
        }
        // Another spelling of the address is no way around it.
        let spelled = email.to_uppercase();
        for spelled in [
            format!(" {spelled} "),
            format!("{spelled}."),
            format!("{spelled}。"),
        ] {
            let answer = stranger.log_in(&spelled, password).await;
            assert_eq!(code(&answer), WAIT, "{spelled}");
        }
        assert_eq!(server.app.passwords.hashes(), before);
    }
    // The browser in which somebody has logged in before has a count of its own, also when logged out.
    known.call(Method::POST, "/api/logout", None).await;
    assert_eq!(known.log_in(EMAIL, PASSWORD).await.0, OK);
    // One that is known for another account is a stranger here.
    let (_, elsewhere) = with_password(&server, "sanka.b@example.com", "参加者B").await;
    assert_eq!(code(&elsewhere.log_in(EMAIL, PASSWORD).await), WAIT);

    // A link from the administrator gets past the wait, and makes the browser known. The others are strangers then,
    // until they have logged in again.
    let link = server.store.make_password_link(&id).await.unwrap().unwrap();
    let new = Browser::new(&server);
    assert_eq!(new.use_link(&link, OTHER).await.0, OK);
    assert_eq!(known.log_in(EMAIL, OTHER).await.0, OK);
    let stranger = Browser::new(&server);
    for _ in 0..5 {
        assert_eq!(code(&stranger.log_in(EMAIL, WRONG).await), LOGIN_FAILED);
    }
    assert_eq!(code(&stranger.log_in(EMAIL, OTHER).await), WAIT);
    assert_eq!(new.log_in(EMAIL, OTHER).await.0, OK);

    // Whoever guesses in a known browser waits as well, and nobody else does because of that.
    for _ in 0..5 {
        assert_eq!(code(&new.log_in(EMAIL, WRONG).await), LOGIN_FAILED);
    }
    assert_eq!(code(&new.log_in(EMAIL, OTHER).await), WAIT);
    assert_eq!(known.log_in(EMAIL, OTHER).await.0, OK);
}

/// Whoever knew the password once could have made any number of marks with it, and each has a count of its own.
#[tokio::test]
async fn marks_from_before_a_new_password_count_for_nothing() {
    for way in ["with a link", "in the browser", "in the app"] {
        let server = server().await;
        let marks = async || server.count("select count(*) from known_browsers").await;
        let (id, browser) = with_password(&server, EMAIL, NAME).await;
        let app = DesktopApp::new(&server);
        assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
        let old = [(); 3].map(|()| DesktopApp::new(&server));
        for old in &old {
            assert_eq!(old.log_in(EMAIL, PASSWORD).await.0, OK);
        }
        assert_eq!(marks().await, 5);
        let set = match way {
            "with a link" => {
                let link = server.store.make_password_link(&id).await.unwrap().unwrap();
                assert_eq!(marks().await, 0);
                browser.use_link(&link, OTHER).await
            }
            "in the browser" => browser.change_password(PASSWORD, OTHER).await,
            _ => app.change_password(PASSWORD, OTHER).await,
        };
        assert_eq!(set.0, OK, "{way}: {}", set.1);
        assert_eq!(marks().await, 1, "{way}");

        let mut guesses = 0;
        for old in &old {
            let old = old.only_mark();
            while code(&old.log_in(EMAIL, WRONG).await) == LOGIN_FAILED {
                guesses += 1;
            }
        }
        assert_eq!(guesses, 5, "{way}: like one stranger");
        // They hold up everybody but the device in which the password was set.
        let is_set_in_app = way == "in the app";
        let (in_browser, in_app) = (
            browser.log_in(EMAIL, OTHER).await,
            app.only_mark().log_in(EMAIL, OTHER).await,
        );
        let expected = |is_known: bool| if is_known { (200, "") } else { WAIT };
        assert_eq!(code(&in_browser), expected(!is_set_in_app), "{way}");
        assert_eq!(code(&in_app), expected(is_set_in_app), "{way}");
    }
}

/// An open browser is enough to let in one app after the other, without the password.
#[tokio::test]
async fn an_account_knows_only_the_devices_that_were_used_last() {
    let server = server().await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, _) = with_password(&server, EMAIL_B, NAME_B).await;
    let first = DesktopApp::new(&server);
    assert_eq!(first.log_in(EMAIL, PASSWORD).await.0, OK);
    for n in 0..25 {
        let app = DesktopApp::new(&server);
        assert_eq!(app.log_in_through(&browser).await.0, OK);
        if n == 10 {
            assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
        }
    }
    let marks = "select count(*) from known_browsers group by account_id order by count(*) desc";
    assert_eq!(server.count(&format!("{marks} limit 1")).await, 20);
    assert_eq!(server.count(&format!("{marks} offset 1")).await, 1);

    for _ in 0..5 {
        let answer = Browser::new(&server).log_in(EMAIL, WRONG).await;
        assert_eq!(code(&answer), LOGIN_FAILED);
    }
    assert_eq!(code(&first.log_in(EMAIL, PASSWORD).await), WAIT);
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
}

#[tokio::test]
async fn getting_into_one_account_does_not_help_to_guess_another() {
    let server = server().await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, link) = with_link(&server, EMAIL_B, NAME_B).await;
    assert_eq!(browser.use_link(&link, OTHER).await.0, OK);
    // This browser is known to both now.
    for _ in 0..5 {
        assert_eq!(browser.log_in("sanka.b@example.com", OTHER).await.0, OK);
        assert_eq!(code(&browser.log_in(EMAIL, WRONG).await), LOGIN_FAILED);
    }
    assert_eq!(code(&browser.log_in(EMAIL, PASSWORD).await), WAIT);
}

#[tokio::test]
async fn strangers_cannot_keep_a_host_out() {
    let patience = Duration::from_millis(300);
    let server = server_with(|config| config.timing.password_patience = patience).await;
    let (_, known) = with_password(&server, EMAIL, NAME).await;
    known.call(Method::POST, "/api/logout", None).await;
    // They take the place in which their passwords are hashed.
    let place = server.app.passwords.place(Place::Stranger);
    let taken = place.acquire_owned().await.unwrap();
    let stranger = Browser::new(&server);
    let before = server.app.passwords.hashes();
    for _ in 0..6 {
        assert_eq!(code(&stranger.log_in(EMAIL, PASSWORD).await), WAIT);
    }
    assert_eq!(server.app.passwords.hashes(), before);
    assert_eq!(known.log_in(EMAIL, PASSWORD).await.0, OK);
    drop(taken);
    // Whoever did not get the place was not counted.
    assert_eq!(stranger.log_in(EMAIL, PASSWORD).await.0, OK);

    // And without a break.
    let guess = async || {
        loop {
            Browser::new(&server).log_in(EMAIL, WRONG).await;
        }
    };
    let come_and_go = async || {
        for _ in 0..5 {
            assert_eq!(known.log_in(EMAIL, PASSWORD).await.0, OK);
            known.call(Method::POST, "/api/logout", None).await;
        }
    };
    tokio::select! {
        () = come_and_go() => {}
        () = guess() => {}
    }

    // With a link nobody waits for the strangers' place either.
    let id = server.store.accounts().await.unwrap().remove(0).id;
    let link = server.store.make_password_link(&id).await.unwrap().unwrap();
    let place = server.app.passwords.place(Place::Stranger);
    let _taken = place.acquire_owned().await.unwrap();
    assert_eq!(known.use_link(&link, OTHER).await.0, OK);
    assert_eq!(known.log_in(EMAIL, OTHER).await.0, OK);
    // Their own place is taken too: nobody waits for ever.
    let place = server.app.passwords.place(Place::Known);
    let _taken = place.acquire_owned().await.unwrap();
    assert_eq!(code(&known.log_in(EMAIL, OTHER).await), WAIT);
}

/// Right passwords are not counted, so this one can go on for ever.
#[tokio::test]
async fn whoever_logs_in_without_a_break_keeps_nobody_out() {
    let patience = Duration::from_millis(300);
    let server = server_with(|config| config.timing.password_patience = patience).await;
    let (_, busy) = with_password(&server, EMAIL, NAME).await;
    let (_, known) = with_password(&server, EMAIL_B, NAME_B).await;
    // Far more than can be hashed in the same time.
    let many = async {
        let mut waiting = FuturesUnordered::new();
        let mut next = tokio::time::interval(Duration::from_millis(2));
        loop {
            tokio::select! {
                _ = next.tick() => {
                    let browser = busy.copy();
                    waiting.push(async move { browser.log_in(EMAIL, PASSWORD).await });
                }
                Some(answer) = waiting.next() => {
                    assert!([(200, ""), WAIT].contains(&code(&answer)), "{answer:?}");
                }
            }
        }
    };
    let other = async {
        for n in 0..5 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let answer = known.log_in(EMAIL_B, PASSWORD).await;
            assert_eq!(answer.0, OK, "{n}: {}", answer.1);
        }
    };
    tokio::select! {
        () = other => {}
        () = many => {}
    }
}

#[tokio::test]
async fn logging_in_again_in_the_same_browser_keeps_the_call() {
    let server = server().await;
    let room = server.room().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, _) = with_password(&server, EMAIL_B, NAME_B).await;
    invite_as_co_host(&server, &room, &id).await;
    let joined = browser.come_in(&room.invite).await;
    let stop = async |browser: &Browser<'_>| {
        let path = room.path("recording");
        browser
            .call_as(&joined, Method::DELETE, &path, None)
            .await
            .0
    };

    let before = browser.copy();
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
    assert_ne!(browser.cookie("login"), before.cookie("login"));
    assert!(!before.is_in().await, "the old one is worth nothing");
    assert_eq!(stop(&browser).await, OK);
    // The same with a link, which is for another account here.
    let (account, link) = with_link(&server, "sanka.c@example.com", "参加者C").await;
    invite_as_co_host(&server, &room, &account).await;
    let before = browser.copy();
    assert_eq!(browser.use_link(&link, OTHER).await.0, OK);
    assert!(!before.is_in().await);
    assert_eq!(stop(&browser).await, OK);
    server.some_rounds().await;
    assert_eq!(server.media.shown(&joined), Some(Role::CoHost));
    assert!(server.media.labelled.lock().unwrap().is_empty());

    // Whoever has no place in the meeting is a guest from then on.
    assert_eq!(browser.log_in(EMAIL_B, PASSWORD).await.0, OK);
    server.until_shown(&joined, Role::Guest).await;
    assert_eq!(stop(&browser).await, StatusCode::FORBIDDEN);
    assert!(server.media.is_there(&joined));
}

#[tokio::test]
async fn logging_in_again_keeps_the_request_to_come_in() {
    let server = server().await;
    let room = server.room().await;
    server.set_guest_entry(&room, "ask").await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, link) = with_link(&server, EMAIL_B, NAME_B).await;
    let path = format!("/api/invites/{}/requests", room.invite.0);
    let name = Some(json!({"display_name": "Someone"}));
    assert_eq!(browser.call(Method::POST, &path, name).await.0, OK);
    // As the host sees it before the page has asked again how it stands.
    let shown = async || -> Vec<Option<String>> {
        let path = room.path("requests");
        let list: EntryRequestList = server.ask(Method::GET, &path, &room.host, None).await;
        let names = list.requests.into_iter().map(|entry| entry.account_name);
        names.collect()
    };
    assert_eq!(shown().await, [Some(NAME.to_owned())]);
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
    assert_eq!(shown().await, [Some(NAME.to_owned())]);
    assert_eq!(browser.use_link(&link, OTHER).await.0, OK);
    assert_eq!(shown().await, [Some(NAME_B.to_owned())]);
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
    assert_eq!(shown().await, [Some(NAME.to_owned())]);
    browser.call(Method::POST, "/api/logout", None).await;
    assert_eq!(shown().await, [None]);

    // In the app too, by both ways.
    server.sql("delete from entry_requests").await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let name = Some(json!({"display_name": "Someone"}));
    assert_eq!(app.call(Method::POST, &path, name).await.0, OK);
    assert_eq!(shown().await, [Some(NAME.to_owned())]);
    assert_eq!(app.log_in(EMAIL_B, OTHER).await.0, OK);
    assert_eq!(shown().await, [Some(NAME_B.to_owned())]);
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
    assert_eq!(app.log_in_through(&browser).await.0, OK);
    assert_eq!(shown().await, [Some(NAME.to_owned())]);
    assert_eq!(app.change_password(PASSWORD, OTHER).await.0, OK);
    assert_eq!(shown().await, [Some(NAME.to_owned())]);
}

#[tokio::test]
async fn logging_out_shows_in_the_call() {
    let server = server().await;
    let room = server.room().await;
    let logout = "/api/logout";
    let answer = server
        .call(Method::POST, logout, room.host.login(), None)
        .await;
    assert_eq!(answer.0, NO_CONTENT);
    server.until_shown(&room.host, Role::Guest).await;
    let (status, value) = server.rejoin(room.host.session(), &room.id).await;
    assert_eq!((status, &value["role"]), (OK, &json!("guest")));

    // The same when it is ended on another device.
    let co_host = room.co_host.somebody();
    let device = server.log_in(co_host.id()).await;
    let all = "/api/account/logins";
    let answer = server.call(Method::DELETE, all, &device, None).await;
    assert_eq!(answer.0, NO_CONTENT);
    server.until_shown(&room.co_host, Role::Guest).await;
    assert_eq!(
        server.put(&room.co_host, "audio").await.0,
        StatusCode::FORBIDDEN
    );

    // And when only this one is ended there.
    let device = server.log_in(room.invited.somebody().id()).await;
    let list: LoginList = server.ask(Method::GET, all, &device, None).await;
    let other = list.logins.iter().find(|login| !login.current).unwrap();
    let path = format!("{all}/{}", other.id);
    let answer = server.call(Method::DELETE, &path, &device, None).await;
    assert_eq!(answer.0, NO_CONTENT);
    server.until_shown(&room.invited, Role::Guest).await;
    assert!(server.media.is_there(&room.invited));
}

#[tokio::test]
async fn a_login_that_is_under_way_does_not_survive_what_ends_all_of_them() {
    let server = server().await;
    let store = &server.store;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let device = device();
    let verified = store.password_check(EMAIL, None).await.unwrap().unwrap();
    let verified = verified.password_hash.unwrap();
    let log_in = async || store.log_in(&id, &verified, &device, HOUR).await.unwrap();
    assert!(log_in().await.is_some());

    // Stopped.
    let admin = administrator(&server).await;
    let set = async |disabled: bool| {
        let updated = store.update_account(&admin.login, &id, Some(disabled), None);
        updated.await.unwrap().unwrap();
    };
    set(true).await;
    assert!(log_in().await.is_none());
    set(false).await;
    assert!(log_in().await.is_none(), "the password from before is gone");
    let left = format!("select count(*) from logins where account_id = '{id}'");
    assert_eq!(server.count(&left).await, 0, "from before it was stopped");
    let same_password = "update accounts set password_hash = $2 where id = $1";
    let same_password = sqlx::query(same_password).bind(&id.0).bind(&verified);
    same_password.execute(&server.pool).await.unwrap();
    // The password was changed.
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
    assert_eq!(browser.change_password(PASSWORD, OTHER).await.0, OK);
    assert!(log_in().await.is_none());
    // A change of the password that has checked the old one.
    let login = LoginToken(browser.cookie("login").unwrap());
    let changed = store.change_password(&login, &verified, "new", &device, HOUR);
    assert_eq!(
        changed.await.unwrap().unwrap_err(),
        PasswordRefusal::OutOfDate
    );

    // The app, whose login was approved in a browser that is logged out before the app comes for it.
    let approved = async || store.log_in_app(&login, &device, HOUR).await.unwrap();
    assert!(approved().await.is_some());
    let other = server.log_in(&id).await;
    store.end_other_logins(&id, &other.login).await.unwrap();
    assert!(approved().await.is_none());
    // Or while it comes.
    let entered = server.overtake(
        ("accounts", &id.0),
        "delete from logins",
        store.log_in_app(&other.login, &device, HOUR),
    );
    assert!(entered.await.unwrap().is_none());
    let changed = store.change_password(&login, &verified, "new", &device, HOUR);
    assert_eq!(
        changed.await.unwrap().unwrap_err(),
        PasswordRefusal::LoginEnded
    );
}

/// Each of them waits for the account while somebody else changes it, so it has to look again.
#[tokio::test]
async fn what_changes_an_account_counts_for_those_who_wait_for_it() {
    let server = server().await;
    let store = &server.store;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let device = device();
    let verified = store.password_check(EMAIL, None).await.unwrap().unwrap();
    let verified = verified.password_hash.unwrap();
    let login = LoginToken(browser.cookie("login").unwrap());
    let row = ("accounts", &*id.0);
    let stopped = "update accounts set disabled = true";
    let resumed = "update accounts set disabled = false";
    let other_password = "update accounts set password_hash = 'another'";
    let no_password = "update accounts set password_hash = null";
    let same_password = format!("update accounts set password_hash = '{verified}'");

    for change in [stopped, other_password, no_password] {
        let log_in = store.log_in(&id, &verified, &device, HOUR);
        let entered = server.overtake(row, change, log_in).await.unwrap();
        assert!(entered.is_none(), "{change}");
        server.sql(resumed).await;
        server.sql(&same_password).await;
    }
    for (change, expected) in [
        (other_password, PasswordRefusal::OutOfDate),
        ("delete from logins", PasswordRefusal::LoginEnded),
    ] {
        let changed = store.change_password(&login, &verified, "new", &device, HOUR);
        let changed = server.overtake(row, change, changed).await.unwrap();
        assert_eq!(changed.unwrap_err(), expected);
        server.sql(&same_password).await;
    }

    let link = store.make_password_link(&id);
    let link = server.overtake(row, stopped, link).await.unwrap();
    assert_eq!(link.unwrap_err(), AccountRefusal::Stopped);
    server.sql(resumed).await;

    let link = store.make_password_link(&id).await.unwrap().unwrap();
    for change in [stopped, "delete from password_links"] {
        let used = store.use_password_link(&link, "new", &device, HOUR);
        let entered = server.overtake(row, change, used).await.unwrap();
        assert!(entered.is_none(), "{change}");
        server.sql(resumed).await;
    }
    assert_eq!(server.count("select count(*) from logins").await, 0);
}

/// Both at the same moment, many times: whatever comes first, no login is left that began before.
#[tokio::test]
async fn ending_all_logins_and_logging_in_at_the_same_moment() {
    let server = server().await;
    let admin = administrator(&server).await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let mut passwords = [PASSWORD, OTHER];
    let left = format!("select count(*) from logins where account_id = '{id}'");
    let account = format!("/api/accounts/{id}");
    let after = async |n: u64| tokio::time::sleep(Duration::from_millis(5 * (n % 10))).await;
    for n in 0..20 {
        // The hash of the old password was compared just before it was changed.
        let known = browser.copy();
        let (changed, _, _) = tokio::join!(
            browser.change_password(passwords[0], passwords[1]),
            async {
                after(n).await;
                known.log_in(EMAIL, passwords[0]).await
            },
            async {
                after(n + 5).await;
                app.log_in(EMAIL, passwords[0]).await
            }
        );
        if changed.0 == OK {
            passwords.reverse();
            assert_eq!(server.count(&left).await, 1, "round {n}");
        } else {
            // The other one came first, and has taken the place of the login that asks.
            assert_eq!(code(&changed), LOGIN_REQUIRED, "round {n}");
        }
        assert_eq!(browser.log_in(EMAIL, passwords[0]).await.0, OK);

        // Stopped while somebody logs in, while the app fetches its login and while a link is made.
        let fetch = json!({"code": browser.approve_app().await, "verifier": "abc"});
        let hash = "select password_hash from accounts where id = $1";
        let hash = sqlx::query_scalar(hash).bind(&id.0);
        let hash: String = hash.fetch_one(&server.pool).await.unwrap();
        let set = async |disabled: bool| {
            let body = json!({ "disabled": disabled });
            let _: ManagedAccount = server.ask(Method::PUT, &account, &admin, Some(body)).await;
        };
        let known = browser.copy();
        let answers = tokio::join!(
            async {
                after(n / 2).await;
                set(true).await;
            },
            known.log_in(EMAIL, passwords[0]),
            server.call(Method::POST, APP_TOKEN, (), Some(fetch)),
            server.store.make_password_link(&id),
            app.log_in(EMAIL, passwords[0]),
        );
        for (status, value) in [&answers.1, &answers.2, &answers.4] {
            assert!(!status.is_server_error(), "{value}");
        }
        assert!(answers.3.is_ok(), "round {n}");
        set(false).await;
        assert_eq!(server.count(&left).await, 0, "round {n}");
        let links = format!("select count(*) from password_links where account_id = '{id}'");
        assert_eq!(server.count(&links).await, 0, "round {n}");
        // The link has taken the password away if it came first.
        let back = format!("update accounts set password_hash = '{hash}' where id = '{id}'");
        server.sql(&back).await;
        assert_eq!(browser.log_in(EMAIL, passwords[0]).await.0, OK);
        assert_eq!(app.log_in(EMAIL, passwords[0]).await.0, OK);
    }
}

/// The same for everything else that ends all logins but one.
#[tokio::test]
async fn ending_all_other_logins_and_logging_in_at_the_same_moment() {
    let server = server().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let mut passwords = [PASSWORD, OTHER];
    let left = format!("select count(*) from logins where account_id = '{id}'");
    let after = async |n: u64| tokio::time::sleep(Duration::from_millis(5 * (n % 10))).await;
    let approved_in = async |browser: &Browser<'_>| json!({"code": browser.approve_app().await, "verifier": "abc"});
    let fetch = async |code: Value| {
        let answer = server.call(Method::POST, APP_TOKEN, (), Some(code)).await;
        assert!(
            [(200, ""), NOT_FOUND].contains(&self::code(&answer)),
            "{answer:?}"
        );
        answer.0 == OK
    };
    let mut fetched = [0, 0];
    for n in 0..20 {
        // Somebody logs in while a link takes the password away.
        let somebody = Browser::new(&server);
        let make = async {
            after(n).await;
            server.store.make_password_link(&id).await
        };
        let (link, answer) = tokio::join!(make, somebody.log_in(EMAIL, passwords[0]));
        assert!(
            [(200, ""), LOGIN_FAILED].contains(&self::code(&answer)),
            "{answer:?}"
        );
        assert_eq!(server.count(&left).await, 0, "round {n}");
        let link = link.unwrap().unwrap();
        let used = browser.use_link(&link, passwords[1]).await;
        assert_eq!(used.0, OK, "{}", used.1);
        assert_eq!(server.count(&left).await, 1, "round {n}");
        assert!(
            browser.is_in().await && !somebody.is_in().await,
            "round {n}"
        );
        passwords.reverse();

        // The app comes for its login while the password changes.
        let code = approved_in(&browser).await;
        let (changed, came) =
            tokio::join!(browser.change_password(passwords[0], passwords[1]), async {
                after(n).await;
                fetch(code).await
            });
        assert_eq!(changed.0, OK, "{}", changed.1);
        assert_eq!(server.count(&left).await, 1, "round {n}");
        fetched[usize::from(came)] += 1;
        passwords.reverse();

        // And while another browser ends all logins but its own.
        let elsewhere = Browser::new(&server);
        assert_eq!(elsewhere.log_in(EMAIL, passwords[0]).await.0, OK);
        let code = approved_in(&browser).await;
        let end = elsewhere.call(Method::DELETE, "/api/account/logins", None);
        let (came, ended) = at_the_same_moment(2 * n, fetch(code), end).await;
        assert_eq!(ended.0, NO_CONTENT);
        assert_eq!(server.count(&left).await, 1, "round {n}");
        assert!(elsewhere.is_in().await, "round {n}");
        fetched[usize::from(came)] += 1;
        assert_eq!(browser.log_in(EMAIL, passwords[0]).await.0, OK);
    }
    assert!(fetched.iter().all(|count| *count > 0), "{fetched:?}");
}

#[tokio::test]
async fn joining_and_logging_out_at_the_same_moment() {
    let server = server().await;
    let room = server.room().await;
    server.set_guest_entry(&room, "ask").await;
    let id = room.invited.somebody().id().clone();
    let ask = format!("/api/invites/{}/requests", room.invite.0);
    for n in 0..40 {
        let login = server.log_in(&id).await;
        let stranger = server.account().await;
        let name = Some(json!({"display_name": "Someone"}));
        let answers = tokio::join!(
            server.try_to_join(&room.invite, &login, None),
            server.rejoin(
                Caller {
                    login: Some(login.login.clone()),
                    ..room.invited.session()
                },
                &room.id
            ),
            async {
                tokio::time::sleep(Duration::from_micros(200 * (n % 20))).await;
                server.call(Method::POST, "/api/logout", &login, None).await
            },
            server.call(Method::POST, &ask, &stranger, name),
            server.call(Method::POST, "/api/logout", &stranger, None),
        );
        let answers = [&answers.0, &answers.1, &answers.2, &answers.3, &answers.4];
        for (status, value) in answers {
            assert!(!status.is_server_error(), "{status} {value}");
        }
        let (status, value) = answers[0];
        let is_fine = *status == OK || value["code"] == "must_ask";
        assert!(is_fine, "{status} {value}");
        // The other device of the same account is not touched.
        assert_eq!(
            server.rejoin(&room.invited, &room.id).await.1["role"],
            "invited"
        );
        // Ending the requests keeps the places free.
        server.sql("delete from entry_requests").await;
    }
}

#[tokio::test]
async fn the_desktop_app_gets_a_login_of_its_own() {
    let server = server().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let address: WebAddress = server.ask(Method::GET, "/api/web-address", (), None).await;
    assert_eq!(address.origin, "http://web.test");

    let approve = async || browser.approve_app().await.as_str().unwrap().to_owned();
    let fetch = async |code: &str, verifier: &str| {
        let body = json!({"code": code, "verifier": verifier});
        server.call(Method::POST, APP_TOKEN, (), Some(body)).await
    };
    let code_of_app = approve().await;
    let (status, value) = fetch(&code_of_app, "abc").await;
    assert_eq!(status, OK, "{value}");
    let app: AppLoginResponse = serde_json::from_value(value).unwrap();
    assert_eq!(app.account.id, id);
    let login = Caller::login(&app.login_token.0);
    let list: LoginList = (server.ask(Method::GET, "/api/account/logins", &login, None)).await;
    assert!(list.logins.iter().any(|login| login.current
        && login.kind == LoginKind::App
        && login.label == "clowdermeet アプリ"));
    assert_eq!(
        code(&fetch(&code_of_app, "abc").await),
        NOT_FOUND,
        "it was used"
    );

    let wrong = approve().await;
    assert_eq!(code(&fetch(&wrong, "abd").await), NOT_FOUND);
    assert_eq!(
        code(&fetch(&wrong, "abc").await),
        NOT_FOUND,
        "it is used up"
    );
    assert_eq!(code(&fetch("made up", "abc").await), NOT_FOUND);

    let upper = CHALLENGE.to_uppercase();
    for challenge in ["", "abc", &upper, &CHALLENGE[1..]] {
        let body = json!({ "challenge": challenge });
        let answer = browser
            .call(Method::POST, "/api/app-logins", Some(body))
            .await;
        assert_eq!(code(&answer), INVALID, "{challenge}");
    }

    // Fetched with the cookie of a browser, it takes nothing away from that browser.
    let body = json!({"code": approve().await, "verifier": "abc"});
    let answer = browser.call(Method::POST, APP_TOKEN, Some(body)).await;
    assert_eq!(answer.0, OK, "{}", answer.1);
    assert!(browser.is_in().await);

    // The app's login lives on without the browser's, but one that it has not fetched yet does not come.
    let late = approve().await;
    browser.call(Method::POST, "/api/logout", None).await;
    assert_eq!(code(&fetch(&late, "abc").await), NOT_FOUND);
    let answer = server.call(Method::GET, "/api/account", &login, None).await;
    assert_eq!(answer.0, OK);
}

#[tokio::test]
async fn the_desktop_app_logs_in_with_a_password() {
    let server = server().await;
    let (id, _) = with_password(&server, EMAIL, NAME).await;
    server.sql("update accounts set is_admin = true").await;
    let app = DesktopApp::new(&server);
    let (status, value) = app.log_in(" Sanka.A@Example.COM ", PASSWORD).await;
    assert_eq!(status, OK, "{value}");
    let account = json!({
        "id": id, "email": EMAIL, "display_name": NAME, "is_admin": true, "email_proven": false,
    });
    assert_eq!(value["account"], account);
    for secret in ["login_token", "mark"] {
        assert_eq!(value[secret].as_str().unwrap().len(), 64, "{secret}");
    }
    let list: LoginList = (server.ask(Method::GET, "/api/account/logins", app.login(), None)).await;
    let own = list.logins.iter().find(|login| login.current).unwrap();
    assert_eq!(
        (own.kind, &*own.label),
        (LoginKind::App, "clowdermeet アプリ")
    );

    // It has all rights of the account, those of an administrator included.
    let other = server.account().await;
    let other = format!("/api/accounts/{}", other.id());
    for (method, path, body) in [
        (Method::GET, "/api/account", None),
        (
            Method::PUT,
            "/api/account",
            Some(json!({ "display_name": NAME })),
        ),
        (Method::GET, "/api/people", None),
        (Method::GET, "/api/rooms", None),
        (Method::GET, "/api/accounts", None),
        (Method::PUT, &other, Some(json!({"disabled": true}))),
        (Method::DELETE, "/api/account/logins", None),
    ] {
        let answer = app.call(method.clone(), path, body).await;
        assert!(
            answer.0.is_success(),
            "{method} {path}: {} {}",
            answer.0,
            answer.1
        );
    }

    let copy = app.copy();
    app.log_out().await;
    assert!(!copy.is_in().await);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
}

#[tokio::test]
async fn wrong_passwords_count_together_wherever_they_are_typed() {
    let server = server().await;
    with_password(&server, EMAIL, NAME).await;
    let (app, browser) = (DesktopApp::new(&server), Browser::new(&server));
    for _ in 0..2 {
        assert_eq!(code(&app.log_in(EMAIL, WRONG).await), LOGIN_FAILED);
        assert_eq!(code(&browser.log_in(EMAIL, WRONG).await), LOGIN_FAILED);
    }
    assert_eq!(code(&app.log_in(EMAIL, WRONG).await), LOGIN_FAILED);
    let before = server.app.passwords.hashes();
    for password in [PASSWORD, WRONG] {
        let answers = [
            app.log_in(EMAIL, password).await,
            browser.log_in(EMAIL, password).await,
        ];
        assert_eq!(code(&answers[0]), WAIT);
        assert_eq!(answers[0], answers[1]);
    }
    assert_eq!(server.app.passwords.hashes(), before);
}

#[tokio::test]
async fn strangers_cannot_keep_the_app_out() {
    let server = server().await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, _) = with_password(&server, EMAIL_B, NAME_B).await;
    let (app, elsewhere) = (DesktopApp::new(&server), DesktopApp::new(&server));
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    app.log_out().await;
    assert_eq!(elsewhere.log_in(EMAIL_B, PASSWORD).await.0, OK);
    let made_up = DesktopApp::new(&server);
    made_up
        .mark
        .replace(Some(DeviceMark("0123456789abcdef".repeat(4))));
    let new = DesktopApp::new(&server);

    for _ in 0..5 {
        let answer = Browser::new(&server).log_in(EMAIL, WRONG).await;
        assert_eq!(code(&answer), LOGIN_FAILED);
    }
    // Without a mark that this account knows, everybody is a stranger.
    for stranger in [&new, &made_up, &elsewhere] {
        assert_eq!(code(&stranger.log_in(EMAIL, PASSWORD).await), WAIT);
    }
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    // Changing the password asks for the present one, which is counted in the same way.
    let unmarked = app.copy();
    unmarked.mark.replace(None);
    let answer = unmarked.change_password(PASSWORD, OTHER).await;
    assert_eq!(code(&answer), WAIT);
    // The way through a browser that the account knows brings a mark along.
    assert_eq!(new.log_in_through(&browser).await.0, OK);
    new.log_out().await;
    assert_eq!(new.log_in(EMAIL, PASSWORD).await.0, OK);

    // Also if they never stop.
    let guess = async || {
        loop {
            DesktopApp::new(&server).log_in(EMAIL, WRONG).await;
        }
    };
    let come_and_go = async || {
        for _ in 0..5 {
            app.log_out().await;
            assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
        }
    };
    tokio::select! {
        () = come_and_go() => {}
        () = guess() => {}
    }

    // Whoever guesses in an app that the account knows waits as well, and nobody else does because of that.
    for _ in 0..5 {
        assert_eq!(code(&app.log_in(EMAIL, WRONG).await), LOGIN_FAILED);
    }
    assert_eq!(code(&app.log_in(EMAIL, PASSWORD).await), WAIT);
    assert_eq!(new.log_in(EMAIL, PASSWORD).await.0, OK);
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
}

#[tokio::test]
async fn the_app_keeps_the_mark_that_the_server_knows() {
    let server = server().await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, _) = with_password(&server, EMAIL_B, NAME_B).await;
    let app = DesktopApp::new(&server);
    let mark = || app.mark.borrow().clone().unwrap();
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let first = mark();
    app.log_out().await;
    assert_eq!(app.log_in(EMAIL_B, PASSWORD).await.0, OK);
    assert_eq!(mark(), first);
    assert_eq!(app.change_password(PASSWORD, OTHER).await.0, OK);
    assert_eq!(mark(), first);
    assert_eq!(app.log_in_through(&browser).await.0, OK);
    assert_eq!(mark(), first);

    // One that nobody has given out is replaced, by each of the three.
    let made_up = || DeviceMark("0123456789abcdef".repeat(4));
    app.mark.replace(Some(made_up()));
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    assert!(![first.clone(), made_up()].contains(&mark()));
    app.mark.replace(Some(made_up()));
    assert_eq!(app.log_in_through(&browser).await.0, OK);
    assert_ne!(mark(), made_up());
    app.mark.replace(Some(made_up()));
    assert_eq!(app.change_password(PASSWORD, OTHER).await.0, OK);
    assert_ne!(mark(), made_up());
}

#[tokio::test]
async fn logging_in_again_in_the_app_keeps_the_call() {
    let server = server().await;
    let room = server.room().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let (_, _) = with_password(&server, EMAIL_B, NAME_B).await;
    invite_as_co_host(&server, &room, &id).await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let joined = server.join(&room.invite, app.login()).await;
    server.media.connect(&joined);
    assert_eq!(joined.role, Role::CoHost);
    let is_kept = async |old: DesktopApp<'_>| {
        assert!(!old.is_in().await, "the old one is worth nothing");
        assert!(app.is_in().await);
        server.some_rounds().await;
        assert_eq!(server.media.shown(&joined), Some(Role::CoHost));
        assert!(server.media.labelled.lock().unwrap().is_empty());
    };

    let old = app.copy();
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    is_kept(old).await;
    let old = app.copy();
    assert_eq!(app.log_in_through(&browser).await.0, OK);
    is_kept(old).await;
    assert!(browser.is_in().await);

    // As somebody else they get that person's role, in both ways.
    let old = app.copy();
    assert_eq!(app.log_in(EMAIL_B, PASSWORD).await.0, OK);
    assert!(!old.is_in().await);
    server.until_shown(&joined, Role::Guest).await;
    let old = app.copy();
    assert_eq!(app.log_in_through(&browser).await.0, OK);
    assert!(!old.is_in().await);
    server.until_shown(&joined, Role::CoHost).await;
    assert!(server.media.is_there(&joined));

    // One that does not work replaces nothing and is no obstacle.
    let old = app.copy();
    assert!(old.is_in().await);
    app.login.replace(Some(LoginToken("made up".into())));
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    assert!(old.is_in().await);
}

/// The app has sent its password, and then the network was gone. The server has given out a login that nobody holds.
#[tokio::test]
async fn a_login_that_never_arrived_goes_with_the_next_one() {
    let server = server().await;
    let room = server.room().await;
    let (id, _) = with_password(&server, EMAIL, NAME).await;
    let (_, _) = with_password(&server, EMAIL_B, NAME_B).await;
    invite_as_co_host(&server, &room, &id).await;
    let apps = format!("select count(*) from logins where account_id = '{id}' and kind = 'app'");
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let joined = server.join(&room.invite, app.login()).await;
    server.media.connect(&joined);
    assert_eq!(joined.role, Role::CoHost);
    let lose_an_answer = async || {
        assert_eq!(app.copy().log_in(EMAIL, PASSWORD).await.0, OK);
        assert!(!app.is_in().await);
        assert_eq!(server.count(&apps).await, 1);
        server.some_rounds().await;
        assert_eq!(server.media.shown(&joined), Some(Role::CoHost));
    };

    // The same person again, with and without the login that has ended.
    for is_there in [true, false] {
        lose_an_answer().await;
        if !is_there {
            app.login.replace(None);
        }
        assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
        assert_eq!(server.count(&apps).await, 1);
        server.some_rounds().await;
        assert_eq!(server.media.shown(&joined), Some(Role::CoHost));
    }
    // Somebody else.
    lose_an_answer().await;
    assert_eq!(app.log_in(EMAIL_B, PASSWORD).await.0, OK);
    assert_eq!(server.count(&apps).await, 0);
    server.until_shown(&joined, Role::Guest).await;
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    server.until_shown(&joined, Role::CoHost).await;
    // And logging out takes the role away.
    lose_an_answer().await;
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    app.log_out().await;
    server.until_shown(&joined, Role::Guest).await;
    assert_eq!(server.count(&apps).await, 0);

    // Two at once with the same login.
    for _ in 0..5 {
        assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
        let (a, b) = (app.copy(), app.copy());
        let answers = tokio::join!(a.log_in(EMAIL, PASSWORD), b.log_in(EMAIL, PASSWORD));
        assert_eq!((answers.0.0, answers.1.0), (OK, OK));
        assert_eq!(server.count(&apps).await, 1);
        assert_ne!(a.is_in().await, b.is_in().await);
        let last = if a.is_in().await { a } else { b };
        app.login.replace(last.login.take());
    }
}

/// As when a new computer was set up as a copy of the old one, and both are used.
#[tokio::test]
async fn a_login_that_is_used_stays_beside_another_one_with_the_same_mark() {
    let server = server().await;
    let (_, _) = with_password(&server, EMAIL, NAME).await;
    let first = DesktopApp::new(&server);
    assert_eq!(first.log_in(EMAIL, PASSWORD).await.0, OK);
    let second = first.only_mark();
    for _ in 0..3 {
        for app in [&first, &second] {
            app.login.replace(None);
            assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
            assert!(app.is_in().await);
        }
        assert!(first.is_in().await && second.is_in().await);
    }
    // Coming into a call counts as well.
    let room = server.room().await;
    let third = first.only_mark();
    assert_eq!(third.log_in(EMAIL, PASSWORD).await.0, OK);
    server.join(&room.invite, third.login()).await;
    assert_eq!(second.only_mark().log_in(EMAIL, PASSWORD).await.0, OK);
    assert!(third.is_in().await);
}

#[tokio::test]
async fn changing_the_password_in_the_app() {
    let server = server().await;
    let room = server.room().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let (app, elsewhere) = (DesktopApp::new(&server), DesktopApp::new(&server));
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    assert_eq!(elsewhere.log_in(EMAIL, PASSWORD).await.0, OK);
    invite_as_co_host(&server, &room, &id).await;
    let joined = server.join(&room.invite, app.login()).await;
    server.media.connect(&joined);
    assert_eq!(joined.role, Role::CoHost);
    let link = link_from_before(&server, &id).await;

    let before = app.copy();
    for (current, new, expected) in [
        (WRONG, OTHER, LOGIN_FAILED),
        ("short", OTHER, LOGIN_FAILED),
        (PASSWORD, "passwordpassword", WEAK),
        (PASSWORD, "sanka.a-clowdermeet-1", WEAK),
        (PASSWORD, "short", INVALID),
    ] {
        let answer = app.change_password(current, new).await;
        assert_eq!(code(&answer), expected, "{current} {new}");
    }
    assert!(before.is_in().await && elsewhere.is_in().await && browser.is_in().await);

    let (status, value) = app.change_password(PASSWORD, OTHER).await;
    assert_eq!((status, &value["account"]["id"]), (OK, &json!(id)));
    assert!(app.is_in().await);
    assert!(!before.is_in().await && !elsewhere.is_in().await && !browser.is_in().await);
    assert_eq!(code(&browser.use_link(&link, PASSWORD).await), NOT_FOUND);
    assert_eq!(code(&browser.log_in(EMAIL, PASSWORD).await), LOGIN_FAILED);
    assert_eq!(browser.log_in(EMAIL, OTHER).await.0, OK);
    // The call goes on as before.
    server.some_rounds().await;
    assert_eq!(server.media.shown(&joined), Some(Role::CoHost));
    assert!(server.media.labelled.lock().unwrap().is_empty());
    let list: LoginList = (server.ask(Method::GET, "/api/account/logins", app.login(), None)).await;
    let own = list.logins.iter().find(|login| login.current).unwrap();
    assert_eq!(
        (own.kind, &*own.label),
        (LoginKind::App, "clowdermeet アプリ")
    );

    for _ in 0..5 {
        let answer = app.change_password(WRONG, PASSWORD).await;
        assert_eq!(code(&answer), LOGIN_FAILED);
    }
    assert_eq!(code(&app.change_password(OTHER, PASSWORD).await), WAIT);
}

/// What comes with the login cookie comes out of a page, and its scripts could read a login in the answer.
#[tokio::test]
async fn no_page_gets_a_login_that_its_scripts_can_read() {
    for (web_origin, prefix) in [("http://web.test", ""), ("https://web.test", "__Host-")] {
        let server = server_with(|config| config.web_origin = web_origin.into()).await;
        let (id, _) = with_password(&server, EMAIL, NAME).await;
        let of_app = server.log_in(&id).await.login.0;
        let of_browser = server.log_in(&id).await.login.0;
        server.in_browser(Caller::login(&of_browser)).await;
        let logins = "select count(*) from logins";
        let before = server.count(logins).await;
        let body = json!({
            "email": EMAIL, "password": PASSWORD, "current": PASSWORD, "new": OTHER, "mark": null,
        });
        let send = async |method: Method, headers: &[(&str, &str)]| {
            let mut request = server.request(method, APP_PASSWORD, ()).json(&body);
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            let answer = request.send().await.unwrap();
            assert!(!answer.headers().contains_key(header::SET_COOKIE));
            answer_of(answer).await
        };
        for login in [&*of_app, &of_browser, "made up"] {
            let cookie = format!("a=b; {prefix}clowdermeet-login={login}");
            for method in [Method::POST, Method::PUT] {
                for headers in [
                    &[("cookie", &*cookie)][..],
                    &[("cookie", &cookie), (LOGIN_HEADER, &of_app)],
                    &[("cookie", &cookie), (LOGIN_HEADER, &of_browser)],
                ] {
                    let answer = send(method.clone(), headers).await;
                    assert_eq!(code(&answer), LOGIN_REQUIRED, "{method} {headers:?}");
                }
            }
        }
        // And the password is changed only by the login of an app.
        for headers in [
            &[][..],
            &[(LOGIN_HEADER, &*of_browser)],
            &[(LOGIN_HEADER, "made up")],
        ] {
            let answer = send(Method::PUT, headers).await;
            assert_eq!(code(&answer), LOGIN_REQUIRED, "{headers:?}");
        }
        assert_eq!(server.count(logins).await, before);
        assert_eq!(send(Method::POST, &[]).await.0, OK);
        let answer = send(Method::PUT, &[(LOGIN_HEADER, &of_app)]).await;
        assert_eq!(answer.0, OK, "{}", answer.1);
    }
}

#[tokio::test]
async fn what_belongs_to_a_browser_is_not_for_the_login_of_an_app() {
    let server = server().await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let (of_app, of_browser) = (app.login(), browser.login());
    let cookie = |who: &Caller| {
        let login = who.login.as_ref().unwrap();
        format!("clowdermeet-login={}", login.0)
    };
    for (method, path, body) in [
        (
            Method::POST,
            "/api/app-logins",
            json!({ "challenge": CHALLENGE }),
        ),
        (
            Method::PUT,
            "/api/account/password",
            json!({"current": PASSWORD, "new": OTHER}),
        ),
    ] {
        let send = async |who: &Caller, beside: Option<&Caller>| {
            let mut request = server.request(method.clone(), path, who).json(&body);
            if let Some(beside) = beside {
                request = request.header(header::COOKIE, cookie(beside));
            }
            answer_of(request.send().await.unwrap()).await
        };
        for (what, who, beside) in [
            ("an app", of_app.clone(), None),
            ("an app, as the cookie", of_app.clone().by_cookie(), None),
            ("an app, in both ways", of_app.clone(), Some(&of_app)),
            ("an app beside a browser", of_app.clone(), Some(&of_browser)),
            ("a browser, in the header", of_browser.clone(), None),
            (
                "a browser, in both ways",
                of_browser.clone(),
                Some(&of_browser),
            ),
        ] {
            let answer = send(&who, beside).await;
            assert_eq!(
                code(&answer),
                LOGIN_REQUIRED,
                "{path} with the login of {what}"
            );
        }
        assert_eq!(
            send(&of_browser.clone().by_cookie(), None).await.0,
            OK,
            "{path}"
        );
    }
}

/// Whoever has stolen the login of an app has it for as long as that one lasts, and cannot make more of it.
#[tokio::test]
async fn the_login_of_an_app_makes_no_other_one() {
    let server = server().await;
    let admin = administrator(&server).await;
    let (id, login) = (admin.id(), &*admin.login.0);
    let logins = "select coalesce(string_agg(id, ' ' order by id), '') from logins";
    let logins = async || -> String {
        let logins = sqlx::query_scalar(logins);
        logins.fetch_one(&server.pool).await.unwrap()
    };
    let before = logins().await;
    // Everything that one of the routes reads, filled with what the thief has.
    let body = json!({
        "email": admin.account.email, "display_name": admin.account.display_name, "disabled": false,
        "password": login, "current": login, "new": OTHER, "mark": login, "challenge": CHALLENGE,
        "code": login, "verifier": "abc", "token": login, "request": login, "proof": login,
        "link": login, "current_password": login, "is_admin": true, "who": "link", "domains": [],
        "max_uses": 1, "co_host": false,
    });
    let cookie = format!("clowdermeet-login={login}");
    let bearer = format!("Bearer {login}");
    let ways = [
        &[(LOGIN_HEADER, login)][..],
        &[("cookie", &cookie)],
        &[(LOGIN_HEADER, login), ("cookie", &cookie)],
        &[("authorization", &bearer)],
    ];
    let mut asked = 0;
    for (method, path) in changing_routes() {
        if path == "/api/logout" {
            continue;
        }
        let path = path.replace("{account_id}", &id.0);
        for way in ways {
            let mut request = server.request(method.clone(), &path, ()).json(&body);
            for (name, value) in way {
                request = request.header(*name, *value);
            }
            let answer = request.send().await.unwrap();
            let what = format!("{method} {path} {way:?}");
            assert!(!answer.headers().contains_key(header::SET_COOKIE), "{what}");
            let (status, value) = answer_of(answer).await;
            let url = value["url"].as_str().unwrap_or_default();
            let gives_one = value.get("login_token").is_some()
                || value.get("code").is_some()
                || url.contains("/password#");
            assert!(!status.is_success() || !gives_one, "{what}: {value}");
            asked += 1;
        }
    }
    assert!(asked > 80, "{asked}");
    assert_eq!(logins().await, before);
    let links = format!("select count(*) from password_links where account_id = '{id}'");
    assert_eq!(server.count(&links).await, 0);
}

/// The same as for browsers: whatever changes while the app logs in or changes the password counts.
#[tokio::test]
async fn an_app_that_waits_for_its_login_looks_again() {
    let server = server().await;
    let (id, browser) = with_password(&server, EMAIL, NAME).await;
    let app = DesktopApp::new(&server);
    assert_eq!(app.log_in(EMAIL, PASSWORD).await.0, OK);
    let hash = "select password_hash from accounts where id = $1";
    let hash = sqlx::query_scalar(hash).bind(&id.0);
    let hash: String = hash.fetch_one(&server.pool).await.unwrap();
    let as_before = format!("update accounts set password_hash = '{hash}', disabled = false");
    let row = ("accounts", &*id.0);
    let stopped = "update accounts set disabled = true";
    let other_password = "update accounts set password_hash = 'another'";
    let no_password = "update accounts set password_hash = null";
    let no_login = "delete from logins";

    let new = app.only_mark();
    for change in [stopped, other_password, no_password] {
        let log_in = new.log_in(EMAIL, PASSWORD);
        let answer = server.overtake(row, change, log_in).await;
        assert_eq!(code(&answer), LOGIN_FAILED, "{change}");
        server.sql(&as_before).await;
    }
    for (change, expected) in [
        (other_password, LOGIN_FAILED),
        (stopped, LOGIN_REQUIRED),
        (no_login, LOGIN_REQUIRED),
    ] {
        let changed = app.change_password(PASSWORD, OTHER);
        let answer = server.overtake(row, change, changed).await;
        assert_eq!(code(&answer), expected, "{change}");
        server.sql(&as_before).await;
    }
    assert_eq!(browser.log_in(EMAIL, PASSWORD).await.0, OK);
    for (change, expected) in [(stopped, NOT_FOUND), (no_login, NOT_FOUND)] {
        let body = json!({"code": browser.approve_app().await, "verifier": "abc"});
        let fetch = new.enter(Method::POST, APP_TOKEN, body);
        let answer = server.overtake(row, change, fetch).await;
        assert_eq!(code(&answer), expected, "{change}");
        server.sql(&as_before).await;
    }
    assert_eq!(server.count("select count(*) from logins").await, 0);
}

/// Every route that changes something, from the list in the contract.
fn changing_routes() -> Vec<(Method, String)> {
    let contract = include_str!("../../protocol/src/lib.rs");
    let routes = contract.lines().filter_map(|line| {
        let (route, _) = line.strip_prefix("//! | `")?.split_once('`')?;
        let (method, path) = route.split_once(' ')?;
        let method: Method = method.parse().unwrap();
        (method != Method::GET).then(|| (method, format!("/api{path}")))
    });
    routes.collect()
}

#[tokio::test]
async fn foreign_pages_change_nothing() {
    let server = server().await;
    let room = server.room().await;
    let cookie = format!("clowdermeet-login={}", room.host.somebody().login.0);
    let send = async |method: &Method, path: &str, headers: &[(&str, &str)]| {
        let mut request = server.request(method.clone(), path, ());
        request = request.header(header::COOKIE, &cookie);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let answer = request.json(&json!({})).send().await.unwrap();
        answer_of(answer).await
    };
    let routes = changing_routes();
    assert!(routes.len() > 20, "{routes:?}");
    let foreign = [
        vec![
            ("sec-fetch-site", "cross-site"),
            ("origin", "https://example.com"),
        ],
        // Another program on the same computer.
        vec![
            ("sec-fetch-site", "same-site"),
            ("origin", "http://web.test:8080"),
        ],
        // A browser without the newer header.
        vec![("origin", "https://example.com")],
        vec![("origin", "null")],
    ];
    for (method, path) in &routes {
        for headers in &foreign {
            let answer = send(method, path, headers).await;
            assert_eq!(
                code(&answer),
                (403, "forbidden"),
                "{method} {path} {headers:?}"
            );
            assert_eq!(answer.1["message"], "not for other web pages");
        }
    }
    let host = server.base.trim_start_matches("http://");
    let own = format!("http://{host}");
    for headers in [
        vec![],
        vec![("sec-fetch-site", "same-origin")],
        vec![("origin", "http://web.test")],
        vec![
            ("sec-fetch-site", "same-site"),
            ("origin", "http://web.test"),
        ],
        vec![("origin", &*own)],
    ] {
        let answer = send(&Method::DELETE, &room.path("recording"), &headers).await;
        assert_eq!(answer.0, OK, "{headers:?}");
    }
    // Looking at something is no change.
    let answer = send(&Method::GET, "/api/account", &foreign[0]).await;
    assert_eq!(answer.0, OK);
}

#[tokio::test]
async fn the_web_origin_is_brought_into_the_form_of_the_browsers() {
    let origin = clowdermeet_server::web_origin("https://Web.Test:443/").unwrap();
    let server = server_with(|config| config.web_origin = origin).await;
    let logout = async |origin: &str| {
        let request = server.request(Method::POST, "/api/logout", ());
        let answer = request.header(header::ORIGIN, origin).send().await;
        answer.unwrap().status()
    };
    assert_eq!(logout("https://web.test").await, NO_CONTENT);
    assert_eq!(logout("https://web.test:8443").await, StatusCode::FORBIDDEN);
    let account = server.account().await;
    let meeting = server.create(&account, json!({})).await;
    assert!(meeting.url.starts_with("https://web.test/join/"));
}

#[tokio::test]
async fn the_database_has_no_secret() {
    let server = server().await;
    let room = server.room().await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    let app = DesktopApp::new(&server);
    let (_, entered) = app.log_in(EMAIL, PASSWORD).await;
    let entered: AppLoginResponse = serde_json::from_value(entered).unwrap();
    let (_, link) = with_link(&server, EMAIL_B, NAME_B).await;
    server.set_guest_entry(&room, "ask").await;
    let ask = format!("/api/invites/{}/requests", room.invite.0);
    let name = Some(json!({"display_name": "Someone"}));
    let asked: EntryRequestCreated = server.ask(Method::POST, &ask, (), name).await;

    // Somebody is registering with a link, and somebody has changed their address.
    let admin = administrator(&server).await;
    let one = Some(json!({"max_uses": 1}));
    let made = server.ask(Method::POST, "/api/registration-links", &admin, one);
    let made: RegistrationLinkCreated = made.await;
    let registering = RegistrationLinkToken::from_link(&made.url).unwrap();
    let mut proofs = Vec::new();
    for (email, path, who) in [
        (
            "sanka.c@example.com",
            "/api/registrations",
            Caller::default(),
        ),
        ("sanka.d@example.com", "/api/account/email", browser.login()),
        ("sanka.e@example.com", "/api/account/email", browser.login()),
    ] {
        let body = json!({"email": email, "link": registering, "current_password": PASSWORD});
        let started: ProofStarted = server.ask(Method::POST, path, who, Some(body)).await;
        proofs.push((started.proof, server.mail.code_for(email, 1).await));
        if email == "sanka.d@example.com" {
            let (proof, code) = &proofs[1];
            let body = Some(json!({"proof": proof, "code": code}));
            let changed = server.call(Method::PUT, path, browser.login(), body).await;
            assert_eq!(changed.0, OK, "{}", changed.1);
        }
    }

    let mut everything = String::new();
    let tables = "select string_agg(table_name, ' ') from information_schema.tables
        where table_schema = 'public' and table_type = 'BASE TABLE'";
    let tables: String = sqlx::query_scalar(tables)
        .fetch_one(&server.pool)
        .await
        .unwrap();
    for table in tables.split(' ') {
        let text = format!("select coalesce(string_agg(t::text, ''), '') from {table} t");
        let text = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(text));
        let text = text.fetch_one(&server.pool).await.unwrap();
        // Nobody records here, so there is nothing to write down either.
        let is_empty = [
            "recordings",
            "video_jobs",
            "transcripts",
            "transcript_speakers",
            "transcript_parcels",
            "transcript_lines",
            "summaries",
            "service_leftovers",
            "service_use",
            // Of the keys in here `service_settings.rs` looks for the plain ones.
            "service_settings",
        ]
        .contains(&table);
        assert_eq!(text.is_empty(), is_empty, "{table}");
        everything += &text;
    }
    for (what, secret) in [
        ("login", &room.host.somebody().login.0),
        ("login", &browser.cookie("login").unwrap()),
        ("browser", &browser.cookie("browser").unwrap()),
        ("login of the app", &entered.login_token.0),
        ("mark", &entered.mark.0),
        ("session", &room.guest.session_token.0),
        ("password link", &link.0),
        ("request", &asked.request.0),
        ("password", &PASSWORD.to_owned()),
        ("link for registering", &registering.0),
        ("proof", &proofs[0].0.0),
        ("code", &proofs[0].1.0),
        ("proof of an account", &proofs[2].0.0),
        ("code of an account", &proofs[2].1.0),
    ] {
        assert!(!everything.contains(secret), "{what}");
    }
    // Nobody who reads the database can find a code by trying all of them.
    let plain = "select count(*) from proofs where code_hash = sha256($1::bytea)";
    let plain = sqlx::query_scalar::<_, i64>(plain).bind(proofs[0].1.0.as_bytes());
    assert_eq!(plain.fetch_one(&server.pool).await.unwrap(), 0);
    // This one is there on purpose, because the host has to see it again. It makes nobody more than a guest.
    assert!(everything.contains(&room.invite.0));
}

#[tokio::test]
async fn without_the_database_nobody_gets_a_wrong_answer() {
    use support::database::{Relay, Way, new_database};
    let relay = Relay::to(&new_database().await).await;
    let server = start(|_| {}, relay.url.clone()).await;
    let (_, browser) = with_password(&server, EMAIL, NAME).await;
    relay.set(Way::Down);
    let answers = tokio::join!(
        browser.log_in(EMAIL, PASSWORD),
        browser.call(Method::GET, "/api/account", None),
        browser.call(Method::GET, "/api/rooms", None),
    );
    for (status, value) in [answers.0, answers.1, answers.2] {
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{value}");
    }
    assert_eq!(server.media.removed.lock().unwrap().len(), 0);
    relay.set(Way::Open);
    assert!(browser.is_in().await);
    assert_eq!(server.media.opened.load(SeqCst), 0);
}
