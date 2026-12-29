//! How often somebody can have a mail sent, begin to register, ask about an address, order a transcript, or try a key.
//!
//! All counts are in memory, like those of wrong passwords, and a restart forgets them. They are told the time. An
//! address counts in the form of `accounts::address`. Beyond a limit the answer is 429 `too_often` with the seconds
//! until it goes on, the same for everybody.
//!
//! What is counted, and how much of it is allowed:
//!
//! | Counted by | Limit |
//! |---|---|
//! | address, one count each for `Start::Register`, `Start::Reset` and `Start::NewEmail` | 1 mail a minute, 5 an hour, 10 a day |
//! | address together with a registration link that works | the same numbers, a count of its own |
//! | address, for a new password, asked for by a device that this account knows | the same numbers, a count of its own |
//! | registration link | 5 mails a day for each person it is for, at least 10. On a server without mail as many starts |
//! | account, for a new address | 10 starts a day, with and without mail |
//! | account, for proving the address that it has | 1 mail a minute, 5 an hour, 10 a day. Nothing that others do with this address counts |
//! | account, for the news that it has another password | 3 mails an hour, 10 a day. Beyond that the password changes all the same, and no mail goes out |
//! | account, for inviting on a server without mail | 30 invitations an hour that are refused because nobody has the address |
//! | account, for a transcript, for trying one again and for a summary, together | 30 orders an hour, with and without mail |
//! | account, for trying a key that is saved | 5 a minute, 60 an hour, with and without mail |
//! | origin | 30 starts an hour. Those with a registration link that works do not count |
//! | the whole server | 150 mails an hour for registering without a link, and 150 for new passwords. Only mails that go out count, and none for a device that the account knows |
//!
//! On a server without mail only those of the link, of the account, of inviting, of ordering and of keys hold.
//!
//! The limits hold for the last minute, hour or day at any moment, and not from one full hour to the next.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::Context;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use clowdermeet_protocol::{AccountId, RegistrationLinkId};
use ipnet::{IpNet, Ipv6Net};
use sha2::{Digest, Sha256};
use tracing::warn;

use crate::App;
use crate::http::Failure;

/// The proxies whose `X-Forwarded-For` counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrustedProxies(Vec<IpNet>);

impl TrustedProxies {
    /// Addresses and networks with commas between them, such as `127.0.0.1,10.0.0.0/8`.
    pub fn read(text: &str) -> anyhow::Result<Self> {
        let entries = text.split(',').map(str::trim);
        let entries = entries.filter(|entry| !entry.is_empty());
        let read = |entry: &str| {
            let address = entry.parse::<IpAddr>().map(IpNet::from);
            address.or_else(|_| entry.parse::<IpNet>())
        };
        let proxies = entries.map(read).collect::<Result<_, _>>();
        Ok(Self(proxies.context(
            "it has to be addresses and networks, such as 127.0.0.1,10.0.0.0/8",
        )?))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        let address = address.to_canonical();
        self.0.iter().any(|network| network.contains(&address))
    }
}

const FORWARDED_FOR: &str = "x-forwarded-for";

/// Where a request comes from, as far as it is counted: an IPv4 address, or the first 56 bits of an IPv6 address.
/// Providers give a household as many of those as that to use as it likes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Origin(IpNet);

impl Origin {
    /// `peer` is whoever has connected. Only if that is a proxy that the operator has named does the header count.
    /// Anybody else can write into it whatever they like.
    pub fn of(peer: IpAddr, headers: &HeaderMap, proxies: &TrustedProxies) -> Self {
        Self::at(whoever_asks(peer, headers, proxies))
    }

    fn at(address: IpAddr) -> Self {
        Self(match address {
            IpAddr::V4(_) => IpNet::from(address),
            IpAddr::V6(address) => {
                let household = Ipv6Net::new(address, 56).expect("56 is less than 128");
                household.trunc().into()
            }
        })
    }
}

/// One of the proxies if that does not say for whom it asks.
fn whoever_asks(peer: IpAddr, headers: &HeaderMap, proxies: &TrustedProxies) -> IpAddr {
    let mut address = peer.to_canonical();
    // Each proxy adds the address of whoever has connected to it at the end. So what stands before the first
    // address that is no proxy of ours is only what somebody claims.
    let entries = headers.get_all(FORWARDED_FOR).iter().rev();
    let mut entries = entries.flat_map(|line| line.as_bytes().rsplit(|byte| *byte == b','));
    while proxies.contains(address) {
        // One that cannot be read ends it as well.
        let Some(before) = entries.next().and_then(forwarded) else {
            break;
        };
        address = before;
    }
    address
}

/// Some proxies write the port too.
fn forwarded(entry: &[u8]) -> Option<IpAddr> {
    let entry = std::str::from_utf8(entry).ok()?.trim();
    let address = entry.parse::<IpAddr>().ok();
    let address = address.or_else(|| Some(entry.parse::<SocketAddr>().ok()?.ip()));
    address.map(|address| address.to_canonical())
}

impl FromRequestParts<Arc<App>> for Origin {
    type Rejection = Failure;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, Failure> {
        let peer = ConnectInfo::<SocketAddr>::from_request_parts(parts, app).await;
        let ConnectInfo(peer) = peer.map_err(Failure::internal)?;
        let proxies = &app.config.trusted_proxies;
        if parts.headers.contains_key(FORWARDED_FOR) && !proxies.contains(peer.ip()) {
            app.limits.tell_about_proxy(peer.ip());
        }
        let address = whoever_asks(peer.ip(), &parts.headers, proxies);
        if proxies.contains(address) {
            app.limits.tell_about_silent_proxy(address);
        }
        Ok(Self::at(address))
    }
}

/// What somebody wants to have a mail for, or begins without one on a server without mail.
#[derive(Clone, Copy, Debug)]
pub enum Start<'a> {
    /// Registering without a link.
    Register,
    /// Registering with a link that works, for so many people.
    RegisterWithLink {
        link: &'a RegistrationLinkId,
        max_uses: u32,
    },
    /// A new password.
    Reset,
    /// A new password, asked for by a browser or an app that this account knows.
    ResetOnKnownDevice,
    /// A new address for an account.
    NewEmail { account: &'a AccountId },
    /// That the address which this account has already is its own. Anybody can use the count of an address up by wanting
    /// it for themselves, and that must not keep its owner from this.
    OwnEmail { account: &'a AccountId },
}

/// A count is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooOften {
    /// Until it goes on.
    pub wait: Duration,
}

impl From<TooOften> for Failure {
    fn from(TooOften { wait }: TooOften) -> Self {
        Self::too_often(wait)
    }
}

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What an address has a count of its own for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Purpose {
    Register,
    Reset,
    ResetOnKnownDevice,
    NewEmail,
}

/// What has a count of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Counted {
    Address(Email, Purpose),
    AddressWithLink(Email, RegistrationLinkId),
    Link {
        id: RegistrationLinkId,
        max_uses: u32,
    },
    NewEmailOf(AccountId),
    OwnEmailOf(AccountId),
    NewPasswordOf(AccountId),
    InvitingBy(AccountId),
    TextsBy(AccountId),
    KeysBy(AccountId),
    Origin(Origin),
    /// Mails of the whole server.
    Server(Purpose),
}

/// The hash of an address, so that all are as long as each other, and none stands in the memory for a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Email([u8; 32]);

impl Counted {
    /// So many within so long, the shortest time first.
    fn limits(&self) -> Vec<(usize, Duration)> {
        match self {
            Self::Address(..) | Self::AddressWithLink(..) | Self::OwnEmailOf(_) => {
                vec![(1, MINUTE), (5, HOUR), (10, DAY)]
            }
            Self::Link { max_uses, .. } => vec![((*max_uses as usize * 5).max(10), DAY)],
            Self::NewEmailOf(_) => vec![(10, DAY)],
            Self::NewPasswordOf(_) => vec![(3, HOUR), (10, DAY)],
            Self::InvitingBy(_) | Self::TextsBy(_) | Self::Origin(_) => vec![(30, HOUR)],
            Self::KeysBy(_) => vec![(5, MINUTE), (60, HOUR)],
            Self::Server(_) => vec![(150, HOUR)],
        }
    }

    /// Whether it is asked on a server without mail.
    fn holds_without_mail(&self) -> bool {
        matches!(
            self,
            Self::Link { .. }
                | Self::NewEmailOf(_)
                | Self::InvitingBy(_)
                | Self::TextsBy(_)
                | Self::KeysBy(_)
        )
    }
}

const MAX_COUNTED: usize = 10_000;

/// When each of them was counted, the last one at the end. Not more than its limits ask for.
#[derive(Debug, Default)]
struct Counts(HashMap<Counted, VecDeque<Instant>>);

impl Counts {
    /// How long until one more is allowed. Zero if it is allowed now.
    fn wait(&self, counted: &Counted, now: Instant) -> Duration {
        let Some(times) = self.0.get(counted) else {
            return Duration::ZERO;
        };
        let waits = counted.limits().into_iter().map(|(most, within)| {
            let first = times.len().checked_sub(most).map(|first| times[first]);
            first.map_or(Duration::ZERO, |first| {
                within.saturating_sub(now.saturating_duration_since(first))
            })
        });
        waits.max().unwrap_or_default()
    }

    fn add(&mut self, counted: Counted, now: Instant) {
        if !self.0.contains_key(&counted) && self.0.len() >= MAX_COUNTED {
            self.make_room(now);
        }
        let most = counted.limits().into_iter().map(|(most, _)| most).max();
        let times = self.0.entry(counted).or_default();
        times.push_back(now);
        while times.len() > most.unwrap_or_default() {
            times.pop_front();
        }
    }

    /// First goes what no limit asks for any more. If that is not enough, the one goes that has been counted least, and
    /// of those the oldest. So whoever makes up many addresses pushes out their own, and not the one that they have
    /// used up.
    fn make_room(&mut self, now: Instant) {
        self.0.retain(|counted, times| {
            let longest = counted.limits().last().map(|(_, within)| *within);
            let last = times.back();
            last.map(|last| now.saturating_duration_since(*last)) < longest
        });
        if self.0.len() >= MAX_COUNTED {
            let least = self
                .0
                .iter()
                .min_by_key(|(_, times)| (times.len(), times.back().copied()));
            let least = least.map(|(counted, _)| counted.clone());
            least.and_then(|counted| self.0.remove(&counted));
        }
    }
}

/// Every count of this server.
#[derive(Debug)]
pub struct Limits {
    has_mail: bool,
    counts: Mutex<Counts>,
    /// When the log has said for the last time that a count of the whole server is full.
    told: Mutex<HashMap<Purpose, Instant>>,
    has_told_about_proxy: AtomicBool,
    has_told_about_silent_proxy: AtomicBool,
}

impl Limits {
    pub fn new(has_mail: bool) -> Self {
        Self {
            has_mail,
            counts: Mutex::default(),
            told: Mutex::default(),
            has_told_about_proxy: AtomicBool::new(false),
            has_told_about_silent_proxy: AtomicBool::new(false),
        }
    }

    /// Before the account is looked for. Counts a start with this address, or another mail for it, unless one of the
    /// counts is full. Then nothing is counted.
    pub fn start(
        &self,
        what: Start<'_>,
        email: &str,
        origin: Origin,
        now: Instant,
    ) -> Result<(), TooOften> {
        let email = Email(Sha256::digest(email).into());
        let (mut counted, server) = match what {
            Start::Register => (
                vec![
                    Counted::Address(email, Purpose::Register),
                    Counted::Origin(origin),
                ],
                Some(Counted::Server(Purpose::Register)),
            ),
            // No origin: a whole class may sit behind one address.
            Start::RegisterWithLink { link, max_uses } => (
                vec![
                    Counted::AddressWithLink(email, link.clone()),
                    Counted::Link {
                        id: link.clone(),
                        max_uses,
                    },
                ],
                None,
            ),
            Start::Reset => (
                vec![
                    Counted::Address(email, Purpose::Reset),
                    Counted::Origin(origin),
                ],
                Some(Counted::Server(Purpose::Reset)),
            ),
            Start::ResetOnKnownDevice => (
                vec![
                    Counted::Address(email, Purpose::ResetOnKnownDevice),
                    Counted::Origin(origin),
                ],
                None,
            ),
            Start::NewEmail { account } => (
                vec![
                    Counted::Address(email, Purpose::NewEmail),
                    Counted::NewEmailOf(account.clone()),
                    Counted::Origin(origin),
                ],
                None,
            ),
            Start::OwnEmail { account } => (
                vec![
                    Counted::OwnEmailOf(account.clone()),
                    Counted::Origin(origin),
                ],
                None,
            ),
        };
        counted.retain(|counted| self.has_mail || counted.holds_without_mail());
        let server = server.filter(|_| self.has_mail);
        let mut counts = self.counts();
        let waits = counted.iter().chain(&server);
        let wait = waits.map(|counted| counts.wait(counted, now)).max();
        if let Some(wait) = wait.filter(|wait| !wait.is_zero()) {
            return Err(TooOften { wait });
        }
        for counted in counted {
            counts.add(counted, now);
        }
        Ok(())
    }

    /// A mail for this goes into the queue. Only this raises the count of the whole server, which `start` looks at.
    pub fn mail_goes_out(&self, what: Start<'_>, now: Instant) {
        let (purpose, mails) = match what {
            Start::Register => (Purpose::Register, "for registering without a link"),
            Start::Reset => (Purpose::Reset, "for new passwords"),
            Start::RegisterWithLink { .. }
            | Start::ResetOnKnownDevice
            | Start::NewEmail { .. }
            | Start::OwnEmail { .. } => return,
        };
        let server = Counted::Server(purpose);
        let is_full = {
            let mut counts = self.counts();
            counts.add(server.clone(), now);
            !counts.wait(&server, now).is_zero()
        };
        if is_full && self.has_to_tell(purpose, now) {
            warn!(
                "no more mails {mails} for now: this server has sent as many as it may in an hour"
            );
        }
    }

    /// Once an hour is enough, however long somebody goes on.
    fn has_to_tell(&self, purpose: Purpose, now: Instant) -> bool {
        let mut told = self.told.lock().expect("nothing panics while holding it");
        let last = told.get(&purpose);
        if last.is_some_and(|last| now.saturating_duration_since(*last) < HOUR) {
            return false;
        }
        told.insert(purpose, now);
        true
    }

    /// Whether the person hears by mail that this account has another password now. Counts it if so. Otherwise a single
    /// login could send as many mails as it likes, also to somebody whose address it only claims to have.
    ///
    /// The news that an account has another address needs no count: each of them has a start of its own before it.
    pub fn tell_of_new_password(&self, account: &AccountId, now: Instant) -> bool {
        let news = Counted::NewPasswordOf(account.clone());
        let mut counts = self.counts();
        let is_allowed = self.has_mail && counts.wait(&news, now).is_zero();
        if is_allowed {
            counts.add(news, now);
        }
        is_allowed
    }

    /// On a server without mail, before somebody learns whether an address that they invite has an account. It counts
    /// until `everybody_was_there`, so that asking many at once does not help.
    pub fn invite(&self, account: &AccountId, now: Instant) -> Result<(), TooOften> {
        self.one_more(Counted::InvitingBy(account.clone()), now)
    }

    /// Before anything is sent to a service that costs money, on a server without mail too. Every order counts, also one
    /// that is refused afterwards.
    pub fn order_text(&self, account: &AccountId, now: Instant) -> Result<(), TooOften> {
        self.one_more(Counted::TextsBy(account.clone()), now)
    }

    /// Before a service is asked whether it takes a key. It has no price, but it is a request of this server.
    pub fn try_key(&self, account: &AccountId, now: Instant) -> Result<(), TooOften> {
        self.one_more(Counted::KeysBy(account.clone()), now)
    }

    fn one_more(&self, counted: Counted, now: Instant) -> Result<(), TooOften> {
        let mut counts = self.counts();
        let wait = counts.wait(&counted, now);
        if !wait.is_zero() {
            return Err(TooOften { wait });
        }
        counts.add(counted, now);
        Ok(())
    }

    /// Takes the last `invite` of this account back.
    pub fn everybody_was_there(&self, account: &AccountId) {
        let inviting = Counted::InvitingBy(account.clone());
        if let Entry::Occupied(mut times) = self.counts().0.entry(inviting) {
            times.get_mut().pop_back();
            if times.get().is_empty() {
                times.remove();
            }
        }
    }

    /// Once after each start. Without it nobody would notice that all people behind a proxy share the counts of one.
    fn tell_about_proxy(&self, peer: IpAddr) {
        if !self.has_told_about_proxy.swap(true, Relaxed) {
            warn!(
                %peer,
                "X-Forwarded-For came from an address that TRUSTED_PROXIES does not name, so it does not count. If \
                 this is the proxy in front of this server, put its address there"
            );
        }
    }

    /// The same for a proxy that the setting does name, but that does not write the header, or not so that it can be read.
    fn tell_about_silent_proxy(&self, proxy: IpAddr) {
        if !self.has_told_about_silent_proxy.swap(true, Relaxed) {
            warn!(
                %proxy,
                "this proxy does not say in X-Forwarded-For for whom it asks, so all people behind it share the counts \
                 of one. Let the proxy write the header"
            );
        }
    }

    fn counts(&self) -> MutexGuard<'_, Counts> {
        let counts = self.counts.lock();
        counts.expect("nothing panics while holding the counts")
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const EMAIL: &str = "sanka.a@example.com";

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    /// Another computer for each number.
    fn origin(number: u32) -> Origin {
        let address = IpAddr::V4(Ipv4Addr::from_bits(0x0a00_0000 + number));
        Origin::of(address, &HeaderMap::new(), &TrustedProxies::default())
    }

    fn email(number: u32) -> String {
        format!("sanka.{number}@example.com")
    }

    fn wait(answer: Result<(), TooOften>) -> Duration {
        answer.expect_err("nothing is full").wait
    }

    /// Everything that somebody can begin with an address, each for somebody of their own.
    fn every_start(test: impl Fn(Start<'_>)) {
        let (link, account) = (
            RegistrationLinkId("link".into()),
            AccountId("account".into()),
        );
        test(Start::Register);
        test(Start::RegisterWithLink {
            link: &link,
            max_uses: 100,
        });
        test(Start::Reset);
        test(Start::ResetOnKnownDevice);
        test(Start::NewEmail { account: &account });
        test(Start::OwnEmail { account: &account });
    }

    #[test]
    fn an_address_gets_one_mail_a_minute_and_five_an_hour_and_ten_a_day() {
        every_start(|what| {
            let limits = Limits::new(true);
            let first = Instant::now();
            // Always from another computer, so that only the count of the address is full.
            let start = |after: u64| {
                let origin = origin(after as u32);
                limits.start(what, EMAIL, origin, first + seconds(after))
            };
            start(0).unwrap();
            assert_eq!(wait(start(0)), seconds(60), "{what:?}");
            assert_eq!(wait(start(59)), seconds(1), "{what:?}");
            for after in [60, 120, 180, 240] {
                start(after).unwrap();
            }
            assert_eq!(wait(start(300)), seconds(3300), "{what:?}");
            assert_eq!(wait(start(3599)), seconds(1), "{what:?}");
            for after in [3600, 3660, 3720, 3780, 3840] {
                start(after).unwrap();
            }
            // The day is longer than what is left of the hour.
            assert_eq!(wait(start(3900)), seconds(86_400 - 3900), "{what:?}");
            assert_eq!(wait(start(86_399)), seconds(1), "{what:?}");
            start(86_400).unwrap();
            assert_eq!(wait(start(86_401)), seconds(59), "{what:?}");
        });
    }

    /// Otherwise a stranger who asks for new passwords for an address, which sends nothing if it has no account, could
    /// keep its owner from registering without anybody noticing. And one who knows the address could keep them from a
    /// new password at home.
    #[test]
    fn using_one_count_of_an_address_up_leaves_the_others() {
        let limits = Limits::new(true);
        let now = Instant::now();
        let one = RegistrationLinkId("one".into());
        let other = RegistrationLinkId("other".into());
        let with = |link| Start::RegisterWithLink { link, max_uses: 1 };
        let account = AccountId("account".into());
        let starts = [
            Start::Register,
            Start::Reset,
            Start::ResetOnKnownDevice,
            Start::NewEmail { account: &account },
            with(&one),
            with(&other),
        ];
        for what in starts {
            limits
                .start(what, EMAIL, origin(1), now)
                .expect("a count of its own");
            assert_eq!(wait(limits.start(what, EMAIL, origin(2), now)), seconds(60));
        }
        for what in starts {
            let other = limits.start(what, "sanka.b@example.com", origin(3), now);
            other.expect("another address");
        }
    }

    /// Whoever is logged in can begin to change to the address of somebody else.
    #[test]
    fn strangers_keep_nobody_from_proving_the_address_that_they_have() {
        let limits = Limits::new(true);
        let now = Instant::now();
        let (stranger, owner) = (AccountId("stranger".into()), AccountId("owner".into()));
        for number in 0..10 {
            let now = now + HOUR * number;
            let what = Start::NewEmail { account: &stranger };
            limits.start(what, EMAIL, origin(1), now).unwrap();
            let own = Start::OwnEmail { account: &owner };
            limits.start(own, EMAIL, origin(2), now).unwrap();
        }
        // That is a count too, and it leaves the one for another address.
        let later = now + HOUR * 10;
        let own = Start::OwnEmail { account: &owner };
        assert_eq!(
            wait(limits.start(own, EMAIL, origin(2), later)),
            DAY - HOUR * 10
        );
        let what = Start::NewEmail { account: &owner };
        limits.start(what, &email(1), origin(2), later).unwrap();
    }

    /// It changes all the same.
    #[test]
    fn an_account_with_ever_another_password_gets_three_mails_an_hour_and_ten_a_day() {
        let limits = Limits::new(true);
        let first = Instant::now();
        let (account, other) = (AccountId("account".into()), AccountId("other".into()));
        let told = |after: u64| limits.tell_of_new_password(&account, first + seconds(after));
        let within = |hour: u64| (0..100).filter(|n| told(hour * 3600 + n)).count();
        assert_eq!([0, 1, 2, 3, 4, 23].map(within), [3, 3, 3, 1, 0, 0]);
        assert!(limits.tell_of_new_password(&other, first));
        assert!(told(86_400));
        assert!(!Limits::new(false).tell_of_new_password(&account, first));
    }

    #[test]
    fn a_registration_link_sends_five_mails_a_day_for_each_person_and_at_least_ten() {
        for (max_uses, most) in [(1, 10), (2, 10), (10, 50), (100, 500)] {
            // Without mail the same number of starts, because there each answer tells whether there is an account.
            for has_mail in [true, false] {
                let limits = Limits::new(has_mail);
                let now = Instant::now();
                let link = RegistrationLinkId("link".into());
                let what = Start::RegisterWithLink {
                    link: &link,
                    max_uses,
                };
                for number in 0..most {
                    // From one place all the time: a class behind one address.
                    let started = limits.start(what, &email(number), origin(1), now);
                    started.unwrap_or_else(|_| panic!("{number} of {most}"));
                }
                let later = now + seconds(1000);
                let started = limits.start(what, &email(most), origin(1), later);
                assert_eq!(wait(started), seconds(86_400 - 1000), "{max_uses}");
                let other = RegistrationLinkId("other".into());
                let what = Start::RegisterWithLink {
                    link: &other,
                    max_uses,
                };
                limits.start(what, EMAIL, origin(1), later).unwrap();
            }
        }
    }

    #[test]
    fn an_account_begins_ten_new_addresses_a_day() {
        for has_mail in [true, false] {
            let limits = Limits::new(has_mail);
            let now = Instant::now();
            let account = AccountId("account".into());
            let what = Start::NewEmail { account: &account };
            for number in 0..10 {
                limits
                    .start(what, &email(number), origin(number), now)
                    .unwrap();
            }
            let started = limits.start(what, &email(10), origin(10), now);
            assert_eq!(wait(started), DAY);
            let other = AccountId("other".into());
            let what = Start::NewEmail { account: &other };
            limits.start(what, &email(10), origin(10), now).unwrap();
        }
    }

    #[test]
    fn an_account_invites_thirty_strangers_an_hour() {
        let limits = Limits::new(false);
        let now = Instant::now();
        let (account, other) = (AccountId("account".into()), AccountId("other".into()));
        // Those who are there do not count.
        for _ in 0..100 {
            limits.invite(&account, now).unwrap();
            limits.everybody_was_there(&account);
        }
        assert!(limits.counts().0.is_empty());
        for _ in 0..30 {
            limits.invite(&account, now).unwrap();
        }
        assert_eq!(wait(limits.invite(&account, now)), HOUR);
        limits.invite(&other, now).unwrap();
        // One that is there gives its place back, and no more than its own.
        limits.everybody_was_there(&account);
        limits.invite(&account, now + seconds(10)).unwrap();
        let refused = limits.invite(&account, now + seconds(20));
        assert_eq!(wait(refused), HOUR - seconds(20));
        for _ in 0..29 {
            limits.invite(&account, now + HOUR).unwrap();
        }
        // Nobody can take back what they have not taken.
        limits.everybody_was_there(&AccountId("nobody".into()));
    }

    #[test]
    fn an_account_orders_thirty_texts_an_hour_with_and_without_mail() {
        for has_mail in [true, false] {
            let limits = Limits::new(has_mail);
            let now = Instant::now();
            let (account, other) = (AccountId("account".into()), AccountId("other".into()));
            for number in 0..30 {
                limits.order_text(&account, now + seconds(number)).unwrap();
            }
            let refused = limits.order_text(&account, now + seconds(100));
            assert_eq!(wait(refused), HOUR - seconds(100), "{has_mail}");
            // Neither what others order nor whom this one invites is held up by it.
            limits.order_text(&other, now + seconds(100)).unwrap();
            limits.invite(&account, now + seconds(100)).unwrap();
            limits.order_text(&account, now + HOUR).unwrap();
            let refused = limits.order_text(&account, now + HOUR);
            assert_eq!(wait(refused), seconds(1));
        }
        assert!(Counted::TextsBy(AccountId("account".into())).holds_without_mail());
    }

    #[test]
    fn an_account_tries_five_keys_a_minute() {
        for has_mail in [true, false] {
            let limits = Limits::new(has_mail);
            let now = Instant::now();
            let (account, other) = (AccountId("account".into()), AccountId("other".into()));
            for _ in 0..5 {
                limits.try_key(&account, now).unwrap();
            }
            let refused = limits.try_key(&account, now + seconds(10));
            assert_eq!(wait(refused), seconds(50), "{has_mail}");
            limits.try_key(&other, now).unwrap();
            limits.order_text(&account, now).unwrap();
            limits.try_key(&account, now + MINUTE).unwrap();
        }
    }

    /// Nobody needs an answer to begin with it: many at once have to count as well.
    #[test]
    fn invitations_that_have_no_answer_yet_count() {
        let limits = Limits::new(false);
        let account = AccountId("account".into());
        let now = Instant::now();
        let passed = (0..100).filter(|_| limits.invite(&account, now).is_ok());
        assert_eq!(passed.count(), 30);
    }

    #[test]
    fn a_computer_begins_thirty_times_an_hour() {
        let limits = Limits::new(true);
        let now = Instant::now();
        let account = |number| AccountId(format!("account {}", number / 4));
        for number in 0..30 {
            let account = account(number);
            let what = [
                Start::Register,
                Start::Reset,
                Start::ResetOnKnownDevice,
                Start::NewEmail { account: &account },
            ][number as usize % 4];
            limits.start(what, &email(number), origin(1), now).unwrap();
        }
        let later = now + seconds(600);
        let fresh = AccountId("fresh".into());
        for what in [
            Start::Register,
            Start::Reset,
            Start::ResetOnKnownDevice,
            Start::NewEmail { account: &fresh },
            Start::OwnEmail { account: &fresh },
        ] {
            let started = limits.start(what, EMAIL, origin(1), later);
            assert_eq!(wait(started), HOUR - seconds(600), "{what:?}");
        }
        // Whoever has a link comes in from there all the same, and so does everybody from elsewhere.
        let link = RegistrationLinkId("link".into());
        let what = Start::RegisterWithLink {
            link: &link,
            max_uses: 1,
        };
        limits.start(what, EMAIL, origin(1), later).unwrap();
        limits
            .start(Start::Register, EMAIL, origin(2), later)
            .unwrap();
        limits
            .start(Start::Reset, EMAIL, origin(1), now + HOUR)
            .unwrap();
    }

    #[test]
    fn the_server_sends_150_mails_an_hour_for_each_of_two_things() {
        let (register, reset) = (Start::Register, Start::Reset);
        for (full, open) in [(register, reset), (reset, register)] {
            let limits = Limits::new(true);
            let now = Instant::now();
            for _ in 0..149 {
                limits.mail_goes_out(full, now);
            }
            limits.start(full, &email(1), origin(1), now).unwrap();
            limits.mail_goes_out(full, now + seconds(5));
            let later = now + seconds(100);
            let started = limits.start(full, &email(2), origin(2), later);
            assert_eq!(wait(started), HOUR - seconds(100));
            limits.start(open, &email(2), origin(2), later).unwrap();
            // Neither whoever has a link nor whoever is known here has to wait for strangers.
            let link = RegistrationLinkId("link".into());
            let account = AccountId("account".into());
            for what in [
                Start::RegisterWithLink {
                    link: &link,
                    max_uses: 1,
                },
                Start::ResetOnKnownDevice,
                Start::NewEmail { account: &account },
                Start::OwnEmail { account: &account },
            ] {
                limits.start(what, EMAIL, origin(3), later).unwrap();
            }
            limits
                .start(full, &email(3), origin(4), now + HOUR)
                .unwrap();
        }
    }

    /// Asking for a new password for a made-up address sends nothing. If it counted, a few computers could keep
    /// everybody from a new password.
    #[test]
    fn only_mails_that_go_out_count_for_the_server() {
        let limits = Limits::new(true);
        let now = Instant::now();
        for number in 0..1000 {
            for what in [Start::Register, Start::Reset] {
                limits
                    .start(what, &email(number), origin(number), now)
                    .unwrap();
            }
        }
        let link = RegistrationLinkId("link".into());
        let account = AccountId("account".into());
        for _ in 0..1000 {
            limits.mail_goes_out(Start::ResetOnKnownDevice, now);
            limits.mail_goes_out(Start::NewEmail { account: &account }, now);
            limits.mail_goes_out(Start::OwnEmail { account: &account }, now);
            let what = Start::RegisterWithLink {
                link: &link,
                max_uses: 100,
            };
            limits.mail_goes_out(what, now);
        }
        for what in [Start::Register, Start::Reset] {
            limits.start(what, EMAIL, origin(5000), now).unwrap();
        }
    }

    #[test]
    fn the_log_says_once_an_hour_that_the_server_is_full() {
        let limits = Limits::new(true);
        let now = Instant::now();
        assert!(limits.has_to_tell(Purpose::Reset, now));
        assert!(limits.has_to_tell(Purpose::Register, now));
        assert!(!limits.has_to_tell(Purpose::Reset, now + HOUR - seconds(1)));
        assert!(limits.has_to_tell(Purpose::Reset, now + HOUR));
    }

    #[test]
    fn a_start_that_is_refused_counts_nowhere() {
        let limits = Limits::new(true);
        let now = Instant::now();
        limits
            .start(Start::Register, EMAIL, origin(1), now)
            .unwrap();
        for _ in 0..100 {
            let refused = limits.start(Start::Register, EMAIL, origin(1), now);
            assert_eq!(wait(refused), seconds(60));
        }
        // 29 are left for this computer, and four in this hour for the address.
        for number in 0..29 {
            let started = limits.start(Start::Register, &email(number), origin(1), now);
            started.unwrap();
        }
        let refused = limits.start(Start::Register, EMAIL, origin(1), now + seconds(10));
        assert_eq!(wait(refused), HOUR - seconds(10), "the longest wait counts");
        for minute in 1..5 {
            let now = now + seconds(60 * minute);
            limits
                .start(Start::Register, EMAIL, origin(2), now)
                .unwrap();
        }
    }

    /// Nothing is sent there, and registering without a link is refused before anything is counted.
    #[test]
    fn without_mail_only_links_and_accounts_count() {
        let limits = Limits::new(false);
        let now = Instant::now();
        let account = AccountId("account".into());
        for _ in 0..10 {
            let what = Start::NewEmail { account: &account };
            limits.start(what, EMAIL, origin(1), now).unwrap();
        }
        let link = RegistrationLinkId("link".into());
        let what = Start::RegisterWithLink {
            link: &link,
            max_uses: 10,
        };
        for _ in 0..50 {
            limits.start(what, EMAIL, origin(1), now).unwrap();
        }
        assert_eq!(wait(limits.start(what, EMAIL, origin(1), now)), DAY);
    }

    #[test]
    fn strangers_cannot_fill_the_memory_or_push_out_what_is_used_up() {
        let mut counts = Counts::default();
        let now = Instant::now();
        let address = |number: u32| {
            let email = Email(Sha256::digest(email(number)).into());
            Counted::Address(email, Purpose::Reset)
        };
        let used_up = address(0);
        for _ in 0..5 {
            counts.add(used_up.clone(), now);
        }
        for number in 1..=MAX_COUNTED as u32 {
            counts.add(address(number), now + Duration::from_millis(number.into()));
        }
        assert_eq!(counts.0.len(), MAX_COUNTED);
        assert!(!counts.0.contains_key(&address(1)), "the oldest one goes");
        assert!(counts.0.contains_key(&address(2)));
        assert_eq!(counts.wait(&used_up, now), HOUR);
        // One that is there already pushes nobody out.
        counts.add(address(2), now + seconds(60));
        assert!(counts.0.contains_key(&address(3)));
        // Those that no limit asks for go together.
        let later = now + seconds(60) + DAY - Duration::from_millis(1);
        counts.add(address(1), later);
        assert_eq!(counts.0.len(), 2);
        // And of one that goes on for ever there are never more than its limits need.
        for minute in 0..1000 {
            counts.add(address(1), later + seconds(60 * minute));
        }
        assert_eq!(counts.0[&address(1)].len(), 10);
    }

    fn headers(lines: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for line in lines {
            headers.append(FORWARDED_FOR, line.parse().unwrap());
        }
        headers
    }

    fn of(peer: &str, lines: &[&str], proxies: &str) -> Origin {
        let proxies = TrustedProxies::read(proxies).unwrap();
        Origin::of(peer.parse().unwrap(), &headers(lines), &proxies)
    }

    fn direct(peer: &str) -> Origin {
        of(peer, &[], "")
    }

    #[test]
    fn neighbours_in_one_household_share_a_count() {
        let one = direct("2001:db8:1:2200::1");
        assert_eq!(direct("2001:db8:1:22ff:1234:5678:9abc:def0"), one);
        assert_ne!(direct("2001:db8:1:2300::1"), one);
        assert_ne!(direct("192.0.2.1"), direct("192.0.2.2"));
        // An IPv4 address that is written as IPv6. In 56 bits all of those would be the same.
        assert_eq!(direct("::ffff:192.0.2.1"), direct("192.0.2.1"));
        assert_ne!(direct("::ffff:192.0.2.1"), direct("::ffff:192.0.2.2"));
        let limits = Limits::new(true);
        let now = Instant::now();
        for number in 0..30 {
            let address = format!("2001:db8:1:22{number:02x}::{number}");
            let started = limits.start(Start::Register, &email(number), direct(&address), now);
            started.unwrap();
        }
        assert_eq!(wait(limits.start(Start::Register, EMAIL, one, now)), HOUR);
    }

    /// Whoever connects directly can write any header. It must not give them a new count each time.
    #[test]
    fn without_the_setting_the_header_changes_nothing() {
        for proxies in ["", "10.0.0.0/8"] {
            for line in ["198.51.100.7", "10.0.0.1", "", "nonsense"] {
                assert_eq!(of("192.0.2.1", &[line], proxies), direct("192.0.2.1"));
            }
        }
        let limits = Limits::new(true);
        let now = Instant::now();
        let start = |number: u32| {
            let claimed = format!("198.51.100.{number}");
            let origin = of("192.0.2.1", &[&claimed], "");
            limits.start(Start::Reset, &email(number), origin, now)
        };
        for number in 0..30 {
            start(number).unwrap();
        }
        assert_eq!(wait(start(30)), HOUR);
    }

    #[test]
    fn behind_a_proxy_the_header_counts_from_the_right() {
        const PROXIES: &str = "127.0.0.1,10.0.0.0/8,fd00::/8";
        let person = direct("192.0.2.1");
        for (peer, lines) in [
            ("127.0.0.1", vec!["192.0.2.1"]),
            ("::ffff:127.0.0.1", vec!["192.0.2.1"]),
            // Through two proxies, and with what somebody has made up.
            ("127.0.0.1", vec!["192.0.2.1, 10.0.0.5"]),
            (
                "127.0.0.1",
                vec!["198.51.100.7, 192.0.2.1,10.0.0.5,fd00::1"],
            ),
            ("127.0.0.1", vec!["127.0.0.1, 192.0.2.1"]),
            ("127.0.0.1", vec!["nonsense,192.0.2.1"]),
            // A proxy can write a line of its own, and the port.
            ("127.0.0.1", vec!["198.51.100.7", "192.0.2.1", "10.0.0.5"]),
            ("127.0.0.1", vec!["192.0.2.1:50123"]),
            ("127.0.0.1", vec!["::ffff:192.0.2.1"]),
        ] {
            assert_eq!(of(peer, &lines, PROXIES), person, "{peer} {lines:?}");
        }
        let ipv6 = of("127.0.0.1", &["[2001:db8::1]:50123"], PROXIES);
        assert_eq!(ipv6, direct("2001:db8::1"));
        // What the next proxy says cannot be read, or it says nothing. What stands further left is only a claim.
        for lines in [vec!["198.51.100.7,unknown"], vec!["198.51.100.7,"], vec![]] {
            assert_eq!(of("127.0.0.1", &lines, PROXIES), direct("127.0.0.1"));
        }
        // Somebody at home in the network of the proxies.
        assert_eq!(of("127.0.0.1", &["10.0.0.9"], PROXIES), direct("10.0.0.9"));
        // Whoever makes up entries on the left has one count all the same.
        let limits = Limits::new(true);
        let now = Instant::now();
        let start = |number: u32| {
            let line = format!("198.51.100.{number}, 192.0.2.1");
            let origin = of("127.0.0.1", &[&line], PROXIES);
            limits.start(Start::Reset, &email(number), origin, now)
        };
        for number in 0..30 {
            start(number).unwrap();
        }
        assert_eq!(wait(start(30)), HOUR);
    }

    /// It would be in every dump of the server otherwise.
    #[test]
    fn nobody_sees_an_address_in_debug_output() {
        let limits = Limits::new(true);
        limits
            .start(Start::Reset, EMAIL, origin(1), Instant::now())
            .unwrap();
        assert!(!format!("{limits:?}").contains("sanka"));
    }

    #[test]
    fn trusted_proxies_are_addresses_and_networks() {
        assert!(TrustedProxies::read("").unwrap().is_empty());
        assert!(TrustedProxies::read(" , ").unwrap().is_empty());
        let proxies = TrustedProxies::read("127.0.0.1, 10.0.0.0/8,fd00::/8").unwrap();
        let contains = |address: &str| proxies.contains(address.parse().unwrap());
        for address in ["127.0.0.1", "10.1.2.3", "fd00::1", "::ffff:10.1.2.3"] {
            assert!(contains(address), "{address}");
        }
        for address in ["127.0.0.2", "11.0.0.1", "::1"] {
            assert!(!contains(address), "{address}");
        }
        for text in ["proxy.example.com", "10.0.0.0/33", "127.0.0.1 10.0.0.1"] {
            assert!(TrustedProxies::read(text).is_err(), "{text}");
        }
    }
}
