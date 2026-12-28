//! Registering, a new password by mail, a new address, and who may register, with a mailbox that keeps every mail.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use clowdermeet_protocol::*;
use clowdermeet_server::limits::TrustedProxies;
use clowdermeet_server::mail::SendFailure;
use futures_util::future::join_all;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgPool};

mod support;
use support::database::new_database;
use support::devices::*;
use support::fakes::*;
use support::mail::code_in;

type Answer = (StatusCode, Value);

const OK: (u16, &str) = (200, "");
const STARTED: (u16, &str) = (202, "");
const DONE: (u16, &str) = (204, "");
const INVALID: (u16, &str) = (400, "invalid_request");
const WEAK: (u16, &str) = (400, "weak_password");
const CODE_WRONG: (u16, &str) = (400, "code_wrong");
const LOGIN_FAILED: (u16, &str) = (401, "login_failed");
const LOGIN_REQUIRED: (u16, &str) = (401, "login_required");
const FORBIDDEN: (u16, &str) = (403, "forbidden");
const REGISTERING_CLOSED: (u16, &str) = (403, "registering_closed");
const LINK_NEEDED: (u16, &str) = (403, "link_needed");
const NOT_ALLOWED: (u16, &str) = (403, "address_not_allowed");
const NOT_FOUND: (u16, &str) = (404, "not_found");
const CONFLICT: (u16, &str) = (409, "conflict");
const TAKEN: (u16, &str) = (409, "address_taken");
const CODE_OVER: (u16, &str) = (410, "code_over");
const WAIT: (u16, &str) = (429, "too_many_attempts");
const TOO_OFTEN: (u16, &str) = (429, "too_often");
const NO_MAIL: (u16, &str) = (503, "mail_unavailable");

const EMAIL: &str = "sanka.a@example.com";
const NAME: &str = "参加者A";

const REGISTER: &str = "/api/registrations";
const RESET: &str = "/api/password-resets";
const OWN_ADDRESS: &str = "/api/account/email";

/// One of the two clients. Whatever gives a login has a route for each of them, and the rest is the same.
enum Client<'a> {
    Web(Browser<'a>),
    App(DesktopApp<'a>),
}

impl<'a> Client<'a> {
    fn both(server: &'a Server) -> [Self; 2] {
        [
            Self::Web(Browser::new(server)),
            Self::App(DesktopApp::new(server)),
        ]
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Answer {
        match self {
            Self::Web(browser) => browser.call(method, path, body).await,
            Self::App(app) => app.call(method, path, body).await,
        }
    }

    /// The first step, with the mark that the app has. The browser has its cookie.
    async fn begin(&self, path: &str, mut body: Value) -> Answer {
        if let Self::App(app) = self {
            body["mark"] = json!(*app.mark.borrow());
        }
        self.call(Method::POST, path, Some(body)).await
    }

    async fn register(&self, proof: &ProofToken, name: &str, password: &str) -> Answer {
        let body = json!({"proof": proof, "display_name": name, "password": password});
        match self {
            Self::Web(browser) => {
                let path = "/api/registrations/finish";
                browser.call(Method::POST, path, Some(body)).await
            }
            Self::App(app) => {
                let path = "/api/app-logins/registration";
                app.enter(Method::POST, path, body).await
            }
        }
    }

    async fn reset(&self, proof: &ProofToken, password: &str) -> Answer {
        let body = json!({"proof": proof, "password": password});
        match self {
            Self::Web(browser) => {
                let path = "/api/password-resets/finish";
                browser.call(Method::POST, path, Some(body)).await
            }
            Self::App(app) => {
                let path = "/api/app-logins/password-reset";
                app.enter(Method::POST, path, body).await
            }
        }
    }

    async fn change_address(&self, proof: &ProofToken, code: Option<&str>) -> Answer {
        let body = json!({"proof": proof, "code": code});
        self.call(Method::PUT, OWN_ADDRESS, Some(body)).await
    }

    async fn log_in(&self, email: &str, password: &str) -> Answer {
        match self {
            Self::Web(browser) => browser.log_in(email, password).await,
            Self::App(app) => app.log_in(email, password).await,
        }
    }

    fn login(&self) -> Caller {
        match self {
            Self::Web(browser) => browser.login(),
            Self::App(app) => app.login(),
        }
    }

    async fn is_in(&self) -> bool {
        code(&self.call(Method::GET, "/api/account", None).await) == OK
    }

    /// Whoever is logged in there.
    async fn account(&self) -> Account {
        let (status, value) = self.call(Method::GET, "/api/account", None).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        serde_json::from_value(value).unwrap()
    }
}

fn proof_in((status, value): Answer) -> ProofToken {
    assert_eq!(status, StatusCode::ACCEPTED, "{value}");
    let started: ProofStarted = serde_json::from_value(value).unwrap();
    assert!(started.needs_code);
    started.proof
}

async fn try_code(server: &Server, proof: &ProofToken, typed: &str) -> Answer {
    let body = json!({"proof": proof, "code": typed});
    server
        .call(Method::POST, "/api/proofs/code", (), Some(body))
        .await
}

async fn ask_for_another_mail(server: &Server, proof: &ProofToken) -> Answer {
    let body = json!({ "proof": proof });
    server
        .call(Method::POST, "/api/proofs/mail", (), Some(body))
        .await
}

/// The code of every proof that comes from `proof`.
const CODE: &str = "01234567";

/// A proof as the routes make it, but without a mail, so that no count stands in the way of the test.
async fn proof(
    server: &Server,
    purpose: &str,
    email: &str,
    account: Option<&AccountId>,
) -> ProofToken {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let token = format!("proof {}", COUNT.fetch_add(1, Relaxed));
    let add = "insert into proofs (token_hash, purpose, email, account_id, needs_code, code_hash,
             expires_at)
         values (sha256($1::bytea), $2, $3, $4, true, sha256($5::bytea),
             now() + interval '30 minutes')";
    let add = sqlx::query(add)
        .bind(token.as_bytes())
        .bind(purpose)
        .bind(email)
        .bind(account.map(|account| &account.0))
        .bind(format!("{token}:{CODE}").into_bytes());
    add.execute(&server.pool).await.unwrap();
    ProofToken(token)
}

/// The same after the right code.
async fn proven(
    server: &Server,
    purpose: &str,
    email: &str,
    account: Option<&AccountId>,
) -> ProofToken {
    let proof = proof(server, purpose, email, account).await;
    change_proof(server, &proof, "proven_at = now()").await;
    proof
}

async fn change_proof(server: &Server, proof: &ProofToken, change: &str) {
    let change = format!(
        "update proofs set {change} where token_hash = sha256('{}')",
        proof.0
    );
    assert_eq!(server.sql(&change).await, 1);
}

/// What a column of the proof has. None if the proof is gone.
async fn of_proof(server: &Server, proof: &ProofToken, what: &str) -> Option<i64> {
    let query = format!(
        "select ({what})::bigint from proofs where token_hash = sha256('{}')",
        proof.0
    );
    let query = sqlx::query_scalar(AssertSqlSafe(query));
    query.fetch_optional(&server.pool).await.unwrap()
}

/// Seconds until the proof is over.
const LEFT: &str = "extract(epoch from expires_at - now())";

fn is_about(seconds: Option<i64>, minutes: i64) -> bool {
    seconds.is_some_and(|seconds| (minutes * 60 - 20..=minutes * 60).contains(&seconds))
}

/// Who may register, as if an administrator had chosen it.
async fn let_register(server: &Server, who: &str, domains: &str) {
    let change = format!("update server_settings set registering = '{who}', domains = '{domains}'");
    server.sql(&change).await;
}

const LINKS: &str = "/api/registration-links";

async fn links(server: &Server, admin: impl Into<Caller>) -> Vec<RegistrationLinkEntry> {
    let list: RegistrationLinkList = server.ask(Method::GET, LINKS, admin, None).await;
    list.links
}

/// A link for registering, made on the page of the administrators.
async fn new_link(
    server: &Server,
    admin: impl Into<Caller>,
    max_uses: u32,
) -> (RegistrationLinkToken, RegistrationLinkEntry) {
    let body = Some(json!({ "max_uses": max_uses }));
    let made: RegistrationLinkCreated = server.ask(Method::POST, LINKS, admin, body).await;
    let token = RegistrationLinkToken::from_link(&made.url).unwrap();
    (token, made.link)
}

/// Ties a proof to a link, as the start with this link does.
async fn with_this_link(server: &Server, proof: &ProofToken, link: &RegistrationLinkEntry) {
    change_proof(server, proof, &format!("link_id = '{}'", link.id)).await;
}

/// Somebody with `PASSWORD`, logged in in this browser. Nobody has proven their address.
async fn unproven<'a>(server: &'a Server, email: &str, name: &str) -> (AccountId, Browser<'a>) {
    let (id, browser) = with_password(server, email, name).await;
    let options: LoginOptions = server.ask(Method::GET, "/api/login", (), None).await;
    if options.mail {
        // The news that the password was set. No test is about that one.
        server.mail.wait_for(email, 1).await;
        let mut kept = server.mail.kept.lock().unwrap();
        kept.retain(|mail| mail.to != email);
    }
    (id, browser)
}

/// The same with a proven address.
async fn person<'a>(server: &'a Server, email: &str, name: &str) -> (AccountId, Browser<'a>) {
    let (id, browser) = unproven(server, email, name).await;
    let prove = format!("update accounts set email_proven_at = now() where id = '{id}'");
    server.sql(&prove).await;
    (id, browser)
}

/// All accounts, proofs and links, to see that nothing has changed.
async fn everything(pool: &PgPool) -> String {
    let query = "select concat(
        (select string_agg(t::text, ' ' order by t::text) from accounts t), ' proofs ',
        (select string_agg(t::text, ' ' order by t::text) from proofs t), ' links ',
        (select string_agg(t::text, ' ' order by t::text) from registration_links t), ' logins ',
        (select string_agg(id, ' ' order by id) from logins))";
    sqlx::query_scalar(query).fetch_one(pool).await.unwrap()
}

/// Makes a change while `asking` waits for what `lock` has locked, so after it has looked at everything for the first
/// time.
async fn overtake<T>(
    server: &Server,
    lock: &str,
    change: &str,
    asking: impl Future<Output = T>,
) -> T {
    let mut first = server.pool.begin().await.unwrap();
    let lock = sqlx::query(AssertSqlSafe(lock.to_owned()));
    lock.execute(&mut *first).await.unwrap();
    let change = async {
        let waits = "select count(*) from pg_stat_activity
            where datname = current_database() and wait_event_type = 'Lock'";
        let somebody_waits = async || server.count(waits).await > 0;
        server.until("somebody waits", somebody_waits).await;
        let change = sqlx::raw_sql(AssertSqlSafe(change.to_owned()));
        change.execute(&mut *first).await.unwrap();
        first.commit().await.unwrap();
    };
    tokio::join!(asking, change).0
}

/// For `overtake`: whoever looks who has this address waits.
fn address_lock(email: &str) -> String {
    format!("select pg_advisory_xact_lock(hashtextextended('{email}', 0))")
}

// The way, from the start to the end.

#[tokio::test]
async fn registering_with_a_link_and_a_code() {
    let server = server().await;
    let admin = administrator(&server).await;
    let (link, _) = new_link(&server, &admin, 10).await;
    let (_, others) = person(&server, "sanka.e@example.com", "参加者E").await;
    for (n, client) in Client::both(&server).iter().enumerate() {
        let email = format!("sanka.{n}@example.com");
        // Somebody else is logged in there, as on a computer that several people use.
        client.log_in("sanka.e@example.com", PASSWORD).await;
        let before = client.login();

        let typed = format!(" Sanka.{n}@Example.com. ");
        let body = json!({"email": typed, "link": link});
        let proof = proof_in(client.begin(REGISTER, body).await);
        let mail = server.mail.wait_for(&email, 1).await;
        assert!(mail.subject.contains("登録の確認コード"));
        let answer = client.register(&proof, NAME, PASSWORD).await;
        assert_eq!(code(&answer), NOT_FOUND, "before the code");
        let sent = server.mail.code_for(&email, 1).await;
        assert_eq!(code(&try_code(&server, &proof, &sent.0).await), DONE);
        assert_eq!(client.account().await.display_name, "参加者E");

        let answer = client.register(&proof, " 参加者F ", PASSWORD).await;
        assert_eq!(code(&answer), OK, "{}", answer.1);
        let account = client.account().await;
        assert_eq!(
            (&*account.email, &*account.display_name),
            (&*email, "参加者F")
        );
        assert!(account.email_proven && !account.is_admin);
        if let Client::Web(_) = client {
            assert_eq!(answer.1, json!(account), "no login in the body");
        }
        // The new login has taken the place of the one that was there, and of no other.
        let answer = server.call(Method::GET, "/api/account", before, None).await;
        assert_eq!(code(&answer), LOGIN_REQUIRED);
        assert!(others.is_in().await);
        assert_eq!(links(&server, &admin).await[0].uses, n as u32 + 1);
        let answer = client.register(&proof, NAME, PASSWORD).await;
        assert_eq!(code(&answer), NOT_FOUND, "it is used up");
        for client in Client::both(&server) {
            assert_eq!(code(&client.log_in(&email, PASSWORD).await), OK);
        }
    }
    // Nothing else was sent to anybody.
    assert_eq!(server.mail.count(), 2);
}

#[tokio::test]
async fn a_new_password_by_mail() {
    let server = server().await;
    let (_, others) = person(&server, "sanka.e@example.com", "参加者E").await;
    for (n, client) in Client::both(&server).iter().enumerate() {
        let email = format!("sanka.{n}@example.com");
        let (id, first) = person(&server, &email, NAME).await;
        let app = DesktopApp::new(&server);
        assert_eq!(code(&app.log_in(&email, PASSWORD).await), OK);
        client.log_in("sanka.e@example.com", PASSWORD).await;
        let link = format!(
            "insert into password_links (token_hash, account_id, expires_at)
             values (sha256('link {n}'), '{id}', now() + interval '1 day')"
        );
        server.sql(&link).await;
        let other_proof = proven(&server, "reset", &email, Some(&id)).await;
        // Strangers have used the count of wrong passwords up.
        let stranger = Browser::new(&server);
        while code(&stranger.log_in(&email, WRONG).await) == LOGIN_FAILED {}
        assert_eq!(code(&stranger.log_in(&email, PASSWORD).await), WAIT);

        let proof = proof_in(client.begin(RESET, json!({ "email": email })).await);
        let mail = server.mail.wait_for(&email, 1).await;
        assert!(mail.subject.contains("パスワード再設定の確認コード"));
        assert_eq!(code(&client.reset(&proof, OTHER).await), NOT_FOUND);
        let sent = code_in(&mail.text).unwrap();
        assert_eq!(code(&try_code(&server, &proof, &sent).await), DONE);
        // Until now it is only a proof.
        assert!(first.is_in().await && app.is_in().await);

        for (password, expected) in [("short", INVALID), ("sanka.0-clowdermeet-1", WEAK)] {
            let password = password.replace('0', &n.to_string());
            assert_eq!(code(&client.reset(&proof, &password).await), expected);
        }
        let answer = client.reset(&proof, OTHER).await;
        assert_eq!(code(&answer), OK, "{}", answer.1);
        let account = client.account().await;
        assert_eq!((&account.id, account.email_proven), (&id, true));
        assert!(!first.is_in().await && !app.is_in().await);
        assert!(others.is_in().await);
        let marks = format!("select count(*) from known_browsers where account_id = '{id}'");
        assert_eq!(server.count(&marks).await, 1);
        assert_eq!(code(&stranger.log_in(&email, PASSWORD).await), LOGIN_FAILED);
        assert_eq!(code(&stranger.log_in(&email, OTHER).await), OK);
        for old in [&proof, &other_proof] {
            assert_eq!(
                code(&first_client(&server).reset(old, WRONG).await),
                NOT_FOUND
            );
        }
        let link = PasswordLinkToken(format!("link {n}"));
        assert_eq!(code(&first.use_link(&link, WRONG).await), NOT_FOUND);
        let mail = server.mail.wait_for(&email, 2).await;
        assert!(mail.subject.contains("パスワードが変更されました"));
    }
}

fn first_client(server: &Server) -> Client<'_> {
    Client::Web(Browser::new(server))
}

#[tokio::test]
async fn a_new_address() {
    let server = server().await;
    for (n, client) in Client::both(&server).iter().enumerate() {
        let (old, new) = (
            format!("sanka.{n}@example.com"),
            format!("sanka.{n}@example.test"),
        );
        let (id, first) = person(&server, &old, NAME).await;
        client.log_in(&old, PASSWORD).await;
        let for_old = proven(&server, "reset", &old, Some(&id)).await;

        let begin = async |password: Option<&str>| {
            let body = json!({"email": new, "current_password": password});
            client.begin(OWN_ADDRESS, body).await
        };
        assert_eq!(code(&begin(None).await), INVALID);
        assert_eq!(code(&begin(Some(WRONG)).await), LOGIN_FAILED);
        assert_eq!(server.mail.to(&new).len(), 0);
        let proof = proof_in(begin(Some(PASSWORD)).await);
        let mail = server.mail.wait_for(&new, 1).await;
        assert!(mail.subject.contains("メールアドレスの確認コード"));
        let sent = code_in(&mail.text).unwrap();
        // This code goes only with the change itself.
        assert_eq!(code(&try_code(&server, &proof, &sent).await), NOT_FOUND);
        assert_eq!(code(&client.change_address(&proof, None).await), INVALID);
        let wrong = if sent == CODE { "00000000" } else { CODE };
        let answer = client.change_address(&proof, Some(wrong)).await;
        assert_eq!(code(&answer), CODE_WRONG);
        assert_eq!(of_proof(&server, &proof, "tries").await, Some(1));
        assert_eq!(client.account().await.email, old);

        let answer = client.change_address(&proof, Some(&sent)).await;
        assert_eq!(code(&answer), OK, "{}", answer.1);
        let account = client.account().await;
        assert_eq!(answer.1, json!(account));
        assert_eq!((&account.id, &account.email), (&id, &new));
        assert!(account.email_proven);
        // Every login stays, but a code for a new password that went to the old mailbox is worth nothing any more.
        assert!(first.is_in().await);
        let answer = first_client(&server).reset(&for_old, OTHER).await;
        assert_eq!(code(&answer), NOT_FOUND);
        assert_eq!(code(&first.log_in(&old, PASSWORD).await), LOGIN_FAILED);
        assert_eq!(code(&first.log_in(&new, PASSWORD).await), OK);
        let mail = server.mail.wait_for(&old, 1).await;
        assert!(mail.subject.contains("メールアドレスが変更されました"));
        assert!(
            !mail.text.contains(&new),
            "the mailbox may be somebody else's"
        );
        let kept = format!(
            "select count(*) from former_addresses
             where account_id = '{id}' and email = '{old}' and proven_at is not null"
        );
        assert_eq!(server.count(&kept).await, 1);
    }
}

/// Whoever has had their account from before there was mail proves the address that they have. That needs no password,
/// because it goes to where it belongs.
#[tokio::test]
async fn proving_the_own_address() {
    let server = server().await;
    let begin = json!({"email": " Sanka.A@Example.com "});
    let (id, browser) = unproven(&server, EMAIL, NAME).await;
    let client = Client::Web(browser);
    // Without that no new password goes there: it was only typed as a name to log in with.
    let reset = proof_in(client.begin(RESET, json!({ "email": EMAIL })).await);
    let mail = server.mail.wait_for(EMAIL, 1).await;
    assert!(mail.subject.contains("メールでは再設定できません"));
    assert_eq!(code_in(&mail.text), None);

    let proof = proof_in(client.begin(OWN_ADDRESS, begin).await);
    let sent = server.mail.code_for(EMAIL, 2).await;
    let answer = client.change_address(&proof, Some(&sent.0)).await;
    assert_eq!(code(&answer), OK, "{}", answer.1);
    let account = client.account().await;
    assert_eq!((&*account.email, account.email_proven), (EMAIL, true));
    assert_eq!(
        server.count("select count(*) from former_addresses").await,
        0
    );
    assert_eq!(server.mail.count(), 2, "nothing has changed for anybody");

    // Now it does, and not with what was begun before.
    let left = of_proof(&server, &reset, "num_nonnulls(account_id, proven_at)").await;
    assert_eq!(left, Some(0));
    let proof = proven(&server, "reset", EMAIL, Some(&id)).await;
    assert_eq!(code(&client.reset(&proof, OTHER).await), OK);
}

/// That start needs no password. So it must not do for an address that is another one by then. Here the account gets a
/// new one between the look at its address and the proof.
#[tokio::test]
async fn a_proof_for_the_own_address_gives_no_former_one_back() {
    let server = server().await;
    let (id, browser) = person(&server, EMAIL, NAME).await;
    let client = Client::Web(browser);
    let row = format!("select from accounts where id = '{id}' for update");
    let change = format!("update accounts set email = 'new@example.com' where id = '{id}'");
    let begin = client.begin(OWN_ADDRESS, json!({ "email": EMAIL }));
    let proof = proof_in(overtake(&server, &row, &change, begin).await);
    let sent = server.mail.code_for(EMAIL, 1).await;
    let answer = client.change_address(&proof, Some(&sent.0)).await;
    assert_eq!(code(&answer), NOT_FOUND, "{}", answer.1);
    assert_eq!(client.account().await.email, "new@example.com");
}

/// The first administrator comes in with a command, and nobody has proven that address either.
#[tokio::test]
async fn an_administrator_from_before_gets_no_password_by_mail_either() {
    let server = server().await;
    server.store.admin_link(EMAIL, NAME).await.unwrap();
    let client = first_client(&server);
    proof_in(client.begin(RESET, json!({ "email": EMAIL })).await);
    let mail = server.mail.wait_for(EMAIL, 1).await;
    assert!(mail.subject.contains("メールでは再設定できません"));
    let id = "select id from accounts";
    let id: String = sqlx::query_scalar(id)
        .fetch_one(&server.pool)
        .await
        .unwrap();
    // Not even with a proof that is there somehow.
    let proof = proven(&server, "reset", EMAIL, Some(&AccountId(id))).await;
    assert_eq!(code(&client.reset(&proof, OTHER).await), NOT_FOUND);
}

// The code.

#[tokio::test]
async fn a_code_can_be_typed_in_several_ways() {
    let server = server().await;
    let forms = [
        " 0123-4567 ",
        "0123 4567",
        "０１２３　４５６７",
        "0123‐4567",
        "0123ー4567",
        "01234567\n",
    ];
    for typed in forms {
        let proof = proof(&server, "register", EMAIL, None).await;
        assert_eq!(
            code(&try_code(&server, &proof, typed).await),
            DONE,
            "{typed:?}"
        );
    }
    for typed in ["", "1234567", "0123456", "012345670", "abcdefgh"] {
        let proof = proof(&server, "register", EMAIL, None).await;
        let answer = try_code(&server, &proof, typed).await;
        assert_eq!(code(&answer), CODE_WRONG, "{typed:?}");
    }
}

#[tokio::test]
async fn a_code_has_five_tries() {
    let server = server().await;
    let last = proof(&server, "register", "sanka.b@example.com", None).await;
    let proof = proof(&server, "register", EMAIL, None).await;
    for n in 1..=5 {
        // The last one says at once that no other can be right any more.
        let expected = if n < 5 { CODE_WRONG } else { CODE_OVER };
        let answer = try_code(&server, &proof, "76543210").await;
        assert_eq!(code(&answer), expected, "{n}");
        let typed = if n < 5 { "76543210" } else { CODE };
        let answer = try_code(&server, &last, typed).await;
        let expected = if n < 5 { CODE_WRONG } else { DONE };
        assert_eq!(code(&answer), expected, "{n}");
    }
    for typed in [CODE, "76543210"] {
        assert_eq!(code(&try_code(&server, &proof, typed).await), CODE_OVER);
    }
    assert_eq!(of_proof(&server, &proof, "tries").await, Some(5));

    // Another mail has another code, and it can be tried as often. The one before is worth nothing.
    let answer = ask_for_another_mail(&server, &proof).await;
    assert_eq!(code(&answer), DONE, "{}", answer.1);
    let sent = server.mail.code_for(EMAIL, 1).await;
    assert_eq!(code(&try_code(&server, &proof, CODE).await), CODE_WRONG);
    assert_eq!(code(&try_code(&server, &proof, &sent.0).await), DONE);
    // From a second tab.
    assert_eq!(code(&try_code(&server, &proof, &sent.0).await), DONE);
    for _ in 0..6 {
        assert_eq!(code(&try_code(&server, &proof, CODE).await), CODE_WRONG);
    }
    assert_eq!(code(&try_code(&server, &proof, &sent.0).await), DONE);
    assert_eq!(
        of_proof(&server, &proof, "tries").await,
        Some(2),
        "nothing is counted"
    );
    assert_eq!(code(&ask_for_another_mail(&server, &proof).await), CONFLICT);
    server.some_rounds().await;
    assert_eq!(server.mail.count(), 1);
}

/// The count comes first and the comparison after it.
#[tokio::test]
async fn twelve_tries_at_the_same_moment_count_five() {
    let server = server().await;
    for _ in 0..5 {
        let proof = proof(&server, "reset", EMAIL, None).await;
        let tries = (0..12).map(|n| {
            let typed = format!("7654321{}", n % 10);
            let (server, proof) = (&server, &proof);
            async move { code(&try_code(server, proof, &typed).await).1.to_owned() }
        });
        let answers = join_all(tries).await;
        let wrong = answers.iter().filter(|code| *code == "code_wrong").count();
        let over = answers.iter().filter(|code| *code == "code_over").count();
        assert_eq!((wrong, over), (4, 8));
        assert_eq!(code(&try_code(&server, &proof, CODE).await), CODE_OVER);
    }
}

#[tokio::test]
async fn a_code_belongs_to_its_proof() {
    let server = server().await;
    let (first, second) = (
        proof(&server, "register", EMAIL, None).await,
        proof(&server, "register", EMAIL, None).await,
    );
    change_proof(&server, &second, "code_hash = sha256('another code')").await;
    assert_eq!(code(&try_code(&server, &second, CODE).await), CODE_WRONG);
    let nobodys = ProofToken("00".repeat(32));
    assert_eq!(code(&try_code(&server, &nobodys, CODE).await), NOT_FOUND);
    // A stranger who begins with the same address disturbs nobody.
    assert_eq!(code(&try_code(&server, &first, CODE).await), DONE);
}

#[tokio::test]
async fn a_proof_is_over_after_a_while() {
    let server = server().await;
    let client = first_client(&server);
    let body = json!({"email": EMAIL, "link": null});
    let_register(&server, "anybody", "{}").await;
    let begun = proof_in(client.begin(REGISTER, body).await);
    assert!(is_about(of_proof(&server, &begun, LEFT).await, 30));

    // Half an hour for the code, and then again for the name and the password.
    let next = proof(&server, "register", "sanka.b@example.com", None).await;
    let nearly_over = "expires_at = now() + interval '1 minute'";
    change_proof(&server, &next, nearly_over).await;
    assert_eq!(code(&try_code(&server, &next, CODE).await), DONE);
    assert!(is_about(of_proof(&server, &next, LEFT).await, 30));
    // Not once more for whoever sends the code again.
    change_proof(&server, &next, nearly_over).await;
    assert_eq!(code(&try_code(&server, &next, CODE).await), DONE);
    assert!(is_about(of_proof(&server, &next, LEFT).await, 1));

    // Never beyond three hours from the start.
    let long_ago = "created_at = now() - interval '170 minutes'";
    let asked = proof(&server, "register", "sanka.c@example.com", None).await;
    change_proof(&server, &asked, long_ago).await;
    assert_eq!(code(&ask_for_another_mail(&server, &asked).await), DONE);
    assert!(is_about(of_proof(&server, &asked, LEFT).await, 10));
    let typed = proof(&server, "register", "sanka.d@example.com", None).await;
    change_proof(&server, &typed, long_ago).await;
    assert_eq!(code(&try_code(&server, &typed, CODE).await), DONE);
    assert!(is_about(of_proof(&server, &typed, LEFT).await, 10));

    let (id, browser) = person(&server, "sanka.e@example.com", NAME).await;
    let reset = proven(&server, "reset", "sanka.e@example.com", Some(&id)).await;
    let change = proven(&server, "change", "sanka.f@example.com", Some(&id)).await;
    for proof in [&begun, &next, &reset, &change] {
        change_proof(&server, proof, "expires_at = now()").await;
        assert_eq!(code(&try_code(&server, proof, CODE).await), NOT_FOUND);
        assert_eq!(code(&ask_for_another_mail(&server, proof).await), NOT_FOUND);
    }
    let answer = client.register(&next, NAME, PASSWORD).await;
    assert_eq!(code(&answer), NOT_FOUND);
    assert_eq!(code(&client.reset(&reset, OTHER).await), NOT_FOUND);
    let answer = Client::Web(browser)
        .change_address(&change, Some(CODE))
        .await;
    assert_eq!(code(&answer), NOT_FOUND);
}

/// What the client does with a proof that needs no code, or a request that leaves something out.
#[tokio::test]
async fn a_proof_without_a_code_has_nothing_to_type() {
    let server = server().await;
    let proof = proof(&server, "register", EMAIL, None).await;
    change_proof(&server, &proof, "needs_code = false, code_hash = null").await;
    assert_eq!(code(&try_code(&server, &proof, CODE).await), NOT_FOUND);
    assert_eq!(
        code(&ask_for_another_mail(&server, &proof).await),
        NOT_FOUND
    );
}

// What a proof is good for.

/// Otherwise a proof for the own address, which needs no password, would do for a new password.
#[tokio::test]
async fn a_proof_is_good_for_one_purpose() {
    let server = server().await;
    let_register(&server, "anybody", "{}").await;
    let (id, browser) = person(&server, EMAIL, NAME).await;
    let (other, _) = person(&server, "sanka.b@example.com", "参加者B").await;
    let [web, app] = Client::both(&server);
    let own = Client::Web(browser);
    for purpose in ["register", "reset", "change"] {
        for email in [EMAIL, "new@example.com"] {
            for is_proven in [true, false] {
                let account = (purpose != "register").then_some(&id);
                let proof = match is_proven {
                    true => proven(&server, purpose, email, account).await,
                    false => proof(&server, purpose, email, account).await,
                };
                let before = everything(&server.pool).await;
                let what = format!("{purpose} {email} {is_proven}");
                if purpose != "register" {
                    for client in [&web, &app] {
                        let answer = client.register(&proof, NAME, OTHER).await;
                        assert_eq!(code(&answer), NOT_FOUND, "{what}");
                    }
                }
                if purpose != "reset" {
                    for client in [&web, &app, &own] {
                        assert_eq!(
                            code(&client.reset(&proof, OTHER).await),
                            NOT_FOUND,
                            "{what}"
                        );
                    }
                }
                if purpose != "change" {
                    let answer = own.change_address(&proof, Some(CODE)).await;
                    assert_eq!(code(&answer), NOT_FOUND, "{what}");
                } else {
                    let answer = try_code(&server, &proof, CODE).await;
                    assert_eq!(code(&answer), NOT_FOUND, "{what}");
                }
                assert_eq!(everything(&server.pool).await, before, "{what}");
            }
        }
    }
    assert_eq!(code(&own.log_in(EMAIL, PASSWORD).await), OK);

    // That of another account is none here either.
    for proof in [
        proof(&server, "change", "new@example.com", Some(&other)).await,
        proven(&server, "change", "new@example.com", Some(&other)).await,
    ] {
        let before = everything(&server.pool).await;
        let answer = own.change_address(&proof, Some(CODE)).await;
        assert_eq!(code(&answer), NOT_FOUND);
        assert_eq!(everything(&server.pool).await, before);
        // Nor for whoever is not logged in.
        let answer = web.change_address(&proof, Some(CODE)).await;
        assert_eq!(code(&answer), LOGIN_REQUIRED);
    }
}

// At the end.

#[tokio::test]
async fn of_two_who_finish_at_the_same_moment_one_counts() {
    let server = server().await;
    let_register(&server, "anybody", "{}").await;
    for n in 0..5 {
        let email = format!("sanka.{n}@example.com");
        let [first, second] = Client::both(&server);
        let same = proven(&server, "register", &email, None).await;
        // Whoever has the mailbox can have begun twice.
        let other = match n % 2 {
            0 => same.clone(),
            _ => proven(&server, "register", &email, None).await,
        };
        let answers = tokio::join!(
            first.register(&same, "参加者A", PASSWORD),
            second.register(&other, "参加者B", OTHER),
        );
        let mut found = [code(&answers.0), code(&answers.1)];
        found.sort_unstable();
        assert_eq!(found[0], OK, "{} {}", answers.0.1, answers.1.1);
        assert!([TAKEN, NOT_FOUND].contains(&found[1]), "{found:?}");
        assert_ne!(first.is_in().await, second.is_in().await);
        let accounts = format!("select count(*) from accounts where email = '{email}'");
        assert_eq!(server.count(&accounts).await, 1);

        let id = "select id from accounts where email = $1";
        let id = sqlx::query_scalar(id).bind(&email);
        let id = AccountId(id.fetch_one(&server.pool).await.unwrap());
        let [first, second] = Client::both(&server);
        let same = proven(&server, "reset", &email, Some(&id)).await;
        let other = match n % 2 {
            0 => same.clone(),
            _ => proven(&server, "reset", &email, Some(&id)).await,
        };
        let answers = tokio::join!(first.reset(&same, PASSWORD), second.reset(&other, OTHER));
        let mut found = [code(&answers.0), code(&answers.1)];
        found.sort_unstable();
        assert_eq!(found, [OK, NOT_FOUND], "round {n}");
        assert_ne!(first.is_in().await, second.is_in().await);
    }
}

/// Refused by what everybody may know, and before the server works out a hash for them. Afterwards everything is as it
/// was, so the same proof does it as soon as the reason has gone.
#[tokio::test]
async fn a_refusal_at_the_end_uses_nothing_up() {
    let server = server().await;
    let admin = administrator(&server).await;
    let client = first_client(&server);
    let proof = proven(&server, "register", EMAIL, None).await;
    let refused = async |expected: (u16, &str), what: &str| {
        let before = (
            everything(&server.pool).await,
            server.app.passwords.hashes(),
        );
        let answer = client.register(&proof, NAME, PASSWORD).await;
        assert_eq!(code(&answer), expected, "{what}: {}", answer.1);
        let after = (
            everything(&server.pool).await,
            server.app.passwords.hashes(),
        );
        assert_eq!(after, before, "{what}");
    };
    refused(LINK_NEEDED, "without a link").await;
    let_register(&server, "domains", "{example.test}").await;
    refused(NOT_ALLOWED, "another domain").await;
    let_register(&server, "nobody", "{}").await;
    refused(REGISTERING_CLOSED, "closed").await;

    let (_, link) = new_link(&server, &admin, 1).await;
    with_this_link(&server, &proof, &link).await;
    refused(REGISTERING_CLOSED, "closed, with a link").await;
    let_register(&server, "link", "{}").await;
    server.sql("update registration_links set uses = 1").await;
    refused(LINK_NEEDED, "with a link that is used up").await;
    let_register(&server, "domains", "{example.test}").await;
    refused(LINK_NEEDED, "the same, and another domain").await;
    let over = "update registration_links set uses = 0, expires_at = now()";
    server.sql(over).await;
    refused(LINK_NEEDED, "with an old link").await;
    let works = "update registration_links set expires_at = now() + interval '1 day'";
    server.sql(works).await;
    let id = add_account(&server.pool, EMAIL, "参加者B").await;
    refused(TAKEN, "somebody has the address").await;
    server
        .sql(&format!("delete from accounts where id = '{id}'"))
        .await;

    let hashes = server.app.passwords.hashes();
    let long = "あ".repeat(65);
    for (name, password, expected) in [
        ("", PASSWORD, INVALID),
        (&long, PASSWORD, INVALID),
        ("\u{202E}B者加参", PASSWORD, INVALID),
        (NAME, "short", INVALID),
        (NAME, "passwordpassword", WEAK),
        (NAME, "sanka.a-clowdermeet-1", WEAK),
        (NAME, EMAIL, WEAK),
    ] {
        let answer = client.register(&proof, name, password).await;
        assert_eq!(code(&answer), expected, "{name:?} {password}");
    }
    assert_eq!(server.app.passwords.hashes(), hashes);
    assert_eq!(links(&server, &admin).await[0].uses, 0);
    let answer = client.register(&proof, NAME, PASSWORD).await;
    assert_eq!(code(&answer), OK, "{}", answer.1);
    assert_eq!(
        links(&server, &admin).await.len(),
        0,
        "it was for one person"
    );
}

/// The same for a new password.
#[tokio::test]
async fn a_new_password_that_cannot_be_set_costs_no_hash() {
    let server = server().await;
    let client = first_client(&server);
    let (id, _) = person(&server, EMAIL, NAME).await;
    for change in [
        "disabled = true",
        "email_proven_at = null",
        "email = 'other@example.com'",
    ] {
        let proof = proven(&server, "reset", EMAIL, Some(&id)).await;
        server.sql(&format!("update accounts set {change}")).await;
        let hashes = server.app.passwords.hashes();
        let answer = client.reset(&proof, OTHER).await;
        assert_eq!(code(&answer), NOT_FOUND, "{change}");
        assert_eq!(server.app.passwords.hashes(), hashes, "{change}");
        let as_before = format!(
            "update accounts set disabled = false, email = '{EMAIL}', email_proven_at = now()"
        );
        server.sql(&as_before).await;
        // The proof is still good.
        assert_eq!(code(&client.reset(&proof, "short").await), INVALID);
        assert_eq!(code(&client.reset(&proof, OTHER).await), OK);
    }
}

/// The same for what changes between the first look and the last one.
#[tokio::test]
async fn whatever_changes_before_the_end_counts() {
    let server = server().await;
    let admin = administrator(&server).await;
    let client = first_client(&server);
    let (_, link) = new_link(&server, &admin, 1).await;
    let as_before = format!(
        "update server_settings set registering = 'link';
         update registration_links set uses = 0, expires_at = now() + interval '1 day';
         delete from accounts where id <> '{}'",
        admin.id()
    );
    let somebody = format!(
        "insert into accounts (id, email, display_name) values ('b', '{EMAIL}', '参加者B')"
    );
    for (change, expected) in [
        (&*somebody, TAKEN),
        (
            "update server_settings set registering = 'nobody'",
            REGISTERING_CLOSED,
        ),
        ("update registration_links set uses = 1", LINK_NEEDED),
        (
            "update registration_links set expires_at = now()",
            LINK_NEEDED,
        ),
        ("delete from proofs", NOT_FOUND),
        ("update proofs set expires_at = now()", NOT_FOUND),
    ] {
        let proof = proven(&server, "register", EMAIL, None).await;
        with_this_link(&server, &proof, &link).await;
        let finish = client.register(&proof, NAME, PASSWORD);
        let answer = overtake(&server, &address_lock(EMAIL), change, finish).await;
        assert_eq!(code(&answer), expected, "{change}");
        assert!(!client.is_in().await);
        let used = server
            .count("select sum(uses) from registration_links")
            .await;
        assert_eq!(used, i64::from(change.contains("uses = 1")), "{change}");
        let left = i64::from(!change.contains("proofs"));
        let proofs = "select count(*) from proofs where expires_at > now()";
        assert_eq!(server.count(proofs).await, left, "{change}");
        let accounts = 1 + i64::from(expected == TAKEN);
        assert_eq!(
            server.count("select count(*) from accounts").await,
            accounts
        );
        server.sql("delete from proofs").await;
        sqlx::raw_sql(AssertSqlSafe(as_before.clone()))
            .execute(&server.pool)
            .await
            .unwrap();
    }

    let (id, _) = person(&server, EMAIL, NAME).await;
    let hash = "select password_hash from accounts where id = $1";
    let hash = async || -> String {
        let hash = sqlx::query_scalar(hash).bind(&id.0);
        hash.fetch_one(&server.pool).await.unwrap()
    };
    let before = hash().await;
    let row = format!("select from accounts where id = '{id}' for no key update");
    for change in [
        "delete from proofs",
        "update accounts set disabled = true",
        "update accounts set email = id",
        "update accounts set email_proven_at = null",
    ] {
        let proof = proven(&server, "reset", EMAIL, Some(&id)).await;
        let finish = client.reset(&proof, OTHER);
        let answer = overtake(&server, &row, change, finish).await;
        assert_eq!(code(&answer), NOT_FOUND, "{change}");
        assert!(!client.is_in().await);
        assert_eq!(hash().await, before);
        let as_before = format!(
            "update accounts set disabled = false, email = '{EMAIL}', email_proven_at = now()
             where id = '{id}'"
        );
        server.sql(&as_before).await;
    }
}

/// A deadlock would only show as an answer that takes a second longer, because the server runs such a transaction again.
/// Here PostgreSQL waits for a minute before it ends one, so that nobody can overlook it.
async fn server_that_hangs_in_a_deadlock() -> Server {
    let database = new_database().await;
    let (_, name) = database.rsplit_once('/').unwrap();
    let pool = PgPool::connect(&database).await.unwrap();
    let wait = format!("alter database {name} set deadlock_timeout = '1min'");
    let wait = sqlx::query(AssertSqlSafe(wait)).execute(&pool);
    wait.await.unwrap();
    start(|_| {}, database).await
}

async fn in_time<T>(what: &str, asking: impl Future<Output = T>) -> T {
    let answer = tokio::time::timeout(Duration::from_secs(20), asking).await;
    answer.unwrap_or_else(|_| panic!("{what}: they wait for each other"))
}

/// 停止する takes the links of somebody back while somebody else registers with one of them.
#[tokio::test]
async fn an_administrator_is_stopped_while_somebody_registers_with_their_link() {
    let server = server_that_hangs_in_a_deadlock().await;
    let admin = administrator(&server).await;
    let mut registered = 0;
    for n in 0..40 {
        let maker = administrator(&server).await;
        let (_, link) = new_link(&server, &maker, 10).await;
        let email = format!("new{n}@example.com");
        let proof = proven(&server, "register", &email, None).await;
        with_this_link(&server, &proof, &link).await;
        // Another one of theirs is under way with the same link.
        let waiting = proven(&server, "register", "waiting@example.com", None).await;
        with_this_link(&server, &waiting, &link).await;
        let device = device();
        let register = server
            .store
            .register(&proof, true, NAME, "of no password", &device, HOUR);
        let path = format!("/api/accounts/{}", maker.id());
        let stop = Some(json!({"disabled": true}));
        let stop = server.call(Method::PUT, &path, &admin, stop);
        let both = at_the_same_moment(n, register, stop);
        let (entered, stopped) = in_time("stopping", both).await;
        assert_eq!(code(&stopped), OK, "round {n}: {}", stopped.1);
        registered += i64::from(entered.unwrap().is_ok());
        assert_eq!(links(&server, &admin).await.len(), 0);
        let accounts = "select count(*) from accounts where email like 'new%'";
        assert_eq!(server.count(accounts).await, registered);
    }
    assert!(registered > 0 && registered < 40, "{registered} of 40");
}

/// Two locks for addresses, one for the account and some rows, and everybody wants them at once.
#[tokio::test]
async fn nobody_waits_for_each_other_in_a_circle() {
    let server = server_that_hangs_in_a_deadlock().await;
    let admin = administrator(&server).await;
    let host = server.account().await;
    let one = server.account().await;
    let two = administrator(&server).await;
    let (id_one, id_two) = (one.id(), two.id());
    let mut counts = [0; 3];
    for n in 0..30 {
        // The two swap their addresses, and somebody new wants one of them as well.
        let emails = [format!("a{n}@example.com"), format!("z{n}@example.com")];
        for (id, email) in [(id_one, &emails[0]), (id_two, &emails[1])] {
            let set = format!(
                "update accounts set email = '{email}', disabled = false, email_proven_at = now(),
                     is_admin = '{id}' = '{id_two}' where id = '{id}'"
            );
            server.sql(&set).await;
        }
        let (login_one, login_two) = (
            server
                .store
                .make_password_link(id_one)
                .await
                .unwrap()
                .unwrap(),
            server
                .store
                .make_password_link(id_two)
                .await
                .unwrap()
                .unwrap(),
        );
        let device = device();
        let enter = async |link| {
            let entered = server
                .store
                .use_password_link(link, "of no password", &device, HOUR);
            entered.await.unwrap().unwrap()
        };
        let two = enter(&login_two).await;
        enter(&login_one).await;
        let (_, link) = new_link(&server, Caller::login(&two.login.0), 10).await;
        let next = format!("new{n}@example.com");
        let for_one = proven(&server, "change", &emails[1], Some(id_one)).await;
        let for_two = proven(&server, "change", &next, Some(id_two)).await;
        let new = proven(&server, "register", &emails[0], None).await;
        with_this_link(&server, &new, &link).await;
        let reset = proven(&server, "reset", &emails[1], Some(id_two)).await;

        let list = [&emails[1], &emails[0], &next];
        let list = list.map(|email| json!({"email": email, "co_host": false}));
        let after = |steps: u64| tokio::time::sleep(Duration::from_micros(300 * steps));
        let everybody = async {
            tokio::join!(
                async {
                    after(n % 5).await;
                    server
                        .store
                        .change_address(id_one, &for_one)
                        .await
                        .unwrap()
                        .is_ok()
                },
                async {
                    after(n % 3).await;
                    server
                        .store
                        .change_address(id_two, &for_two)
                        .await
                        .unwrap()
                        .is_ok()
                },
                async {
                    after(n % 4).await;
                    let store = &server.store;
                    let new = store.register(&new, true, NAME, "none", &device, HOUR);
                    new.await.unwrap().is_ok()
                },
                async {
                    after(n % 6).await;
                    let store = &server.store;
                    let reset = store.reset_password(&reset, "none", &device, HOUR);
                    reset.await.unwrap();
                },
                async {
                    after(n % 7).await;
                    let stop = store_update(&server, &admin, id_two, Some(n % 2 == 0));
                    stop.await;
                },
                server.create(&host, json!({ "invited": list })),
                ask_for_another_mail(&server, &for_one),
            )
        };
        let answers = in_time(&format!("round {n}"), everybody).await;
        for (count, is_ok) in counts.iter_mut().zip([answers.0, answers.1, answers.2]) {
            *count += u32::from(is_ok);
        }
        // Whoever is invited by an address that has an account now is on the list as this account.
        let lost = "select count(*) from invited join accounts using (email)
            where account_id is null and email_proven_at is not null";
        assert_eq!(server.count(lost).await, 0, "round {n}");
        server.sql("delete from proofs").await;
    }
    assert!(counts[1] > 0, "{counts:?}");
}

/// The command works beside a server that is running, for the same account and the same address.
#[tokio::test]
async fn an_address_is_changed_by_the_person_and_by_the_command_at_once() {
    let server = server_that_hangs_in_a_deadlock().await;
    let somebody = server.account().await;
    let id = somebody.id();
    let mut by_the_person = 0;
    for n in 0..60 {
        let [before, wanted, given] =
            ["before", "wanted", "given"].map(|kind| format!("{kind}{n}@example.com"));
        server
            .sql(&format!(
                "update accounts set email = '{before}' where id = '{id}'"
            ))
            .await;
        let proof = proven(&server, "change", &wanted, Some(id)).await;
        let store = &server.store;
        let both = at_the_same_moment(
            10 + n / 3,
            store.change_address(id, &proof),
            store.set_address(&before, &given),
        );
        let (person, command) = in_time("one address", both).await;
        let (person, command) = (person.unwrap().is_ok(), command.unwrap().is_ok());
        assert_ne!(person, command, "round {n}");
        let has = if person { wanted } else { given };
        let has = format!("select count(*) from accounts where id = '{id}' and email = '{has}'");
        assert_eq!(server.count(&has).await, 1, "round {n}");
        by_the_person += u32::from(person);
    }
    assert!(
        by_the_person > 0 && by_the_person < 60,
        "{by_the_person} of 60"
    );
}

async fn store_update(server: &Server, admin: &Somebody, id: &AccountId, disabled: Option<bool>) {
    let updated = server
        .store
        .update_account(&admin.login, id, disabled, None);
    updated.await.unwrap().unwrap();
}

/// Two people have begun to change to the same address. Whoever is first has it.
#[tokio::test]
async fn two_people_change_to_the_same_address() {
    let server = server().await;
    for n in 0..5 {
        let (a, b) = (server.account().await, server.account().await);
        let email = format!("new{n}@example.com");
        let first = proven(&server, "change", &email, Some(a.id())).await;
        let second = proven(&server, "change", &email, Some(b.id())).await;
        let change = async |who: &Somebody, proof: &ProofToken| {
            let body = json!({"proof": proof, "code": CODE});
            let answer = server.call(Method::PUT, OWN_ADDRESS, who, Some(body)).await;
            (code(&answer).0, code(&answer).1.to_owned())
        };
        let answers = tokio::join!(change(&a, &first), change(&b, &second));
        let mut found = [answers.0.0, answers.1.0];
        found.sort_unstable();
        assert_eq!(found, [200, 409], "round {n}: {answers:?}");
        // Nothing of the other one is used up: their address is the same, and so is the proof.
        let (loser, proof) = if answers.0.0 == 409 {
            (&a, &first)
        } else {
            (&b, &second)
        };
        assert_eq!(
            change(loser, proof).await,
            (409, "address_taken".to_owned())
        );
        let account: Account = server.ask(Method::GET, "/api/account", loser, None).await;
        assert_eq!(account, loser.account);
    }
}

/// Every way in which somebody takes an account back kills what an intruder has under way.
#[tokio::test]
async fn what_ends_the_proofs_of_an_account() {
    for way in [
        "a changed password",
        "a changed password in the app",
        "a password link",
        "another new password by mail",
        "another address",
        "the own address",
        "stopping it",
        "the command password-link",
        "the command admin-link",
        "the command set-address",
    ] {
        let server = server().await;
        let admin = administrator(&server).await;
        let (id, browser) = person(&server, EMAIL, NAME).await;
        let app = DesktopApp::new(&server);
        assert_eq!(code(&app.log_in(EMAIL, PASSWORD).await), OK);
        let reset = proven(&server, "reset", EMAIL, Some(&id)).await;
        let change = proven(&server, "change", "thief@example.com", Some(&id)).await;
        let not_proven = proof(&server, "reset", EMAIL, Some(&id)).await;
        let of_another = proven(&server, "reset", "nobody@example.com", None).await;

        let owner = Client::Web(browser);
        let origin = "http://web.test";
        let (store, path) = (&server.store, format!("/api/accounts/{id}"));
        let is_ok = match way {
            "a changed password" => {
                let Client::Web(browser) = &owner else {
                    unreachable!()
                };
                code(&browser.change_password(PASSWORD, OTHER).await) == OK
            }
            "a changed password in the app" => {
                code(&app.change_password(PASSWORD, OTHER).await) == OK
            }
            "a password link" => {
                let link = "insert into password_links (token_hash, account_id, expires_at)
                    values (sha256('link'), $1, now() + interval '1 day')";
                let link = sqlx::query(link).bind(&id.0);
                link.execute(&server.pool).await.unwrap();
                let link = PasswordLinkToken("link".into());
                code(&Browser::new(&server).use_link(&link, OTHER).await) == OK
            }
            "another new password by mail" => {
                let mine = proven(&server, "reset", EMAIL, Some(&id)).await;
                code(&owner.reset(&mine, OTHER).await) == OK
            }
            "another address" => {
                let mine = proven(&server, "change", "new@example.com", Some(&id)).await;
                code(&owner.change_address(&mine, Some(CODE)).await) == OK
            }
            "the own address" => {
                let mine = proven(&server, "change", EMAIL, Some(&id)).await;
                code(&owner.change_address(&mine, Some(CODE)).await) == OK
            }
            "stopping it" => {
                let mut is_ok = true;
                for disabled in [true, false] {
                    let body = Some(json!({ "disabled": disabled }));
                    let answer = server.call(Method::PUT, &path, &admin, body).await;
                    is_ok &= code(&answer) == OK;
                }
                is_ok
            }
            "the command password-link" => {
                let link = clowdermeet_server::password_link(store, origin, EMAIL);
                link.await.is_ok()
            }
            "the command admin-link" => {
                let link = clowdermeet_server::admin_link(store, origin, EMAIL, true);
                link.await.is_ok()
            }
            _ => {
                let set = clowdermeet_server::set_address(store, EMAIL, "new@example.com", true);
                set.await.is_ok()
            }
        };
        assert!(is_ok, "{way}");
        let left = "select count(*) from proofs where account_id is not null";
        assert_eq!(server.count(left).await, 0, "{way}");
        assert_eq!(of_proof(&server, &of_another, "1").await, Some(1), "{way}");
        let thief = first_client(&server);
        assert_eq!(code(&thief.reset(&reset, WRONG).await), NOT_FOUND, "{way}");
        // Whoever has begun that one without having the mailbox does not hear that it is worth nothing any more.
        assert_eq!(
            code(&try_code(&server, &not_proven, CODE).await),
            CODE_WRONG,
            "{way}"
        );
        for (proof, is_left) in [(&reset, Some(0)), (&not_proven, Some(0)), (&change, None)] {
            let left = of_proof(&server, proof, "num_nonnulls(account_id, proven_at)").await;
            assert_eq!(left, is_left, "{way}");
        }
        if owner.is_in().await {
            let answer = owner.change_address(&change, Some(CODE)).await;
            assert_eq!(code(&answer), NOT_FOUND, "{way}");
        }
    }
}

/// So that nobody finds a new password half set at a computer that several people use.
#[tokio::test]
async fn a_new_password_by_mail_ends_when_its_owner_logs_in_or_out() {
    for way in ["logging in", "logging in with the app", "logging out"] {
        let server = server().await;
        let (id, browser) = person(&server, EMAIL, NAME).await;
        let (other, _) = person(&server, "sanka.b@example.com", "参加者B").await;
        let reset = proven(&server, "reset", EMAIL, Some(&id)).await;
        let not_proven = proof(&server, "reset", EMAIL, Some(&id)).await;
        let change = proven(&server, "change", "new@example.com", Some(&id)).await;
        let of_another = proven(&server, "reset", "sanka.b@example.com", Some(&other)).await;
        let answer = match way {
            "logging in" => Browser::new(&server).log_in(EMAIL, PASSWORD).await,
            "logging in with the app" => DesktopApp::new(&server).log_in(EMAIL, PASSWORD).await,
            _ => browser.call(Method::POST, "/api/logout", None).await,
        };
        assert!(answer.0.is_success(), "{way}: {answer:?}");

        let thief = first_client(&server);
        assert_eq!(code(&thief.reset(&reset, WRONG).await), NOT_FOUND, "{way}");
        // Like that of an address that nobody has.
        assert_eq!(
            code(&try_code(&server, &not_proven, CODE).await),
            CODE_WRONG,
            "{way}"
        );
        for (proof, left) in [
            (&reset, 0),
            (&not_proven, 0),
            (&change, 2),
            (&of_another, 2),
        ] {
            let is = of_proof(&server, proof, "num_nonnulls(account_id, proven_at)").await;
            assert_eq!(is, Some(left), "{way}");
        }
    }
}

// Who hears what.

/// What a stranger can see of a start: everything but the token itself.
async fn seen(server: &Server, path: &str, email: &str, origin: &str) -> (String, ProofToken) {
    let who = Caller::default().behind_proxy(origin);
    let body = json!({ "email": email });
    let answer = server.request(Method::POST, path, who).json(&body);
    let answer = answer.send().await.unwrap();
    let status = answer.status();
    let headers: Vec<_> = (answer.headers().iter())
        .filter(|(name, _)| *name != "date")
        .map(|(name, value)| format!("{name}: {value:?}"))
        .collect();
    let started = proof_in(answer_of(answer).await);
    (format!("{status} {headers:?}"), started)
}

async fn server_behind_a_proxy() -> Server {
    server_with(|config| {
        config.trusted_proxies = TrustedProxies::read("127.0.0.1").unwrap();
    })
    .await
}

#[tokio::test]
async fn nobody_learns_whether_an_address_has_an_account() {
    let server = server_behind_a_proxy().await;
    let_register(&server, "anybody", "{}").await;
    let kinds = [
        (
            REGISTER,
            [
                "【clowdermeet】登録の確認コード",
                "【clowdermeet】このメールアドレスのアカウントはもうあります",
                "【clowdermeet】このメールアドレスのアカウントはもうあります",
                "【clowdermeet】このメールアドレスのアカウントはもうあります",
            ],
        ),
        (
            RESET,
            [
                "",
                "【clowdermeet】パスワード再設定の確認コード",
                "【clowdermeet】メールでは再設定できません",
                "【clowdermeet】パスワードは再設定できません",
            ],
        ),
    ];
    for (n, (path, subjects)) in kinds.into_iter().enumerate() {
        let emails = four_kinds(&server, 2 * n).await;
        let others = four_kinds(&server, 2 * n + 1).await;
        let mut same = BTreeSet::new();
        for ((email, next), subject) in emails.iter().zip(&others).zip(subjects) {
            server.mail.kept.lock().unwrap().clear();
            let (answer, started) = seen(&server, path, email, "198.51.100.1").await;
            let row = format!(
                "select concat_ws(' ', purpose, link_id, needs_code, length(code_hash), tries, proven_at,
                     expires_at - created_at)
                 from proofs where token_hash = sha256('{}')",
                started.0
            );
            let row = sqlx::query_scalar::<_, String>(AssertSqlSafe(row));
            let row = row.fetch_one(&server.pool).await.unwrap();
            // The mail is the only thing that is different.
            let mail = match subject {
                "" => {
                    server.some_rounds().await;
                    assert_eq!(server.mail.count(), 0);
                    None
                }
                _ => {
                    let mail = server.mail.wait_for(email, 1).await;
                    assert_eq!(mail.subject, subject);
                    code_in(&mail.text)
                }
            };
            assert_eq!(mail.is_some(), subject.contains("確認コード"), "{subject}");

            let mut tries = Vec::new();
            for _ in 0..6 {
                let answer = try_code(&server, &started, "no code").await;
                tries.push(format!("{answer:?}"));
            }
            // Of the same kind, but with an address of its own, because each has to wait a minute for the next mail.
            let purpose = if path == RESET { "reset" } else { "register" };
            let again = proof(&server, purpose, next, None).await;
            let another = ask_for_another_mail(&server, &again).await;
            assert_eq!(code(&another), DONE);
            same.insert(format!("{answer} {row} {tries:?} {another:?}"));
        }
        assert_eq!(same.len(), 1, "{path}: {same:#?}");
        assert!(same.first().unwrap().contains("code_over"));
    }
}

/// Nor from a proof that they have begun before. What happens to the account meanwhile is not for them to see.
#[tokio::test]
async fn nobody_learns_later_what_happens_to_an_account() {
    for way in [
        "a changed password",
        "a new password by mail",
        "another address",
        "stopping it",
        "the command password-link",
    ] {
        let server = server().await;
        let admin = administrator(&server).await;
        let (id, browser) = person(&server, EMAIL, NAME).await;
        let mut begun = Vec::new();
        for (email, account) in [(EMAIL, Some(&id)), ("nobody@example.com", None)] {
            let mut proofs = Vec::new();
            for tries in [5, 2] {
                let proof = proof(&server, "reset", email, account).await;
                for _ in 0..tries {
                    try_code(&server, &proof, "no code").await;
                }
                proofs.push(proof);
            }
            begun.push(proofs);
        }

        let owner = Client::Web(browser);
        let is_ok = match way {
            "a changed password" => {
                let body = Some(json!({"current": PASSWORD, "new": OTHER}));
                let answer = owner.call(Method::PUT, "/api/account/password", body).await;
                code(&answer) == OK
            }
            "a new password by mail" => {
                let mine = proven(&server, "reset", EMAIL, Some(&id)).await;
                code(&owner.reset(&mine, OTHER).await) == OK
            }
            "another address" => {
                let mine = proven(&server, "change", "new@example.com", Some(&id)).await;
                code(&owner.change_address(&mine, Some(CODE)).await) == OK
            }
            "stopping it" => {
                let path = format!("/api/accounts/{id}");
                let stop = Some(json!({"disabled": true}));
                code(&server.call(Method::PUT, &path, &admin, stop).await) == OK
            }
            _ => {
                let link =
                    clowdermeet_server::password_link(&server.store, "http://web.test", EMAIL);
                link.await.is_ok()
            }
        };
        assert!(is_ok, "{way}");

        let stranger = first_client(&server);
        let mut heard = Vec::new();
        for proofs in &begun {
            let mut answers = Vec::new();
            for proof in proofs {
                answers.push(try_code(&server, proof, "no code").await);
                answers.push(stranger.reset(proof, WRONG).await);
            }
            answers.push(ask_for_another_mail(&server, &proofs[0]).await);
            answers.push(try_code(&server, &proofs[0], "no code").await);
            heard.push(answers);
        }
        assert_eq!(heard[0], heard[1], "{way}");
        let heard: Vec<_> = heard[0].iter().map(code).collect();
        let expected = [
            CODE_OVER, NOT_FOUND, CODE_WRONG, NOT_FOUND, DONE, CODE_WRONG,
        ];
        assert_eq!(heard, expected, "{way}");
    }
}

/// By turns, so that whatever else the computer does meets all of them. On several servers, because each sends only so
/// many mails in an hour. A difference of one question to the database is too small for this. `tests/log.rs` counts
/// those.
#[tokio::test]
async fn an_answer_takes_as_long_for_every_address() {
    const ROUNDS: usize = 25;
    let mut took: [[Vec<Duration>; 4]; 2] = Default::default();
    for _ in 0..4 {
        let server = server_behind_a_proxy().await;
        let_register(&server, "anybody", "{}").await;
        for n in 0..ROUNDS {
            let emails = four_kinds(&server, n).await;
            for (path, took) in [REGISTER, RESET].into_iter().zip(&mut took) {
                for kind in 0..4 {
                    let kind = (kind + n) % 4;
                    let origin = format!("198.51.{n}.{kind}");
                    let asked = Instant::now();
                    seen(&server, path, &emails[kind], &origin).await;
                    took[kind].push(asked.elapsed());
                }
            }
        }
    }
    for took in &mut took {
        let middle = took.each_mut().map(|took| {
            assert_eq!(took.len(), 100);
            took.sort_unstable();
            took[took.len() / 2]
        });
        let (least, most) = (middle.iter().min().unwrap(), middle.iter().max().unwrap());
        assert!(
            *most < *least * 3 / 2 + Duration::from_millis(1),
            "{middle:?}"
        );
    }
}

// Who may register.

const SETTING: &str = "/api/registering";

/// Begins without a mail in the way: only what the setting and the link say.
async fn may_begin(server: &Server, email: &str, link: Option<&RegistrationLinkToken>) -> Answer {
    // Each from somewhere else, so that not all of them count together.
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let count = COUNT.fetch_add(1, Relaxed);
    let who = Caller::default().behind_proxy(&format!("203.0.{}.{}", count / 200, count % 200 + 1));
    let body = Some(json!({"email": email, "link": link}));
    server.call(Method::POST, REGISTER, who, body).await
}

#[tokio::test]
async fn an_administrator_chooses_who_may_register() {
    let server = server_behind_a_proxy().await;
    let admin = administrator(&server).await;
    let (link, _) = new_link(&server, &admin, 100).await;
    let wrong = RegistrationLinkToken("00".repeat(32));
    let set = async |who: &str, domains: Value| {
        let body = Some(json!({"who": who, "domains": domains}));
        server.call(Method::PUT, SETTING, &admin, body).await
    };
    let offer = async || -> LoginOptions { server.ask(Method::GET, "/api/login", (), None).await };
    // Nobody has chosen anything yet.
    let setting: RegisteringSettings = server.ask(Method::GET, SETTING, &admin, None).await;
    assert_eq!(
        json!(setting),
        json!({"who": "link", "domains": [], "mail": true})
    );

    let mut count = 0;
    for (who, domains, offered, in_list, elsewhere) in [
        ("link", json!([]), "link", LINK_NEEDED, LINK_NEEDED),
        (
            "domains",
            json!([" Example.COM. ", "例え.test"]),
            "free",
            STARTED,
            NOT_ALLOWED,
        ),
        ("anybody", json!([]), "free", STARTED, STARTED),
        (
            "nobody",
            json!([]),
            "closed",
            REGISTERING_CLOSED,
            REGISTERING_CLOSED,
        ),
    ] {
        let (status, value) = set(who, domains).await;
        assert_eq!(
            (status, &value["who"]),
            (StatusCode::OK, &json!(who)),
            "{value}"
        );
        if who == "domains" {
            assert_eq!(value["domains"], json!(["example.com", "xn--r8jz45g.test"]));
        }
        let setting: RegisteringSettings = server.ask(Method::GET, SETTING, &admin, None).await;
        assert_eq!(json!(setting), value);
        let options = offer().await;
        assert_eq!(
            (json!(options.registering), options.mail),
            (json!(offered), true)
        );

        for (address, expected) in [
            ("@example.com", in_list),
            ("@例え.test", in_list),
            ("@sub.example.com", elsewhere),
            ("@example.com.example.test", elsewhere),
            ("@notexample.com", elsewhere),
            ("@example.test", elsewhere),
        ] {
            count += 1;
            let email = format!("new{count}{address}");
            let answer = may_begin(&server, &email, None).await;
            assert_eq!(code(&answer), expected, "{who} {email}: {}", answer.1);
            // One that does not work is no better than none, also for whoever needs none.
            let answer = may_begin(&server, &email, Some(&wrong)).await;
            let refused = if who == "nobody" {
                REGISTERING_CLOSED
            } else {
                NOT_FOUND
            };
            assert_eq!(code(&answer), refused, "{who} {email}");
            count += 1;
            let email = format!("new{count}{address}");
            let answer = may_begin(&server, &email, Some(&link)).await;
            let with_link = if who == "nobody" {
                REGISTERING_CLOSED
            } else {
                STARTED
            };
            assert_eq!(code(&answer), with_link, "{who} {email}");
        }
        let read = Some(json!({ "link": link }));
        let read = server.call(Method::POST, "/api/registration-links/read", (), read);
        let expected = if who == "nobody" {
            REGISTERING_CLOSED
        } else {
            DONE
        };
        assert_eq!(code(&read.await), expected);
    }

    // Only what could be a domain, twenty of them, and with ドメイン at least one.
    let many = |count: usize| -> Vec<String> { (0..count).map(|n| format!("a{n}.test")).collect() };
    for (who, domains, expected) in [
        ("domains", json!([]), INVALID),
        ("domains", json!([""]), INVALID),
        ("domains", json!(["a@example.com"]), INVALID),
        ("domains", json!(["@example.com"]), INVALID),
        ("domains", json!(["example.com example.test"]), INVALID),
        ("domains", json!(["127.0.0.1"]), INVALID),
        ("domains", json!(["https://example.com"]), INVALID),
        // A slip, and no address can register with it.
        ("domains", json!(["examplecom"]), INVALID),
        ("domains", json!(["ex%61mple.com"]), INVALID),
        ("domains", json!(many(21)), INVALID),
        ("somebody", json!([]), INVALID),
        ("domains", json!(many(20)), OK),
    ] {
        let answer = set(who, domains.clone()).await;
        assert_eq!(code(&answer), expected, "{who} {domains}");
    }
    let who = "select count(*) from server_settings where registering = 'domains' and cardinality(domains) = 20";
    assert_eq!(server.count(who).await, 1);
}

/// It counts at the end too, and not only at the start.
#[tokio::test]
async fn the_setting_changes_while_somebody_registers() {
    let server = server().await;
    let admin = administrator(&server).await;
    let (_, link) = new_link(&server, &admin, 10).await;
    let client = first_client(&server);
    for (n, (who, domains, has_link, expected)) in [
        ("link", "{}", false, LINK_NEEDED),
        ("domains", "{example.test}", false, NOT_ALLOWED),
        ("nobody", "{}", false, REGISTERING_CLOSED),
        ("nobody", "{}", true, REGISTERING_CLOSED),
        ("domains", "{example.com}", false, OK),
        ("anybody", "{}", false, OK),
        ("anybody", "{}", true, OK),
        ("domains", "{example.com}", true, OK),
        ("domains", "{example.test}", true, OK),
        ("link", "{}", true, OK),
    ]
    .into_iter()
    .enumerate()
    {
        let proof = proven(&server, "register", &format!("new{n}@example.com"), None).await;
        if has_link {
            with_this_link(&server, &proof, &link).await;
        }
        let_register(&server, who, domains).await;
        let answer = client.register(&proof, NAME, PASSWORD).await;
        assert_eq!(code(&answer), expected, "{who} {domains} {has_link}");
    }
    // A link is used up only by those who need it.
    let used = "select uses::bigint from registration_links";
    assert_eq!(server.count(used).await, 2);
}

/// The setting is about who comes, and not about who is there.
#[tokio::test]
async fn an_account_can_change_to_an_address_that_could_not_register() {
    let server = server().await;
    let somebody = server.account().await;
    for (who, email) in [
        ("domains", "a@example.test"),
        ("link", "b@example.test"),
        ("nobody", "c@example.test"),
    ] {
        let_register(&server, who, "{example.com}").await;
        let proof = proof(&server, "change", email, Some(somebody.id())).await;
        let body = Some(json!({"proof": proof, "code": CODE}));
        let account: Account = server.ask(Method::PUT, OWN_ADDRESS, &somebody, body).await;
        assert_eq!((&*account.email, account.email_proven), (email, true));
    }
}

#[tokio::test]
async fn a_start_needs_an_address_that_a_mail_can_reach() {
    let server = server().await;
    let_register(&server, "nobody", "{}").await;
    let (_, browser) = person(&server, EMAIL, NAME).await;
    let client = Client::Web(browser);
    for email in [
        "",
        "nobody",
        "a..b@example.com",
        "a@example..com",
        "a@127.0.0.1",
        "a@ex%61mple.com",
        "さとう@example.com",
    ] {
        let body = json!({"email": email, "current_password": PASSWORD});
        for path in [REGISTER, RESET, OWN_ADDRESS] {
            let answer = client.begin(path, body.clone()).await;
            assert_eq!(code(&answer), INVALID, "{path} {email}");
        }
    }
    // Slips, and mailboxes of the machine on which the mail server runs. No stranger can have this server write there.
    let_register(&server, "anybody", "{}").await;
    for email in ["a@examplecom", "root@localhost", "root@localhost."] {
        let body = json!({"email": email, "current_password": PASSWORD});
        for path in [REGISTER, OWN_ADDRESS] {
            let answer = client.begin(path, body.clone()).await;
            assert_eq!(code(&answer), INVALID, "{path} {email}");
        }
    }
    assert_eq!(server.count("select count(*) from proofs").await, 0);
    server.some_rounds().await;
    assert_eq!(server.mail.count(), 0);
}

/// Somebody can have such an address from before, or from whoever runs the server, who knows the mail server.
#[tokio::test]
async fn an_account_with_a_local_mailbox_goes_on() {
    let server = server().await;
    let email = "sanka.a@localhost";
    let (_, browser) = unproven(&server, email, NAME).await;
    let client = Client::Web(browser);
    let proof = proof_in(client.begin(OWN_ADDRESS, json!({ "email": email })).await);
    let sent = server.mail.code_for(email, 1).await;
    let answer = client.change_address(&proof, Some(&sent.0)).await;
    assert_eq!(code(&answer), OK, "{}", answer.1);
    assert!(client.account().await.email_proven);
    let proof = proof_in(client.begin(RESET, json!({ "email": email })).await);
    let sent = server.mail.code_for(email, 2).await;
    assert_eq!(code(&try_code(&server, &proof, &sent.0).await), DONE);
    assert_eq!(code(&client.reset(&proof, OTHER).await), OK);
    // Nobody hears that there is one.
    let begin = json!({"email": "nobody@localhost"});
    assert_eq!(code(&client.begin(RESET, begin).await), STARTED);
}

// Links for registering.

#[tokio::test]
async fn a_link_lets_so_many_people_register() {
    let server = server().await;
    let admin = administrator(&server).await;
    let make = async |max_uses: Value| {
        let body = Some(json!({ "max_uses": max_uses }));
        server.call(Method::POST, LINKS, &admin, body).await
    };
    for wrong in [
        json!(0),
        json!(2),
        json!(101),
        json!(-1),
        json!("1"),
        json!(null),
    ] {
        assert_eq!(code(&make(wrong.clone()).await), INVALID, "{wrong}");
    }
    let (status, value) = make(json!(10)).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let made: RegistrationLinkCreated = serde_json::from_value(value).unwrap();
    let token = made.url.strip_prefix("http://web.test/register#").unwrap();
    assert_eq!(token.len(), 64);
    let link = &made.link;
    assert_eq!(
        (&*link.ending, link.max_uses, link.uses),
        (&token[60..], 10, 0)
    );
    assert_eq!(link.made_by.id, *admin.id());
    assert_eq!(link.made_by.display_name, admin.account.display_name);
    let week = 7 * 24 * 3600 * 1000;
    assert_eq!(link.expires_at.0 - link.created_at.0, week);

    // The newest first, and only those that work.
    let (one, _) = new_link(&server, &admin, 1).await;
    let (_, hundred) = new_link(&server, &admin, 100).await;
    let listed = links(&server, &admin).await;
    let sizes: Vec<_> = listed.iter().map(|link| link.max_uses).collect();
    assert_eq!(sizes, [100, 1, 10]);
    assert_eq!(listed[0], hundred);

    // Two at once with the one for one person.
    let mut proofs = Vec::new();
    for n in 0..2 {
        let body = json!({"email": format!("new{n}@example.com"), "link": one});
        let started = proof_in(first_client(&server).begin(REGISTER, body).await);
        change_proof(&server, &started, "proven_at = now()").await;
        proofs.push(started);
    }
    let [a, b] = Client::both(&server);
    let answers = tokio::join!(
        a.register(&proofs[0], "参加者A", PASSWORD),
        b.register(&proofs[1], "参加者B", PASSWORD),
    );
    let mut found = [code(&answers.0), code(&answers.1)];
    found.sort_unstable();
    assert_eq!(found, [OK, LINK_NEEDED]);
    // The other one can still come, once there is another way.
    let (left, late) = if code(&answers.0) == OK {
        (&proofs[1], &b)
    } else {
        (&proofs[0], &a)
    };
    let_register(&server, "anybody", "{}").await;
    assert_eq!(code(&late.register(left, NAME, PASSWORD).await), OK);
    let_register(&server, "link", "{}").await;

    let read = async |link: &RegistrationLinkToken| {
        let body = Some(json!({ "link": link }));
        let path = "/api/registration-links/read";
        code(&server.call(Method::POST, path, (), body).await).0
    };
    let token = RegistrationLinkToken(token.to_owned());
    assert_eq!((read(&one).await, read(&token).await), (404, 204));
    let begin = json!({"email": "late@example.com", "link": one});
    assert_eq!(code(&a.begin(REGISTER, begin).await), NOT_FOUND);
    assert_eq!(links(&server, &admin).await.len(), 2);

    // Taken back, twice, and old.
    let path = format!("{LINKS}/{}", link.id);
    for _ in 0..2 {
        assert_eq!(
            code(&server.call(Method::DELETE, &path, &admin, None).await),
            DONE
        );
    }
    assert_eq!(read(&token).await, 404);
    server
        .sql("update registration_links set expires_at = now()")
        .await;
    assert_eq!(links(&server, &admin).await, []);
}

#[tokio::test]
async fn fifty_links_can_work_at_the_same_time() {
    let server = server().await;
    let (admin, other) = (administrator(&server).await, administrator(&server).await);
    let add = |count: usize| {
        format!(
            "insert into registration_links (id, token_hash, ending, made_by, expires_at, max_uses)
             select 'link' || n, sha256(('link' || n)::bytea), 'abcd', '{}', now() + interval '1 day', 1
             from generate_series(1, {count}) as n",
            admin.id()
        )
    };
    server.sql(&add(49)).await;
    let make = async |who: &Somebody| {
        let body = Some(json!({"max_uses": 1}));
        let answer = server.call(Method::POST, LINKS, who, body).await;
        code(&answer).0
    };
    let answers = tokio::join!(make(&admin), make(&other), make(&admin));
    let mut answers = [answers.0, answers.1, answers.2];
    answers.sort_unstable();
    assert_eq!(answers, [200, 409, 409]);
    server
        .sql("update registration_links set uses = 1 where id = 'link7'")
        .await;
    assert_eq!((make(&other).await, make(&other).await), (200, 409));
}

/// A link of an intruder must not outlive the rescue.
#[tokio::test]
async fn the_links_of_an_administrator_end_with_them() {
    let server = server().await;
    let (admin, maker) = (administrator(&server).await, administrator(&server).await);
    let change = async |body: Value| {
        let path = format!("/api/accounts/{}", maker.id());
        let answer = server.call(Method::PUT, &path, &admin, Some(body)).await;
        assert_eq!(code(&answer), OK, "{}", answer.1);
    };
    let origin = "http://web.test";
    let email = &*maker.account.email;
    let (kept, _) = new_link(&server, &admin, 1).await;
    for way in [
        "stopped",
        "no administrator",
        "admin-link",
        "password-link",
        "set-address",
    ] {
        let as_before = format!(
            "update accounts set password_hash = 'none', is_admin = true where id = '{}'",
            maker.id()
        );
        server.sql(&as_before).await;
        let login = server.log_in(maker.id()).await;
        let (link, entry) = new_link(&server, &login, 100).await;
        let begun = proven(&server, "register", "new@example.com", None).await;
        with_this_link(&server, &begun, &entry).await;
        match way {
            "stopped" => {
                change(json!({"disabled": true})).await;
                change(json!({"disabled": false})).await;
            }
            "no administrator" => {
                change(json!({"is_admin": false})).await;
                // As 管理者にする does.
                let again = format!(
                    "update accounts set is_admin = true where id = '{}'",
                    maker.id()
                );
                server.sql(&again).await;
            }
            "admin-link" => {
                let made = clowdermeet_server::admin_link(&server.store, origin, email, true);
                made.await.unwrap();
            }
            "password-link" => {
                let made = clowdermeet_server::password_link(&server.store, origin, email);
                made.await.unwrap();
            }
            _ => {
                let set =
                    clowdermeet_server::set_address(&server.store, email, "b@example.com", true);
                set.await.unwrap();
            }
        }
        let read = async |link: &RegistrationLinkToken| {
            let body = Some(json!({ "link": link }));
            let path = "/api/registration-links/read";
            code(&server.call(Method::POST, path, (), body).await).0
        };
        assert_eq!((read(&link).await, read(&kept).await), (404, 204), "{way}");
        assert_eq!(links(&server, &admin).await.len(), 1, "{way}");
        let client = first_client(&server);
        let answer = client.register(&begun, NAME, PASSWORD).await;
        assert_eq!(code(&answer), LINK_NEEDED, "{way}");
    }
}

/// Somebody who knew the password may have made one, and the new password is the rescue.
#[tokio::test]
async fn a_new_password_ends_the_links_of_the_account() {
    for way in [
        "by mail",
        "with a password link",
        "with the password before",
        "with the password before, in the app",
    ] {
        let server = server().await;
        let admin = administrator(&server).await;
        let (kept, _) = new_link(&server, &admin, 1).await;
        let (id, browser) = person(&server, EMAIL, NAME).await;
        let role = format!("update accounts set is_admin = true where id = '{id}'");
        server.sql(&role).await;
        let app = DesktopApp::new(&server);
        assert_eq!(code(&app.log_in(EMAIL, PASSWORD).await), OK);
        let intruder = Browser::new(&server);
        assert_eq!(code(&intruder.log_in(EMAIL, PASSWORD).await), OK);
        let (link, entry) = new_link(&server, intruder.login(), 100).await;
        let begun = proven(&server, "register", "new@example.com", None).await;
        with_this_link(&server, &begun, &entry).await;

        let answer = match way {
            "by mail" => {
                let proof = proven(&server, "reset", EMAIL, Some(&id)).await;
                first_client(&server).reset(&proof, OTHER).await
            }
            "with a password link" => {
                let link = format!(
                    "insert into password_links (token_hash, account_id, expires_at)
                     values (sha256('link'), '{id}', now() + interval '1 day')"
                );
                server.sql(&link).await;
                let link = PasswordLinkToken("link".into());
                Browser::new(&server).use_link(&link, OTHER).await
            }
            "with the password before" => browser.change_password(PASSWORD, OTHER).await,
            _ => app.change_password(PASSWORD, OTHER).await,
        };
        assert_eq!(code(&answer), OK, "{way}: {}", answer.1);
        assert!(!intruder.is_in().await, "{way}");
        let read = async |link: &RegistrationLinkToken| {
            let body = Some(json!({ "link": link }));
            let path = "/api/registration-links/read";
            code(&server.call(Method::POST, path, (), body).await).0
        };
        assert_eq!((read(&link).await, read(&kept).await), (404, 204), "{way}");
        assert_eq!(links(&server, &admin).await.len(), 1, "{way}");
        let answer = first_client(&server).register(&begun, NAME, PASSWORD).await;
        assert_eq!(code(&answer), LINK_NEEDED, "{way}");
    }
}

/// 停止する takes the role too. Otherwise 再開する would give an administrator back, and that needs no password.
#[tokio::test]
async fn a_stopped_administrator_comes_back_without_the_role() {
    let server = server().await;
    let admin = administrator(&server).await;
    let (id, browser) = person(&server, EMAIL, NAME).await;
    let role = format!("update accounts set is_admin = true where id = '{id}'");
    server.sql(&role).await;
    let path = format!("/api/accounts/{id}");
    for disabled in [true, false] {
        let body = Some(json!({ "disabled": disabled }));
        let answer = server.call(Method::PUT, &path, &admin, body).await;
        let now = (code(&answer), &answer.1["is_admin"]);
        assert_eq!(now, (OK, &json!(false)), "{disabled}");
    }
    let client = Client::Web(browser);
    let proof = proven(&server, "reset", EMAIL, Some(&id)).await;
    assert_eq!(code(&client.reset(&proof, OTHER).await), OK);
    assert!(!client.account().await.is_admin);
    let other = format!("/api/accounts/{}", admin.id());
    for (method, path, body) in [
        (Method::GET, "/api/accounts", None),
        (Method::GET, SETTING, None),
        (Method::POST, LINKS, Some(json!({"max_uses": 1}))),
        (Method::PUT, &other, Some(json!({"disabled": true}))),
    ] {
        let answer = client.call(method, path, body).await;
        assert_eq!(code(&answer), FORBIDDEN, "{path}");
    }
}

/// Whoever is shut out at this moment makes no link that stays.
#[tokio::test]
async fn no_link_comes_into_being_beside_the_rescue() {
    let server = server().await;
    let maker = administrator(&server).await;
    let row = format!(
        "select from accounts where id = '{}' for no key update",
        maker.id()
    );
    for change in [
        "update accounts set disabled = true",
        "update accounts set is_admin = false",
        "delete from logins",
    ] {
        let make = server.call(Method::POST, LINKS, &maker, Some(json!({"max_uses": 1})));
        let answer = overtake(&server, &row, change, make).await;
        assert_eq!(code(&answer), FORBIDDEN, "{change}");
        server
            .sql("update accounts set disabled = false, is_admin = true")
            .await;
    }
    assert_eq!(
        server
            .count("select count(*) from registration_links")
            .await,
        0
    );
}

/// Both are links with a secret at the end, and people mix them up.
#[tokio::test]
async fn a_link_for_registering_is_no_link_of_a_meeting() {
    let server = server().await;
    let admin = administrator(&server).await;
    let room = server.room().await;
    let (link, _) = new_link(&server, &admin, 1).await;
    let of_meeting = RegistrationLinkToken(room.invite.0.clone());
    let answer = may_begin(&server, "new@example.com", Some(&of_meeting)).await;
    assert_eq!(code(&answer), NOT_FOUND);
    let body = Some(json!({ "link": of_meeting }));
    let answer = server.call(Method::POST, "/api/registration-links/read", (), body);
    assert_eq!(code(&answer.await), NOT_FOUND);
    for path in ["", "/join", "/requests"] {
        let path = format!("/api/invites/{}{path}", link.0);
        let (method, body) = match path.ends_with(&link.0) {
            true => (Method::GET, None),
            false => (Method::POST, Some(json!({"display_name": "N"}))),
        };
        assert_eq!(code(&server.call(method, &path, (), body).await), NOT_FOUND);
    }
    let link = PasswordLinkToken(link.0);
    assert_eq!(
        code(&Browser::new(&server).use_link(&link, PASSWORD).await),
        NOT_FOUND
    );
}

// With strangers, without mail, and while the mail server is away.

/// The address of an account is no secret, so anybody can use up the count of wrong passwords for it.
#[tokio::test]
async fn strangers_cannot_keep_somebody_from_a_new_address() {
    let server = server().await;
    let (_, browser) = person(&server, EMAIL, NAME).await;
    let app = DesktopApp::new(&server);
    assert_eq!(code(&app.log_in(EMAIL, PASSWORD).await), OK);
    let stranger = Browser::new(&server);
    while code(&stranger.log_in(EMAIL, WRONG).await) == LOGIN_FAILED {}
    assert_eq!(code(&stranger.log_in(EMAIL, PASSWORD).await), WAIT);
    // The login alone, without the mark, is a stranger too: it may be a stolen one.
    let body = json!({"email": "new@example.com", "current_password": PASSWORD});
    let answer = server.call(Method::POST, OWN_ADDRESS, app.login(), Some(body.clone()));
    assert_eq!(code(&answer.await), WAIT);
    for (n, client) in [Client::Web(browser), Client::App(app)].iter().enumerate() {
        let body = json!({"email": format!("new{n}@example.com"), "current_password": PASSWORD});
        assert_eq!(code(&client.begin(OWN_ADDRESS, body).await), STARTED);
    }
}

#[tokio::test]
async fn a_server_without_mail() {
    let server = server_with(|config| config.mail = None).await;
    let admin = administrator(&server).await;
    let room = server.room().await;
    let (link, _) = new_link(&server, &admin, 10).await;
    for who in ["link", "domains", "anybody"] {
        // The last two are from the time when there was mail.
        let_register(&server, who, "{example.com}").await;
        let options: Value = server.ask(Method::GET, "/api/login", (), None).await;
        let expected =
            json!({"registering": "link", "mail": false, "contact": null, "texts": false});
        assert_eq!(options, expected);
        let setting: Value = server.ask(Method::GET, SETTING, &admin, None).await;
        let expected = json!({"who": who, "domains": ["example.com"], "mail": false});
        assert_eq!(setting, expected);
        let answer = may_begin(&server, "new@example.com", None).await;
        assert_eq!(code(&answer), LINK_NEEDED, "{who}");
    }
    for (who, expected) in [
        ("domains", INVALID),
        ("anybody", INVALID),
        ("nobody", OK),
        ("link", OK),
    ] {
        let body = Some(json!({"who": who, "domains": ["example.com"]}));
        let answer = server.call(Method::PUT, SETTING, &admin, body).await;
        assert_eq!(code(&answer), expected, "{who}");
    }

    let begun = async |client: &Client<'_>, path: &str, body: Value| -> ProofToken {
        let (status, value) = client.begin(path, body).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{value}");
        let started: ProofStarted = serde_json::from_value(value).unwrap();
        assert!(!started.needs_code);
        started.proof
    };
    for (n, client) in Client::both(&server).iter().enumerate() {
        let email = format!("new{n}@example.com");
        let body = json!({"email": email, "link": link});
        let proof = begun(client, REGISTER, body).await;
        assert_eq!(code(&try_code(&server, &proof, CODE).await), NOT_FOUND);
        assert_eq!(
            code(&ask_for_another_mail(&server, &proof).await),
            NOT_FOUND
        );
        // An invitation from the time with mail waits for whoever proves the address, and nobody has.
        let waits = format!(
            "insert into invited (room_id, id, email, co_host)
             values ('{}', 'waits{n}', '{email}', true)",
            room.id
        );
        server.sql(&waits).await;
        assert_eq!(code(&client.register(&proof, NAME, PASSWORD).await), OK);
        assert!(!client.account().await.email_proven);
        let found =
            "select count(*) from invited where id like 'waits%' and account_id is not null";
        assert_eq!(server.count(found).await, 0);
        // Nothing else can tell whoever has the link that somebody is there with this address.
        let body = json!({"email": email, "link": link});
        let proof = begun(client, REGISTER, body).await;
        assert_eq!(code(&client.register(&proof, NAME, PASSWORD).await), TAKEN);

        // A new address needs the password in any case, and is not proven by that.
        for wanted in [&*email, "other@example.com"] {
            let answer = client.begin(OWN_ADDRESS, json!({ "email": wanted })).await;
            assert_eq!(code(&answer), INVALID, "{wanted}");
        }
        let other = format!("other{n}@example.com");
        let body = json!({"email": other, "current_password": PASSWORD});
        let proof = begun(client, OWN_ADDRESS, body).await;
        let answer = client.change_address(&proof, None).await;
        assert_eq!(code(&answer), OK, "{}", answer.1);
        let account = client.account().await;
        assert_eq!((&account.email, account.email_proven), (&other, false));
        let body = json!({"email": admin.account.email, "current_password": PASSWORD});
        let proof = begun(client, OWN_ADDRESS, body).await;
        assert_eq!(code(&client.change_address(&proof, None).await), TAKEN);

        // One that was proven while there was mail stays so if nothing changes.
        server
            .sql("update accounts set email_proven_at = now()")
            .await;
        let body = json!({"email": other, "current_password": PASSWORD});
        let proof = begun(client, OWN_ADDRESS, body).await;
        assert_eq!(code(&client.change_address(&proof, None).await), OK);
        assert!(client.account().await.email_proven);

        for email in [&*other, "nobody@example.com"] {
            let answer = client.begin(RESET, json!({ "email": email })).await;
            assert_eq!(code(&answer), NO_MAIL, "{email}");
        }
    }
    assert_eq!(server.mail.count(), 0);
}

/// The letters before the @ can be written in several ways that look the same, and with Japanese input they come in
/// full width. On this server they can be any.
#[tokio::test]
async fn two_spellings_of_a_name_are_one_address() {
    let server = server_with(|config| config.mail = None).await;
    let admin = administrator(&server).await;
    let (link, _) = new_link(&server, &admin, 10).await;
    let client = first_client(&server);
    for (typed, same, stored) in [
        (
            "\u{304C}@example.com",
            "\u{304B}\u{3099}@example.com",
            "\u{304C}@example.com",
        ),
        (
            "Ｓａｎｋａ．Ａ@example.com",
            "sanka.a@example.com",
            "sanka.a@example.com",
        ),
    ] {
        for (n, email) in [typed, same].into_iter().enumerate() {
            let body = json!({"email": email, "link": link});
            let (status, value) = client.begin(REGISTER, body).await;
            assert_eq!(status, StatusCode::ACCEPTED, "{value}");
            let started: ProofStarted = serde_json::from_value(value).unwrap();
            let answer = client.register(&started.proof, NAME, PASSWORD).await;
            assert_eq!(code(&answer), if n == 0 { OK } else { TAKEN }, "{email}");
            assert_eq!(client.account().await.email, stored);
            assert_eq!(code(&client.log_in(email, PASSWORD).await), OK, "{email}");
        }
    }
}

/// Without that anybody could type an address of the right domain today, and come in with it tomorrow.
#[tokio::test]
async fn a_proof_from_a_server_without_mail_needs_its_link() {
    let server = server().await;
    let admin = administrator(&server).await;
    let_register(&server, "anybody", "{}").await;
    let proof = proof(&server, "register", EMAIL, None).await;
    change_proof(&server, &proof, "needs_code = false, code_hash = null").await;
    let client = first_client(&server);
    let answer = client.register(&proof, NAME, PASSWORD).await;
    assert_eq!(code(&answer), LINK_NEEDED);
    let (_, link) = new_link(&server, &admin, 1).await;
    with_this_link(&server, &proof, &link).await;
    assert_eq!(code(&client.register(&proof, NAME, PASSWORD).await), OK);
    assert!(!client.account().await.email_proven);
}

/// Everybody hears the same, whatever address they have typed.
#[tokio::test]
async fn while_the_mail_server_is_away_nobody_begins() {
    let server = server_with(|config| {
        config.timing.mail.check_every = Duration::from_millis(50);
        config.timing.mail.again = [Duration::from_millis(50); 4];
    })
    .await;
    let (_, browser) = person(&server, EMAIL, NAME).await;
    let waiting = proof(&server, "register", "waiting@example.com", None).await;
    let client = Client::Web(browser);
    let away = SendFailure::Server("no connection".into());
    *server.mail.fails.lock().unwrap() = Some(away);
    // The first one finds out.
    let body = json!({"email": "sanka.b@example.com", "current_password": PASSWORD});
    assert_eq!(code(&client.begin(OWN_ADDRESS, body).await), STARTED);
    let_register(&server, "anybody", "{}").await;
    let is_refused = async || {
        let answer = client
            .begin(RESET, json!({"email": "nobody@example.com"}))
            .await;
        code(&answer) == NO_MAIL
    };
    server.until("somebody has found out", is_refused).await;
    let before = everything(&server.pool).await;
    for (path, email) in [
        (REGISTER, "sanka.c@example.com"),
        (REGISTER, EMAIL),
        (RESET, "sanka.d@example.com"),
        (RESET, EMAIL),
        (OWN_ADDRESS, "sanka.e@example.com"),
        (OWN_ADDRESS, EMAIL),
    ] {
        let body = json!({"email": email, "current_password": PASSWORD});
        let answer = client.begin(path, body).await;
        assert_eq!(code(&answer), NO_MAIL, "{path} {email}");
    }
    assert_eq!(
        code(&ask_for_another_mail(&server, &waiting).await),
        NO_MAIL
    );
    assert_eq!(everything(&server.pool).await, before);
    // Whoever has their code already goes on.
    assert_eq!(code(&try_code(&server, &waiting, CODE).await), DONE);

    *server.mail.fails.lock().unwrap() = None;
    let is_back = async || {
        let asked = proof(&server, "register", "back@example.com", None).await;
        code(&ask_for_another_mail(&server, &asked).await) == DONE
    };
    server.until("it is back", is_back).await;
    // Nobody was counted meanwhile.
    for path in [REGISTER, RESET, OWN_ADDRESS] {
        let body = json!({"email": EMAIL, "current_password": PASSWORD});
        assert_eq!(code(&client.begin(path, body).await), STARTED, "{path}");
    }
}

// How often. The numbers are in `limits.rs`, and this is about which route asks for which of them.

const ANOTHER_MAIL: &str = "/api/proofs/mail";

/// Everybody may register, and requests can come from everywhere.
async fn open_server(has_mail: bool) -> Server {
    let server = server_with(|config| {
        config.trusted_proxies = TrustedProxies::read("127.0.0.1").unwrap();
        if !has_mail {
            config.mail = None;
        }
    })
    .await;
    let_register(&server, "anybody", "{}").await;
    server
}

/// Another computer for each number.
fn computer(number: usize) -> String {
    format!("198.51.{}.{}", number / 200, number % 200 + 1)
}

/// Somebody without a login, on a computer of their own for each number.
fn stranger(number: usize) -> Caller {
    Caller::default().behind_proxy(&computer(number))
}

async fn ask(server: &Server, who: Caller, path: &str, body: Value) -> Answer {
    server.call(Method::POST, path, who, Some(body)).await
}

fn wait_seconds(answer: &Answer) -> u64 {
    assert_eq!(code(answer), TOO_OFTEN, "{}", answer.1);
    answer.1["wait_seconds"].as_u64().unwrap()
}

/// Uses the minute of an address up, as anybody can.
async fn use_up(server: &Server, path: &str, email: &str) {
    let body = json!({ "email": email });
    let first = ask(server, stranger(900), path, body.clone()).await;
    assert_eq!(code(&first), STARTED, "{path} {email}: {}", first.1);
    let second = ask(server, stranger(901), path, body).await;
    assert_eq!(code(&second), TOO_OFTEN, "{path} {email}");
}

/// The same for every address, whether there is an account and whether a mail goes out. A mail that is asked for again
/// is one more.
#[tokio::test]
async fn an_address_gets_one_mail_a_minute() {
    let server = open_server(true).await;
    let (_, browser) = person(&server, EMAIL, NAME).await;
    for (n, (path, email)) in [
        (REGISTER, EMAIL),
        (REGISTER, "nobody@example.com"),
        (RESET, EMAIL),
        (RESET, "nobody@example.com"),
        (OWN_ADDRESS, "new@example.com"),
        (OWN_ADDRESS, EMAIL),
    ]
    .into_iter()
    .enumerate()
    {
        // Always from somewhere else, so that it is the address that counts.
        let who = |step: usize| match path {
            OWN_ADDRESS => browser.login().behind_proxy(&computer(10 * n + step)),
            _ => stranger(10 * n + step),
        };
        let body = json!({"email": email, "current_password": PASSWORD});
        let first = ask(&server, who(0), path, body.clone()).await;
        assert_eq!(code(&first), STARTED, "{path} {email}: {}", first.1);
        let before = everything(&server.pool).await;
        let proof = json!({ "proof": first.1["proof"] });
        for (step, path, body) in [(1, path, body), (2, ANOTHER_MAIL, proof)] {
            let wait = wait_seconds(&ask(&server, who(step), path, body).await);
            assert!((50..=60).contains(&wait), "{path} {email}: {wait}");
        }
        // There is no new proof, and the code from the first mail is still the right one.
        assert_eq!(everything(&server.pool).await, before, "{path} {email}");
    }
    // The other way round.
    let waits = "waits@example.com";
    let proof = json!({ "proof": proof(&server, "register", waits, None).await });
    let answer = ask(&server, stranger(100), ANOTHER_MAIL, proof).await;
    assert_eq!(code(&answer), DONE);
    let answer = ask(&server, stranger(101), REGISTER, json!({ "email": waits })).await;
    assert_eq!(code(&answer), TOO_OFTEN);
}

/// Anybody can use the count of an address up. That must not keep its owner from a new password.
#[tokio::test]
async fn strangers_keep_nobody_from_a_new_password_on_a_known_device() {
    let server = open_server(true).await;
    let (web, app) = ("sanka.b@example.com", "sanka.c@example.com");
    let (again_web, again_app) = ("sanka.d@example.com", "sanka.e@example.com");
    // Each of the two is known to an account that begins and to one that asks for another mail.
    let (_, _) = person(&server, web, "参加者B").await;
    let (_, _) = person(&server, app, "参加者C").await;
    let (id_web, _) = person(&server, again_web, "参加者D").await;
    let (id_app, _) = person(&server, again_app, "参加者E").await;
    let clients = Client::both(&server);
    let accounts = [(web, again_web, id_web), (app, again_app, id_app)];
    for (client, (email, again, id)) in clients.iter().zip(&accounts) {
        assert_eq!(code(&client.log_in(again, PASSWORD).await), OK);
        assert_eq!(code(&client.log_in(email, PASSWORD).await), OK);
        // Nobody is logged in there any more. The mark is left.
        let answer = client.call(Method::POST, "/api/logout", None).await;
        assert_eq!(code(&answer), DONE);

        use_up(&server, RESET, email).await;
        use_up(&server, RESET, again).await;
        let answer = client.begin(RESET, json!({ "email": email })).await;
        assert_eq!(code(&answer), STARTED, "{email}: {}", answer.1);
        // That is a count too.
        let answer = client.begin(RESET, json!({ "email": email })).await;
        assert_eq!(code(&answer), TOO_OFTEN, "{email}");

        let proof = json!({ "proof": proof(&server, "reset", again, Some(id)).await });
        let answer = ask(&server, stranger(1), ANOTHER_MAIL, proof.clone()).await;
        assert_eq!(code(&answer), TOO_OFTEN, "{again}");
        let answer = client.begin(ANOTHER_MAIL, proof).await;
        assert_eq!(code(&answer), DONE, "{again}: {}", answer.1);
    }

    // A device that another account knows is one of a stranger, and so is a made-up one.
    let (_, _) = person(&server, EMAIL, NAME).await;
    use_up(&server, RESET, EMAIL).await;
    for client in &clients {
        let answer = client.begin(RESET, json!({ "email": EMAIL })).await;
        assert_eq!(code(&answer), TOO_OFTEN);
    }
    let made_up = json!({"email": EMAIL, "mark": "made up"});
    let answer = ask(&server, stranger(2), RESET, made_up).await;
    assert_eq!(code(&answer), TOO_OFTEN);
}

/// Whoever is logged in can begin to change to an address that somebody else has.
#[tokio::test]
async fn strangers_keep_nobody_from_proving_the_address_that_they_have() {
    let server = open_server(true).await;
    let (_, other) = person(&server, "sanka.b@example.com", "参加者B").await;
    let begin = async |browser: &Browser<'_>, number: usize, email: &str| {
        let who = browser.login().behind_proxy(&computer(number));
        let body = json!({"email": email, "current_password": PASSWORD});
        ask(&server, who, OWN_ADDRESS, body).await
    };
    let (_, begins) = unproven(&server, EMAIL, NAME).await;
    assert_eq!(code(&begin(&other, 1, EMAIL).await), STARTED);
    assert_eq!(code(&begin(&other, 2, EMAIL).await), TOO_OFTEN);
    let answer = begin(&begins, 3, EMAIL).await;
    assert_eq!(code(&answer), STARTED, "{}", answer.1);
    // That is a count too.
    assert_eq!(code(&begin(&begins, 4, EMAIL).await), TOO_OFTEN);

    // The same for another mail.
    let email = "sanka.c@example.com";
    let (id, _) = unproven(&server, email, "参加者C").await;
    assert_eq!(code(&begin(&other, 5, email).await), STARTED);
    let proof = proof(&server, "change", email, Some(&id)).await;
    let body = json!({ "proof": proof });
    for (only_own, expected) in [(false, TOO_OFTEN), (true, DONE), (true, TOO_OFTEN)] {
        let change = format!("only_own_address = {only_own}");
        change_proof(&server, &proof, &change).await;
        let answer = ask(&server, stranger(6), ANOTHER_MAIL, body.clone()).await;
        assert_eq!(code(&answer), expected, "{only_own}: {}", answer.1);
    }
}

#[tokio::test]
async fn strangers_keep_nobody_from_registering() {
    let server = open_server(true).await;
    let admin = administrator(&server).await;
    let (token, link) = new_link(&server, &admin, 1).await;
    // Whoever has been given a link has a count of their own.
    let new = "new@example.com";
    use_up(&server, REGISTER, new).await;
    let body = json!({"email": new, "link": token});
    let answer = ask(&server, stranger(1), REGISTER, body).await;
    assert_eq!(code(&answer), STARTED, "{}", answer.1);

    // The same for another mail, but only as long as the link works.
    for (n, (change, expected)) in [
        ("uses = 0", DONE),
        ("uses = max_uses", TOO_OFTEN),
        ("uses = 0, expires_at = now()", TOO_OFTEN),
    ]
    .into_iter()
    .enumerate()
    {
        let email = format!("again{n}@example.com");
        use_up(&server, REGISTER, &email).await;
        let proof = proof(&server, "register", &email, None).await;
        with_this_link(&server, &proof, &link).await;
        let change = format!("update registration_links set {change}");
        assert_eq!(server.sql(&change).await, 1);
        let body = json!({ "proof": proof });
        let answer = ask(&server, stranger(2), ANOTHER_MAIL, body).await;
        assert_eq!(code(&answer), expected, "{change}");
    }

    // Asking for a new password for an address without an account sends nothing, so nobody would notice.
    let other = "other@example.com";
    use_up(&server, RESET, other).await;
    let answer = ask(&server, stranger(3), REGISTER, json!({ "email": other })).await;
    assert_eq!(code(&answer), STARTED);
    server.mail.wait_for(other, 1).await;
}

#[tokio::test]
async fn a_computer_begins_thirty_times_an_hour() {
    let server = open_server(true).await;
    let admin = administrator(&server).await;
    let (link, _) = new_link(&server, &admin, 100).await;
    let (_, browser) = person(&server, EMAIL, NAME).await;
    for n in 0..30 {
        let email = format!("new{n}@example.com");
        let (path, body, expected) = match n % 3 {
            0 => (REGISTER, json!({ "email": email }), STARTED),
            1 => (RESET, json!({ "email": email }), STARTED),
            _ => {
                let proof = proof(&server, "register", &email, None).await;
                (ANOTHER_MAIL, json!({ "proof": proof }), DONE)
            }
        };
        let answer = ask(&server, stranger(1), path, body).await;
        assert_eq!(code(&answer), expected, "{n}: {}", answer.1);
    }
    let last = "last@example.com";
    let proof = proof(&server, "register", last, None).await;
    let body = json!({"email": last, "current_password": PASSWORD, "proof": proof});
    let own = browser.login().behind_proxy(&computer(1));
    for (path, who) in [
        (REGISTER, stranger(1)),
        (RESET, stranger(1)),
        (ANOTHER_MAIL, stranger(1)),
        (OWN_ADDRESS, own),
    ] {
        let wait = wait_seconds(&ask(&server, who, path, body.clone()).await);
        assert!((3000..=3600).contains(&wait), "{path}: {wait}");
    }
    // A whole class sits behind one address.
    for n in 0..31 {
        let body = json!({"email": format!("class{n}@example.com"), "link": link});
        let answer = ask(&server, stranger(1), REGISTER, body).await;
        assert_eq!(code(&answer), STARTED, "{n}: {}", answer.1);
    }
    let answer = ask(&server, stranger(2), RESET, body).await;
    assert_eq!(code(&answer), STARTED, "from somewhere else");
}

/// Otherwise a few computers that ask for made-up addresses would keep everybody from a new password.
#[tokio::test]
async fn only_mails_that_go_out_count_for_the_whole_server() {
    let server = open_server(true).await;
    let admin = administrator(&server).await;
    let (link, _) = new_link(&server, &admin, 1).await;
    let (_, browser) = person(&server, EMAIL, NAME).await;
    // By turns a start and another mail, never more than 25 from one computer.
    let nth = async |purpose: &str, path: &str, n: usize| {
        let email = format!("{purpose}{n}@example.com");
        let (path, body) = match n % 2 {
            0 => (path, json!({ "email": email })),
            _ => {
                let proof = proof(&server, purpose, &email, None).await;
                (ANOTHER_MAIL, json!({ "proof": proof }))
            }
        };
        let first = if purpose == "reset" { 0 } else { 100 };
        ask(&server, stranger(first + n / 25), path, body).await
    };
    // As many of each kind as would fill the count alone.
    for n in 0..302 {
        let answer = nth("reset", RESET, n).await;
        assert!(answer.0.is_success(), "{n}: {}", answer.1);
    }
    let body = json!({ "email": EMAIL });
    let answer = ask(&server, stranger(50), RESET, body.clone()).await;
    assert_eq!(code(&answer), STARTED);

    // Here every address gets a mail, one or the other.
    for n in 0..150 {
        let answer = nth("register", REGISTER, n).await;
        assert!(answer.0.is_success(), "{n}: {}", answer.1);
    }
    for n in [150, 151] {
        let answer = nth("register", REGISTER, n).await;
        assert_eq!(code(&answer), TOO_OFTEN, "{n}");
    }
    // That says nothing about new passwords, and nothing about whoever has a link.
    let answer = browser.call(Method::POST, RESET, Some(body)).await;
    assert_eq!(code(&answer), STARTED);
    let with_link = json!({"email": "linked@example.com", "link": link});
    let answer = ask(&server, stranger(200), REGISTER, with_link).await;
    assert_eq!(code(&answer), STARTED);
}

/// Whoever holds a link can neither write to thousands of addresses nor, without mail, ask about them.
#[tokio::test]
async fn a_link_for_one_person_is_good_for_ten_starts_a_day() {
    for has_mail in [true, false] {
        let server = open_server(has_mail).await;
        let admin = administrator(&server).await;
        let (token, link) = new_link(&server, &admin, 1).await;
        let nth = async |n: usize| {
            let email = format!("new{n}@example.com");
            if has_mail && n % 2 == 1 {
                let proof = proof(&server, "register", &email, None).await;
                with_this_link(&server, &proof, &link).await;
                let body = json!({ "proof": proof });
                return ask(&server, stranger(n), ANOTHER_MAIL, body).await;
            }
            let body = json!({"email": email, "link": token});
            ask(&server, stranger(n), REGISTER, body).await
        };
        for n in 0..10 {
            let answer = nth(n).await;
            assert!(answer.0.is_success(), "{has_mail} {n}: {}", answer.1);
        }
        for n in [10, 11] {
            let wait = wait_seconds(&nth(n).await);
            assert!(wait > 80_000, "{has_mail} {n}: {wait}");
        }
        let (other, _) = new_link(&server, &admin, 1).await;
        let body = json!({"email": "new10@example.com", "link": other});
        let answer = ask(&server, stranger(10), REGISTER, body).await;
        assert_eq!(code(&answer), STARTED, "{has_mail}: {}", answer.1);
    }
}

/// The same for whoever is logged in.
#[tokio::test]
async fn an_account_begins_ten_new_addresses_a_day() {
    for has_mail in [true, false] {
        let server = open_server(has_mail).await;
        let (id, browser) = person(&server, EMAIL, NAME).await;
        let (_, other) = person(&server, "sanka.b@example.com", "参加者B").await;
        let nth = async |n: usize, browser: &Browser<'_>, password: &str| {
            let email = format!("new{n}@example.com");
            if has_mail && n % 2 == 1 {
                let proof = proof(&server, "change", &email, Some(&id)).await;
                let body = json!({ "proof": proof });
                return ask(&server, stranger(n), ANOTHER_MAIL, body).await;
            }
            let body = json!({"email": email, "current_password": password});
            let who = browser.login().behind_proxy(&computer(n));
            ask(&server, who, OWN_ADDRESS, body).await
        };
        // A wrong password asks nothing about an address, and has a count of its own.
        assert_eq!(code(&nth(0, &browser, WRONG).await), LOGIN_FAILED);
        for n in 0..10 {
            let answer = nth(n, &browser, PASSWORD).await;
            assert!(answer.0.is_success(), "{has_mail} {n}: {}", answer.1);
        }
        for n in [10, 11] {
            let wait = wait_seconds(&nth(n, &browser, PASSWORD).await);
            assert!(wait > 80_000, "{has_mail} {n}: {wait}");
        }
        let answer = nth(12, &other, PASSWORD).await;
        assert_eq!(code(&answer), STARTED, "{has_mail}: {}", answer.1);
    }
}

/// It changes each time. But one login cannot fill the mailbox of its address, which may be that of somebody else.
#[tokio::test]
async fn an_account_with_ever_another_password_gets_three_mails_an_hour() {
    let server = open_server(true).await;
    for (n, client) in Client::both(&server).into_iter().enumerate() {
        let email = format!("again{n}@example.com");
        // The first mail is that somebody has set the password. It is not kept.
        let (_, _) = unproven(&server, &email, NAME).await;
        assert_eq!(code(&client.log_in(&email, PASSWORD).await), OK);
        let (mut present, mut new) = (PASSWORD, OTHER);
        for _ in 0..8 {
            let answer = match &client {
                Client::Web(browser) => browser.change_password(present, new).await,
                Client::App(app) => app.change_password(present, new).await,
            };
            assert_eq!(code(&answer), OK, "{}", answer.1);
            (present, new) = (new, present);
        }
        server.mail.wait_for(&email, 2).await;
        server.some_rounds().await;
        assert_eq!(server.mail.to(&email).len(), 2);
    }
}

/// The mail server says "not now", and the person asks for another mail. The first one must not come after it: its code
/// is not the right one any more.
#[tokio::test]
async fn a_mail_that_waits_goes_out_no_more_after_a_newer_one() {
    let server = server_with(|config| {
        config.trusted_proxies = TrustedProxies::read("127.0.0.1").unwrap();
        config.timing.mail.again = [Duration::from_millis(300); 4];
    })
    .await;
    let (_, browser) = person(&server, EMAIL, NAME).await;
    *server.mail.fails.lock().unwrap() = Some(SendFailure::Later("not now".into()));
    let answer = browser
        .call(Method::POST, RESET, Some(json!({ "email": EMAIL })))
        .await;
    let proof = proof_in(answer);
    // Somebody whom the account does not know has a count of their own, so nobody has to wait for a minute here.
    let body = json!({ "proof": proof });
    let answer = ask(&server, stranger(1), ANOTHER_MAIL, body).await;
    assert_eq!(code(&answer), DONE, "{}", answer.1);
    *server.mail.fails.lock().unwrap() = None;
    let sent = server.mail.code_for(EMAIL, 1).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(server.mail.to(EMAIL).len(), 1);
    assert_eq!(code(&try_code(&server, &proof, &sent.0).await), DONE);
}
