//! How people make their account, get a new password by mail and change their address, and who may register at all.
//!
//! All three begin with an address and end with a proof of it. The start gives the client a token for the proof, and a
//! mail brings the code. No answer tells whether an address has an account, only the mail does.
//!
//! Each route with a proof names the purpose that it takes. A token of another purpose is 404 there and changes
//! nothing. Otherwise a proof for the own address, which needs no password, would do for a new password.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use clowdermeet_protocol::{
    Account, AppFinishPasswordResetRequest, AppFinishRegistrationRequest, AppLoginResponse,
    CodeRequest, DeviceMark, ErrorCode, FinishNewEmailRequest, FinishPasswordResetRequest,
    FinishRegistrationRequest, LoginOptions, MAX_DOMAINS, NewEmailRequest, NewRegistrationLink,
    Password, PasswordResetRequest, ProofRequest, ProofStarted, ProofToken, RegisteringChange,
    RegisteringOffer, RegisteringSettings, RegistrationLinkCreated, RegistrationLinkId,
    RegistrationLinkList, RegistrationLinkRequest, RegistrationLinkToken, RegistrationRequest,
    WhoMayRegister,
};

use crate::App;
use crate::accounts::{
    address_of_ones_own, check_password, has_another_password, mail_address, mark_of, new_password,
    no_administrator, of_address, required_address_of_ones_own, required_mail_address,
    required_name, this_app, this_browser, welcome, welcome_app,
};
use crate::http::{Administrator, Failure, LoggedIn, Path, body, outside_of_pages};
use crate::limits::{Origin, Start};
use crate::mail::texts::Letter;
use crate::passwords::Place;
use crate::store::registering::{
    AddressRefusal, AnotherMail, CodeRefusal, LinkRefusal, Purpose, RegisterRefusal, Registering,
    Wanted, WorkingLink,
};
use crate::store::{Device, Entered};

/// How long the first code is good, and how long it is tried to get a mail out that has none.
const GOOD_FOR: Duration = Duration::from_secs(30 * 60);
/// For how many people a link for registering can be.
const USES: [u32; 3] = [1, 10, 100];

/// `POST /api/login` is in `accounts`, and so is everything else about somebody's own account but the address.
pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/login", get(login_options))
        .route("/api/registration-links/read", post(read_registration_link))
        .route("/api/registrations", post(begin_to_register))
        .route("/api/registrations/finish", post(register))
        .route("/api/app-logins/registration", post(register_in_app))
        .route("/api/password-resets", post(begin_a_new_password))
        .route("/api/password-resets/finish", post(reset_password))
        .route(
            "/api/app-logins/password-reset",
            post(reset_password_in_app),
        )
        .route("/api/proofs/code", post(check_code))
        .route("/api/proofs/mail", post(send_another_mail))
        .route(
            "/api/account/email",
            post(begin_a_new_address).put(change_address),
        )
        .route("/api/registering", get(settings).put(change_settings))
        .route(
            "/api/registration-links",
            get(registration_links).post(make_registration_link),
        )
        .route(
            "/api/registration-links/{id}",
            delete(take_registration_link_back),
        )
}

type Body<T> = Result<Json<T>, JsonRejection>;

/// What every start answers.
type Started = (StatusCode, Json<ProofStarted>);

fn proof_is_over() -> Failure {
    Failure::new(ErrorCode::NotFound, "begin again, this proof does not work")
}

fn no_mail_now() -> Failure {
    Failure::new(ErrorCode::MailUnavailable, "no mail can be sent now")
}

fn no_such_link() -> Failure {
    Failure::new(ErrorCode::NotFound, "this link does not work any more")
}

impl From<CodeRefusal> for Failure {
    fn from(refusal: CodeRefusal) -> Self {
        match refusal {
            CodeRefusal::Unknown => proof_is_over(),
            CodeRefusal::Wrong => Self::new(ErrorCode::CodeWrong, "this is not the code"),
            CodeRefusal::Over => Self::new(ErrorCode::CodeOver, "ask for another mail"),
        }
    }
}

impl From<RegisterRefusal> for Failure {
    fn from(refusal: RegisterRefusal) -> Self {
        let (code, message) = match refusal {
            RegisterRefusal::Unknown => return proof_is_over(),
            RegisterRefusal::Closed => {
                (ErrorCode::RegisteringClosed, "nobody can register here now")
            }
            RegisterRefusal::LinkNeeded => (
                ErrorCode::LinkNeeded,
                "registering needs a link that still works",
            ),
            RegisterRefusal::AddressNotAllowed => (
                ErrorCode::AddressNotAllowed,
                "this address needs a link to register",
            ),
            RegisterRefusal::AddressTaken => return address_is_taken(),
        };
        Self::new(code, message)
    }
}

impl From<AddressRefusal> for Failure {
    fn from(refusal: AddressRefusal) -> Self {
        match refusal {
            AddressRefusal::Unknown => proof_is_over(),
            AddressRefusal::Taken => address_is_taken(),
        }
    }
}

fn address_is_taken() -> Failure {
    Failure::new(ErrorCode::AddressTaken, "an account has this address")
}

impl From<LinkRefusal> for Failure {
    fn from(refusal: LinkRefusal) -> Self {
        match refusal {
            LinkRefusal::NoAdministrator => no_administrator(),
            LinkRefusal::TooMany => {
                Self::new(ErrorCode::Conflict, "too many links, take one back first")
            }
        }
    }
}

async fn login_options(State(app): State<Arc<App>>) -> Result<Json<LoginOptions>, Failure> {
    let has_mail = app.has_mail();
    let registering = match app.store.registering().await?.who {
        WhoMayRegister::Nobody => RegisteringOffer::Closed,
        WhoMayRegister::Domains | WhoMayRegister::Anybody if has_mail => RegisteringOffer::Free,
        _ => RegisteringOffer::Link,
    };
    Ok(Json(LoginOptions {
        registering,
        mail: has_mail,
        contact: app.config.contact.clone(),
        texts: app.sources.of_server().await?.speech.is_some()
            || app.store.has_transcripts().await?,
    }))
}

async fn read_registration_link(
    State(app): State<Arc<App>>,
    request: Body<RegistrationLinkRequest>,
) -> Result<StatusCode, Failure> {
    let link = body(request)?.link;
    if app.store.registering().await?.who == WhoMayRegister::Nobody {
        return Err(RegisterRefusal::Closed.into());
    }
    find_link(&app, &link).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn find_link(app: &App, link: &RegistrationLinkToken) -> Result<WorkingLink, Failure> {
    let link = app.store.registration_link(link).await?;
    link.ok_or_else(no_such_link)
}

/// Refuses while the mail server is away, for everybody alike. On a server without mail nothing is asked.
async fn mail_is_ready(app: &App) -> Result<(), Failure> {
    match &app.post {
        Some(post) if !post.is_ready().await => Err(no_mail_now()),
        _ => Ok(()),
    }
}

/// Puts the mail of a proof into the queue. No answer waits for it.
fn send(app: &App, proof: &ProofToken, email: &str, letter: &Letter, good_for: Duration) {
    if let Some(post) = &app.post {
        let mail = app.texts.mail(email, letter);
        post.post_for(proof, mail, Instant::now() + good_for);
    }
}

/// Tells somebody what has happened to their account, if this server sends mail. Nothing depends on whether it arrives.
pub fn send_news(app: &App, email: &str, letter: &Letter) {
    // Accounts from before can have an address that no mail could reach.
    if let (Some(post), Some(email)) = (&app.post, mail_address(email, true)) {
        let mail = app.texts.mail(&email, letter);
        post.post(mail, Instant::now() + GOOD_FOR);
    }
}

/// The same for all three starts, once it is clear that somebody with this address may begin. What it answers and what
/// it does is the same for every address. Only the mail differs, and that goes out on its own.
///
/// Whatever can refuse comes before the look for the account. So no refusal tells whether there is one.
async fn begin(
    app: &App,
    wanted: Wanted<'_>,
    email: &str,
    what: Start<'_>,
    origin: Origin,
) -> Result<Started, Failure> {
    mail_is_ready(app).await?;
    app.limits.start(what, email, origin, Instant::now())?;
    let needs_code = app.has_mail();
    let (proof, letter) = app.store.begin_proof(wanted, email, needs_code).await?;
    if let Some(letter) = letter {
        app.limits.mail_goes_out(what, Instant::now());
        send(app, &proof, email, &letter, GOOD_FOR);
    }
    Ok((
        StatusCode::ACCEPTED,
        Json(ProofStarted { proof, needs_code }),
    ))
}

/// Which counts hold for registering, at the start and for each mail after it.
fn start_to_register(link: Option<&WorkingLink>) -> Start<'_> {
    match link {
        Some(link) => Start::RegisterWithLink {
            link: &link.id,
            max_uses: link.max_uses,
        },
        None => Start::Register,
    }
}

/// The same for a new password. Strangers can use up the counts of an address, but not those of a device that the
/// account knows.
async fn start_to_reset(
    app: &App,
    headers: &HeaderMap,
    mark: Option<DeviceMark>,
    email: &str,
) -> Result<Start<'static>, Failure> {
    let is_known = match mark_of(app, headers, mark) {
        Some(mark) => app.store.knows_device(email, &mark).await?,
        None => false,
    };
    Ok(match is_known {
        true => Start::ResetOnKnownDevice,
        false => Start::Reset,
    })
}

async fn begin_to_register(
    State(app): State<Arc<App>>,
    origin: Origin,
    request: Body<RegistrationRequest>,
) -> Result<Started, Failure> {
    let RegistrationRequest { email, link } = body(request)?;
    let email = required_address_of_ones_own(&app, &email)?;
    let setting = app.store.registering().await?;
    setting.uses_up(&email, app.has_mail(), link.as_ref())?;
    // Also if this address could do without. Somebody who was given a link hears at once that it is over.
    let link = match &link {
        Some(link) => Some(find_link(&app, link).await?),
        None => None,
    };
    let wanted = Wanted::Account(link.as_ref().map(|link| &link.id));
    let what = start_to_register(link.as_ref());
    begin(&app, wanted, &email, what, origin).await
}

/// Everything that can refuse is looked at before there is a hash to work out, and once more with it.
async fn make_account(
    app: &App,
    proof: &ProofToken,
    display_name: &str,
    password: &Password,
    device: &Device,
) -> Result<Entered, Failure> {
    let has_mail = app.has_mail();
    let email = app.store.may_register(proof, has_mail).await??;
    let name = required_name(display_name)?;
    let password = new_password(password, &email, &name)?;
    let guesser = of_address(&email);
    let hash = app.passwords.hash(Place::Known, guesser, password).await?;
    let ttl = app.config.login_ttl;
    let entered = app
        .store
        .register(proof, has_mail, &name, &hash, device, ttl)
        .await??;
    Ok(entered)
}

async fn register(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Body<FinishRegistrationRequest>,
) -> Result<impl IntoResponse, Failure> {
    let FinishRegistrationRequest {
        proof,
        display_name,
        password,
    } = body(request)?;
    let device = this_browser(&app, &headers);
    let entered = make_account(&app, &proof, &display_name, &password, &device).await?;
    Ok(welcome(&app, entered))
}

async fn register_in_app(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Body<AppFinishRegistrationRequest>,
) -> Result<Json<AppLoginResponse>, Failure> {
    outside_of_pages(&app.config, &headers)?;
    let AppFinishRegistrationRequest {
        proof,
        display_name,
        password,
        mark,
    } = body(request)?;
    let device = this_app(&headers, mark);
    let entered = make_account(&app, &proof, &display_name, &password, &device).await?;
    Ok(welcome_app(&app, entered))
}

async fn begin_a_new_password(
    State(app): State<Arc<App>>,
    origin: Origin,
    headers: HeaderMap,
    request: Body<PasswordResetRequest>,
) -> Result<Started, Failure> {
    let PasswordResetRequest { email, mark } = body(request)?;
    let email = required_mail_address(&app, &email)?;
    if !app.has_mail() {
        return Err(no_mail_now());
    }
    let what = start_to_reset(&app, &headers, mark, &email).await?;
    begin(&app, Wanted::Password, &email, what, origin).await
}

async fn set_new_password(
    app: &App,
    proof: &ProofToken,
    password: &Password,
    device: &Device,
) -> Result<Entered, Failure> {
    let whose = app.store.may_reset(proof).await?;
    let whose = whose.ok_or_else(proof_is_over)?;
    let password = new_password(password, &whose.email, &whose.display_name)?;
    let guesser = of_address(&whose.email);
    let hash = app.passwords.hash(Place::Known, guesser, password).await?;
    let ttl = app.config.login_ttl;
    let entered = app.store.reset_password(proof, &hash, device, ttl).await?;
    let entered = entered.ok_or_else(proof_is_over)?;
    has_another_password(app, &entered);
    Ok(entered)
}

async fn reset_password(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Body<FinishPasswordResetRequest>,
) -> Result<impl IntoResponse, Failure> {
    let FinishPasswordResetRequest { proof, password } = body(request)?;
    let device = this_browser(&app, &headers);
    let entered = set_new_password(&app, &proof, &password, &device).await?;
    Ok(welcome(&app, entered))
}

async fn reset_password_in_app(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Body<AppFinishPasswordResetRequest>,
) -> Result<Json<AppLoginResponse>, Failure> {
    outside_of_pages(&app.config, &headers)?;
    let AppFinishPasswordResetRequest {
        proof,
        password,
        mark,
    } = body(request)?;
    let device = this_app(&headers, mark);
    let entered = set_new_password(&app, &proof, &password, &device).await?;
    Ok(welcome_app(&app, entered))
}

/// The code for a new address goes with `PUT /api/account/email`, where the account has to be the right one too.
async fn check_code(
    State(app): State<Arc<App>>,
    request: Body<CodeRequest>,
) -> Result<StatusCode, Failure> {
    let CodeRequest { proof, code } = body(request)?;
    let purposes = [Purpose::Register, Purpose::Reset];
    app.store.try_code(&proof, &purposes, None, &code).await??;
    Ok(StatusCode::NO_CONTENT)
}

/// It counts like the start of this proof.
async fn send_another_mail(
    State(app): State<Arc<App>>,
    origin: Origin,
    headers: HeaderMap,
    request: Body<ProofRequest>,
) -> Result<StatusCode, Failure> {
    let ProofRequest { proof, mark } = body(request)?;
    let found = app.store.proof(&proof).await?;
    let found = found.filter(|found| found.needs_code);
    let found = found.ok_or_else(proof_is_over)?;
    if found.is_proven {
        // From a second tab. The first one has typed the code already.
        return Err(Failure::new(
            ErrorCode::Conflict,
            "the address is proven already",
        ));
    }
    if !app.has_mail() {
        return Err(no_mail_now());
    }
    mail_is_ready(&app).await?;
    let what = match found.purpose {
        Purpose::Register => start_to_register(found.link.as_ref()),
        Purpose::Reset => start_to_reset(&app, &headers, mark, &found.email).await?,
        Purpose::Change => {
            let account = found.account.as_ref().ok_or_else(proof_is_over)?;
            match found.only_own_address {
                true => Start::OwnEmail { account },
                false => Start::NewEmail { account },
            }
        }
    };
    app.limits
        .start(what, &found.email, origin, Instant::now())?;
    let another = app.store.renew_proof(&proof).await?;
    let AnotherMail {
        email,
        letter,
        good_for,
    } = another.ok_or_else(proof_is_over)?;
    if let Some(letter) = letter {
        app.limits.mail_goes_out(what, Instant::now());
        send(&app, &proof, &email, &letter, good_for);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn begin_a_new_address(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    origin: Origin,
    headers: HeaderMap,
    request: Body<NewEmailRequest>,
) -> Result<Started, Failure> {
    let NewEmailRequest {
        email,
        current_password,
        mark,
    } = body(request)?;
    let account = &who.account.id;
    let own = &who.account.email;
    let is_own = app.has_mail() && mail_address(&email, true).as_ref() == Some(own);
    let (email, wanted, what) = match is_own {
        // That changes nothing for anybody else, and the mail goes to where it belongs.
        true => (
            own.clone(),
            Wanted::OwnAddress(account),
            Start::OwnEmail { account },
        ),
        false => {
            let email = required_address_of_ones_own(&app, &email)?;
            let password = current_password
                .ok_or_else(|| Failure::invalid("another address needs the present password"))?;
            let mark = mark_of(&app, &headers, mark);
            check_password(&app, own, &password, mark.as_ref()).await?;
            (email, Wanted::Address(account), Start::NewEmail { account })
        }
    };
    begin(&app, wanted, &email, what, origin).await
}

async fn change_address(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    request: Body<FinishNewEmailRequest>,
) -> Result<Json<Account>, Failure> {
    let FinishNewEmailRequest { proof, code } = body(request)?;
    let account = &who.account.id;
    let found = app.store.proof(&proof).await?.filter(|found| {
        found.purpose == Purpose::Change && found.account.as_ref() == Some(account)
    });
    if found.ok_or_else(proof_is_over)?.needs_code {
        let code = code.ok_or_else(|| Failure::invalid("this needs the code from the mail"))?;
        let purposes = [Purpose::Change];
        app.store
            .try_code(&proof, &purposes, Some(account), &code)
            .await??;
    }
    let changed = app.store.change_address(account, &proof).await??;
    if let Some(before) = &changed.before {
        send_news(&app, before, &Letter::EmailChanged);
    }
    // An invitation may have waited for the new address in a meeting in which they are at this moment.
    app.roles_changed.notify_one();
    Ok(Json(changed.account))
}

fn shown(setting: Registering, app: &App) -> Json<RegisteringSettings> {
    let Registering { who, domains } = setting;
    Json(RegisteringSettings {
        who,
        domains,
        mail: app.has_mail(),
    })
}

async fn settings(
    State(app): State<Arc<App>>,
    _: Administrator,
) -> Result<Json<RegisteringSettings>, Failure> {
    Ok(shown(app.store.registering().await?, &app))
}

/// A domain in the form in which addresses have it. None if nobody could register with an address of it.
fn domain_of_people(typed: &str) -> Option<String> {
    let somebody = address_of_ones_own(&format!("a@{}", typed.trim()), true)?;
    let (_, domain) = somebody.split_once('@')?;
    Some(domain.to_owned())
}

async fn change_settings(
    State(app): State<Arc<App>>,
    _: Administrator,
    request: Body<RegisteringChange>,
) -> Result<Json<RegisteringSettings>, Failure> {
    let RegisteringChange { who, domains } = body(request)?;
    let needs_mail = matches!(who, WhoMayRegister::Domains | WhoMayRegister::Anybody);
    if needs_mail && !app.has_mail() {
        return Err(Failure::invalid(
            "without mail nobody can prove an address, so everybody needs a link",
        ));
    }
    let mut kept: Vec<String> = Vec::new();
    for typed in &domains {
        let domain = domain_of_people(typed);
        let domain =
            domain.ok_or_else(|| Failure::invalid("domains has something that is no domain"))?;
        if !kept.contains(&domain) {
            kept.push(domain);
        }
    }
    if kept.len() > MAX_DOMAINS || (who == WhoMayRegister::Domains && kept.is_empty()) {
        return Err(Failure::invalid(format!(
            "domains needs 1 to {MAX_DOMAINS} of them"
        )));
    }
    let setting = Registering { who, domains: kept };
    app.store.set_registering(&setting).await?;
    Ok(shown(setting, &app))
}

async fn registration_links(
    State(app): State<Arc<App>>,
    _: Administrator,
) -> Result<Json<RegistrationLinkList>, Failure> {
    let links = app.store.registration_links().await?;
    Ok(Json(RegistrationLinkList { links }))
}

async fn make_registration_link(
    State(app): State<Arc<App>>,
    Administrator(who): Administrator,
    request: Body<NewRegistrationLink>,
) -> Result<Json<RegistrationLinkCreated>, Failure> {
    let max_uses = body(request)?.max_uses;
    if !USES.contains(&max_uses) {
        return Err(Failure::invalid("max_uses has to be 1, 10 or 100"));
    }
    let (token, link) = app
        .store
        .make_registration_link(&who.login, &who.account.id, max_uses)
        .await??;
    // The part after # reaches no server and so no log, as with a link that sets a password.
    let url = format!("{}/register#{}", app.config.web_origin, token.0);
    Ok(Json(RegistrationLinkCreated { link, url }))
}

async fn take_registration_link_back(
    State(app): State<Arc<App>>,
    _: Administrator,
    Path(link): Path<String>,
) -> Result<StatusCode, Failure> {
    app.store
        .end_registration_link(&RegistrationLinkId(link))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
