//! What leaves the server as a mail, seen from a mail server, and what happens when that does not work.
//!
//! Nothing here speaks with a mail server other than the receiver of `support/mail.rs`. Settings are passed on, and
//! none is read from the environment or from `.env`.

mod support;

use std::cell::RefCell;
use std::collections::HashSet;
use std::io;
use std::process::{Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use clowdermeet_protocol::{MailCode, ProofToken};
use clowdermeet_server::limits::TrustedProxies;
use clowdermeet_server::mail::smtp::Smtp;
use clowdermeet_server::mail::texts::{Letter, Texts};
use clowdermeet_server::mail::{
    Mail, MailLogin, MailSecurity, MailSettings, MailTiming, Mailer, Post, SendFailure,
};
use futures_util::future::{BoxFuture, join_all};
use reqwest::Method;
use serde_json::json;
use support::certificates::{secure_receiver, starttls_receiver};
use support::database::new_database;
use support::fakes::{Caller, server_with};
use support::mail::{Login, Manner, Receiver};
use support::program::program_in;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Semaphore;

const ORIGIN: &str = "https://meet.example.com";
const TO: &str = "sanka.a@example.com";
const CODE: &str = "12345678";
const PASSWORD: &str = "letmein-password";

fn settings(port: u16, security: MailSecurity) -> MailSettings {
    MailSettings {
        host: "localhost".into(),
        security,
        port,
        login: Some(MailLogin {
            user: "meet".into(),
            password: PASSWORD.into(),
        }),
        from: "no-reply@example.com".into(),
        from_name: "会議のサーバー".into(),
    }
}

fn sender(port: u16, security: MailSecurity) -> Smtp {
    Smtp::new(&settings(port, security), ORIGIN).unwrap()
}

fn mail(letter: &Letter) -> Mail {
    Texts::new(ORIGIN, None).mail(TO, letter)
}

fn code_mail() -> Mail {
    mail(&Letter::RegisterCode(MailCode(CODE.into())))
}

/// Every mail there is, with the subject behind the name of the program.
fn letters() -> [(Letter, &'static str); 9] {
    let code = || MailCode(CODE.into());
    [
        (Letter::RegisterCode(code()), "登録の確認コード"),
        (
            Letter::AccountExists,
            "このメールアドレスのアカウントはもうあります",
        ),
        (Letter::ResetCode(code()), "パスワード再設定の確認コード"),
        (Letter::AccountStopped, "パスワードは再設定できません"),
        (Letter::NewEmailCode(code()), "メールアドレスの確認コード"),
        (Letter::EmailChanged, "メールアドレスが変更されました"),
        (Letter::PasswordChanged, "パスワードが変更されました"),
        (Letter::Test, "メールのテスト"),
        (Letter::NotByMail, "メールでは再設定できません"),
    ]
}

#[tokio::test]
async fn a_mail_arrives_as_it_was_written() {
    let receiver = Receiver::start().await;
    let smtp = sender(receiver.port, MailSecurity::None);
    let mail = code_mail();
    smtp.check().await.unwrap();
    assert_eq!(receiver.count(), 0);
    let said = smtp.send(&mail).await.unwrap();
    assert_eq!(said, format!("2.0.0 queued for {TO}"));
    let received = receiver.wait_for(TO, 1).await;
    assert_eq!(received.from, "no-reply@example.com");
    assert_eq!(received.sender, "会議のサーバー <no-reply@example.com>");
    assert_eq!(received.subject, "【clowdermeet】登録の確認コード");
    assert_eq!(received.text, mail.text);
    assert_eq!(received.code().as_deref(), Some(CODE));
    assert_eq!(received.hello, "meet.example.com");
    for line in [
        "Auto-Submitted: auto-generated",
        "Content-Language: ja",
        "Content-Type: text/plain; charset=utf-8",
        "@meet.example.com>",
        "Date: ",
    ] {
        assert!(received.raw.contains(line), "{line}: {}", received.raw);
    }
    // A mail server can refuse a name that is only an address, unless it stands in brackets.
    for (origin, hello) in [
        ("http://127.0.0.1:5183", "[127.0.0.1]"),
        ("http://[::1]:5183", "[IPv6:::1]"),
        ("http://localhost:5183", "localhost"),
    ] {
        let settings = settings(receiver.port, MailSecurity::None);
        let smtp = Smtp::new(&settings, origin).unwrap();
        smtp.send(&mail).await.unwrap();
        let received = receiver.to(TO).pop().unwrap();
        assert_eq!(received.hello, hello);
        assert!(received.raw.contains(&format!("@{hello}>")), "{origin}");
    }
}

/// A phone or a laptop shows the subject and the beginning of a new mail to whoever looks at the screen, also in the
/// middle of a shared one. Whoever has begun something with the address of somebody else waits for just that.
#[tokio::test]
async fn every_mail_can_be_read_and_no_code_stands_at_its_beginning() {
    let receiver = Receiver::start().await;
    let smtp = sender(receiver.port, MailSecurity::None);
    for contact in [None, Some("参加者Aに聞いてください help@example.com")] {
        let texts = Texts::new(ORIGIN, contact);
        for (letter, subject) in letters() {
            let mail = texts.mail(TO, &letter);
            smtp.send(&mail).await.unwrap();
            let received = receiver.to(TO).pop().unwrap();
            assert_eq!(received.subject, format!("【clowdermeet】{subject}"));
            assert_eq!(received.sender, "会議のサーバー <no-reply@example.com>");
            assert_eq!(received.text, mail.text);
            let raw = &received.raw;
            assert!(raw.is_ascii(), "{letter:?}: {raw}");
            assert!(
                raw.lines().all(|line| line.len() <= 100),
                "{letter:?}: {raw}"
            );
            let end = match contact {
                Some(contact) => format!("\n\nclowdermeet\n{ORIGIN}\n問い合わせ先: {contact}\n"),
                None => format!("\n\nclowdermeet\n{ORIGIN}\n"),
            };
            assert!(received.text.ends_with(&end), "{}", received.text);

            let has_code = matches!(
                letter,
                Letter::RegisterCode(_) | Letter::ResetCode(_) | Letter::NewEmailCode(_)
            );
            assert_eq!(received.code().is_some(), has_code, "{letter:?}");
            assert_eq!(received.text.contains("1234 5678"), has_code);
            let beginning: String = received.text.chars().take(100).collect();
            for shown in [&received.subject, &beginning] {
                let digits: String = shown.chars().filter(char::is_ascii_digit).collect();
                assert!(!digits.contains("1234"), "{letter:?}: {shown}");
            }
        }
    }
}

#[tokio::test]
async fn a_mail_server_can_refuse() {
    let receiver = Receiver::start().await;
    let smtp = sender(receiver.port, MailSecurity::None);
    let mail = mail(&Letter::Test);
    receiver.set(Manner::RefusesRecipient);
    let refused = smtp.send(&mail).await;
    assert!(
        matches!(refused, Err(SendFailure::Refused(_))),
        "{refused:?}"
    );
    receiver.set(Manner::NotNow);
    let later = smtp.send(&mail).await;
    assert!(matches!(later, Err(SendFailure::Later(_))), "{later:?}");
    // It is refused with a number of the same kind as the recipient, but it holds for every mail.
    receiver.set(Manner::RefusesLogin);
    let server = smtp.send(&mail).await;
    let Err(SendFailure::Server(said)) = server else {
        panic!("{server:?}");
    };
    assert!(said.contains("535"), "{said}");
    assert!(matches!(smtp.check().await, Err(SendFailure::Server(_))));
    assert_eq!(receiver.count(), 0);
}

/// Otherwise anybody between the two could read the codes and the login to the mail server.
#[tokio::test]
async fn without_the_tls_that_is_demanded_nothing_goes_out() {
    let mail = mail(&Letter::Test);
    let plain = Receiver::start().await;
    // Nobody trusts their certificates.
    let (secure, _) = secure_receiver("localhost").await;
    let (starttls, _) = starttls_receiver("localhost").await;
    for (receiver, security) in [
        (&plain, MailSecurity::StartTls),
        (&plain, MailSecurity::Tls),
        (&secure, MailSecurity::Tls),
        (&secure, MailSecurity::StartTls),
        (&starttls, MailSecurity::StartTls),
        (&starttls, MailSecurity::Tls),
    ] {
        let smtp = sender(receiver.port, security);
        // Whoever gets no answer to what they say first waits for ever. That is for `Post` to end.
        let sent = tokio::time::timeout(Duration::from_secs(1), smtp.send(&mail)).await;
        assert!(
            matches!(sent, Err(_) | Ok(Err(SendFailure::Server(_)))),
            "{sent:?}"
        );
        assert_eq!(receiver.count(), 0);
        assert_eq!(receiver.logins(), []);
    }
}

/// So short that a test can wait for them, and long enough for a computer that has much to do.
fn quick() -> MailTiming {
    MailTiming {
        patience: Duration::from_secs(1),
        check_patience: Duration::from_secs(1),
        check_every: Duration::from_secs(1),
        again: [30, 40, 50, 60].map(Duration::from_millis),
    }
}

fn post_to(receiver: &Receiver, timing: MailTiming) -> Post {
    let smtp = sender(receiver.port, MailSecurity::None);
    Post::new(Arc::new(smtp), timing)
}

/// As long as a code is good.
fn in_time() -> Instant {
    Instant::now() + Duration::from_secs(1800)
}

async fn until(what: impl Fn() -> bool) {
    for _ in 0..1000 {
        if what() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it never happens");
}

async fn a_while() {
    tokio::time::sleep(Duration::from_millis(500)).await;
}

/// "Not now" is what many mail servers say to a sender whom they have never seen. And the mail server can be away for a
/// moment, or not say anything.
#[tokio::test]
async fn a_mail_is_tried_again_until_it_is_taken() {
    for manner in [Manner::NotNow, Manner::SaysNothing, Manner::RefusesLogin] {
        let receiver = Receiver::start().await;
        receiver.set(manner);
        let timing = MailTiming {
            again: [500, 500, 1000, 2000].map(Duration::from_millis),
            ..quick()
        };
        let post = post_to(&receiver, timing);
        post.post(code_mail(), in_time());
        match manner {
            Manner::NotNow => until(|| receiver.tries() >= 1).await,
            // The mail, and the check that tells whose fault it is.
            Manner::RefusesLogin => until(|| receiver.logins().len() >= 2).await,
            _ => tokio::time::sleep(timing.patience).await,
        }
        receiver.set(Manner::Polite);
        let received = receiver.wait_for(TO, 1).await;
        assert_eq!(received.code().as_deref(), Some(CODE));
        a_while().await;
        assert_eq!(receiver.count(), 1, "{manner:?}: once is enough");
    }
}

#[tokio::test]
async fn after_four_more_tries_a_mail_is_given_up() {
    let receiver = Receiver::start().await;
    receiver.set(Manner::NotNow);
    let post = post_to(&receiver, quick());
    post.post(code_mail(), in_time());
    until(|| receiver.tries() == 5).await;
    receiver.set(Manner::Polite);
    a_while().await;
    assert_eq!(receiver.tries(), 5);
    assert_eq!(receiver.count(), 0);
}

#[tokio::test]
async fn an_address_that_is_refused_is_not_tried_again() {
    let receiver = Receiver::start().await;
    receiver.set(Manner::RefusesRecipient);
    let post = post_to(&receiver, quick());
    post.post(code_mail(), in_time());
    until(|| receiver.tries() == 1).await;
    a_while().await;
    assert_eq!(receiver.tries(), 1);
    // It says nothing about the mail server. Otherwise one wrong address would keep everybody from a mail.
    assert!(post.is_ready().await);
    assert_eq!(
        receiver.logins().len(),
        2,
        "only the check behind the refusal"
    );
}

/// A code that is no longer good helps nobody.
#[tokio::test]
async fn nothing_goes_out_after_its_time() {
    let receiver = Receiver::start().await;
    receiver.set(Manner::NotNow);
    let timing = MailTiming {
        again: [Duration::from_secs(1); 4],
        ..quick()
    };
    let post = post_to(&receiver, timing);
    post.post(code_mail(), Instant::now() + Duration::from_millis(900));
    until(|| receiver.tries() == 1).await;
    receiver.set(Manner::Polite);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(receiver.tries(), 1);
    post.post(code_mail(), Instant::now());
    a_while().await;
    assert_eq!(receiver.tries(), 1);
    post.post(code_mail(), in_time());
    receiver.wait_for(TO, 1).await;
}

/// The mail server has the mail, but its answer gets lost. Both have the same code, so it does not matter which one
/// somebody reads.
#[tokio::test]
async fn a_mail_that_comes_twice_has_the_same_code() {
    let receiver = Receiver::start().await;
    receiver.set(Manner::LeavesOpen);
    let post = post_to(&receiver, quick());
    post.post(code_mail(), in_time());
    receiver.wait_for(TO, 1).await;
    receiver.set(Manner::Polite);
    let second = receiver.wait_for(TO, 2).await;
    assert_eq!(second.code().as_deref(), Some(CODE));
    a_while().await;
    assert_eq!(receiver.count(), 2);
}

/// The mail server says "not now", and the person asks for another mail. Then only one of the two codes is right, and the
/// other one must not arrive as the last one.
#[tokio::test]
async fn a_newer_mail_of_a_proof_takes_the_place_of_the_one_before() {
    let receiver = Receiver::start().await;
    receiver.set(Manner::NotNow);
    let timing = MailTiming {
        again: [Duration::from_millis(500); 4],
        ..quick()
    };
    let post = post_to(&receiver, timing);
    let with_code = |code: &str| mail(&Letter::RegisterCode(MailCode(code.into())));
    let (one, other) = (ProofToken("one".into()), ProofToken("other".into()));
    post.post_for(&one, with_code("11111111"), in_time());
    // Somebody else has begun with the same address. That is none of their business.
    post.post_for(&other, with_code("22222222"), in_time());
    until(|| receiver.tries() == 2).await;
    post.post_for(&one, with_code("33333333"), in_time());
    until(|| receiver.tries() == 3).await;
    receiver.set(Manner::Polite);
    receiver.wait_for(TO, 2).await;
    a_while().await;
    a_while().await;
    let codes = receiver.to(TO).into_iter().filter_map(|mail| mail.code());
    let mut codes: Vec<String> = codes.collect();
    codes.sort();
    assert_eq!(codes, ["22222222", "33333333"]);
    // One that has arrived is nothing to take back, and the next one goes out all the same.
    post.post_for(&one, with_code("44444444"), in_time());
    let last = receiver.wait_for(TO, 3).await;
    assert_eq!(last.code().as_deref(), Some("44444444"));
}

/// The same while the one before is at the mail server, and its place is free at once.
#[tokio::test]
async fn it_gives_up_a_mail_that_is_just_going_out() {
    let mailer = Held::new();
    let patient = MailTiming {
        patience: Duration::from_secs(60),
        ..quick()
    };
    let post = Post::new(mailer.clone(), patient);
    let proof = ProofToken("proof".into());
    for _ in 0..500 {
        post.post_for(&proof, code_mail(), in_time());
        a_blink().await;
    }
    assert!(post.is_ready().await);
    mailer.go.add_permits(1000);
    until(|| mailer.sent.load(SeqCst) == 1).await;
    a_moment().await;
    assert_eq!(mailer.sent.load(SeqCst), 1);
}

#[tokio::test]
async fn four_go_out_at_once_each_over_a_connection_of_its_own() {
    let receiver = Receiver::start().await;
    receiver.set(Manner::LeavesOpen);
    let patient = MailTiming {
        patience: Duration::from_secs(60),
        ..quick()
    };
    let post = post_to(&receiver, patient);
    let begun = Instant::now();
    for _ in 0..10 {
        post.post(code_mail(), in_time());
    }
    assert!(post.is_ready().await);
    let passed = begun.elapsed();
    assert!(passed < Duration::from_secs(5), "nobody waits: {passed:?}");
    until(|| receiver.count() == 4).await;
    a_while().await;
    let connections = receiver.to(TO).into_iter().map(|mail| mail.connection);
    assert_eq!(connections.collect::<HashSet<_>>().len(), 4);
    assert_eq!(receiver.count(), 4);
}

/// Stands in for a mail server where a test has to hold it at a certain moment.
struct Held {
    /// A permit for each mail that may go.
    go: Semaphore,
    sent: AtomicUsize,
    works: AtomicBool,
    checks: AtomicUsize,
    /// How long a check takes.
    check_takes: Mutex<Duration>,
}

impl Held {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            go: Semaphore::new(0),
            sent: AtomicUsize::new(0),
            works: AtomicBool::new(true),
            checks: AtomicUsize::new(0),
            check_takes: Mutex::default(),
        })
    }

    fn answer(&self) -> Result<(), SendFailure> {
        match self.works.load(SeqCst) {
            true => Ok(()),
            false => Err(SendFailure::Server("nobody is here".into())),
        }
    }

    fn checks(&self) -> usize {
        self.checks.load(SeqCst)
    }

    /// A post that has seen it fail once, and has not looked at it since.
    async fn away(self: &Arc<Self>) -> Post {
        let once = MailTiming {
            again: [Duration::from_secs(3600); 4],
            ..quick()
        };
        let post = Post::new(self.clone(), once);
        self.works.store(false, SeqCst);
        self.go.add_permits(1);
        post.post(code_mail(), in_time());
        until(|| self.sent.load(SeqCst) == 1).await;
        a_moment().await;
        post
    }
}

async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(20)).await;
}

async fn a_blink() {
    tokio::time::sleep(Duration::from_millis(1)).await;
}

impl Mailer for Held {
    fn send(&self, _mail: &Mail) -> BoxFuture<'_, Result<String, SendFailure>> {
        Box::pin(async {
            self.go.acquire().await.unwrap().forget();
            self.sent.fetch_add(1, SeqCst);
            self.answer().map(|()| "taken".to_owned())
        })
    }

    fn check(&self) -> BoxFuture<'_, Result<(), SendFailure>> {
        self.checks.fetch_add(1, SeqCst);
        let takes = *self.check_takes.lock().unwrap();
        Box::pin(async move {
            tokio::time::sleep(takes).await;
            self.answer()
        })
    }
}

/// It is asked before the account is looked for, so everybody is refused alike.
#[tokio::test]
async fn two_hundred_can_wait_and_then_nobody_is_let_in() {
    let mailer = Held::new();
    let patient = MailTiming {
        patience: Duration::from_secs(60),
        ..quick()
    };
    let post = Post::new(mailer.clone(), patient);
    for _ in 0..199 {
        post.post(code_mail(), in_time());
    }
    assert!(post.is_ready().await);
    post.post(code_mail(), in_time());
    a_moment().await;
    assert!(!post.is_ready().await);
    // Two can ask at the same moment and both find the last place. Then the memory still has an end.
    post.post(code_mail(), in_time());
    mailer.go.add_permits(1);
    until(|| mailer.sent.load(SeqCst) == 1).await;
    a_moment().await;
    assert!(post.is_ready().await);
    mailer.go.add_permits(1000);
    until(|| mailer.sent.load(SeqCst) == 200).await;
    a_moment().await;
    assert_eq!(mailer.sent.load(SeqCst), 200);
    assert_eq!(mailer.checks(), 0, "it has worked all the time");
}

/// Nobody waits for the news that a password was changed. If the mail server takes nothing, a few accounts must not keep
/// everybody from a code with it.
#[tokio::test]
async fn mails_without_a_code_leave_room_for_the_others() {
    let mailer = Held::new();
    let patient = MailTiming {
        patience: Duration::from_secs(60),
        ..quick()
    };
    let post = Post::new(mailer.clone(), patient);
    for _ in 0..300 {
        post.post(mail(&Letter::PasswordChanged), in_time());
    }
    for _ in 0..150 {
        assert!(post.is_ready().await);
        post.post(code_mail(), in_time());
    }
    assert!(!post.is_ready().await);
    mailer.go.add_permits(1000);
    until(|| mailer.sent.load(SeqCst) == 200).await;
    a_moment().await;
    assert_eq!(mailer.sent.load(SeqCst), 200);
    // Their places are free again.
    for _ in 0..50 {
        post.post(mail(&Letter::PasswordChanged), in_time());
    }
    until(|| mailer.sent.load(SeqCst) == 250).await;
}

#[tokio::test]
async fn while_the_mail_server_is_away_one_looks_for_all() {
    let mailer = Held::new();
    let post = mailer.away().await;
    assert_eq!(mailer.checks(), 0);
    *mailer.check_takes.lock().unwrap() = Duration::from_millis(50);
    let everybody = || join_all((0..50).map(|_| post.is_ready()));
    assert_eq!(everybody().await, [false; 50]);
    assert_eq!(mailer.checks(), 1);
    // It is there again, but nobody looks yet.
    mailer.works.store(true, SeqCst);
    assert_eq!(everybody().await, [false; 50]);
    assert_eq!(mailer.checks(), 1);
    tokio::time::sleep(quick().check_every).await;
    assert_eq!(everybody().await, [true; 50]);
    assert_eq!(mailer.checks(), 2);
    tokio::time::sleep(quick().check_every).await;
    assert_eq!(everybody().await, [true; 50]);
    assert_eq!(mailer.checks(), 2, "the first success ends it");
}

/// The next try of a mail that waits can be quicker than the next look.
#[tokio::test]
async fn a_mail_that_goes_out_ends_it_too() {
    let mailer = Held::new();
    let post = mailer.away().await;
    assert!(!post.is_ready().await);
    mailer.works.store(true, SeqCst);
    mailer.go.add_permits(1);
    post.post(code_mail(), in_time());
    until(|| mailer.sent.load(SeqCst) == 2).await;
    a_moment().await;
    assert!(post.is_ready().await);
    assert_eq!(mailer.checks(), 1);
}

#[tokio::test]
async fn nobody_waits_long_for_a_mail_server_that_says_nothing() {
    let mailer = Held::new();
    let post = mailer.away().await;
    mailer.works.store(true, SeqCst);
    *mailer.check_takes.lock().unwrap() = Duration::from_secs(3600);
    let asked = Instant::now();
    assert!(!post.is_ready().await);
    let (passed, patience) = (asked.elapsed(), quick().check_patience);
    assert!(passed >= patience && passed < patience * 5, "{passed:?}");
}

/// Otherwise a stranger who begins again and again and hangs up at once could keep everybody from a mail after the mail
/// server is back.
#[tokio::test]
async fn whoever_hangs_up_does_not_end_the_look() {
    let mailer = Held::new();
    let post = Arc::new(mailer.away().await);
    mailer.works.store(true, SeqCst);
    *mailer.check_takes.lock().unwrap() = Duration::from_millis(500);
    let asking = {
        let post = post.clone();
        tokio::spawn(async move { post.is_ready().await })
    };
    a_moment().await;
    assert_eq!(mailer.checks(), 1);
    asking.abort();
    assert!(asking.await.unwrap_err().is_cancelled());
    assert!(post.is_ready().await);
    assert_eq!(mailer.checks(), 1);
}

/// A mail server can take very long for one address, for instance because it asks the mail server of that one first.
#[tokio::test]
async fn a_mail_that_took_too_long_says_nothing_new_about_the_mail_server() {
    let receiver = Receiver::start().await;
    let post = post_to(&receiver, quick());
    receiver.set(Manner::LeavesOpen);
    // It is not tried again.
    post.post(code_mail(), Instant::now() + quick().patience);
    until(|| receiver.count() == 1).await;
    receiver.set(Manner::Polite);
    let other = Texts::new(ORIGIN, None).mail("sanka.b@example.com", &Letter::Test);
    post.post(other, in_time());
    receiver.wait_for("sanka.b@example.com", 1).await;
    let logins = receiver.logins().len();
    // The first one is given up by now.
    tokio::time::sleep(quick().patience).await;
    assert!(post.is_ready().await);
    assert_eq!(receiver.logins().len(), logins, "nobody had to look");
}

/// Codes in clear stand nowhere but in the memory.
#[test]
fn a_restart_loses_what_waits() {
    let runtime = || tokio::runtime::Runtime::new().unwrap();
    let outside = runtime();
    let receiver = outside.block_on(Receiver::start());
    receiver.set(Manner::NotNow);
    let server = runtime();
    let post = post_to(&receiver, quick());
    server.block_on(async {
        post.post(code_mail(), in_time());
        until(|| receiver.tries() == 1).await;
    });
    drop((post, server));
    receiver.set(Manner::Polite);
    let post = post_to(&receiver, quick());
    runtime().block_on(async {
        post.begin();
        a_while().await;
        assert!(post.is_ready().await);
    });
    assert_eq!(receiver.count(), 0);
}

thread_local! {
    static LOG: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

struct Here;

impl io::Write for Here {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.extend(bytes));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// From now on the log of this test can be read with `logged`. Each test runs on a thread of its own, and one subscriber
/// for all of them does not depend on which of them is the first to log something.
fn keep_log() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let everything = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(|| Here);
        everything.init();
    });
    LOG.take();
}

/// The lines of this program so far, without those of others.
fn logged() -> Vec<String> {
    let log = LOG.with_borrow(|log| String::from_utf8(log.clone()).unwrap());
    let ours = log
        .lines()
        .filter(|line| line.contains(" clowdermeet_server::"));
    ours.map(ToOwned::to_owned).collect()
}

fn times(lines: &[String], text: &str) -> usize {
    lines.iter().filter(|line| line.contains(text)).count()
}

/// Whoever reads the log learns when a mail went out, and nothing about whom it was for. What the mail server says has
/// the address in it, for every manner of the receiver.
#[tokio::test]
async fn the_log_has_a_line_for_each_mail_and_nothing_of_what_is_in_it() {
    keep_log();
    let mut mails = 0;
    for manner in [
        Manner::Polite,
        Manner::NotNow,
        Manner::RefusesRecipient,
        Manner::RefusesLogin,
        Manner::LeavesOpen,
        Manner::SaysNothing,
    ] {
        let receiver = Receiver::start().await;
        receiver.set(manner);
        let patience = match manner {
            Manner::LeavesOpen | Manner::SaysNothing => Duration::from_millis(100),
            _ => Duration::from_secs(10),
        };
        let timing = MailTiming {
            patience,
            again: [Duration::from_millis(1); 4],
            ..quick()
        };
        let post = post_to(&receiver, timing);
        for (letter, _) in letters() {
            post.post(mail(&letter), in_time());
            mails += 1;
        }
        let is_over = |line: &String| {
            line.contains("a mail is out")
                || line.ends_with(" a mail did not go out")
                || (line.contains(" a mail did not go out ") && !line.contains("again_in"))
        };
        until(|| logged().iter().filter(|line| is_over(line)).count() == mails).await;
    }
    let lines = logged();
    for (text, least) in [
        ("mail=\"code\"", 6 * 3),
        ("mail=\"notice\"", 6 * 6),
        ("said=\"2.0.0 queued for (address)\"", 9),
        ("550", 9),
        ("451", 9 * 5),
        ("535", 9 * 5),
        ("no answer within 100ms", 2 * 9),
        ("the mail server does not work", 3),
    ] {
        assert!(times(&lines, text) >= least, "{text}: {lines:#?}");
    }
    let secrets = [
        TO,
        "sanka",
        "example.com",
        "12345678",
        "1234 5678",
        PASSWORD,
        "meet.example",
    ];
    let subjects = letters().map(|(_, subject)| subject);
    for hidden in secrets.iter().chain(&subjects) {
        assert_eq!(times(&lines, hidden), 0, "{hidden}: {lines:#?}");
    }
    // The crate for SMTP can log every line that goes over the wire. That has to stay off.
    let everything = LOG.with_borrow(|log| String::from_utf8_lossy(log).into_owned());
    for hidden in secrets {
        assert!(!everything.contains(hidden), "{hidden}: {everything}");
    }
    // Neither which mail it was, in the words of the program.
    for (letter, _) in letters() {
        let name = format!("{letter:?}");
        let name = name.split('(').next().unwrap();
        assert_eq!(times(&lines, name), 0, "{name}");
    }
}

#[tokio::test]
async fn at_the_start_the_log_says_whether_the_mail_server_is_there() {
    keep_log();
    let receiver = Receiver::start().await;
    post_to(&receiver, quick()).begin();
    until(|| times(&logged(), "the mail server is there") == 1).await;
    receiver.set(Manner::SaysNothing);
    let post = post_to(&receiver, quick());
    post.begin();
    until(|| times(&logged(), "the mail server does not work") == 1).await;
    // Nobody has to send a mail first to find out.
    assert!(!post.is_ready().await);
    receiver.set(Manner::Polite);
    tokio::time::sleep(quick().check_every).await;
    assert!(post.is_ready().await);
    assert_eq!(times(&logged(), "the mail server works again"), 1);
    assert_eq!(receiver.count(), 0);
}

/// Such as after the last mail that it takes in a day, or if `MAIL_FROM` is not allowed there. Everybody goes on getting an
/// answer, and nobody a mail.
#[tokio::test]
async fn the_log_says_that_the_mail_server_takes_no_mail_at_all() {
    keep_log();
    for (manner, tries) in [(Manner::NotNow, 5), (Manner::RefusesRecipient, 1)] {
        let receiver = Receiver::start().await;
        let post = post_to(&receiver, quick());
        LOG.take();
        let told = || times(&logged(), "it has taken none of the last 8 mails");
        // One that goes out begins the count anew, and more tries of one mail are one mail.
        for (before, expected) in [(7, 0), (7, 0), (8, 1), (20, 1)] {
            receiver.set(Manner::Polite);
            let arrived = receiver.count();
            post.post(code_mail(), in_time());
            until(|| receiver.count() == arrived + 1).await;
            a_moment().await;
            LOG.take();
            receiver.set(manner);
            let tried = receiver.tries();
            for _ in 0..before {
                post.post(code_mail(), in_time());
            }
            until(|| receiver.tries() == tried + before * tries).await;
            a_moment().await;
            assert_eq!(told(), expected, "{manner:?} {before}: {:#?}", logged());
            // It keeps nobody from the next mail, because it can be the fault of the addresses.
            assert!(post.is_ready().await);
        }
    }
}

/// Taking `MAIL_HOST` away turns mail off. If it was a slip instead, whoever runs the server learns it here.
#[test]
fn the_log_says_that_only_the_mail_server_is_missing() {
    keep_log();
    let read = |set: &[&str]| {
        LOG.take();
        let var = |name: &str| set.contains(&name).then(|| PASSWORD.to_owned());
        assert_eq!(MailSettings::read(var).unwrap(), None);
        logged()
    };
    assert_eq!(read(&[]), [""; 0]);
    assert_eq!(read(&["CONTACT", "MAIL_HSOT"]), [""; 0]);
    for name in [
        "MAIL_SECURITY",
        "MAIL_PORT",
        "MAIL_USER",
        "MAIL_PASSWORD",
        "MAIL_FROM",
        "MAIL_FROM_NAME",
    ] {
        let lines = read(&[name]);
        let expected = format!("{name} is set, but MAIL_HOST is not");
        assert_eq!((lines.len(), times(&lines, &expected)), (1, 1), "{lines:?}");
        assert_eq!(times(&lines, PASSWORD), 0);
    }
}

#[test]
fn without_tls_the_log_warns_unless_everything_stays_on_this_computer() {
    keep_log();
    let read = |host: &str, security: &str, has_login: bool| {
        LOG.take();
        let var = |name: &str| {
            let value = match name {
                "MAIL_HOST" => host,
                "MAIL_SECURITY" => security,
                "MAIL_FROM" => "no-reply@example.com",
                "MAIL_USER" | "MAIL_PASSWORD" if has_login => PASSWORD,
                _ => return None,
            };
            Some(value.to_owned())
        };
        MailSettings::read(var).unwrap().unwrap();
        times(&logged(), "MAIL_SECURITY is none") == 1
    };
    assert!(read("mail.example.com", "none", false));
    assert!(read("192.0.2.1", "none", false));
    assert!(read("127.0.0.1", "none", true));
    for host in ["127.0.0.1", "localhost", "::1"] {
        assert!(!read(host, "none", false), "{host}");
    }
    assert!(!read("mail.example.com", "starttls", true));
    assert!(!read("mail.example.com", "tls", true));
}

/// All people behind such a proxy share the counts of one, and nobody would notice why they are refused.
#[tokio::test]
async fn the_log_says_once_that_a_proxy_is_not_named() {
    keep_log();
    let ask = json!({ "email": "sanka.a@example.com" });
    for (proxies, expected) in [("", 1), ("127.0.0.1", 0)] {
        let server = server_with(|config| {
            config.trusted_proxies = TrustedProxies::read(proxies).unwrap();
        });
        let server = server.await;
        LOG.take();
        let direct = Caller::default();
        let through_proxy = direct.clone().behind_proxy("198.51.100.7");
        for (caller, expected) in [
            (&direct, 0),
            (&through_proxy, expected),
            (&through_proxy, expected),
        ] {
            let path = "/api/password-resets";
            server
                .call(Method::POST, path, caller, Some(ask.clone()))
                .await;
            let lines = logged();
            assert_eq!(times(&lines, "TRUSTED_PROXIES"), expected, "{lines:#?}");
        }
        assert_eq!(times(&logged(), "peer=127.0.0.1"), expected);
    }
}

/// The same if the proxy is named, but does not say for whom it asks.
#[tokio::test]
async fn the_log_says_once_that_a_proxy_does_not_say_for_whom_it_asks() {
    keep_log();
    let ask = json!({ "email": "sanka.a@example.com" });
    let from = |line: &str| Caller::default().behind_proxy(line);
    for (callers, expected) in [
        (
            vec![from("198.51.100.7"), from("made up, 198.51.100.7")],
            None,
        ),
        (
            vec![from("198.51.100.7"), Caller::default()],
            Some("127.0.0.1"),
        ),
        (vec![from("unknown"), Caller::default()], Some("127.0.0.1")),
        // The second one of two proxies.
        (vec![from("10.0.0.5"), from("10.0.0.6")], Some("10.0.0.5")),
    ] {
        let server = server_with(|config| {
            config.trusted_proxies = TrustedProxies::read("127.0.0.1,10.0.0.0/8").unwrap();
        });
        let server = server.await;
        LOG.take();
        for caller in callers {
            let path = "/api/password-resets";
            server
                .call(Method::POST, path, caller, Some(ask.clone()))
                .await;
        }
        let lines = logged();
        let told = times(&lines, "does not say in X-Forwarded-For");
        assert_eq!(told, usize::from(expected.is_some()), "{lines:#?}");
        if let Some(proxy) = expected {
            assert_eq!(times(&lines, &format!("proxy={proxy}")), 1, "{lines:#?}");
        }
        assert_eq!(times(&lines, "TRUSTED_PROXIES"), 0, "{lines:#?}");
    }
}

/// The real program, with no variable of whoever runs the tests.
async fn program(arguments: &[&str], variables: &[(&str, &str)]) -> Output {
    let nowhere = tempfile::tempdir().unwrap();
    let mut program = program_in(nowhere.path());
    program
        .args(arguments)
        .env_clear()
        .env("WEB_ORIGIN", "http://localhost:5183")
        .envs(variables.iter().copied());
    let output = tokio::time::timeout(Duration::from_secs(20), program.output()).await;
    output.expect("it does not end").unwrap()
}

/// What it says when it refuses.
async fn refusal(arguments: &[&str], variables: &[(&str, &str)]) -> String {
    let output = program(arguments, variables).await;
    assert!(
        !output.status.success() && output.stdout.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stderr).unwrap()
}

/// Otherwise the tests write to the mail server of whoever runs them, if their temporary folder is below their `.env`.
#[tokio::test]
async fn no_test_reads_the_settings_of_whoever_runs_it() {
    let above = tempfile::tempdir().unwrap();
    let settings =
        "WEB_ORIGIN=http://localhost\nMAIL_HOST=127.0.0.1\nMAIL_PORT=1\nMAIL_FROM=a@example.com\n";
    std::fs::write(above.path().join(".env"), settings).unwrap();
    let folder = above.path().join("below");
    std::fs::create_dir(&folder).unwrap();
    let said = async |what: &str| {
        let mut program = program_in(&folder);
        if what == "without" {
            std::fs::remove_file(folder.join(".env")).unwrap();
        }
        let output = program.args(["mail-test", OWNER]).env_clear().output();
        String::from_utf8(output.await.unwrap().stderr).unwrap()
    };
    // This is what the program does for whoever runs it.
    let without = said("without").await;
    assert!(without.contains("接続できない"), "{without}");
    let with = said("with").await;
    assert!(with.contains("WEB_ORIGIN is not set"), "{with}");
}

/// Most of what stands in `.env` is secret, so whoever has to look for the mistake learns where it is and not what.
#[tokio::test]
async fn a_line_of_the_settings_that_cannot_be_read_is_named_by_its_number() {
    let folder = tempfile::tempdir().unwrap();
    let fine = "# letmein\n\nWEB_ORIGIN=http://localhost\nCONTACT='letmein\nand # letmein'\n\n";
    for (wrong, expected) in [
        (
            "MAIL_FROM_NAME=letmein somewhere\nMAIL_PORT=25\n",
            "line 7 of",
        ),
        (
            "MAIL_PORT=25\r\nMAIL_FROM_NAME=letmein somewhere # a\r\n",
            "line 8 of",
        ),
        ("letmein\n", "line 7 of"),
        ("# a comment\n\nMAIL_PASSWORD letmein", "line 9 of"),
        // The quote goes on to the end, over all lines after it.
        (
            "MAIL_PORT=25\nMAIL_PASSWORD=let'mein\nMAIL_USER=letmein\n",
            "line 8 of",
        ),
    ] {
        for begins in ["", "\u{feff}"] {
            let mut program = program_in(folder.path());
            std::fs::write(folder.path().join(".env"), format!("{begins}{fine}{wrong}")).unwrap();
            let output = program.args(["mail-test", OWNER]).env_clear().output();
            let said = String::from_utf8(output.await.unwrap().stderr).unwrap();
            assert!(said.contains(expected), "{wrong}: {said}");
            assert!(!said.contains("letmein"), "{said}");
        }
    }
    // Not all that goes wrong is a line.
    let mut program = program_in(folder.path());
    std::fs::write(folder.path().join(".env"), b"MAIL_USER=letmein\xff\n").unwrap();
    let output = program.args(["mail-test", OWNER]).env_clear().output();
    let said = String::from_utf8(output.await.unwrap().stderr).unwrap();
    assert!(
        said.contains("cannot read .env") && !said.contains("letmein"),
        "{said}"
    );
}

/// Somebody has to see it before the first person cannot register, and without a secret on the terminal.
#[tokio::test]
async fn a_setting_that_cannot_work_stops_the_start_and_is_named_without_its_value() {
    let fine = [
        ("MAIL_HOST", "letmein.example.com"),
        ("MAIL_FROM", "letmein@example.com"),
    ];
    let long = "letmein".repeat(30);
    for (variables, name) in [
        (
            vec![("MAIL_HOST", "letmein.example.com:587")],
            "MAIL_HOST has to be",
        ),
        (
            vec![("MAIL_HOST", "smtp://letmein.example.com")],
            "MAIL_HOST has to be",
        ),
        (
            vec![("MAIL_SECURITY", "letmein")],
            "MAIL_SECURITY has to be",
        ),
        (
            vec![("MAIL_SECURITY", "STARTTLS letmein")],
            "MAIL_SECURITY has to be",
        ),
        (vec![("MAIL_PORT", "letmein")], "MAIL_PORT has to be"),
        (vec![("MAIL_PORT", "0")], "MAIL_PORT has to be"),
        (vec![("MAIL_PORT", "65536")], "MAIL_PORT has to be"),
        (vec![("MAIL_FROM", "")], "MAIL_FROM is not set"),
        (vec![("MAIL_FROM", "letmein")], "MAIL_FROM has to be"),
        (
            vec![("MAIL_FROM", "letmein <a@example.com>")],
            "MAIL_FROM has to be",
        ),
        (vec![("MAIL_USER", "letmein")], "MAIL_PASSWORD is not"),
        (vec![("MAIL_PASSWORD", "letmein")], "MAIL_USER is not"),
        (
            vec![("MAIL_FROM_NAME", "letmein\nBcc: letmein")],
            "MAIL_FROM_NAME has to be",
        ),
        (vec![("CONTACT", &*long)], "CONTACT has to be"),
        (vec![("CONTACT", "letmein\nletmein")], "CONTACT has to be"),
    ] {
        let mut all = fine.to_vec();
        all.extend(&variables);
        let said = refusal(&[], &all).await;
        assert!(said.contains(name), "{variables:?}: {said}");
        assert!(!said.contains("letmein"), "{variables:?}: {said}");
    }
}

/// Meetings do not need mail. So the server starts all the same, and says it.
#[tokio::test]
async fn the_program_starts_without_its_mail_server() {
    let nowhere = [
        ("MAIL_HOST", "127.0.0.1"),
        ("MAIL_PORT", "1"),
        ("MAIL_SECURITY", "none"),
        ("MAIL_FROM", "no-reply@example.com"),
    ];
    starts_and_says(&nowhere, "the mail server does not work").await;
    starts_and_says(&[], "this server sends no mail").await;
}

async fn starts_and_says(variables: &[(&str, &str)], expected: &'static str) {
    let folder = tempfile::tempdir().unwrap();
    let mut program = program_in(folder.path());
    program
        .env_clear()
        .env("DATABASE_URL", new_database().await)
        .env("SERVER_ADDR", "127.0.0.1:0")
        .env("RECORDINGS_DIR", "recordings")
        .env("WEB_DIR", "web")
        .env("WEB_ORIGIN", "http://localhost:5183")
        .env("LIVEKIT_URL", "ws://127.0.0.1:1")
        .env("LIVEKIT_API_KEY", "key")
        .env("LIVEKIT_API_SECRET", "secret")
        .env("EGRESS_RECORDINGS_DIR", "/recordings")
        .env("EGRESS_PAGE_URL", "http://127.0.0.1:1/egress/")
        .envs(variables.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut running = program.spawn().unwrap();
    let line = |lines: BufReader<_>, wanted: &'static str| async move {
        let mut lines = lines.lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.contains(wanted) {
                return;
            }
        }
        panic!("it never says: {wanted}");
    };
    let out: BufReader<Box<dyn tokio::io::AsyncRead + Unpin>> =
        BufReader::new(Box::new(running.stdout.take().unwrap()));
    let log: BufReader<Box<dyn tokio::io::AsyncRead + Unpin>> =
        BufReader::new(Box::new(running.stderr.take().unwrap()));
    let both = async {
        line(out, "listening on http://").await;
        line(log, expected).await;
    };
    let both = tokio::time::timeout(Duration::from_secs(20), both).await;
    both.expect("it takes too long");
    running.kill().await.unwrap();
}

const OWNER: &str = "owner@example.com";

/// `mail-test` with the settings for this receiver.
fn test_settings(port: &str, security: &'static str) -> Vec<(&'static str, String)> {
    vec![
        ("MAIL_HOST", "127.0.0.1".into()),
        ("MAIL_PORT", port.into()),
        ("MAIL_SECURITY", security.into()),
        ("MAIL_FROM", "no-reply@example.com".into()),
        ("MAIL_USER", "meet".into()),
        // Nothing in it means anything on the way.
        ("MAIL_PASSWORD", "a/b+c=d#e%f $HOME letmein".into()),
        ("CONTACT", "help@example.com".into()),
    ]
}

fn as_text<'a>(variables: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    let variables = variables.iter();
    variables.map(|(name, value)| (*name, &**value)).collect()
}

/// A certificate of one's own counts if the operator says so, and the login goes out only once TLS has begun.
#[tokio::test]
async fn mail_test_sends_one_mail_and_says_what_came_back() {
    let plain = Receiver::start().await;
    let (starttls, one) = starttls_receiver("127.0.0.1").await;
    let (secure, other) = secure_receiver("127.0.0.1").await;
    let folder = tempfile::tempdir().unwrap();
    for (receiver, security, certificate) in [
        (&plain, "none", None),
        (&starttls, "starttls", Some(one)),
        (&secure, "tls", Some(other)),
    ] {
        let mut variables = test_settings(&receiver.port.to_string(), security);
        if let Some(certificate) = &certificate {
            let path = folder.path().join(security);
            std::fs::write(&path, certificate).unwrap();
            variables.push(("SSL_CERT_FILE", path.to_str().unwrap().to_owned()));
        }
        let output = program(&["mail-test", OWNER], &as_text(&variables)).await;
        assert!(output.status.success(), "{security}: {output:?}");
        let said = String::from_utf8(output.stdout).unwrap();
        let expected = "the mail server has taken the mail: 2.0.0 queued for owner@example.com\n";
        assert_eq!(said, expected);
        assert_eq!(receiver.count(), 1);
        let received = receiver.to(OWNER).pop().unwrap();
        assert_eq!(received.subject, "【clowdermeet】メールのテスト");
        assert_eq!(received.sender, "clowdermeet <no-reply@example.com>");
        let end = "clowdermeet\nhttp://localhost:5183\n問い合わせ先: help@example.com\n";
        assert!(received.text.ends_with(end), "{}", received.text);
        let login = Login {
            user: "meet".into(),
            password: "a/b+c=d#e%f $HOME letmein".into(),
            with_tls: certificate.is_some(),
        };
        assert!(!receiver.logins().is_empty());
        assert!(receiver.logins().iter().all(|sent| *sent == login));
    }
}

#[tokio::test]
async fn mail_test_says_how_far_it_came() {
    let plain = Receiver::start().await;
    let (secure, _) = secure_receiver("127.0.0.1").await;
    let (starttls, _) = starttls_receiver("127.0.0.1").await;
    let (elsewhere, trusted) = secure_receiver("other.test").await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("trusted.pem");
    std::fs::write(&path, trusted).unwrap();
    let path = path.to_str().unwrap();
    let port = |receiver: &Receiver| receiver.port.to_string();
    let polite = Manner::Polite;
    for (port, security, manner, expected) in [
        ("1".into(), "none", polite, ["接続できない", "refused"]),
        (
            port(&plain),
            "starttls",
            polite,
            ["接続できない", "STARTTLS is not supported"],
        ),
        (
            port(&secure),
            "tls",
            polite,
            ["証明書を確認できない", "invalid peer certificate"],
        ),
        (
            port(&starttls),
            "starttls",
            polite,
            ["証明書を確認できない", "invalid peer certificate"],
        ),
        // This one is trusted, but it is for another host.
        (
            port(&elsewhere),
            "tls",
            polite,
            ["証明書を確認できない", "not valid for name"],
        ),
        (
            port(&plain),
            "none",
            Manner::RefusesLogin,
            ["ログインできない", "535"],
        ),
        (
            port(&plain),
            "none",
            Manner::RefusesRecipient,
            ["宛先か送信元が断られた", "550"],
        ),
        (
            port(&plain),
            "none",
            Manner::NotNow,
            [
                "for now, so try again later (宛先か送信元が断られた)",
                "451",
            ],
        ),
    ] {
        plain.set(manner);
        let mut variables = test_settings(&port, security);
        variables.push(("SSL_CERT_FILE", path.to_owned()));
        let said = refusal(&["mail-test", OWNER], &as_text(&variables)).await;
        for expected in expected {
            assert!(said.contains(expected), "{expected}: {said}");
        }
        // Only one of the four says how far it came.
        let words = [
            "接続できない",
            "証明書を確認できない",
            "ログインできない",
            "断られた",
        ];
        assert_eq!(
            words.iter().filter(|word| said.contains(**word)).count(),
            1,
            "{said}"
        );
        assert!(!said.contains("letmein"), "{said}");
    }
    let everybody = [&plain, &secure, &starttls, &elsewhere];
    assert!(everybody.iter().all(|receiver| receiver.count() == 0));
    for receiver in [&secure, &starttls, &elsewhere] {
        assert_eq!(receiver.logins(), []);
    }

    let said = refusal(&["mail-test", OWNER], &[]).await;
    assert!(said.contains("MAIL_HOST is not set"), "{said}");
    plain.set(Manner::Polite);
    let variables = test_settings(&port(&plain), "none");
    let logins = plain.logins().len();
    for address in ["owner", "owner@127.0.0.1", "さとう@example.com"] {
        let said = refusal(&["mail-test", address], &as_text(&variables)).await;
        assert!(said.contains("no address"), "{address}: {said}");
    }
    assert_eq!(plain.logins().len(), logins, "nobody was asked for these");
}
