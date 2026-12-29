//! The routes of the pages on which people set the services for texts: each account for the meetings that it hosts, and
//! administrators for the whole server.
//!
//! A key comes in here and never goes out: an answer has its last four characters, and the log has none at all.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::{
    AccountId, DeviceMark, Ending, ErrorCode, FixedSpeech, FixedSummary, HOURS_PER_DAY, KEY_LENGTH,
    KeyTest, KeyTestResult, MAX_HOURS_PER_DAY, MAX_MODEL_LENGTH, MAX_TOKENS_PER_DAY,
    MIN_TOKENS_PER_DAY, NewSpeech, NewSummary, Password, SavedSpeech, SavedSummary, ServiceKey,
    ServiceSettings, SpeechChange, SpeechService, SpeechSetting, SummaryChange, SummarySetting,
    TOKENS_PER_DAY, is_key, is_model, is_resource,
};
use tokio::time::timeout;
use tracing::{error, info};

use super::Kind;
use super::asking::ServiceFailure;
use super::keeping::Unsealed;
use super::settings::{Key, owner_of_foreign_key, owner_of_foreign_model};
use super::sources::{Client, Owner, model_of, place_of, speech_service, summary_service};
use super::speech::Speech;
use super::summary::Talk;
use crate::App;
use crate::accounts::{check_password, mark_of, no_administrator};
use crate::http::{Administrator, Failure, LoggedIn, Path};
use crate::store::{NotSaved, SavedService, Whose};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/account/text-services", get(own))
        .route("/api/account/text-services/speech", put(change_own_speech))
        .route(
            "/api/account/text-services/summary",
            put(change_own_summary),
        )
        .route("/api/account/text-services/{kind}/test", post(try_own_key))
        .route("/api/text-services", get(of_server))
        .route("/api/text-services/speech", put(change_speech))
        .route("/api/text-services/summary", put(change_summary))
        .route("/api/text-services/{kind}/test", post(try_key))
}

type Body<T> = Result<Json<T>, JsonRejection>;
type Answer = Result<Json<ServiceSettings>, Failure>;

/// Somebody waits at a button for it.
const PATIENCE: Duration = Duration::from_secs(20);

async fn own(State(app): State<Arc<App>>, who: LoggedIn) -> Answer {
    shown(&app, &Some(who.account.id)).await
}

async fn of_server(State(app): State<Arc<App>>, _: Administrator) -> Answer {
    shown(&app, &None).await
}

async fn change_own_speech(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    headers: HeaderMap,
    request: Body<SpeechChange>,
) -> Answer {
    let owner = Some(who.account.id.clone());
    speech_changed(&app, &who, owner, &headers, request).await
}

async fn change_own_summary(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    headers: HeaderMap,
    request: Body<SummaryChange>,
) -> Answer {
    let owner = Some(who.account.id.clone());
    summary_changed(&app, &who, owner, &headers, request).await
}

async fn change_speech(
    State(app): State<Arc<App>>,
    Administrator(who): Administrator,
    headers: HeaderMap,
    request: Body<SpeechChange>,
) -> Answer {
    speech_changed(&app, &who, None, &headers, request).await
}

async fn change_summary(
    State(app): State<Arc<App>>,
    Administrator(who): Administrator,
    headers: HeaderMap,
    request: Body<SummaryChange>,
) -> Answer {
    summary_changed(&app, &who, None, &headers, request).await
}

/// What somebody wants to have from now on, with everything looked at that can be before the key is there.
struct New {
    service: &'static str,
    resource: Option<String>,
    model: Option<String>,
    per_day: Option<u64>,
    key: Option<ServiceKey>,
}

/// Who changes what, and how they prove that it is them.
struct Change<'a> {
    who: &'a LoggedIn,
    owner: Owner,
    kind: Kind,
    /// None removes it.
    new: Option<New>,
    password: Password,
    mark: Option<DeviceMark>,
}

async fn speech_changed(
    app: &Arc<App>,
    who: &LoggedIn,
    owner: Owner,
    headers: &HeaderMap,
    request: Body<SpeechChange>,
) -> Answer {
    let SpeechChange {
        setting,
        current_password,
        mark,
    } = quiet_body(request)?;
    let new = setting.map(|new| looked_at_speech(new, owner.is_none()));
    let change = Change {
        who,
        owner,
        kind: Kind::Speech,
        new: new.transpose()?,
        password: current_password,
        mark: mark_of(app, headers, mark),
    };
    changed(app, change).await
}

async fn summary_changed(
    app: &Arc<App>,
    who: &LoggedIn,
    owner: Owner,
    headers: &HeaderMap,
    request: Body<SummaryChange>,
) -> Answer {
    let SummaryChange {
        setting,
        current_password,
        mark,
    } = quiet_body(request)?;
    let new = setting.map(|new| looked_at_summary(new, owner.is_none()));
    let change = Change {
        who,
        owner,
        kind: Kind::Summary,
        new: new.transpose()?,
        password: current_password,
        mark: mark_of(app, headers, mark),
    };
    changed(app, change).await
}

/// Without the words of the parser, which can repeat what it has read: a key could stand in the wrong place.
fn quiet_body<T>(request: Body<T>) -> Result<T, Failure> {
    let Json(body) = request.map_err(|_| Failure::invalid("this is no setting for a service"))?;
    Ok(body)
}

fn looked_at_speech(new: NewSpeech, for_server: bool) -> Result<New, Failure> {
    let needs_resource = new.service == SpeechService::Azure;
    if new.resource.is_some() != needs_resource {
        return Err(Failure::invalid(
            "resource goes with azure and with nothing else",
        ));
    }
    if new
        .resource
        .as_deref()
        .is_some_and(|name| !is_resource(name))
    {
        let refused = "resource has 2 to 64 letters, digits and hyphens, and is no address";
        return Err(Failure::invalid(refused));
    }
    let hours = new.hours_per_day;
    if hours.is_some_and(|hours| !(1..=MAX_HOURS_PER_DAY).contains(&hours)) {
        let refused = format!("hours_per_day has to be 1 to {MAX_HOURS_PER_DAY}");
        return Err(Failure::invalid(refused));
    }
    Ok(New {
        service: new.service.id(),
        // A host name is the same in capital letters, and the key is sealed with this.
        resource: new.resource.map(|name| name.to_ascii_lowercase()),
        model: None,
        per_day: limit("hours_per_day", for_server, hours, HOURS_PER_DAY)?.map(u64::from),
        key: looked_at_key(new.key, new.service.id())?,
    })
}

fn looked_at_summary(new: NewSummary, for_server: bool) -> Result<New, Failure> {
    if new.model.as_deref().is_some_and(|model| !is_model(model)) {
        let refused =
            format!("model has to be the name of a model, up to {MAX_MODEL_LENGTH} letters");
        return Err(Failure::invalid(refused));
    }
    let tokens = new.tokens_per_day;
    if tokens.is_some_and(|tokens| !(MIN_TOKENS_PER_DAY..=MAX_TOKENS_PER_DAY).contains(&tokens)) {
        let refused =
            format!("tokens_per_day has to be {MIN_TOKENS_PER_DAY} to {MAX_TOKENS_PER_DAY}");
        return Err(Failure::invalid(refused));
    }
    Ok(New {
        service: new.service.id(),
        resource: None,
        model: new.model,
        per_day: limit("tokens_per_day", for_server, tokens, TOKENS_PER_DAY)?,
        key: looked_at_key(new.key, new.service.id())?,
    })
}

/// Only the whole server has a limit of a day. What somebody pays for themselves they limit at the service.
fn limit<T>(
    name: &str,
    for_server: bool,
    typed: Option<T>,
    usual: T,
) -> Result<Option<T>, Failure> {
    match (for_server, typed) {
        (true, typed) => Ok(Some(typed.unwrap_or(usual))),
        (false, None) => Ok(None),
        (false, Some(_)) => {
            let refused = format!("{name} is only for the whole server");
            Err(Failure::invalid(refused))
        }
    }
}

fn looked_at_key(typed: Option<ServiceKey>, service: &str) -> Result<Option<ServiceKey>, Failure> {
    let Some(ServiceKey(typed)) = typed else {
        return Ok(None);
    };
    let key = typed.trim();
    if !is_key(key) {
        let (least, most) = (KEY_LENGTH.start(), KEY_LENGTH.end());
        let refused = format!("key has {least} to {most} letters, digits and signs, and no space");
        return Err(Failure::invalid(refused));
    }
    // The first request would give the key for one service to another.
    if let Some(other) = owner_of_foreign_key(key, service) {
        let refused = format!("key looks like one for {other}, but the service is {service}");
        return Err(Failure::new(ErrorCode::KeyOfAnother, refused));
    }
    Ok(Some(ServiceKey(key.to_owned())))
}

async fn changed(app: &Arc<App>, change: Change<'_>) -> Answer {
    let Change {
        who,
        owner,
        kind,
        new,
        password,
        mark,
    } = change;
    // Removing is possible all the same: nobody has to leave a key here that is not even used.
    if new.is_some() && is_set_elsewhere(app, &owner, kind).await? {
        return Err(Failure::new(
            ErrorCode::Conflict,
            "this is set for the whole server and cannot be changed here",
        ));
    }
    // Whoever has only stolen a login could have everything that is said sent to an account of their own at the service.
    check_password(app, &who.account.email, &password, mark.as_ref()).await?;
    let not_allowed = || match owner {
        Some(_) => Failure::no_login(),
        None => no_administrator(),
    };
    let last_key = last_speech_key(app, &owner, kind).await?;
    let service = match new {
        Some(new) => {
            let service = new.service;
            let Sealed { saved, kept } = sealed(app, &owner, kind, new).await?;
            let saving = (app.store).save_service(&who.login, &saved, kept.as_deref());
            saving.await?.map_err(|why| match why {
                NotSaved::NotAllowed => not_allowed(),
                NotSaved::Overtaken => {
                    Failure::invalid("key has to be typed again, somebody has just changed it")
                }
            })?;
            Some(service.to_owned())
        }
        None => {
            let removing = app.store.remove_service(&who.login, owner.as_ref(), kind);
            let removed = removing.await?.map_err(|_| not_allowed())?;
            if let Some(service) = removed {
                say(
                    who,
                    &owner,
                    kind,
                    &service,
                    "somebody has removed a service for texts",
                );
            }
            None
        }
    };
    if let Some(service) = &service {
        say(
            who,
            &owner,
            kind,
            service,
            "somebody has set a service for texts",
        );
    }
    services_changed(app, &owner, kind);
    if let Some(speech) = last_key {
        // Only the hours a day may be others, and then the key is still there.
        let stays = last_speech_key(app, &owner, kind).await?;
        if stays.is_none_or(|now| now.mark("") != speech.mark("")) {
            app.worker.forget_with_the_last_key(speech, owner.clone());
        }
    }
    shown(app, &owner).await
}

/// The client with the key that this owner has now, before that one is removed or replaced. What the service still keeps
/// can be deleted only with it.
async fn last_speech_key(
    app: &App,
    owner: &Owner,
    kind: Kind,
) -> sqlx::Result<Option<Arc<dyn Speech>>> {
    let saved = match kind {
        Kind::Speech => saved_by(app, owner, kind).await?,
        Kind::Summary => None,
    };
    Ok(match saved {
        Some(saved) => match app.sources.client_of(&saved).await {
            Some(Client::Speech(speech)) => Some(speech),
            _ => None,
        },
        None => None,
    })
}

/// After a setting has been saved or removed. What waits is looked at again, and people in calls hear other names.
fn services_changed(app: &App, owner: &Owner, kind: Kind) {
    app.sources.forget(owner, kind);
    app.worker.look();
    app.control.tell_new_names();
}

/// What an account has set and loses when it is stopped.
pub struct Services {
    owner: Owner,
    last_key: Option<Arc<dyn Speech>>,
}

/// Before this account is stopped.
pub async fn services_of(app: &App, account: &AccountId) -> sqlx::Result<Services> {
    let owner = Some(account.clone());
    let last_key = last_speech_key(app, &owner, Kind::Speech).await?;
    Ok(Services { owner, last_key })
}

/// After it was stopped, which has removed what it had set.
pub fn services_gone(app: &App, Services { owner, last_key }: Services) {
    for kind in [Kind::Speech, Kind::Summary] {
        services_changed(app, &owner, kind);
    }
    if let Some(speech) = last_key {
        app.worker.forget_with_the_last_key(speech, owner);
    }
}

fn say(who: &LoggedIn, owner: &Owner, kind: Kind, service: &str, what: &str) {
    let (account, kind) = (&who.account.id, kind.id());
    let whole_server = owner.is_none();
    info!(%account, kind, service, whole_server, "{what}");
}

/// Whether something counts that this owner cannot change.
async fn is_set_elsewhere(app: &App, owner: &Owner, kind: Kind) -> sqlx::Result<bool> {
    match owner {
        Some(_) => app.sources.is_shared(kind).await,
        None => Ok(app.sources.is_in_env(kind)),
    }
}

/// What is to be saved.
struct Sealed {
    saved: SavedService,
    /// The key that is there and stays, as it was read.
    kept: Option<Vec<u8>>,
}

/// With the key that was typed, or with the one that is there if it stays with the same service.
async fn sealed(app: &App, owner: &Owner, kind: Kind, new: New) -> Result<Sealed, Failure> {
    let (key, kept) = match new.key {
        Some(ServiceKey(key)) => (Key::new(key), None),
        None => {
            let before = saved_by(app, owner, kind).await?;
            let same = before
                .filter(|before| before.service == new.service && before.resource == new.resource);
            let same = same.ok_or_else(|| Failure::invalid("key is needed for this service"))?;
            let key = app.sources.key_of(&same).await;
            let closed = || Failure::invalid("key has to be typed again, it does not open");
            (key.ok_or_else(closed)?, Some(same.sealed))
        }
    };
    let mut saved = SavedService {
        owner: owner.clone(),
        kind,
        service: new.service.to_owned(),
        resource: new.resource,
        model: new.model,
        per_day: new.per_day,
        sealed: Vec::new(),
    };
    let sealing = app.sources.keeping.seal(place_of(&saved), key.expose());
    saved.sealed = sealing.await.map_err(|why| match why {
        Unsealed::Unreadable => {
            error!("the file in KEYS_SECRET_FILE has no secret in it, or cannot be read. So nobody can save a key");
            Failure::new(
                ErrorCode::SecretUnreadable,
                "the server cannot read the secret that seals the keys",
            )
        }
        Unsealed::Other(error) => Failure::internal(error),
    })?;
    Ok(Sealed { saved, kept })
}

async fn saved_by(app: &App, owner: &Owner, kind: Kind) -> sqlx::Result<Option<SavedService>> {
    let whose = owner.as_ref().map_or(Whose::Server, Whose::Account);
    let saved = app.store.saved_services(whose).await?.into_iter();
    Ok(saved
        .into_iter()
        .find(|saved| saved.kind == kind && saved.owner == *owner))
}

/// For whoever may change it, which is this owner or, for the whole server, an administrator.
async fn shown(app: &App, owner: &Owner) -> Answer {
    let whose = owner.as_ref().map_or(Whose::Server, Whose::Account);
    let saved = app.store.saved_services(whose).await?;
    let find = |owner: &Owner, kind| {
        let mut saved = saved.iter();
        saved.find(|saved| saved.kind == kind && saved.owner == *owner)
    };
    let for_server = owner.is_none();
    let of_env = app.config.texts.as_ref();
    let shared = |kind| find(&None, kind).filter(|_| !for_server);
    let fixed_speech = match of_env {
        Some(texts) => Some(FixedSpeech {
            service: texts.service,
            hours_per_day: for_server.then_some(texts.hours_per_day),
        }),
        None => shared(Kind::Speech).and_then(|saved| {
            Some(FixedSpeech {
                service: speech_service(&saved.service)?,
                hours_per_day: None,
            })
        }),
    };
    let summaries = of_env.and_then(|texts| texts.summary.as_ref());
    let fixed_summary = match summaries.or(app.config.summaries.as_ref()) {
        Some(summary) => Some(FixedSummary {
            service: summary.service,
            model: for_server.then(|| summary.model.clone()),
            tokens_per_day: for_server.then_some(summary.tokens_per_day),
        }),
        None => shared(Kind::Summary).and_then(|saved| {
            Some(FixedSummary {
                service: summary_service(&saved.service)?,
                model: None,
                tokens_per_day: None,
            })
        }),
    };
    let speech = match find(owner, Kind::Speech) {
        Some(saved) => saved_speech(app, saved).await,
        None => None,
    };
    let summary = match find(owner, Kind::Summary) {
        Some(saved) => saved_summary(app, saved).await,
        None => None,
    };
    let chosen = match owner {
        Some(owner) => app.sources.of_host(owner).await?,
        None => app.sources.of_server().await?,
    };
    Ok(Json(ServiceSettings {
        speech: SpeechSetting {
            fixed: fixed_speech,
            saved: speech,
        },
        summary: SummarySetting {
            fixed: fixed_summary,
            saved: summary,
        },
        ready: chosen.speech.is_some(),
    }))
}

async fn saved_speech(app: &App, saved: &SavedService) -> Option<SavedSpeech> {
    Some(SavedSpeech {
        service: speech_service(&saved.service)?,
        resource: saved.resource.clone(),
        ending: ending_of(app, saved).await,
        hours_per_day: saved.per_day.map(|hours| hours as u32),
    })
}

async fn saved_summary(app: &App, saved: &SavedService) -> Option<SavedSummary> {
    let service = summary_service(&saved.service)?;
    let model = model_of(service, saved.model.as_deref());
    Some(SavedSummary {
        service,
        model: model.to_owned(),
        usual_model: saved.model.is_none(),
        model_of: owner_of_foreign_model(model, service),
        ending: ending_of(app, saved).await,
        tokens_per_day: saved.per_day,
    })
}

/// Out of the key itself, so nothing of it stands in the database.
async fn ending_of(app: &App, saved: &SavedService) -> Option<Ending> {
    let key = app.sources.key_of(saved).await?;
    let key = key.expose();
    // It was looked at when it was saved: all of it is ASCII, and there is much more in front of this.
    Some(Ending(key[key.len() - 4..].to_owned()))
}

async fn try_own_key(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(kind): Path<String>,
) -> Result<Json<KeyTest>, Failure> {
    let owner = Some(who.account.id.clone());
    tried(&app, &who, &owner, &kind).await
}

async fn try_key(
    State(app): State<Arc<App>>,
    Administrator(who): Administrator,
    Path(kind): Path<String>,
) -> Result<Json<KeyTest>, Failure> {
    tried(&app, &who, &None, &kind).await
}

/// Asks the service something that it has no price for, once.
async fn tried(
    app: &App,
    who: &LoggedIn,
    owner: &Owner,
    kind: &str,
) -> Result<Json<KeyTest>, Failure> {
    let nothing = || Failure::new(ErrorCode::NotFound, "there is no key to try");
    let kind = match kind {
        "speech" => Kind::Speech,
        "summary" => Kind::Summary,
        _ => return Err(nothing()),
    };
    let saved = saved_by(app, owner, kind).await?.ok_or_else(nothing)?;
    let client = app.sources.client_of(&saved).await.ok_or_else(nothing)?;
    app.limits.try_key(&who.account.id, Instant::now())?;
    let result = match client {
        Client::Speech(speech) => match timeout(PATIENCE, speech.try_key()).await {
            Ok(Ok(())) => KeyTestResult::Works,
            // It does not take the question, which says nothing about the key.
            Ok(Err(ServiceFailure::Never(_))) | Err(_) => KeyTestResult::Unanswered,
            Ok(Err(failure)) => result_of(&failure),
        },
        Client::Summary(summarizer) => {
            match timeout(PATIENCE, summarizer.count(&Talk::default())).await {
                Ok(Ok(_)) => KeyTestResult::Works,
                Ok(Err(failure)) => result_of(&failure),
                Err(_) => KeyTestResult::Unanswered,
            }
        }
    };
    let (account, kind, service) = (&who.account.id, kind.id(), &saved.service);
    info!(%account, kind, service, ?result, "somebody has tried a key");
    Ok(Json(KeyTest { result }))
}

fn result_of(failure: &ServiceFailure) -> KeyTestResult {
    match failure {
        // A question about a model that is not there is one that the service never takes.
        ServiceFailure::Refused(_) | ServiceFailure::Never(_) => KeyTestResult::Refused,
        ServiceFailure::Limit(_) => KeyTestResult::UsedUp,
        ServiceFailure::Busy { .. }
        | ServiceFailure::Later { .. }
        | ServiceFailure::Enough { .. } => KeyTestResult::Unanswered,
    }
}
