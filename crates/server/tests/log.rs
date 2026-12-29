//! What the log says. Alone in its program, because whoever else writes to a log at the same time decides for
//! everybody whether a line is written at all.

use std::collections::BTreeSet;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

use anthropic::types::messages::{MessageCreateParams, MessageParam, Model};
use clowdermeet_protocol::*;
use clowdermeet_server::logging::subscriber;
use clowdermeet_server::mail::SendFailure;
use clowdermeet_server::transcripts::asking::ServiceFailure;
use clowdermeet_server::transcripts::speech::{Word, Written};
use clowdermeet_server::transcripts::summary::{SummaryFailure, Units};
use reqwest::{Method, StatusCode};
use serde_json::json;
use tracing_subscriber::EnvFilter;

mod support;
use support::database::new_database;
use support::devices::*;
use support::fakes::*;
use support::program::{InItsPlace, program_in, running_server, until_it_says};
use support::services::{Misbehaviour, PretendServices, VOICES, Wanted};
use support::texts::text_settings;

/// One test after the other, for the same reason. Also those that only make a database for the real program.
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

/// Asks the pretend service for a summary as the server will, and returns what was in it that nobody may read.
async fn ask_for_a_summary(services: &PretendServices) -> [String; 2] {
    let (key, words) = ("letmein-key", "こんばんは、参加者Aです");
    let claude = anthropic::Client::builder()
        .api_key(key)
        .base_url(&services.url)
        .max_retries(0)
        .build()
        .unwrap();
    let question = MessageCreateParams::new(Model::ClaudeOpus5_6, [MessageParam::user(words)], 100);
    let answer = claude.messages().create(question).await;
    assert!(answer.is_err(), "it is none of the requests of this server");
    let asked = services.asked().pop().unwrap();
    assert!(String::from_utf8_lossy(&asked.body).contains(words));
    [key, words].map(str::to_owned)
}

/// The crate for Claude writes whole requests to the log, and people search for a fault with everything turned on.
#[tokio::test]
async fn no_setting_brings_a_request_to_a_service_into_the_log() {
    let _alone = ALONE.lock().await;
    let services = PretendServices::start().await;
    // This test would find it.
    let (log, here) = logged_up_to(tracing::Level::TRACE);
    let [_, words] = ask_for_a_summary(&services).await;
    drop(here);
    assert!(
        std::fs::read_to_string(log.path())
            .unwrap()
            .contains(&words)
    );

    let one_by_one = "anthropic=trace,anthropic::http::body=trace,reqwest=trace,hyper=trace,hyper_util=trace,\
        h2=trace,rustls=trace,info";
    for wanted in [
        "trace",
        "anthropic=debug",
        "anthropic::http::body=trace",
        one_by_one,
    ] {
        let log = tempfile::NamedTempFile::new().unwrap();
        let writer = Mutex::new(log.reopen().unwrap());
        let here = subscriber(EnvFilter::new(wanted), writer);
        let _here = tracing::subscriber::set_default(here);
        let secrets = ask_for_a_summary(&services).await;
        tracing::warn!(target: "anthropic::later", "of the crate");
        for quiet in ["reqwest", "hyper", "hyper_util", "h2", "rustls"] {
            // Our own lines have to be in there, so that this does not only count nothing.
            match quiet {
                "reqwest" => tracing::info!(target: "reqwest::connect", "of the crate"),
                "hyper" => tracing::info!(target: "hyper::proto", "of the crate"),
                "hyper_util" => tracing::info!(target: "hyper_util::client", "of the crate"),
                "h2" => tracing::info!(target: "h2::codec", "of the crate"),
                _ => tracing::info!(target: "rustls::client", "of the crate"),
            }
        }
        tracing::warn!(target: "hyper::proto", "something is wrong");
        tracing::trace!("a line of ours");
        let log = std::fs::read_to_string(log.path()).unwrap();
        has_none_of(&log, &secrets);
        assert!(!log.contains("of the crate"), "{wanted}: {log}");
        let has = |line| log.contains(line);
        // The filter takes away, and adds nothing to what was wanted.
        let (warns, traces) = (has("something is wrong"), has("a line of ours"));
        let expected = match wanted {
            "trace" => (true, true),
            wanted if wanted == one_by_one => (true, false),
            _ => (false, false),
        };
        assert_eq!((warns, traces), expected, "{wanted}: {log}");
    }
}

/// The same with the program as it runs.
#[tokio::test]
async fn the_program_keeps_the_keys_of_the_services_out_of_its_log() {
    let _alone = ALONE.lock().await;
    let folder = tempfile::tempdir().unwrap();
    let variables = [
        ("RUST_LOG", "trace"),
        ("NO_COLOR", "1"),
        ("SPEECH_SERVICE", "elevenlabs"),
        ("SPEECH_KEY", "letmein-one"),
        ("SPEECH_URL", "http://127.0.0.1:1"),
        ("SUMMARY_KEY", "letmein-two"),
        ("SUMMARY_URL", "http://127.0.0.1:1"),
    ];
    let mut running = running_server(folder.path(), &variables).await;
    // By then it has asked the media server something, through the same crates as a service.
    let log = until_it_says(running.stderr.take().unwrap(), "cannot list the rooms").await;
    running.kill().await.unwrap();
    assert!(
        log.contains("transcripts by elevenlabs") && log.contains("DEBUG sqlx"),
        "{log}"
    );
    assert!(!log.contains("letmein"), "{log}");
    for quiet in ["reqwest", "hyper", "h2", "rustls", "anthropic"] {
        for level in ["TRACE", "DEBUG", " INFO"] {
            assert!(!log.contains(&format!("{level} {quiet}")), "{quiet}: {log}");
        }
    }
}

/// The message of a crash quotes what it was about, such as something that somebody has said.
#[tokio::test]
async fn a_crash_says_where_it_was_and_not_why() {
    let _alone = ALONE.lock().await;
    let folder = tempfile::tempdir().unwrap();
    // Nobody reads what the command prints, and Rust crashes then.
    let (nobody, closed) = std::io::pipe().unwrap();
    drop(nobody);
    let mut program = program_in(folder.path());
    program
        .env_clear()
        .env("DATABASE_URL", new_database().await)
        .env("WEB_ORIGIN", "https://meet.example.com")
        .env("RUST_LOG", "trace")
        .env("RUST_BACKTRACE", "full")
        .args(["admin-link", "kanri@example.com"])
        .stdout(closed)
        .stderr(Stdio::piped());
    let output = program.spawn().unwrap().wait_with_output().await.unwrap();
    assert!(!output.status.success());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("clowdermeet-server: crashed at "), "{said}");
    for why in ["failed printing", "Broken pipe", "panicked", "backtrace"] {
        assert!(!said.contains(why), "{said}");
    }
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
    logged_up_to(tracing::Level::DEBUG)
}

fn logged_up_to(
    level: tracing::Level,
) -> (tempfile::NamedTempFile, tracing::subscriber::DefaultGuard) {
    let log = tempfile::NamedTempFile::new().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(level)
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

/// It is asked every hour, for up to 30 days.
#[tokio::test]
async fn a_service_that_deletes_nothing_gets_one_line_for_each_round() {
    let _alone = ALONE.lock().await;
    let server = server_with(|config| config.texts = Some(text_settings("elevenlabs", true))).await;
    let stuck = "insert into service_leftovers (service, id)
        select 'elevenlabs', 'stuck ' || n from generate_series(1, 20) n";
    server.sql(stuck).await;
    let (log, _here) = logged_up_to(tracing::Level::WARN);
    let server = server.restart().await;
    let lines = || -> Vec<String> {
        let log = std::fs::read_to_string(log.path()).unwrap();
        let lines = log.lines().filter(|line| line.contains("speech service"));
        lines.map(str::to_owned).collect()
    };
    server
        .until("it is in the log", async || !lines().is_empty())
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let lines = lines();
    assert!(
        lines.len() == 1 && lines[0].contains("left=20"),
        "{lines:?}"
    );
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

/// What was said in the recording of these tests, by whom, about what, and the keys of the services.
const SAID: [&str; 8] = [
    "いち",
    "ひとつ",
    "deux",
    "参加者",
    "秘密の定例",
    "田んぼの生き物図鑑",
    "直した",
    "letmein",
];

fn what_was_said() -> Vec<String> {
    SAID.map(str::to_owned).to_vec()
}

/// A recording that is over, in which four people say something.
struct Show {
    server: Server,
    room: Room,
    id: RecordingId,
}

impl Show {
    async fn begin() -> Self {
        let server = server_with(|config| config.texts = Some(text_settings("elevenlabs", true)));
        let server = server.await;
        let room = server.room().await;
        // Not in the text of the query, which is in the log.
        let title = sqlx::query("update rooms set title = $1").bind("秘密の定例");
        title.execute(&server.pool).await.unwrap();
        let voices = VOICES.iter().zip(["A", "B", "C", "D"]).enumerate();
        let voices = voices.map(|(number, (voice, letter))| Voice {
            participant_id: ParticipantId(format!("p{number}")),
            display_name: format!("参加者{letter}"),
            samples: voice.speaks(4., &[(1., 3.)]),
        });
        *server.audio.voices.lock().unwrap() = voices.collect();
        assert_eq!(server.put(&room.host, "audio").await.0, StatusCode::OK);
        assert_eq!(server.delete(&room.host).await.0, StatusCode::OK);
        let id = server.recordings(&room.host).await.pop().unwrap().id;
        Self { server, room, id }
    }

    async fn ask(&self, method: Method, rest: &str, body: serde_json::Value) -> StatusCode {
        let path = self.room.path(&format!("recordings/{}/{rest}", self.id));
        let answer = self.server.call(method, &path, &self.room.host, Some(body));
        answer.await.0
    }

    /// Orders something and waits for how it ends. Returns why the transcript has failed, and why its summary.
    async fn order(&self, rest: &str) -> [Option<String>; 2] {
        let list = self.room.path("recordings");
        let list = self.server.ask(Method::GET, &list, &self.room.host, None);
        let RecordingList { text_services, .. } = list.await;
        let order = json!({
            "terms": ["田んぼの生き物図鑑"], "summary": true, "replace": true, "shown": text_services,
        });
        let status = self.ask(Method::POST, rest, order).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{rest}");
        let open = "select (select count(*) from transcripts where state in ('waiting', 'working'))
            + (select count(*) from summaries where state = 'waiting')";
        let is_over = async || self.server.count(open).await == 0;
        self.server.until("it is over", is_over).await;
        let why = async |table: &str| -> Option<String> {
            let why = format!("select max(failure) from {table}");
            let why = sqlx::query_scalar(sqlx::AssertSqlSafe(why));
            why.fetch_one(&self.server.pool).await.unwrap()
        };
        [why("transcripts").await, why("summaries").await]
    }

    async fn first_line(&self) -> TranscriptLine {
        let path = format!("recordings/{}/transcript", self.id);
        let path = self.room.path(&path);
        let read = self.server.ask(Method::GET, &path, &self.room.host, None);
        let Transcript { mut lines, .. } = read.await;
        lines.remove(0)
    }
}

/// The keys that people save on a page, on every way that they go: in, into the database, and out to their service.
#[tokio::test]
async fn no_key_that_somebody_saves_is_in_the_log_of_the_program() {
    let _alone = ALONE.lock().await;
    let services = PretendServices::start().await;
    let mut show = Show::begin().await;
    let admin = administrator(&show.server).await;
    let (with, _) = with_password(&show.server, "sanka.f@example.com", "参加者F").await;
    let change = format!(
        "update accounts set password_hash = (select password_hash from accounts where id = '{with}')"
    );
    show.server.sql(&change).await;
    let variables = [
        ("RUST_LOG", "trace"),
        ("NO_COLOR", "1"),
        ("SPEECH_SERVICE", ""),
        ("SPEECH_KEY", ""),
        ("SUMMARY_KEY", ""),
        ("SPEECH_URL_ELEVENLABS", &*services.url),
        ("SPEECH_URL_AZURE", &services.url),
        ("SUMMARY_URL_ANTHROPIC", &services.url),
        ("SUMMARY_URL_OPENAI", &services.url),
        ("SUMMARY_URL_GOOGLE", &services.url),
    ];
    let running = InItsPlace::of(&mut show.server, &services, &variables).await;
    let host = show.room.host.login();
    let (own, all) = ("/api/account/text-services", "/api/text-services");
    let put = async |who: Caller, path: String, password: &str, setting: serde_json::Value| {
        let body = json!({"setting": setting, "current_password": password});
        let answer = (show.server)
            .call(Method::PUT, &path, who, Some(body))
            .await;
        answer.0
    };
    let speech = |service: &str, resource: Option<&str>, key: &str| json!({"service": service, "resource": resource, "key": key, "hours_per_day": null});
    let summary = |service: &str, key: &str| json!({"service": service, "model": null, "key": key, "tokens_per_day": null});
    for service in ["anthropic", "openai", "google"] {
        let new = summary(service, "letmein-key-summary");
        assert_eq!(
            put(host.clone(), format!("{own}/summary"), PASSWORD, new).await,
            200
        );
        services.misbehave_at(Wanted::CountingTokens, [Misbehaviour::OutOfMoney]);
        let test = format!("{own}/summary/test");
        let tried = show.server.call(Method::POST, &test, &host, None).await;
        assert_eq!(tried.1, json!({"result": "used_up"}));
    }
    for (new, password, expected) in [
        (
            speech("azure", Some("letmein"), "letmein-key-azure"),
            PASSWORD,
            200,
        ),
        (speech("elevenlabs", None, "letmein-key-eleven"), WRONG, 401),
        (
            speech("elevenlabs", None, "sk-ant-letmein-key-of-another"),
            PASSWORD,
            400,
        ),
        (json!({"service": "letmein-key-as-service"}), PASSWORD, 400),
        (json!("letmein-key-as-setting"), PASSWORD, 400),
        (
            speech("elevenlabs", None, "letmein-key-eleven"),
            PASSWORD,
            200,
        ),
    ] {
        let answer = put(host.clone(), format!("{own}/speech"), password, new).await;
        assert_eq!(answer, expected);
    }
    services.misbehave_at(Wanted::Trying, [Misbehaviour::OutOfMoney]);
    let test = format!("{own}/speech/test");
    show.server.call(Method::POST, &test, &host, None).await;
    assert_eq!(show.order("transcript").await, [None, None]);
    services.misbehave_at(Wanted::Transcript, [Misbehaviour::OutOfMoney]);
    show.order("transcript").await;

    let whole = speech("elevenlabs", None, "letmein-key-of-all");
    let speech_of_all = format!("{all}/speech");
    assert_eq!(
        put((&admin).into(), speech_of_all.clone(), PASSWORD, whole).await,
        200
    );
    // Something that nobody has thought of, at the moment at which the key is written down.
    let broken = "alter table service_settings add constraint broken check (false) not valid";
    show.server.sql(broken).await;
    let whole = speech("elevenlabs", None, "letmein-key-of-all-2");
    assert_eq!(
        put((&admin).into(), speech_of_all.clone(), PASSWORD, whole).await,
        500
    );
    assert_eq!(
        put((&admin).into(), speech_of_all, PASSWORD, json!(null)).await,
        200
    );
    let log = running.kill().await;
    let somebody = show.room.host.somebody().id();
    for expected in [
        format!(
            "somebody has set a service for texts account={somebody} kind=\"summary\" service=\"google\""
        ),
        format!(
            "somebody has set a service for texts account={somebody} kind=\"speech\" service=\"azure\""
        ),
        format!(
            "somebody has removed a service for texts account={}",
            admin.id()
        ),
        "somebody has tried a key".to_owned(),
        "whole_server=true".to_owned(),
    ] {
        assert!(log.contains(&expected), "{expected}: {log}");
    }
    assert!(!log.contains("letmein"), "{log}");
}

/// The whole program, with everything turned on, and the one setting that is meant for the crate for Claude. The
/// services repeat in their messages what they were sent.
#[tokio::test]
async fn nothing_that_was_said_is_in_the_log_of_the_program() {
    let _alone = ALONE.lock().await;
    use Misbehaviour::{
        Failed, HalfAnAnswer, MaxTokens, OutOfMoney, Refusal, SchemaEnforcementFailed, Status,
    };
    let status = |status| Status {
        status,
        retry_after: None,
    };
    for (wanted, provider) in [
        ("trace", "anthropic"),
        ("anthropic=debug", "anthropic"),
        ("trace", "openai"),
        ("trace", "google"),
    ] {
        let services = PretendServices::start().await;
        let mut show = Show::begin().await;
        let variables = [
            ("RUST_LOG", wanted),
            ("NO_COLOR", "1"),
            ("SUMMARY_SERVICE", provider),
        ];
        let running = InItsPlace::of(&mut show.server, &services, &variables).await;
        for (rest, wanted, how, expected) in [
            // It has a hole then, and no summary.
            (
                "transcript",
                Wanted::Transcript,
                vec![status(422), status(500), HalfAnAnswer],
                [None, Some("declined")],
            ),
            (
                "transcript/retry",
                Wanted::Transcript,
                vec![OutOfMoney],
                [Some("service_limit"), None],
            ),
            (
                "transcript/retry",
                Wanted::Transcript,
                vec![status(401)],
                [Some("service_refused"), None],
            ),
            ("transcript/retry", Wanted::Transcript, vec![], [None, None]),
            (
                "summary",
                Wanted::CountingTokens,
                vec![status(403)],
                [None, Some("service_refused")],
            ),
            (
                "summary",
                Wanted::Summary,
                vec![OutOfMoney],
                [None, Some("service_limit")],
            ),
            (
                "summary",
                Wanted::Summary,
                vec![status(400)],
                [None, Some("internal")],
            ),
            ("summary", Wanted::Summary, vec![status(529)], [None, None]),
            ("summary", Wanted::Summary, vec![Failed], [None, None]),
        ] {
            services.misbehave_at(wanted, how);
            if rest == "transcript" {
                services.misbehave_at(Wanted::Deleting, [status(500)]);
                let first = match provider {
                    "anthropic" => SchemaEnforcementFailed,
                    _ => MaxTokens,
                };
                services.misbehave_at(Wanted::Summary, [first, Refusal]);
            }
            let [transcript, summary] = show.order(rest).await;
            assert_eq!(transcript.as_deref(), expected[0], "{rest}");
            if transcript.is_none() && rest != "transcript/retry" {
                assert_eq!(summary.as_deref(), expected[1], "{rest}");
            }
        }
        let line = show.first_line().await;
        let line = json!({"lines": [{"id": line.id, "was": line.text, "text": "直した"}]});
        let corrected = show
            .ask(Method::PUT, "transcript/lines", line.clone())
            .await;
        assert_eq!(corrected, StatusCode::OK);
        // Not in the form that it has to have.
        let wrong = json!({"lines": line, "shown": "秘密の定例"});
        for (method, rest) in [
            (Method::PUT, "transcript/lines"),
            (Method::POST, "transcript"),
        ] {
            let refused = show.ask(method, rest, wrong.clone()).await;
            assert_eq!(refused, StatusCode::BAD_REQUEST);
        }
        let file = format!("/api/recordings/{}/transcript.txt", show.id);
        let file = show.server.request(Method::GET, &file, &show.room.host);
        let file = file.send().await.unwrap().text().await.unwrap();
        for said in ["秘密の定例", "参加者D", "直した", "deux"] {
            assert!(file.contains(said), "{said}: {file}");
        }

        let log = running.kill().await;
        has_none_of(&log, &what_was_said());
        let account = &show.room.host.somebody().id().0;
        for line in [
            "a transcript is there",
            "a transcript was not made",
            "a summary is there",
            "a summary was not made",
            "a service has refused a request",
            "a service has given no answer",
            "a speech service has not deleted a text yet",
            &format!("account=\"{account}\""),
        ] {
            assert_eq!(log.contains(line), wanted == "trace", "{wanted}, {line}");
        }
    }
}

/// What a service answers can be about anything, also what makes a part of the server crash, or what the database does not
/// take.
#[tokio::test]
async fn neither_a_crash_nor_the_database_says_in_the_log_what_was_said() {
    let _alone = ALONE.lock().await;
    let log = tempfile::NamedTempFile::new().unwrap();
    let here = subscriber(EnvFilter::new("trace"), Mutex::new(log.reopen().unwrap()));
    let _here = tracing::subscriber::set_default(here);
    let show = Show::begin().await;
    let Show { server, .. } = &show;
    let said = || SAID.join(" ");
    let failures = || {
        let (after, timed_out) = (None, false);
        [
            (
                ServiceFailure::Refused(said()),
                "service_refused",
                "service_refused",
            ),
            (
                ServiceFailure::Limit(said()),
                "service_limit",
                "service_limit",
            ),
            (
                ServiceFailure::Busy {
                    said: said(),
                    after,
                },
                "service_unavailable",
                "service_unavailable",
            ),
            (
                ServiceFailure::Later {
                    said: said(),
                    after,
                    timed_out,
                },
                "service_unavailable",
                "service_unavailable",
            ),
            (
                ServiceFailure::Enough {
                    said: said(),
                    is_free: false,
                },
                "service_unavailable",
                "service_unavailable",
            ),
            (ServiceFailure::Never(said()), "service_refused", "internal"),
        ]
    };
    let hears = |_: usize, _: &_| {
        let words = SAID.iter().zip(0..).map(|(text, number)| Word {
            text: (*text).to_owned(),
            start_ms: number * 100,
            end_ms: number * 100 + 100,
        });
        Ok(Written {
            words: words.collect(),
            kept: None,
        })
    };
    for (failure, reason, _) in failures() {
        server.speech.answers(move |_, _| Err(failure.clone()));
        assert_eq!(show.order("transcript").await[0].as_deref(), Some(reason));
    }
    server
        .speech
        .answers(move |_, _| panic!("{}", SAID.join(" ")));
    let internal = Some("internal");
    assert_eq!(show.order("transcript").await[0].as_deref(), internal);
    server.speech.answers(hears);
    let broken = "alter table transcript_lines add constraint broken check (false) not valid";
    server.sql(broken).await;
    assert_eq!(show.order("transcript").await[0].as_deref(), internal);
    server
        .sql("alter table transcript_lines drop constraint broken")
        .await;

    assert_eq!(show.order("transcript").await, [None, None]);
    for (failure, _, reason) in failures() {
        let failure = SummaryFailure::Service(failure);
        server
            .summarizer
            .answers(move |_, _| (Err(failure.clone()), None));
        assert_eq!(show.order("summary").await[1].as_deref(), Some(reason));
    }
    server
        .summarizer
        .answers(|_, _| (Err(SummaryFailure::Unusable("no JSON")), Some(Units(1))));
    assert_eq!(show.order("summary").await[1].as_deref(), internal);
    server.summarizer.answers(|_, talk| panic!("{talk:?}"));
    assert_eq!(show.order("summary").await[1].as_deref(), internal);

    let log = std::fs::read_to_string(log.path()).unwrap();
    has_none_of(&log, &what_was_said());
    let account = &*show.room.host.somebody().id().0;
    for ours in [
        "a transcript is there",
        "a transcript was not made",
        "a summary was not made",
        "Internal",
        "the database refuses something about a text",
        account,
    ] {
        assert!(log.contains(ours), "{ours}");
    }
}
