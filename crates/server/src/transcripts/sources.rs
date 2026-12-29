//! Whose services make the texts of a meeting.
//!
//! For each of the two kinds on its own: what `.env` sets counts for the whole server. Where it sets nothing, what
//! administrators have saved does. Where they have saved nothing either, each account has its own, and a meeting uses
//! what its host has saved, whoever presses the button.
//!
//! Nothing is remembered here for longer than one question: a setting counts from the moment it is saved, and is gone
//! with the moment it is removed. Whoever asks a service twice asks here twice.

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard};

use clowdermeet_protocol::{AccountId, RoomId};
use tracing::{error, warn};

use super::keeping::{Closed, Keeping, Place};
use super::settings::{
    Addresses, Key, Known as _, SpeechService, SummaryService, SummarySettings, TextSettings,
};
use super::speech::Speech;
use super::summary::{Summarizer, Writer};
use super::{Kind, Service, Services, Today, speech_of};
use crate::Config;
use crate::store::{SavedService, Store, Whose};

pub struct Sources {
    store: Store,
    pub(super) keeping: Keeping,
    addresses: Addresses,
    /// What `.env` sets, with its limits of a day.
    of_env: Services,
    hours_per_day: u32,
    tokens_per_day: u64,
    /// The clients of what was used last, so that not every question makes a new one. They are used again only with
    /// exactly the same setting.
    speech: Clients<TextSettings, Arc<dyn Speech>>,
    summarizers: Clients<SummarySettings, Arc<dyn Summarizer>>,
    /// Those of which the log says already that their key does not open.
    closed: Mutex<HashSet<(Owner, Kind)>>,
}

/// Each with the setting that it was made with.
type Clients<S, T> = Mutex<HashMap<Owner, (S, T)>>;

/// None: the whole server.
pub type Owner = Option<AccountId>;

/// What makes the texts of one meeting at this moment. Both services or none, but `.env` can set speech alone.
#[derive(Clone, Default)]
pub struct Chosen {
    services: Services,
    /// Whose key speech is paid with.
    pub speech_owner: Owner,
    /// The limits of a day. None for an own key: this server limits only what it pays for itself.
    pub hours_per_day: Option<u32>,
    pub tokens_per_day: Option<u64>,
}

impl Deref for Chosen {
    type Target = Services;

    fn deref(&self) -> &Services {
        &self.services
    }
}

impl Chosen {
    /// The same services as the database has them, and whose they are.
    pub fn today(&self) -> Today {
        let Today { speech, summary } = self.services.today();
        // Only what is set for the whole server has a limit of the day.
        let with = |service: Option<Service>, by_host| {
            service.map(|service| Service { by_host, ..service })
        };
        Today {
            speech: with(speech, self.hours_per_day.is_none()),
            summary: with(summary, self.tokens_per_day.is_none()),
        }
    }
}

/// A service together with whose setting it is.
struct Found<T> {
    service: T,
    owner: Owner,
    per_day: Option<u64>,
}

impl Sources {
    pub fn new(config: &Config, store: Store, of_env: Services) -> Self {
        let texts = config.texts.as_ref();
        let summary = texts.and_then(|texts| texts.summary.as_ref());
        let summary = summary.or(config.summaries.as_ref());
        Self {
            store,
            keeping: Keeping::new(config.keys_secret.clone()),
            addresses: config.addresses.clone(),
            of_env,
            hours_per_day: texts.map_or(0, |texts| texts.hours_per_day),
            tokens_per_day: summary.map_or(0, |summary| summary.tokens_per_day),
            speech: Mutex::default(),
            summarizers: Mutex::default(),
            closed: Mutex::default(),
        }
    }

    /// For the meetings of this account.
    pub async fn of_host(&self, host: &AccountId) -> sqlx::Result<Chosen> {
        self.chosen(Whose::Account(host)).await
    }

    pub async fn of_room(&self, room: &RoomId) -> sqlx::Result<Chosen> {
        self.chosen(Whose::HostOf(room)).await
    }

    /// Only what is set for the whole server.
    pub async fn of_server(&self) -> sqlx::Result<Chosen> {
        self.chosen(Whose::Server).await
    }

    /// Whether `.env` sets this kind, so that nobody can set another one on a page.
    pub fn is_in_env(&self, kind: Kind) -> bool {
        match kind {
            Kind::Speech => self.of_env.speech.is_some(),
            Kind::Summary => self.of_env.summarizer.is_some(),
        }
    }

    /// Whether everybody uses the same setting for this kind.
    pub async fn is_shared(&self, kind: Kind) -> sqlx::Result<bool> {
        if self.is_in_env(kind) {
            return Ok(true);
        }
        let saved = self.store.saved_services(Whose::Server).await?;
        Ok(saved.iter().any(|saved| saved.kind == kind))
    }

    /// The speech service that this owner has set, whether it counts now or not. For what it still keeps.
    pub async fn speech_of(&self, owner: &Owner) -> sqlx::Result<Option<Arc<dyn Speech>>> {
        if let (None, Some(speech)) = (owner, &self.of_env.speech) {
            return Ok(Some(speech.clone()));
        }
        let whose = owner.as_ref().map_or(Whose::Server, Whose::Account);
        let saved = self.store.saved_services(whose).await?;
        let mut saved = saved.iter();
        let its = saved.find(|saved| saved.kind == Kind::Speech && saved.owner == *owner);
        Ok(match its {
            Some(its) => self.speech_with(its).await,
            None => None,
        })
    }

    async fn chosen(&self, whose: Whose<'_>) -> sqlx::Result<Chosen> {
        // A server with everything in `.env` asks nobody.
        let saved = match self.is_in_env(Kind::Speech) && self.is_in_env(Kind::Summary) {
            true => Vec::new(),
            false => self.store.saved_services(whose).await?,
        };
        let speech = match &self.of_env.speech {
            Some(speech) => Some(Found {
                service: speech.clone(),
                owner: None,
                per_day: Some(self.hours_per_day.into()),
            }),
            None => match that_counts(&saved, Kind::Speech) {
                Some(saved) => found(saved, self.speech_with(saved).await),
                None => None,
            },
        };
        let summary = match &self.of_env.summarizer {
            Some(summarizer) => Some(Found {
                service: summarizer.clone(),
                owner: None,
                per_day: Some(self.tokens_per_day),
            }),
            None => match that_counts(&saved, Kind::Summary) {
                Some(saved) => found(saved, self.summarizer_with(saved).await),
                None => None,
            },
        };
        // Both are needed. Only an operator who has set nothing but speech has always had transcripts without summaries.
        let has_enough = summary.is_some() || self.is_in_env(Kind::Speech);
        let Some(speech) = speech.filter(|_| has_enough) else {
            return Ok(Chosen::default());
        };
        Ok(Chosen {
            hours_per_day: speech.per_day.map(|hours| hours as u32),
            tokens_per_day: summary.as_ref().and_then(|summary| summary.per_day),
            speech_owner: speech.owner,
            services: Services {
                speech: Some(speech.service),
                summarizer: summary.map(|summary| summary.service),
            },
        })
    }

    /// The key of a saved setting. None if it does not open, and then nothing is sent anywhere.
    pub async fn key_of(&self, saved: &SavedService) -> Option<Key> {
        match self.keeping.open(place_of(saved), &saved.sealed).await {
            Ok(key) => {
                self.closed().remove(&(saved.owner.clone(), saved.kind));
                Some(key)
            }
            Err(closed) => {
                self.say(saved, closed);
                None
            }
        }
    }

    /// Once for each of them, and not for every question that somebody's page asks.
    fn say(&self, saved: &SavedService, closed: Closed) {
        if self.closed().insert((saved.owner.clone(), saved.kind)) {
            let (kind, whole_server) = (saved.kind.id(), saved.owner.is_none());
            let account = saved.owner.as_ref().map(tracing::field::display);
            warn!(kind, account, whole_server, %closed, "a saved key does not open, so it has to be typed again on the page");
        }
    }

    fn closed(&self) -> MutexGuard<'_, HashSet<(Owner, Kind)>> {
        let closed = self.closed.lock();
        closed.expect("nothing panics while holding this")
    }

    /// For the log, when the server starts: whoever has lost the file with the secret hears of it before the first text
    /// fails.
    pub async fn look_at_keys(&self) {
        if self.keeping.is_open_to_others().await {
            warn!(
                "others on this computer can read the file with the secret that seals the saved keys. Only the one who \
                 runs the server should: chmod 600"
            );
        }
        let saved = match self.store.saved_services(Whose::Everybody).await {
            Ok(saved) => saved,
            Err(error) => return warn!(%error, "cannot look at the saved keys"),
        };
        let mut closed = 0;
        for saved in &saved {
            if (self.keeping.open(place_of(saved), &saved.sealed).await).is_err() {
                // One line for all of them, and not one for each as well.
                self.closed().insert((saved.owner.clone(), saved.kind));
                closed += 1;
            }
        }
        if closed > 0 {
            let all = saved.len();
            warn!(
                closed,
                all, "saved keys do not open with the secret in KEYS_SECRET_FILE"
            );
        }
    }

    async fn speech_with(&self, saved: &SavedService) -> Option<Arc<dyn Speech>> {
        let service = speech_service(&saved.service)?;
        let settings = TextSettings {
            service,
            key: self.key_of(saved).await?,
            url: (self.addresses).of_speech(service, saved.resource.as_deref()),
            hours_per_day: 0,
            summary: None,
        };
        let make = || speech_of(&settings);
        client(&self.speech, &saved.owner, &settings, make)
    }

    async fn summarizer_with(&self, saved: &SavedService) -> Option<Arc<dyn Summarizer>> {
        let service = summary_service(&saved.service)?;
        let settings = SummarySettings {
            service,
            key: self.key_of(saved).await?,
            model: model_of(service, saved.model.as_deref()).to_owned(),
            url: self.addresses.of_summary(service),
            tokens_per_day: 0,
        };
        let make = || Ok(Arc::new(Writer::new(&settings)?) as Arc<dyn Summarizer>);
        client(&self.summarizers, &saved.owner, &settings, make)
    }

    /// For trying a saved key, whether its setting counts now or not.
    pub async fn client_of(&self, saved: &SavedService) -> Option<Client> {
        match saved.kind {
            Kind::Speech => self.speech_with(saved).await.map(Client::Speech),
            Kind::Summary => self.summarizer_with(saved).await.map(Client::Summary),
        }
    }

    /// After somebody has removed something, so that its key does not stay in the memory.
    pub fn forget(&self, owner: &Owner, kind: Kind) {
        const HELD: &str = "nothing panics while holding the clients";
        self.closed().remove(&(owner.clone(), kind));
        match kind {
            Kind::Speech => drop(self.speech.lock().expect(HELD).remove(owner)),
            Kind::Summary => drop(self.summarizers.lock().expect(HELD).remove(owner)),
        }
    }
}

pub enum Client {
    Speech(Arc<dyn Speech>),
    Summary(Arc<dyn Summarizer>),
}

/// The one that is there already, if it was made with the same setting.
fn client<S: Clone + PartialEq, T: Clone>(
    clients: &Clients<S, T>,
    owner: &Owner,
    settings: &S,
    make: impl FnOnce() -> anyhow::Result<T>,
) -> Option<T> {
    let mut clients = clients
        .lock()
        .expect("nothing panics while holding the clients");
    if let Some((with, client)) = clients.get(owner)
        && with == settings
    {
        return Some(client.clone());
    }
    let client = make()
        .inspect_err(|error| error!(%error, "cannot make a client for a service"))
        .ok()?;
    clients.insert(owner.clone(), (settings.clone(), client.clone()));
    Some(client)
}

fn found<T>(saved: &SavedService, service: Option<T>) -> Option<Found<T>> {
    service.map(|service| Found {
        service,
        owner: saved.owner.clone(),
        per_day: saved.per_day,
    })
}

/// The setting for the whole server, or else the one of the account. If the first one does not open there is none: it is
/// still set, and nobody can put their own in its place.
fn that_counts(saved: &[SavedService], kind: Kind) -> Option<&SavedService> {
    let of_kind = saved.iter().filter(|saved| saved.kind == kind);
    of_kind.min_by_key(|saved| saved.owner.is_some())
}

pub fn place_of(saved: &SavedService) -> Place<'_> {
    Place {
        owner: saved.owner.as_ref(),
        kind: saved.kind,
        service: &saved.service,
        resource: saved.resource.as_deref(),
        model: saved.model.as_deref(),
        per_day: saved.per_day,
    }
}

pub fn speech_service(id: &str) -> Option<SpeechService> {
    let mut all = SpeechService::ALL.into_iter();
    all.find(|service| service.id() == id)
}

pub fn summary_service(id: &str) -> Option<SummaryService> {
    let mut all = SummaryService::ALL.into_iter();
    all.find(|service| service.id() == id)
}

/// The one that is asked if nobody has chosen one comes from this program and not from the database, so a newer one can
/// have a newer model.
pub fn model_of(service: SummaryService, chosen: Option<&str>) -> &str {
    chosen.unwrap_or(service.usual().1)
}
