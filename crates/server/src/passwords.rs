//! Passwords: which ones are allowed, hashing them, and slowing down whoever guesses.
//!
//! A hash takes some tens of milliseconds on purpose, on the same threads on which recordings are finished. So
//! never more than two run at once: one for people whom the account knows, and one for everybody else, so that
//! strangers cannot take both places.
//!
//! Only wrong passwords are counted. Whoever sends right ones without a break does not hold up the others, because
//! everybody waits for a place with one request at a time. Against strangers who make up a new address for every
//! request only a limit in front of the server helps, for each address that they come from.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use clowdermeet_protocol::Password;
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use unicode_normalization::UnicodeNormalization;

const MIN_CHARS: usize = 15;
const MAX_CHARS: usize = 128;

/// A password in the one form in which it is hashed. The keys that somebody presses give half-width letters in
/// a hidden field, and with Japanese input full-width ones in a visible field. Both are the same password.
pub struct Normalised(String);

/// None if it is too short or too long, as it was typed or in this form.
pub fn normalise(password: &Password) -> Option<Normalised> {
    let fits = |chars: usize| (MIN_CHARS..=MAX_CHARS).contains(&chars);
    // Not more than needed is looked at, whatever somebody sends.
    if !fits(password.0.chars().take(MAX_CHARS + 1).count()) {
        return None;
    }
    let normalised: String = password.0.nfkc().collect();
    fits(normalised.chars().count()).then_some(Normalised(normalised))
}

const ROWS: [&str; 4] = [
    "abcdefghijklmnopqrstuvwxyz",
    "qwertyuiopasdfghjklzxcvbnm",
    "1qaz2wsx3edc4rfv5tgb6yhn7ujm",
    "01234567890123456789",
];

impl Normalised {
    /// Whether it is among the first that somebody would try who knows the account.
    pub fn is_too_easy(&self, email: &str, name: &str) -> bool {
        let chars: Vec<char> = self.0.chars().collect();
        let different: HashSet<&char> = chars.iter().collect();
        if different.len() < 6 {
            return true;
        }
        let repeats = |p: usize| chars[p..].iter().zip(&chars).all(|(a, b)| a == b);
        if (1..=chars.len() * 2 / 3).any(repeats) {
            return true;
        }
        let lower = self.0.to_lowercase();
        let backwards: String = lower.chars().rev().collect();
        if ROWS
            .iter()
            .any(|row| row.contains(&lower) || row.contains(&backwards))
        {
            return true;
        }
        let known = |text: &str| text.nfkc().collect::<String>().to_lowercase();
        let (address, name) = (known(email), known(name));
        let (before, domain) = address.split_once('@').unwrap_or((&address, ""));
        let mut left = lower;
        // The whole address before its parts, or the @ would be left over.
        for word in [&*address, &*name, before, domain, "clowdermeet", "password"] {
            if !word.is_empty() {
                left = left.replace(word, "");
            }
        }
        left.trim_end_matches(|c: char| c.is_ascii_digit())
            .chars()
            .count()
            < 8
    }
}

fn hash(password: &Normalised) -> String {
    // The default is 19 MiB, 2 passes, 1 lane. The parameters are in the text, so they can be raised later.
    Argon2::default()
        .hash_password(password.0.as_bytes())
        .expect("the default parameters and any password are fine")
        .to_string()
}

fn is_right(password: &Normalised, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.0.as_bytes(), &hash)
            .is_ok()
    })
}

/// Stands in where there is no password to compare with, so that this takes as long. Nobody knows its password.
static NOBODYS: LazyLock<String> = LazyLock::new(|| hash(&Normalised(crate::store::new_token())));

/// Who waits for a place to hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A browser or an app that the account knows, or somebody with a link that sets the password.
    Known,
    Stranger,
}

/// The server is busy, or too many wrong passwords came before this one.
#[derive(Debug, PartialEq, Eq)]
pub struct TooMany;

/// Whose failures are counted together, and whose requests wait for each other: those of a browser or an app that the
/// account knows, or all others for an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Guesser([u8; 32]);

impl Guesser {
    pub fn new(device_or_address: &str) -> Self {
        Self(Sha256::digest(device_or_address).into())
    }
}

/// Those who wait for one of the two places.
struct Queue {
    place: Arc<Semaphore>,
    lines: Mutex<HashMap<Guesser, Line>>,
}

/// The requests of one guesser. Only the first of them waits for the place, and the others wait for that one.
struct Line {
    first: Arc<Semaphore>,
    requests: usize,
}

impl Queue {
    fn new() -> Self {
        Self {
            place: Arc::new(Semaphore::new(1)),
            lines: Mutex::default(),
        }
    }

    async fn wait(&self, guesser: Guesser) -> OwnedSemaphorePermit {
        let (_leave, first) = self.line_up(guesser);
        let _first = first.acquire().await.expect("nobody closes it");
        let place = self.place.clone().acquire_owned().await;
        place.expect("nobody closes it")
    }

    fn line_up(&self, guesser: Guesser) -> (Leave<'_>, Arc<Semaphore>) {
        let mut lines = self.lines();
        let line = lines.entry(guesser).or_insert_with(|| Line {
            first: Arc::new(Semaphore::new(1)),
            requests: 0,
        });
        line.requests += 1;
        let leave = Leave {
            queue: self,
            guesser,
        };
        (leave, line.first.clone())
    }

    fn lines(&self) -> MutexGuard<'_, HashMap<Guesser, Line>> {
        self.lines
            .lock()
            .expect("nothing panics while holding the lines")
    }
}

/// Takes a request out of its line, also if nobody waits for it any more.
struct Leave<'a> {
    queue: &'a Queue,
    guesser: Guesser,
}

impl Drop for Leave<'_> {
    fn drop(&mut self) {
        let mut lines = self.queue.lines();
        if let Entry::Occupied(mut line) = lines.entry(self.guesser) {
            line.get_mut().requests -= 1;
            if line.get().requests == 0 {
                line.remove();
            }
        }
    }
}

pub struct Passwords {
    known: Queue,
    strangers: Queue,
    patience: Duration,
    failures: Mutex<Failures>,
    hashes: AtomicUsize,
}

impl Passwords {
    /// `patience` is how long somebody waits for a place.
    pub(crate) fn new(patience: Duration) -> Self {
        LazyLock::force(&NOBODYS);
        Self {
            known: Queue::new(),
            strangers: Queue::new(),
            patience,
            failures: Mutex::default(),
            hashes: AtomicUsize::new(0),
        }
    }

    /// How many hashes were made or compared, to see what the server does with a request.
    pub fn hashes(&self) -> usize {
        self.hashes.load(Relaxed)
    }

    /// Where a hash gets its place. Whoever takes the permit keeps others from it.
    pub fn place(&self, place: Place) -> Arc<Semaphore> {
        self.queue(place).place.clone()
    }

    fn queue(&self, place: Place) -> &Queue {
        match place {
            Place::Known => &self.known,
            Place::Stranger => &self.strangers,
        }
    }

    /// Compares a password with its hash, or with nobody's if there is none. This counts as a failure of
    /// `guesser` until it was right.
    pub(crate) async fn check(
        &self,
        place: Place,
        guesser: Guesser,
        password: Normalised,
        hash: Option<String>,
    ) -> Result<bool, TooMany> {
        let permit = self.wait_for(place, guesser).await?;
        if !self.failures().attempt(guesser, Instant::now()) {
            return Err(TooMany);
        }
        let is_right = self
            .run(permit, move || {
                let is_right = is_right(&password, hash.as_deref().unwrap_or(&NOBODYS));
                is_right && hash.is_some()
            })
            .await;
        if is_right {
            self.forgive(guesser);
        }
        Ok(is_right)
    }

    pub(crate) async fn hash(
        &self,
        place: Place,
        guesser: Guesser,
        password: Normalised,
    ) -> Result<String, TooMany> {
        let permit = self.wait_for(place, guesser).await?;
        Ok(self.run(permit, move || hash(&password)).await)
    }

    pub(crate) fn forgive(&self, guesser: Guesser) {
        self.failures().0.remove(&guesser);
    }

    fn failures(&self) -> MutexGuard<'_, Failures> {
        self.failures
            .lock()
            .expect("nothing panics while holding the failures")
    }

    async fn wait_for(
        &self,
        place: Place,
        guesser: Guesser,
    ) -> Result<OwnedSemaphorePermit, TooMany> {
        let permit = tokio::time::timeout(self.patience, self.queue(place).wait(guesser)).await;
        permit.map_err(|_| TooMany)
    }

    /// The place belongs to the work and not to whoever asked for it. Work that has begun cannot be ended, also
    /// if the client hangs up, and a request that gave its place back then would let the next one begin beside
    /// it.
    async fn run<T: Send + 'static>(
        &self,
        permit: OwnedSemaphorePermit,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        self.hashes.fetch_add(1, Relaxed);
        let work = move || {
            let result = work();
            drop(permit);
            result
        };
        tokio::task::spawn_blocking(work)
            .await
            .expect("hashing does not panic")
    }
}

const FREE_FAILURES: u32 = 4;
const FORGOTTEN_AFTER: Duration = Duration::from_secs(3600);
const MAX_GUESSERS: usize = 10_000;

/// Counts wrong passwords and says when the next one may be tried. It is told the time.
#[derive(Debug, Default)]
struct Failures(HashMap<Guesser, Failed>);

#[derive(Clone, Copy, Debug)]
struct Failed {
    count: u32,
    last: Instant,
}

impl Failed {
    fn wait(self) -> Duration {
        match self.count.checked_sub(FREE_FAILURES + 1) {
            None => Duration::ZERO,
            Some(more) => Duration::from_secs((10 << more.min(3)).min(60)),
        }
    }
}

impl Failures {
    /// False if it is too early. Otherwise it counts as a failure from now on, so that trying many at once does
    /// not help.
    fn attempt(&mut self, guesser: Guesser, now: Instant) -> bool {
        let is_old = |failed: &Failed| now.duration_since(failed.last) >= FORGOTTEN_AFTER;
        let failed = self.0.get(&guesser).copied().filter(|f| !is_old(f));
        if failed.is_some_and(|failed| now.duration_since(failed.last) < failed.wait()) {
            return false;
        }
        if self.0.len() >= MAX_GUESSERS && !self.0.contains_key(&guesser) {
            self.0.retain(|_, failed| !is_old(failed));
            if self.0.len() >= MAX_GUESSERS {
                let oldest = self.0.iter().min_by_key(|(_, failed)| failed.last);
                let oldest = oldest.map(|(guesser, _)| *guesser);
                oldest.and_then(|guesser| self.0.remove(&guesser));
            }
        }
        let count = failed.map_or(0, |failed| failed.count) + 1;
        self.0.insert(guesser, Failed { count, last: now });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMAIL: &str = "sanka.a@example.com";
    const NAME: &str = "参加者A";

    fn typed(text: &str) -> Option<Normalised> {
        normalise(&Password(text.to_owned()))
    }

    fn is_too_easy(text: &str) -> bool {
        typed(text).expect(text).is_too_easy(EMAIL, NAME)
    }

    /// Different characters that are no row of keys.
    fn of_length(chars: usize) -> String {
        "ねこqz7いぬmkとり4vさるwp9うま"
            .chars()
            .cycle()
            .take(chars)
            .collect()
    }

    #[test]
    fn length_counts_as_typed_and_in_the_form_that_is_hashed() {
        for (chars, is_fine) in [
            (0, false),
            (14, false),
            (15, true),
            (128, true),
            (129, false),
        ] {
            assert_eq!(typed(&of_length(chars)).is_some(), is_fine, "{chars}");
        }
        // These become 16 and 18 characters.
        assert!(typed("㍿㌖㌔㍍").is_none());
        assert!(typed("\u{FDFA}").is_none());
        // And 40 of them 720.
        assert!(typed(&"\u{FDFA}".repeat(40)).is_none());
    }

    #[test]
    fn spellings_of_the_same_characters_are_one_password() {
        let same = |a: &str, b: &str| assert_eq!(typed(a).unwrap().0, typed(b).unwrap().0, "{a}");
        same("ａｂｃ１２３　ＸＹＺ！？　ｋｌｍ", "abc123 XYZ!? klm");
        same("ｶﾞｯｺｳﾉｶｴﾘﾐﾁﾃﾞﾈｺｦﾐﾀ", "ガッコウノカエリミチデネコヲミタ");
        let composed: String = "がぎぐげござじずぜぞだぢづでど".nfc().collect();
        let decomposed: String = composed.nfd().collect();
        assert_ne!(composed, decomposed);
        same(&composed, &decomposed);
        assert_ne!(
            typed("Abc123 XYZ!? klm").unwrap().0,
            typed("abc123 XYZ!? klm").unwrap().0
        );
    }

    #[test]
    fn a_few_different_characters_are_too_easy() {
        assert!(is_too_easy("aabbcabcddeabce"));
        assert!(is_too_easy("ねねこここねねねここねこねこね"));
        assert!(!is_too_easy("aabbcabfddeagce mk"));
    }

    #[test]
    fn a_block_that_repeats_itself_is_too_easy() {
        for text in [
            "passwordpassword",
            "123456789012345",
            "ねこといぬねこといぬねこといぬね",
            "kx7mwq4zkx7mwq4z",
            // Repeated after exactly two thirds.
            "kx7mwq4zbtkx7mw",
        ] {
            assert!(is_too_easy(text), "{text}");
        }
        assert!(!is_too_easy("kx7mwq4zbtvkx7m"));
    }

    #[test]
    fn a_part_of_a_row_is_too_easy() {
        for row in ROWS {
            let backwards: String = row.chars().rev().collect();
            for text in [&row[..15], &row[row.len() - 16..], &backwards[1..17]] {
                assert!(is_too_easy(text), "{text}");
                assert!(is_too_easy(&text.to_uppercase()), "{text}");
            }
        }
        assert!(!is_too_easy("qwertyuiopasdfk"));
    }

    #[test]
    fn what_everybody_knows_of_the_account_does_not_count() {
        for text in [
            "clowdermeet2026",
            "Clowdermeet-password-1",
            "sanka.a-password-2026",
            "Sanka.Aclowdermeetabcdefg1234567",
            "参加者a参加者Aねこといぬとと1",
            "sanka.a@example.com",
            "Sanka.A@Example.com2026",
            "ｓａｎｋａ．ａ＠ｅｘａｍｐｌｅ．ｃｏｍ！",
            "参加者a@example.com",
            "password.example.com",
        ] {
            assert!(is_too_easy(text), "{text}");
        }
        for text in [
            "clowdermeet と 青い自転車と雨",
            "sanka.a rides a bike",
            "sanka.a@example.com rides a bike",
            "example.com と 青い自転車",
            "correct horse battery staple",
            "いつもの道で猫を三匹見かけた日",
        ] {
            assert!(!is_too_easy(text), "{text}");
        }
        // Without a name or an address there is nothing to take out.
        assert!(!typed("correct horse battery").unwrap().is_too_easy("", ""));
    }

    #[test]
    fn a_hash_belongs_to_one_password() {
        let password = typed("correct horse battery staple").unwrap();
        let first = hash(&password);
        assert!(
            first.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{first}"
        );
        assert!(is_right(&password, &first));
        assert!(!is_right(
            &typed("Correct horse battery staple").unwrap(),
            &first
        ));
        assert_ne!(first, hash(&password), "the salt is new each time");
        assert!(!is_right(&password, "no hash"));
    }

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn after_four_failures_each_costs_a_longer_wait() {
        let mut failures = Failures::default();
        let (guesser, other) = (
            Guesser::new(EMAIL),
            Guesser::new("participant.b@example.com"),
        );
        let mut now = Instant::now();
        for _ in 0..5 {
            assert!(failures.attempt(guesser, now));
        }
        for wait in [10, 20, 40, 60, 60, 60] {
            assert!(!failures.attempt(guesser, now));
            assert!(!failures.attempt(guesser, now + seconds(wait) - Duration::from_millis(1)));
            // Another one is not held up.
            assert!(failures.attempt(other, now));
            failures.0.remove(&other);
            now += seconds(wait);
            assert!(failures.attempt(guesser, now), "{wait}");
        }
        // Success clears the count.
        failures.0.remove(&guesser);
        for _ in 0..5 {
            assert!(failures.attempt(guesser, now));
        }
        assert!(!failures.attempt(guesser, now));
        // So does an hour without a failure.
        now += FORGOTTEN_AFTER;
        for _ in 0..5 {
            assert!(failures.attempt(guesser, now));
        }
        assert!(!failures.attempt(guesser, now));
    }

    #[test]
    fn strangers_cannot_fill_the_memory() {
        let mut failures = Failures::default();
        let start = Instant::now();
        let guesser = |n: usize| Guesser::new(&n.to_string());
        for n in 0..=MAX_GUESSERS {
            let now = start + Duration::from_millis(n as u64);
            assert!(failures.attempt(guesser(n), now));
        }
        assert_eq!(failures.0.len(), MAX_GUESSERS);
        assert!(!failures.0.contains_key(&guesser(0)), "the oldest one goes");
        assert!(failures.0.contains_key(&guesser(1)));
        // One that is there already pushes nobody out.
        assert!(failures.attempt(guesser(1), start + seconds(60)));
        assert_eq!(failures.0.len(), MAX_GUESSERS);
        // Those older than an hour go together.
        let later = start + seconds(60) + FORGOTTEN_AFTER - Duration::from_millis(1);
        assert!(failures.attempt(guesser(MAX_GUESSERS + 1), later));
        assert_eq!(failures.0.len(), 2);
    }

    #[tokio::test]
    async fn it_takes_as_long_without_a_password_to_compare_with() {
        let passwords = Passwords::new(Duration::from_secs(5));
        let password = || typed("correct horse battery staple").unwrap();
        let known = hash(&typed("another horse battery staple").unwrap());
        let shortest = async |hash: Option<String>| {
            let mut shortest = Duration::MAX;
            for n in 0..5 {
                let guesser = Guesser::new(&format!("{n} {}", hash.is_some()));
                let asked = Instant::now();
                let check = passwords.check(Place::Known, guesser, password(), hash.clone());
                assert_eq!(check.await, Ok(false));
                shortest = shortest.min(asked.elapsed());
            }
            shortest
        };
        let (with, without) = (shortest(Some(known)).await, shortest(None).await);
        assert!(
            without > with / 2 && with > without / 2,
            "{with:?} {without:?}"
        );
    }

    #[tokio::test]
    async fn the_place_stays_taken_until_the_work_ends() {
        let passwords = Arc::new(Passwords::new(Duration::from_millis(100)));
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        let (begin, begun) = tokio::sync::oneshot::channel();
        let asking = {
            let passwords = passwords.clone();
            tokio::spawn(async move {
                let guesser = Guesser::new(EMAIL);
                let permit = passwords.wait_for(Place::Stranger, guesser).await.unwrap();
                let work = move || {
                    begin.send(()).unwrap();
                    finished.recv().unwrap();
                };
                passwords.run(permit, work).await;
            })
        };
        begun.await.unwrap();
        // The client hangs up.
        asking.abort();
        assert!(asking.await.unwrap_err().is_cancelled());
        let password = || typed("correct horse battery staple").unwrap();
        let guesser = Guesser::new(EMAIL);
        let hash = async |place| passwords.hash(place, guesser, password()).await;
        let asked = Instant::now();
        assert_eq!(hash(Place::Stranger).await, Err(TooMany));
        assert!(asked.elapsed() >= Duration::from_millis(100));
        // The other place is free.
        assert!(hash(Place::Known).await.is_ok());
        // Whoever did not get a place was not counted.
        let check = passwords.check(Place::Stranger, guesser, password(), None);
        assert_eq!(check.await, Err(TooMany));
        assert!(passwords.failures().0.is_empty());

        finish.send(()).unwrap();
        assert!(hash(Place::Stranger).await.is_ok());
    }

    #[tokio::test]
    async fn many_who_hang_up_at_once_never_have_more_than_one_place() {
        let passwords = Arc::new(Passwords::new(Duration::from_secs(5)));
        let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut asking = Vec::new();
        let guesser = |n: usize| Guesser::new(&n.to_string());
        for n in 0..50 {
            let (passwords, running, most) = (passwords.clone(), running.clone(), most.clone());
            asking.push(tokio::spawn(async move {
                let permit = passwords.wait_for(Place::Stranger, guesser(n));
                let permit = permit.await.unwrap();
                let work = move || {
                    most.fetch_max(running.fetch_add(1, Relaxed) + 1, Relaxed);
                    std::thread::sleep(Duration::from_millis(5));
                    running.fetch_sub(1, Relaxed);
                };
                passwords.run(permit, work).await;
            }));
        }
        for asking in asking {
            tokio::time::sleep(Duration::from_millis(1)).await;
            asking.abort();
        }
        let last = passwords.wait_for(Place::Stranger, guesser(50));
        let _last = last.await.unwrap();
        assert_eq!(running.load(Relaxed), 0);
        assert_eq!(most.load(Relaxed), 1);
        assert!(passwords.strangers.lines().is_empty());
    }

    #[tokio::test]
    async fn nobody_waits_behind_more_than_one_request_of_somebody_else() {
        for place in [Place::Known, Place::Stranger] {
            let passwords = Passwords::new(Duration::from_secs(5));
            let taken = passwords.place(place).acquire_owned().await.unwrap();
            let served = Mutex::new(Vec::new());
            let ask = async |who: &'static str| {
                let permit = passwords.wait_for(place, Guesser::new(who)).await.unwrap();
                served.lock().unwrap().push(who);
                drop(permit);
            };
            let many = futures_util::future::join_all((0..20).map(|_| ask("busy")));
            let begin = async {
                tokio::task::yield_now().await;
                assert_eq!(passwords.queue(place).lines().len(), 3);
                drop(taken);
            };
            tokio::join!(many, ask("first"), ask("second"), begin);
            let served = served.into_inner().unwrap();
            assert_eq!(served.len(), 22);
            assert_eq!(served[..3], ["busy", "first", "second"]);
            assert!(passwords.queue(place).lines().is_empty());
        }
    }
}
