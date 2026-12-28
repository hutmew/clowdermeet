//! What the log says. Alone in its program, because whoever else writes to a log at the same time decides for
//! everybody whether a line is written at all.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

use clowdermeet_protocol::*;
use clowdermeet_server::mail::SendFailure;
use reqwest::{Method, StatusCode};
use serde_json::json;

mod support;
use support::devices::*;
use support::fakes::*;

/// One test after the other, for the same reason.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// When a stop has taken long, the log is all that is left to find out why.
#[tokio::test]
async fn the_log_says_how_long_each_part_of_a_stop_took() {
    let _alone = ALONE.lock().await;
    let log = tempfile::NamedTempFile::new().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Mutex::new(log.reopen().unwrap()))
        .finish();
    // For this thread, on which everything here runs.
    let _here = tracing::subscriber::set_default(subscriber);
    let server = server().await;
    let room = server.room().await;
    let steps = || -> Vec<(String, u64)> {
        let log = std::fs::read_to_string(log.path()).unwrap();
        let lines = log
            .lines()
            .filter_map(|line| line.split_once("stopping a recording: "));
        let step = |(_, line): (&str, &str)| {
            let (what, fields) = line.split_once(" id=").unwrap();
            let (_, after) = fields.split_once("after_ms=").unwrap();
            (what.to_owned(), after.parse().unwrap())
        };
        lines.map(step).collect()
    };

    server.record_video(&room).await;
    server.audio.stop_delay_ms.store(300, SeqCst);
    server.delete(&room.host).await;
    let video = steps();
    let names: Vec<&str> = video.iter().map(|(what, _)| &**what).collect();
    assert_eq!(
        names,
        [
            "the room was told",
            "the video was asked to end",
            "the video has ended",
            "the audio has ended",
            "the room was told how it went",
        ]
    );
    let after = |step: usize| video[step].1;
    assert!(after(3) >= 300 && after(3) - after(2) >= 200, "{video:?}");
    assert!(after(4) >= after(3), "{video:?}");

    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let audio = steps().split_off(video.len());
    let names: Vec<&str> = audio.iter().map(|(what, _)| &**what).collect();
    let expected = [
        "the room was told",
        "the audio has ended",
        "the room was told how it went",
    ];
    assert_eq!(names, expected);
}

/// Many people can read a log, and it is kept. Everything here goes through once as it should and once not.
#[tokio::test]
async fn no_address_and_no_secret_stands_in_the_log() {
    let _alone = ALONE.lock().await;
    let (log, _here) = everything_is_logged();
    let server = server_with(|config| {
        config.timing.mail.check_every = Duration::from_millis(50);
        config.timing.mail.again = [Duration::from_millis(50); 4];
    })
    .await;
    let admin = administrator(&server).await;
    let mut secrets = vec![
        admin.account.email.clone(),
        admin.login.0.clone(),
        PASSWORD.to_owned(),
        OTHER.to_owned(),
        WRONG.to_owned(),
    ];
    let ask = async |method: Method, path: &str, who: Caller, body| {
        server.call(method, path, who, Some(body)).await
    };

    // Registering, with a wrong code before the right one.
    let made = ask(
        Method::POST,
        "/api/registration-links",
        (&admin).into(),
        json!({"max_uses": 10}),
    );
    let made: RegistrationLinkCreated = serde_json::from_value(made.await.1).unwrap();
    let link = RegistrationLinkToken::from_link(&made.url).unwrap();
    let read = json!({ "link": link });
    ask(
        Method::POST,
        "/api/registration-links/read",
        Caller::default(),
        read,
    )
    .await;
    let app = DesktopApp::new(&server);
    let (first, second) = ("sanka.a@example.com", "sanka.b@example.com");
    let mut proofs = Vec::new();
    for (path, email) in [
        ("/api/registrations", first),
        ("/api/password-resets", first),
        ("/api/account/email", second),
    ] {
        let body = json!({"email": email, "link": link, "current_password": PASSWORD, "mark": *app.mark.borrow()});
        let who = match path {
            "/api/account/email" => app.login(),
            _ => Caller::default(),
        };
        let started = ask(Method::POST, path, who, body).await;
        assert_eq!(started.0, StatusCode::ACCEPTED, "{path}: {}", started.1);
        let started: ProofStarted = serde_json::from_value(started.1).unwrap();
        let mail = async || {
            let mails = server.mail.kept.lock().unwrap().clone();
            let mails = mails.iter().filter(|mail| mail.to == email);
            mails
                .filter_map(|mail| support::mail::code_in(&mail.text))
                .next_back()
        };
        server
            .until("the code", async || {
                mail().await.is_some_and(|code| !secrets.contains(&code))
            })
            .await;
        let code = mail().await.unwrap();
        secrets.extend([email.to_owned(), started.proof.0.clone(), code.clone()]);
        secrets.push(format!("{} {}", &code[..4], &code[4..]));
        for (typed, expected) in [("no code", 400), (&*code, 204)] {
            if path != "/api/account/email" {
                let body = json!({"proof": started.proof, "code": typed});
                let answer = ask(Method::POST, "/api/proofs/code", Caller::default(), body).await;
                assert_eq!(answer.0, expected, "{}", answer.1);
            }
        }
        proofs.push(started.proof.clone());
        let entered = match path {
            "/api/registrations" => {
                let body = json!({"proof": started.proof, "display_name": "参加者A", "password": PASSWORD});
                ask(
                    Method::POST,
                    "/api/app-logins/registration",
                    Caller::default(),
                    body,
                )
                .await
            }
            "/api/password-resets" => {
                let body = json!({"proof": started.proof, "password": PASSWORD});
                ask(
                    Method::POST,
                    "/api/app-logins/password-reset",
                    Caller::default(),
                    body,
                )
                .await
            }
            _ => {
                let body = json!({"proof": started.proof, "code": code});
                ask(Method::PUT, path, app.login(), body).await
            }
        };
        assert_eq!(entered.0, StatusCode::OK, "{path}: {}", entered.1);
        if path != "/api/account/email" {
            assert_eq!(app.log_in(email, PASSWORD).await.0, StatusCode::OK);
            secrets.push(app.login.borrow().as_ref().unwrap().0.clone());
            secrets.push(app.mark.borrow().as_ref().unwrap().0.clone());
        }
    }

    // What an administrator does, and letting in an app.
    let shown = ask(Method::GET, "/api/accounts", (&admin).into(), json!(null))
        .await
        .1;
    let somebody = shown["accounts"].as_array().unwrap().iter();
    let somebody = somebody.clone().find(|one| one["email"] == second).unwrap();
    let account = format!("/api/accounts/{}", somebody["id"].as_str().unwrap());
    let shown = ask(
        Method::GET,
        "/api/registration-links",
        (&admin).into(),
        json!(null),
    )
    .await
    .1;
    let made = format!(
        "/api/registration-links/{}",
        shown["links"][0]["id"].as_str().unwrap()
    );
    let settings = json!({"who": "domains", "domains": ["example.org"]});
    let role = json!({"is_admin": true, "current_password": WRONG});
    for (method, path, body, expected) in [
        (Method::PUT, &*account, role, 401),
        (Method::PUT, &*account, json!({"is_admin": false}), 200),
        (Method::GET, "/api/registering", json!(null), 200),
        (Method::PUT, "/api/registering", settings, 200),
        (Method::DELETE, &*made, json!(null), 204),
        (
            Method::PUT,
            "/api/account",
            json!({"display_name": "参加者B"}),
            200,
        ),
        (Method::DELETE, "/api/account/logins", json!(null), 204),
    ] {
        let answer = ask(method, path, (&admin).into(), body).await;
        assert_eq!(answer.0, expected, "{path}: {}", answer.1);
    }
    let browser = Browser::new(&server);
    browser.log_in(second, PASSWORD).await;
    let code = browser.approve_app().await;
    secrets.push(code.as_str().unwrap().to_owned());
    let body = json!({"code": code, "verifier": "abc"});
    let entered = ask(Method::POST, APP_TOKEN, Caller::default(), body).await;
    assert_eq!(entered.0, StatusCode::OK, "{}", entered.1);
    let entered: AppLoginResponse = serde_json::from_value(entered.1).unwrap();
    secrets.extend([
        entered.login_token.0,
        entered.mark.0,
        browser.cookie("login").unwrap(),
    ]);

    app.log_in(second, WRONG).await;
    app.change_password(PASSWORD, OTHER).await;
    let password_link = server
        .store
        .make_password_link(admin.id())
        .await
        .unwrap()
        .unwrap();
    Browser::new(&server).use_link(&password_link, OTHER).await;
    let set = clowdermeet_server::set_address(&server.store, second, "sanka.c@example.com", true);
    set.await.unwrap();
    secrets.extend([
        link.0.clone(),
        password_link.0,
        "sanka.c@example.com".to_owned(),
    ]);

    // The mail server refuses them, and says the address when it does. Then the mail server is gone.
    let waiting = [
        "sanka.d@example.com",
        "sanka.e@example.com",
        "sanka.f@example.com",
    ];
    for (n, failure) in [
        SendFailure::Refused("550 <sanka.d@example.com> is nobody here".into()),
        SendFailure::Later("451 not now, sanka.e@example.com".into()),
        SendFailure::Server("no connection for SANKA.F@example.com".into()),
    ]
    .into_iter()
    .enumerate()
    {
        *server.mail.fails.lock().unwrap() = Some(failure);
        let another = made_by_sql(&server, "register", waiting[n]).await;
        let body = json!({ "proof": another });
        let answer = ask(Method::POST, "/api/proofs/mail", Caller::default(), body).await;
        assert_eq!(answer.0, StatusCode::NO_CONTENT, "{}", answer.1);
        let lines = || std::fs::read_to_string(log.path()).unwrap();
        let count = || lines().matches("a mail did not go out").count();
        server.until("the log says so", async || count() > n).await;
    }
    *server.mail.fails.lock().unwrap() = None;
    secrets.extend(waiting.map(str::to_owned));

    // Something that nobody has thought of.
    for table in ["proofs", "logins", "former_addresses"] {
        let broken = format!("alter table {table} add constraint broken check (false) not valid");
        server.sql(&broken).await;
    }
    let email = "last@example.com";
    secrets.push(email.to_owned());
    let is_broken = async || {
        let body = json!({ "email": email });
        let answer = ask(
            Method::POST,
            "/api/password-resets",
            Caller::default(),
            body,
        )
        .await;
        answer.0 == StatusCode::INTERNAL_SERVER_ERROR
    };
    // The mail server has to be back before.
    server.until("the database refuses", is_broken).await;

    let log = std::fs::read_to_string(log.path()).unwrap();
    for expected in ["a mail did not go out", "request failed", "broken"] {
        assert!(log.contains(expected), "{expected}");
    }
    has_none_of(&log, &secrets);
}

/// How long an answer takes must not tell whether an address has an account. The time itself says little in a test, because
/// it depends on whatever else the computer does. What the server asks the database does not.
#[tokio::test]
async fn the_database_is_asked_the_same_for_every_address() {
    let _alone = ALONE.lock().await;
    let (log, _here) = everything_is_logged();
    // Nothing but the requests asks anything meanwhile.
    let server = server_with(|config| config.timing.roles = HOUR).await;
    let asked = || -> Vec<String> {
        let log = std::fs::read_to_string(log.path()).unwrap();
        let queries = log.lines().filter(|line| line.contains("sqlx::query"));
        let query = |line: &str| {
            let (_, query) = line.split_once("summary=").unwrap();
            query.split_once(" rows_affected=").unwrap().0.to_owned()
        };
        queries.map(query).collect()
    };
    let has_cleaned_up = async || asked().iter().any(|query| query.contains("400 days"));
    server.until("the start is over", has_cleaned_up).await;
    server
        .sql("update server_settings set registering = 'anybody'")
        .await;

    for (n, (path, purpose)) in [
        ("/api/registrations", "register"),
        ("/api/password-resets", "reset"),
    ]
    .into_iter()
    .enumerate()
    {
        let emails = four_kinds(&server, 2 * n).await;
        // With addresses of their own, because each has to wait a minute for the next mail.
        let others = four_kinds(&server, 2 * n + 1).await;
        let mut same = BTreeSet::new();
        for (email, other) in emails.iter().zip(&others) {
            let proof = made_by_sql(&server, purpose, other).await;
            let mut queries = Vec::new();
            for (path, body, expected) in [
                (path, json!({ "email": email }), "insert into proofs"),
                (
                    "/api/proofs/mail",
                    json!({ "proof": proof }),
                    "update proofs",
                ),
            ] {
                let before = asked().len();
                let answer = server.call(Method::POST, path, (), Some(body)).await;
                assert!(answer.0.is_success(), "{path} {email}: {}", answer.1);
                let now = asked().split_off(before);
                assert!(now.iter().any(|query| query.contains(expected)), "{now:#?}");
                queries.push(now);
            }
            same.insert(queries);
        }
        assert_eq!(same.len(), 1, "{path}: {same:#?}");
    }
}

/// The same for meetings: who is invited, and what lets somebody in.
#[tokio::test]
async fn no_address_and_no_secret_of_a_meeting_stands_in_the_log() {
    let _alone = ALONE.lock().await;
    let (log, _here) = everything_is_logged();
    let server = server().await;
    let room = server.room().await;
    let host = &room.host;
    let mut secrets = vec![room.invite.0.clone()];
    for person in room.everybody() {
        secrets.extend([
            person.session_token.0.clone(),
            person.livekit_token.0.clone(),
        ]);
        if let Some(account) = &person.account {
            secrets.extend([account.account.email.clone(), account.login.0.clone()]);
        }
    }

    // Invited in creating it, afterwards, and with something that is no address.
    let first = "sanka.a@example.com";
    let list = json!({"invited": [{"email": first, "co_host": true}]});
    let other = server.create(host.somebody(), list).await;
    secrets.push(InviteToken::from_link(&other.url).unwrap().0);
    let (second, wrong) = ("sanka.b@example.com", "sanka.c@@example.com");
    secrets.extend([first, second, wrong].map(str::to_owned));
    let answer = server.invite(host, &room.id, wrong, false).await;
    assert_eq!(answer.0, StatusCode::BAD_REQUEST, "{}", answer.1);
    let answer = server.invite(host, &room.id, second, false).await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    let meeting: Meeting = serde_json::from_value(answer.1).unwrap();
    let mut rows = meeting.control.unwrap().invited.into_iter();
    let row = rows.find(|row| row.email.as_deref() == Some(second));
    let row = room.path(&format!("invited/{}", row.unwrap().id));
    let ask = async |method: Method, path: &str, who: Caller, body| {
        let answer = server.call(method, path, who, body).await;
        assert!(answer.0.is_success(), "{path}: {}", answer.1);
        answer.1
    };
    ask(
        Method::PUT,
        &row,
        host.into(),
        Some(json!({"co_host": true})),
    )
    .await;
    ask(Method::DELETE, &row, host.into(), None).await;
    for path in ["/api/people", "/api/rooms", "/api/account/logins"] {
        ask(Method::GET, path, host.login(), None).await;
    }

    // Asking to come in, once with success and once not.
    server.set_guest_entry(&room, "ask").await;
    let at_the_door = format!("/api/invites/{}", room.invite.0);
    ask(Method::GET, &at_the_door, Caller::default(), None).await;
    let refused = server.try_to_join(&room.invite, (), None).await;
    assert_eq!(code(&refused), (403, "must_ask"));
    for let_in in [true, false] {
        let path = format!("{at_the_door}/requests");
        let name = Some(json!({"display_name": "Someone"}));
        let asked = ask(Method::POST, &path, Caller::default(), name).await;
        let asked: EntryRequestCreated = serde_json::from_value(asked).unwrap();
        let requests = room.path("requests");
        let waiting = ask(Method::GET, &requests, host.into(), None).await;
        let id = &waiting["requests"][0]["id"];
        let answer = Some(json!({"requests": [id], "let_in": let_in}));
        let path = format!("{requests}/answer");
        ask(Method::POST, &path, host.into(), answer).await;
        let request = Some(json!({ "request": asked.request }));
        for rest in ["check", "withdraw"] {
            let path = format!("{at_the_door}/requests/{rest}");
            if rest == "check" || !let_in {
                ask(Method::POST, &path, Caller::default(), request.clone()).await;
            }
        }
        let joined = server.try_to_join(&room.invite, (), Some(&asked.request));
        let joined = joined.await;
        assert_eq!(joined.0.is_success(), let_in, "{}", joined.1);
        if let_in {
            let joined: JoinResponse = serde_json::from_value(joined.1).unwrap();
            let out = json!({"participant_id": joined.participant_id, "guest_entry": "ask"});
            ask(Method::POST, &room.path("removals"), host.into(), Some(out)).await;
            secrets.extend([joined.session_token.0, joined.livekit_token.0]);
        }
        secrets.push(asked.request.0);
    }

    // Recording, coming back, and another link.
    assert_eq!(server.put(host, "audio").await.0, StatusCode::OK);
    assert_eq!(server.delete(host).await.0, StatusCode::OK);
    let recording = server.recordings(host).await.remove(0).id;
    let file = format!("/api/recordings/{recording}/files/mixed.wav");
    let file = server.request(Method::GET, &file, host).send().await;
    assert_eq!(file.unwrap().status(), StatusCode::OK);
    let (status, back) = server.rejoin(room.guest.session(), &room.id).await;
    assert_eq!(status, StatusCode::OK, "{back}");
    let back: JoinResponse = serde_json::from_value(back).unwrap();
    secrets.extend([back.session_token.0, back.livekit_token.0]);
    let other = ask(Method::POST, &room.path("invite"), host.into(), None).await;
    let url = other["url"].as_str().unwrap();
    let invite = InviteToken::from_link(url).unwrap();
    secrets.push(invite.0.clone());

    // Something that nobody has thought of.
    for table in ["invited", "sessions", "entry_requests"] {
        let broken = format!("alter table {table} add constraint broken check (false) not valid");
        server.sql(&broken).await;
    }
    let last = "last@example.com";
    secrets.push(last.to_owned());
    let door = format!("/api/invites/{}/requests", invite.0);
    let name = Some(json!({"display_name": "Someone"}));
    for answer in [
        server.invite(host, &room.id, last, false).await,
        server.try_to_join(&invite, host.login(), None).await,
        server.call(Method::POST, &door, (), name).await,
    ] {
        assert_eq!(answer.0, StatusCode::INTERNAL_SERVER_ERROR, "{}", answer.1);
    }

    let log = std::fs::read_to_string(log.path()).unwrap();
    assert_eq!(log.matches("request failed").count(), 3);
    has_none_of(&log, &secrets);
}

/// The file with everything that is written from now on, as long as the second one is there.
fn everything_is_logged() -> (tempfile::NamedTempFile, tracing::subscriber::DefaultGuard) {
    let log = tempfile::NamedTempFile::new().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(Mutex::new(log.reopen().unwrap()))
        .finish();
    // For this thread, on which everything here runs.
    (log, tracing::subscriber::set_default(subscriber))
}

fn has_none_of(log: &str, secrets: &[String]) {
    let log = log.to_lowercase();
    for secret in secrets {
        assert!(!secret.is_empty());
        let secret = secret.to_lowercase();
        let line = log.lines().find(|line| line.contains(&secret));
        assert_eq!(line, None, "{secret}");
    }
}

/// A proof that waits for another mail.
async fn made_by_sql(server: &Server, purpose: &str, email: &str) -> String {
    let token = "another ".to_owned() + &email.replace('@', " ");
    // Bound, because the log has the statements of this test too.
    let add = "insert into proofs (token_hash, purpose, email, needs_code, code_hash, expires_at)
        values (sha256($1::bytea), $2, $3, true, sha256('none'), now() + interval '30 minutes')";
    let add = sqlx::query(add)
        .bind(token.as_bytes())
        .bind(purpose)
        .bind(email);
    add.execute(&server.pool).await.unwrap();
    token
}
