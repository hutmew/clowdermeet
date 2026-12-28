//! Mail: the setting, what stands between the server and the mail server, and the queue in front of it.
//!
//! `texts.rs` has every mail that this server ever sends, `smtp.rs` speaks with the mail server. No answer to a person
//! waits for a mail: `Post` takes it and sends it on its own.

pub mod smtp;
pub mod texts;

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use clowdermeet_protocol::ProofToken;
use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::AbortHandle;
use tracing::{info, warn};
use url::Host;

use crate::accounts::mail_address;
use smtp::Smtp;
use texts::{Letter, Texts};

/// One mail, as plain text. Only `texts.rs` makes them.
#[derive(Clone, PartialEq, Eq)]
pub struct Mail {
    /// In the form of `accounts::mail_address`.
    pub to: String,
    pub subject: String,
    pub text: String,
    /// All that the log says of what is in it. Those without one leave room in the queue for the others.
    pub has_code: bool,
}

/// It has an address in it, and often a code.
impl fmt::Debug for Mail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Mail(redacted)")
    }
}

/// Why a mail did not go out, with what the mail server or the connection has said. That can have the address in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendFailure {
    /// No connection, no TLS, no login, no answer in time: it is the mail server, or our setting.
    Server(String),
    /// "Not now" for this mail (4xx).
    Later(String),
    /// Never for this mail (5xx), such as an address that is not there.
    Refused(String),
}

impl SendFailure {
    fn said(&self) -> &str {
        match self {
            Self::Server(said) | Self::Later(said) | Self::Refused(said) => said,
        }
    }
}

/// The mail server, or what stands in for it in the tests.
pub trait Mailer: Send + Sync {
    /// Gives back what the mail server has said when it took the mail. That can have the address in it too.
    fn send(&self, mail: &Mail) -> BoxFuture<'_, Result<String, SendFailure>>;
    /// Connects and logs in, and sends nothing.
    fn check(&self) -> BoxFuture<'_, Result<(), SendFailure>>;
}

/// The waits of `Post`.
#[derive(Clone, Copy, Debug)]
pub struct MailTiming {
    /// How long everything for one mail may take.
    pub patience: Duration,
    /// How long the check may take whether the mail server is there again.
    pub check_patience: Duration,
    /// How often that is checked at most.
    pub check_every: Duration,
    /// After how long a mail is tried again, one after the other.
    pub again: [Duration; 4],
}

impl Default for MailTiming {
    fn default() -> Self {
        Self {
            patience: Duration::from_secs(30),
            check_patience: Duration::from_secs(5),
            check_every: Duration::from_secs(10),
            again: [5, 30, 120, 600].map(Duration::from_secs),
        }
    }
}

/// How many mails can wait. Those that will be tried again are among them.
const MAX_WAITING: usize = 200;
/// How many of them can be without a code. Nobody waits for those, so they never keep anybody from a code, however long
/// the mail server takes none of them.
const MAX_NOTICES: usize = 50;
/// How many go out at the same time, each with a connection of its own.
const AT_ONCE: usize = 4;
/// If the mail server takes none of so many mails, one after the other, it is hardly because of the addresses.
const MANY_REFUSED: usize = 8;

/// The queue in front of the mail server. The `App` has one, or none on a server without mail.
///
/// It is in memory, because a table would have codes in clear in it. So a restart loses what waits, and people ask for
/// another mail.
pub struct Post {
    /// One permit for each mail that can still come.
    places: Arc<Semaphore>,
    /// The same for those without a code. They need one of each.
    notices: Arc<Semaphore>,
    sender: Arc<Sender>,
    /// The last mail of each proof, as long as it is on its way. By the hash of the token, like everywhere else.
    of_proofs: Mutex<HashMap<[u8; 32], AbortHandle>>,
}

impl Post {
    pub fn new(mailer: Arc<dyn Mailer>, timing: MailTiming) -> Self {
        Self {
            places: Arc::new(Semaphore::new(MAX_WAITING)),
            notices: Arc::new(Semaphore::new(MAX_NOTICES)),
            of_proofs: Mutex::default(),
            sender: Arc::new(Sender {
                mailer,
                timing,
                going: Semaphore::new(AT_ONCE),
                state: Mutex::default(),
                looking: tokio::sync::Mutex::default(),
            }),
        }
    }

    /// Once, when the server starts. It does not wait for the mail server, and starts without it too.
    pub fn begin(&self) {
        let sender = self.sender.clone();
        tokio::spawn(async move {
            let _alone = sender.looking.lock().await;
            if sender.look().await {
                info!("the mail server is there");
            }
        });
    }

    /// Whether a mail has a chance now. The same for every address. As long as the mail server does not work this looks
    /// for it again, which can take some seconds.
    pub async fn is_ready(&self) -> bool {
        self.places.available_permits() > 0 && self.sender.is_there().await
    }

    /// Returns at once. Gives the mail up at `good_until`.
    pub fn post(&self, mail: Mail, good_until: Instant) {
        self.put_in(mail, good_until);
    }

    /// The same for the mail of a proof. It takes the place of the one before for the same proof, if that is still on its
    /// way: the code in it is not the right one any more, and it could arrive after this one.
    pub fn post_for(&self, proof: &ProofToken, mail: Mail, good_until: Instant) {
        let proof = Sha256::digest(&proof.0).into();
        let of_proofs = self.of_proofs.lock();
        let mut of_proofs = of_proofs.expect("nothing panics while holding it");
        of_proofs.retain(|_, on_its_way| !on_its_way.is_finished());
        if let Some(before) = of_proofs.remove(&proof) {
            before.abort();
            info!(
                mail = what(&mail),
                "a mail does not go out any more, because a newer one takes its place"
            );
        }
        if let Some(on_its_way) = self.put_in(mail, good_until) {
            of_proofs.insert(proof, on_its_way);
        }
    }

    /// None if there is no room.
    fn put_in(&self, mail: Mail, good_until: Instant) -> Option<AbortHandle> {
        let Some(place) = self.place_for(&mail) else {
            warn!(
                mail = what(&mail),
                "a mail did not go out, because too many wait"
            );
            return None;
        };
        let sender = self.sender.clone();
        let on_its_way = tokio::spawn(async move {
            sender.deliver(&mail, good_until).await;
            drop(place);
        });
        Some(on_its_way.abort_handle())
    }

    fn place_for(&self, mail: &Mail) -> Option<Vec<OwnedSemaphorePermit>> {
        let needed = match mail.has_code {
            true => vec![&self.places],
            false => vec![&self.notices, &self.places],
        };
        let places = needed.into_iter();
        let places = places.map(|places| places.clone().try_acquire_owned().ok());
        places.collect()
    }
}

/// Sends what is in the queue, and knows whether that works.
struct Sender {
    mailer: Arc<dyn Mailer>,
    timing: MailTiming,
    /// One permit for each mail that can go out now.
    going: Semaphore,
    state: Mutex<State>,
    /// Whoever has it looks whether the mail server is there. The others wait for what comes out of it.
    looking: tokio::sync::Mutex<()>,
}

/// What is known about the mail server.
#[derive(Default)]
struct State {
    /// Something has failed because of it, and nothing has worked since.
    is_away: bool,
    worked_at: Option<Instant>,
    looked_at: Option<Instant>,
    /// How many mails it has not taken since the last one that it has, although it works.
    refused: usize,
}

impl Sender {
    async fn deliver(&self, mail: &Mail, good_until: Instant) {
        let what = what(mail);
        let mut waits = self.timing.again.into_iter();
        let mut was_refused = false;
        loop {
            let going = self.going.acquire().await.expect("nobody closes it");
            let begun = Instant::now();
            if begun >= good_until {
                warn!(mail = what, "a mail did not go out in time");
                return;
            }
            let sent = within(self.timing.patience, self.mailer.send(mail)).await;
            drop(going);
            let failure = match sent {
                Ok(said) => {
                    self.has_worked();
                    self.state().refused = 0;
                    info!(
                        mail = what,
                        said = for_the_log(&said, &mail.to),
                        "a mail is out"
                    );
                    return;
                }
                Err(failure) => failure,
            };
            let reason = for_the_log(failure.said(), &mail.to);
            if matches!(failure, SendFailure::Server(_)) {
                self.has_failed(begun, &reason);
            } else if !was_refused {
                was_refused = true;
                self.has_refused();
            }
            let is_final = matches!(failure, SendFailure::Refused(_));
            let Some(wait) = waits.next().filter(|_| !is_final) else {
                warn!(mail = what, reason, "a mail did not go out");
                return;
            };
            warn!(mail = what, reason, again_in = ?wait, "a mail did not go out yet");
            tokio::time::sleep(wait).await;
        }
    }

    async fn is_there(self: &Arc<Self>) -> bool {
        if !self.state().is_away {
            return true;
        }
        // In a task of its own. Otherwise somebody who hangs up in the middle could keep all others from an answer.
        let sender = self.clone();
        let looking = tokio::spawn(async move {
            let _alone = sender.looking.lock().await;
            let State {
                is_away, looked_at, ..
            } = *sender.state();
            let is_due = looked_at.is_none_or(|at| at.elapsed() >= sender.timing.check_every);
            !is_away || (is_due && sender.look().await)
        });
        looking.await.unwrap_or(false)
    }

    /// Asks the mail server and sends nothing.
    async fn look(&self) -> bool {
        let begun = Instant::now();
        self.state().looked_at = Some(begun);
        match within(self.timing.check_patience, self.mailer.check()).await {
            Ok(()) => self.has_worked(),
            Err(failure) => self.has_failed(begun, &one_line(failure.said())),
        }
        !self.state().is_away
    }

    fn has_worked(&self) {
        let mut state = self.state();
        state.worked_at = Some(Instant::now());
        if std::mem::take(&mut state.is_away) {
            info!("the mail server works again");
        }
    }

    /// What began before the mail server has worked for the last time says nothing new about it. Otherwise one mail that
    /// takes too long would close the queue again after the mail server is back.
    fn has_failed(&self, begun: Instant, reason: &str) {
        let mut state = self.state();
        if state.is_away || state.worked_at.is_some_and(|at| begun < at) {
            return;
        }
        state.is_away = true;
        warn!(
            reason,
            "the mail server does not work, so nobody can have a mail"
        );
    }

    /// One more mail that the mail server has not taken. That keeps nobody from the next one, because it can be the fault
    /// of the address, and somebody could name wrong ones on purpose. But whoever runs the server has to hear of it.
    fn has_refused(&self) {
        let mut state = self.state();
        state.refused += 1;
        if state.refused == MANY_REFUSED {
            warn!(
                "the mail server works, but it has taken none of the last {MANY_REFUSED} mails. What it has said is in \
                 the lines before this one. The command mail-test tries it out"
            );
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        let state = self.state.lock();
        state.expect("nothing panics while holding the state")
    }
}

/// The limit of the crate for SMTP covers connecting only.
async fn within<T>(
    patience: Duration,
    answer: BoxFuture<'_, Result<T, SendFailure>>,
) -> Result<T, SendFailure> {
    let answer = tokio::time::timeout(patience, answer).await;
    answer.unwrap_or_else(|_| {
        let said = format!("no answer within {patience:?}");
        Err(SendFailure::Server(said))
    })
}

/// For the log. Not which mail it is: together with the time that would say more about somebody than it has to.
fn what(mail: &Mail) -> &'static str {
    match mail.has_code {
        true => "code",
        false => "notice",
    }
}

const MAX_SAID_CHARS: usize = 300;

/// What a mail server says can be several lines, and as long as it likes.
fn one_line(said: &str) -> String {
    let words: Vec<&str> = said.split_whitespace().collect();
    let line = words.join(" ");
    let line = line.chars().filter(|c| !c.is_control());
    line.take(MAX_SAID_CHARS).collect()
}

/// The same without the address that the mail goes to, or a part of it, and without all others.
fn for_the_log(said: &str, to: &str) -> String {
    let to = to.to_lowercase();
    let (name, host) = to.split_once('@').unwrap_or((&to, &to));
    let has_address =
        |word: &str| word.contains('@') || has_whole(word, name) || has_whole(word, host);
    let words = said
        .split_whitespace()
        .map(|word| match has_address(&word.to_lowercase()) {
            true => "(address)",
            false => word,
        });
    one_line(&words.collect::<Vec<_>>().join(" "))
}

/// Whether `part` stands in the word with no other letter or digit beside it.
fn has_whole(word: &str, part: &str) -> bool {
    let is_edge = |beside: Option<char>| !beside.is_some_and(char::is_alphanumeric);
    word.match_indices(part).any(|(at, found)| {
        is_edge(word[..at].chars().next_back()) && is_edge(word[at + found.len()..].chars().next())
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailSecurity {
    /// TLS is demanded after the greeting. If the mail server does not offer it, nothing is sent.
    StartTls,
    /// TLS from the start.
    Tls,
    None,
}

/// How this server reaches its mail server.
#[derive(Clone, PartialEq, Eq)]
pub struct MailSettings {
    pub host: String,
    pub security: MailSecurity,
    pub port: u16,
    pub login: Option<MailLogin>,
    /// Address of the sender.
    pub from: String,
    pub from_name: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct MailLogin {
    pub user: String,
    pub password: String,
}

impl fmt::Debug for MailLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MailLogin(redacted)")
    }
}

impl fmt::Debug for MailSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MailSettings")
            .field("host", &self.host)
            .field("security", &self.security)
            .field("port", &self.port)
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

/// What says nothing without `MAIL_HOST`.
const BESIDE_THE_HOST: [&str; 6] = [
    "MAIL_FROM",
    "MAIL_FROM_NAME",
    "MAIL_USER",
    "MAIL_PASSWORD",
    "MAIL_PORT",
    "MAIL_SECURITY",
];

impl MailSettings {
    /// From the variables `MAIL_…`. `var` gives the value of one, and None if it is empty. None without `MAIL_HOST`:
    /// this server sends no mail. An error names the variable and never its value.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Option<Self>> {
        let Some(host) = var("MAIL_HOST") else {
            // To take `MAIL_HOST` away is how mail is turned off. But it can be a slip as well.
            let mut others = BESIDE_THE_HOST.into_iter();
            if let Some(name) = others.find(|name| var(name).is_some()) {
                warn!("{name} is set, but MAIL_HOST is not. Without it this server sends no mail");
            }
            return Ok(None);
        };
        let host = host_of(&host).context(
            "MAIL_HOST has to be the name or the address of the mail server, without a port",
        )?;
        let security = match var("MAIL_SECURITY").as_deref() {
            None | Some("starttls") => MailSecurity::StartTls,
            Some("tls") => MailSecurity::Tls,
            Some("none") => MailSecurity::None,
            Some(_) => bail!("MAIL_SECURITY has to be starttls, tls or none"),
        };
        let port = match var("MAIL_PORT") {
            Some(port) => port.parse().ok().filter(|port| *port != 0),
            None => Some(match security {
                MailSecurity::StartTls => 587,
                MailSecurity::Tls => 465,
                MailSecurity::None => 25,
            }),
        };
        let port = port.context("MAIL_PORT has to be a number from 1 to 65535")?;
        let login = match (var("MAIL_USER"), var("MAIL_PASSWORD")) {
            (Some(user), Some(password)) => Some(MailLogin { user, password }),
            (None, None) => None,
            (Some(_), None) => bail!("MAIL_USER is set, but MAIL_PASSWORD is not"),
            (None, Some(_)) => bail!("MAIL_PASSWORD is set, but MAIL_USER is not"),
        };
        let from = var("MAIL_FROM").context(
            "MAIL_FROM is not set. With MAIL_HOST it has to be the address of the sender",
        )?;
        let from = mail_address(&from, true).context("MAIL_FROM has to be a mail address")?;
        let from_name = var("MAIL_FROM_NAME").unwrap_or_else(|| "clowdermeet".to_owned());
        ensure!(
            !from_name.chars().any(char::is_control),
            "MAIL_FROM_NAME has to be one line of text"
        );
        if security == MailSecurity::None && (login.is_some() || !is_this_computer(&host)) {
            warn!(
                "MAIL_SECURITY is none: mails, codes and the login to the mail server cross the network for everybody to read"
            );
        }
        Ok(Some(Self {
            host,
            security,
            port,
            login,
            from,
            from_name,
        }))
    }
}

/// A name in the form that DNS uses, or an address.
fn host_of(typed: &str) -> Option<String> {
    if let Ok(address) = typed.parse::<IpAddr>() {
        return Some(address.to_string());
    }
    match Host::parse(typed) {
        Ok(Host::Domain(name)) => Some(name),
        _ => None,
    }
}

fn is_this_computer(host: &str) -> bool {
    let is_loopback = |address: IpAddr| address.is_loopback();
    host == "localhost" || host.parse().is_ok_and(is_loopback)
}

const MAX_CONTACT_CHARS: usize = 200;

/// The line of `CONTACT`, for people who need help. None if it is empty.
pub fn contact(line: Option<String>) -> anyhow::Result<Option<String>> {
    let Some(line) = line.map(|line| line.trim().to_owned()) else {
        return Ok(None);
    };
    ensure!(
        line.chars().count() <= MAX_CONTACT_CHARS && !line.chars().any(char::is_control),
        "CONTACT has to be one line with at most {MAX_CONTACT_CHARS} characters"
    );
    Ok((!line.is_empty()).then_some(line))
}

/// The command `mail-test`: sends one mail, and gives back what the mail server has said. An error says how far it
/// came, with the words in brackets that the documents have for it.
pub async fn mail_test(
    settings: Option<&MailSettings>,
    web_origin: &str,
    contact: Option<&str>,
    typed: &str,
) -> anyhow::Result<String> {
    let settings = settings.context("MAIL_HOST is not set, so this server sends no mail")?;
    let to = mail_address(typed, true).context("this is no address that a mail could reach")?;
    let mail = Texts::new(web_origin, contact).mail(&to, &Letter::Test);
    let without_login = MailSettings {
        login: None,
        ..settings.clone()
    };
    let without_login = Smtp::new(&without_login, web_origin)?;
    let mailer = Smtp::new(settings, web_origin)?;
    let patience = MailTiming::default().patience;
    try_out(&without_login, &mailer, &mail, patience).await
}

/// One step after the other. The crate for SMTP calls a wrong login and an address that is refused alike.
async fn try_out(
    without_login: &dyn Mailer,
    mailer: &dyn Mailer,
    mail: &Mail,
    patience: Duration,
) -> anyhow::Result<String> {
    if let Err(failure) = within(patience, without_login.check()).await {
        let said = failure.said();
        // The crate has no other sign for it.
        if said.contains("invalid peer certificate") {
            bail!(
                "the certificate of the mail server does not count (証明書を確認できない): {said}"
            );
        }
        bail!("the mail server cannot be reached (接続できない): {said}");
    }
    if let Err(failure) = within(patience, mailer.check()).await {
        bail!(
            "the mail server refuses the login (ログインできない): {}",
            failure.said()
        );
    }
    match within(patience, mailer.send(mail)).await {
        Ok(said) => Ok(format!("the mail server has taken the mail: {said}")),
        Err(SendFailure::Server(said)) => {
            bail!("the mail server does not answer any more (接続できない): {said}")
        }
        Err(SendFailure::Later(said)) => bail!(
            "the mail server refuses the recipient or the sender for now, so try again later (宛先か送信元が断られた): {said}"
        ),
        Err(SendFailure::Refused(said)) => {
            bail!(
                "the mail server refuses the recipient or the sender (宛先か送信元が断られた): {said}"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(vars: &[(&str, &str)]) -> anyhow::Result<Option<MailSettings>> {
        MailSettings::read(|name| {
            let found = vars.iter().find(|(var, _)| *var == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn a_setting_has_a_host_and_a_sender() {
        assert_eq!(read(&[]).unwrap(), None);
        assert_eq!(read(&[("MAIL_FROM", "meet@example.com")]).unwrap(), None);
        let least = [
            ("MAIL_HOST", "mail.example.com"),
            ("MAIL_FROM", "Meet@例え.test"),
        ];
        let settings = read(&least).unwrap().unwrap();
        assert_eq!(settings.security, MailSecurity::StartTls);
        assert_eq!(settings.port, 587);
        assert_eq!(settings.login, None);
        assert_eq!(settings.from, "meet@xn--r8jz45g.test");
        assert_eq!(settings.from_name, "clowdermeet");
        for (typed, expected) in [
            ("Mail.例え.test", "mail.xn--r8jz45g.test"),
            ("localhost", "localhost"),
            ("192.0.2.1", "192.0.2.1"),
            ("::1", "::1"),
        ] {
            let settings = read(&[("MAIL_HOST", typed), ("MAIL_FROM", "meet@example.com")]);
            assert_eq!(settings.unwrap().unwrap().host, expected);
        }
    }

    /// Whatever the mail server makes of the address, and whoever else it names.
    #[test]
    fn no_part_of_an_address_gets_into_the_log() {
        const TO: &str = "sanka.a+meet@mail.example.com";
        for (said, expected) in [
            ("2.0.0 Ok: queued as 4F1A2B", "2.0.0 Ok: queued as 4F1A2B"),
            (
                "5.1.1 <sanka.a+meet@mail.example.com>: no such user",
                "5.1.1 (address) no such user",
            ),
            (
                "unknown user Sanka.A+Meet in Mail.Example.COM.",
                "unknown user (address) in (address)",
            ),
            ("to=<sanka.a+meet>,host=[mail.example.com]:25", "(address)"),
            ("ask kanri@example.org", "ask (address)"),
            // One line in the log, whatever it says.
            (
                "first line\r\n2026-12-27 INFO\tanother\u{7}",
                "first line 2026-12-27 INFO another",
            ),
        ] {
            assert_eq!(for_the_log(said, TO), expected);
        }
        // A short name stands in many words, and those say what is wrong.
        let said = "a mailbox is unavailable: a@b.test, a";
        let expected = "(address) mailbox is unavailable: (address) (address)";
        assert_eq!(for_the_log(said, "a@b.test"), expected);
        assert_eq!(for_the_log(&"long ".repeat(1000), TO).len(), 300);
    }

    /// Says nothing at one of the three steps of `mail-test`.
    struct Silent(&'static str);

    impl Mailer for Silent {
        fn send(&self, _mail: &Mail) -> BoxFuture<'_, Result<String, SendFailure>> {
            Box::pin(async {
                match self.0 {
                    "send" => std::future::pending().await,
                    _ => Ok("taken".to_owned()),
                }
            })
        }

        fn check(&self) -> BoxFuture<'_, Result<(), SendFailure>> {
            Box::pin(async {
                match self.0 {
                    "check" => std::future::pending().await,
                    _ => Ok(()),
                }
            })
        }
    }

    #[tokio::test]
    async fn mail_test_does_not_wait_for_ever() {
        let mail = Texts::new("https://meet.example.com", None);
        let mail = mail.mail("sanka.a@example.com", &Letter::Test);
        let patience = Duration::from_millis(50);
        for (without_login, with_login, expected) in [
            ("check", "", "接続できない"),
            ("", "check", "ログインできない"),
            ("", "send", "接続できない"),
        ] {
            let (one, other) = (Silent(without_login), Silent(with_login));
            let said = try_out(&one, &other, &mail, patience).await.unwrap_err();
            let said = said.to_string();
            assert!(said.contains(expected), "{said}");
            assert!(said.contains("no answer within 50ms"), "{said}");
        }
        let said = try_out(&Silent(""), &Silent(""), &mail, patience).await;
        assert_eq!(said.unwrap(), "the mail server has taken the mail: taken");
    }

    /// It ends up in logs, together with the rest of the configuration.
    #[test]
    fn nobody_sees_the_login_in_debug_output() {
        let settings = read(&[
            ("MAIL_HOST", "mail.example.com"),
            ("MAIL_FROM", "meet@example.com"),
            ("MAIL_USER", "letmein-user"),
            ("MAIL_PASSWORD", "letmein-password"),
        ]);
        let shown = format!("{:?}", settings.unwrap().unwrap());
        assert!(!shown.contains("letmein"), "{shown}");
        let mail = Mail {
            to: "letmein@example.com".into(),
            subject: "letmein".into(),
            text: "letmein".into(),
            has_code: true,
        };
        assert!(!format!("{mail:?}").contains("letmein"));
    }
}
