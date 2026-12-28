//! Accounts and the logins to them: the routes, the two cookies, and how somebody lets the desktop app in.
//!
//! A login is a secret that a browser has in a cookie and the desktop app sends in a header. All rights in all
//! meetings of the account come from it. The other cookie only marks a browser in which somebody has logged in
//! before, see `passwords.rs`. The app has such a mark too, and sends it in the body.
//!
//! Browsers and apps have routes of their own for whatever gives them a login, because one gets it as a cookie that
//! scripts cannot read, and the other in the body.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::{
    Account, AccountId, AccountList, AppChangePasswordRequest, AppLoginApproval, AppLoginCode,
    AppLoginRequest, AppLoginResponse, AppLoginTokenRequest, AppLoginVerifier,
    AppPasswordLoginRequest, ChangePasswordRequest, DeviceMark, ErrorCode, LoginId, LoginKind,
    LoginList, LoginRequest, LoginToken, ManagedAccount, Password, PasswordLinkInfo,
    PasswordLinkRequest, PasswordLinkToken, SetPasswordRequest, UpdateAccountRequest,
    UpdateOwnAccountRequest, WebAddress,
};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use url::Host;

use crate::http::{
    Administrator, Credentials, Failure, InApp, InBrowser, LoggedIn, Path, body, cookie,
    cookie_name, login_in_cookie, login_in_header, outside_of_pages, text,
};
use crate::mail::texts::Letter;
use crate::passwords::{Guesser, Normalised, Place, TooMany, normalise};
use crate::registering::send_news;
use crate::store::{
    AccountRefusal, Device, Entered, ManagingRefusal, MovingRefusal, PasswordRefusal, Store,
    new_token,
};
use crate::{App, Config};

/// Characters of Unicode, after `trim`. The contract tells the clients too.
pub const MAX_NAME_CHARS: usize = 64;
const MAX_ADDRESS_CHARS: usize = 254;

/// As long as a login can last at most. The database decides when it ends, not the cookie.
const LOGIN_COOKIE_AGE: Duration = Duration::from_secs(31 * 24 * 3600);
/// The most that browsers keep.
const BROWSER_COOKIE_AGE: Duration = Duration::from_secs(400 * 24 * 3600);

const APP_LABEL: &str = "clowdermeet アプリ";

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/login", post(log_in))
        .route("/api/logout", post(log_out))
        .route("/api/account", get(own_account).put(rename_oneself))
        .route("/api/account/password", put(change_password))
        .route("/api/account/logins", get(logins).delete(end_other_logins))
        .route("/api/account/logins/{login_id}", delete(end_login))
        .route("/api/password-links/read", post(read_password_link))
        .route("/api/password-links/use", post(use_password_link))
        .route("/api/accounts", get(accounts))
        .route("/api/accounts/{account_id}", put(update_account))
        .route("/api/web-address", get(web_address))
        .route("/api/app-logins", post(approve_app))
        .route("/api/app-logins/token", post(log_in_app))
        .route(
            "/api/app-logins/password",
            post(log_in_app_by_password).put(change_password_in_app),
        )
}

impl From<TooMany> for Failure {
    fn from(_: TooMany) -> Self {
        Self::new(ErrorCode::TooManyAttempts, "wait before the next attempt")
    }
}

impl From<ManagingRefusal> for Failure {
    fn from(refusal: ManagingRefusal) -> Self {
        match refusal {
            ManagingRefusal::NoAdministrator => no_administrator(),
            ManagingRefusal::Unknown => Self::new(ErrorCode::NotFound, "no such account"),
        }
    }
}

/// For whoever was one when the request came in.
pub fn no_administrator() -> Failure {
    Failure::new(ErrorCode::Forbidden, "only for the administrator")
}

fn login_failed() -> Failure {
    Failure::new(
        ErrorCode::LoginFailed,
        "address and password do not belong together",
    )
}

fn link_is_over() -> Failure {
    Failure::new(ErrorCode::NotFound, "this link does not work any more")
}

/// An address in the form in which it is stored, looked up and counted everywhere, or None if it is none. The letters
/// before the @ are in the form in which passwords are hashed, so that those that look the same are the same. The domain
/// is in the ASCII form that DNS uses, without a dot at the end. What cannot be brought into this form stays as it was
/// typed, so that nobody from before is locked out.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim().to_lowercase();
    if !is_address(&typed) {
        return None;
    }
    let (name, host) = typed.split_once('@')?;
    let host = domain(host).unwrap_or_else(|| host.to_owned());
    let address = format!("{}@{host}", in_one_spelling(name));
    Some(match is_address(&address) {
        true => address,
        // Some letters stand for several others, and a space or an @ can be among them.
        false => format!("{name}@{host}"),
    })
}

/// The same address with its domain in the letters in which people write it, for whoever has invited somebody and looks
/// for them on the list. Only if it leads back to the one that is stored.
pub fn readable(stored: &str) -> String {
    let shown = stored.split_once('@').map(|(name, host)| {
        let host = url::quirks::domain_to_unicode(host);
        format!("{name}@{host}")
    });
    shown
        .filter(|shown| address(shown).as_deref() == Some(stored))
        .unwrap_or_else(|| stored.to_owned())
}

fn is_address(text: &str) -> bool {
    text.split_once('@').is_some_and(|(name, host)| {
        !name.is_empty()
            && !host.is_empty()
            && !host.contains('@')
            && text.chars().count() <= MAX_ADDRESS_CHARS
            && !text
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || shows_nothing(c))
    })
}

fn in_one_spelling(name: &str) -> String {
    let name: String = name.nfkc().collect();
    // Some capital letters turn up only now, and what becomes of them can be written in several ways again.
    name.to_lowercase().nfkc().collect()
}

/// None for what is no name in DNS, such as `127.0.0.1` or `example.com:25`.
fn domain(host: &str) -> Option<String> {
    let Ok(Host::Domain(domain)) = Host::parse(host) else {
        return None;
    };
    let domain = domain.strip_suffix('.').unwrap_or(&domain);
    let is_fine = !domain.is_empty() && !domain.ends_with('.');
    is_fine.then(|| domain.to_owned())
}

/// The same for an address that this server writes to or puts down for later. None also for those that no mail could ever
/// reach. If this server sends mail, letters outside ASCII before the @ are among them.
pub fn mail_address(typed: &str, has_mail: bool) -> Option<String> {
    let address = address(typed)?;
    let (name, host) = address.split_once('@')?;
    let can_be_reached = domain(host).is_some_and(|domain| domain == host)
        && address.parse::<lettre::Address>().is_ok()
        && address.chars().count() <= MAX_ADDRESS_CHARS
        && (name.is_ascii() || !has_mail)
        // Whatever reads the domain takes `%41` for an A, as in the address of a page. Nobody writes one like that.
        && !typed.rsplit('@').next().is_some_and(|host| host.contains('%'));
    can_be_reached.then_some(address)
}

/// The same for one that people choose themselves, when they register or change theirs. None also for a domain without a
/// dot: it is a slip, or a mailbox of the machine on which the mail server runs, and strangers must not have this server
/// write there. Whoever runs the server can still give one to an account, with a command.
pub fn address_of_ones_own(typed: &str, has_mail: bool) -> Option<String> {
    mail_address(typed, has_mail).filter(|address| {
        let domain = address.split_once('@').map(|(_, domain)| domain);
        domain.is_some_and(|domain| domain.contains('.'))
    })
}

fn no_mail_address() -> Failure {
    Failure::invalid("email is no address that a mail could reach")
}

pub fn required_mail_address(app: &App, typed: &str) -> Result<String, Failure> {
    mail_address(typed, app.has_mail()).ok_or_else(no_mail_address)
}

pub fn required_address_of_ones_own(app: &App, typed: &str) -> Result<String, Failure> {
    address_of_ones_own(typed, app.has_mail()).ok_or_else(no_mail_address)
}

/// The name of an account. One that is typed for a single meeting proves nothing, and is taken as it is.
pub fn required_name(typed: &str) -> Result<String, Failure> {
    let name = text(typed, "display_name", MAX_NAME_CHARS)?;
    if name.chars().any(turns_text_around) {
        return Err(Failure::invalid(
            "display_name has a character that changes the direction of the text",
        ));
    }
    if name.chars().all(|c| c.is_whitespace() || shows_nothing(c)) {
        return Err(Failure::invalid("nothing of display_name can be seen"));
    }
    Ok(name)
}

/// What Unicode calls Bidi_Control. With one of these a name can read like another one that has other letters.
fn turns_text_around(c: char) -> bool {
    matches!(
        c,
        '\u{61C}' | '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// What Unicode calls default ignorable, and the braille letter without a dot.
fn shows_nothing(c: char) -> bool {
    matches!(
        c,
        '\u{AD}'
            | '\u{34F}'
            | '\u{61C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// Our own words for a browser and its system, so that nothing a stranger sends gets into somebody's list.
fn label(headers: &HeaderMap) -> String {
    let sent = headers.get(header::USER_AGENT);
    let sent = sent.and_then(|sent| sent.to_str().ok()).unwrap_or_default();
    let find = |words: &[(&str, &'static str)]| {
        let found = words.iter().find(|(sign, _)| sent.contains(sign));
        found.map(|(_, word)| *word)
    };
    // Most browsers also claim to be those further down.
    let browser = find(&[
        ("Edg", "Edge"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("CriOS/", "Chrome"),
        ("Safari/", "Safari"),
    ]);
    let system = find(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("Linux", "Linux"),
    ]);
    let browser = browser.unwrap_or("ブラウザ");
    match system {
        Some(system) => format!("{browser} / {system}"),
        None => browser.to_owned(),
    }
}

/// The browser that has sent this. A new login takes the place of the one that it has.
pub fn this_browser(app: &App, headers: &HeaderMap) -> Device {
    Device {
        kind: LoginKind::Browser,
        label: label(headers),
        replaces: login_in_cookie(&app.config, headers),
        browser: cookie(headers, &cookie_name(&app.config, "browser")).map(DeviceMark),
    }
}

/// The same for the desktop app. It has no cookies, so its mark comes in the body.
pub fn this_app(headers: &HeaderMap, mark: Option<DeviceMark>) -> Device {
    Device {
        kind: LoginKind::App,
        label: APP_LABEL.to_owned(),
        replaces: login_in_header(headers),
        browser: mark,
    }
}

/// The mark of whoever asks, for a route that both take. A browser has it in its cookie.
pub fn mark_of(app: &App, headers: &HeaderMap, in_body: Option<DeviceMark>) -> Option<DeviceMark> {
    in_body.or_else(|| this_browser(app, headers).browser)
}

fn set_cookie(config: &Config, name: &str, value: &str, age: Duration) -> HeaderValue {
    let cookie = format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        cookie_name(config, name),
        age.as_secs(),
        if config.has_https() { "; Secure" } else { "" },
    );
    HeaderValue::from_str(&cookie).expect("tokens are plain letters and digits")
}

/// The answer to everybody who has just logged in in a browser.
pub fn welcome(app: &App, entered: Entered) -> impl IntoResponse + use<> {
    // Calls that run under the login which this one replaces get a new role.
    app.roles_changed.notify_one();
    let cookies = [
        ("login", &entered.login.0, LOGIN_COOKIE_AGE),
        ("browser", &entered.browser.0, BROWSER_COOKIE_AGE),
    ];
    let cookies = cookies.map(|(name, value, age)| {
        let cookie = set_cookie(&app.config, name, value, age);
        (header::SET_COOKIE, cookie)
    });
    (AppendHeaders(cookies), Json(entered.account))
}

/// The same for the desktop app, which gets everything in the body.
pub fn welcome_app(app: &App, entered: Entered) -> Json<AppLoginResponse> {
    app.roles_changed.notify_one();
    Json(AppLoginResponse {
        login_token: entered.login,
        account: entered.account,
        mark: entered.browser,
    })
}

/// The account that has this password, and the hash with which it was compared. Every wrong one is counted.
pub async fn check_password(
    app: &App,
    email: &str,
    password: &Password,
    mark: Option<&DeviceMark>,
) -> Result<(AccountId, String), Failure> {
    let password = normalise(password).ok_or_else(login_failed)?;
    let found = match address(email) {
        Some(email) => app.store.password_check(&email, mark).await?,
        None => None,
    };
    let known = found.as_ref().filter(|found| found.is_known_device);
    let (place, guesser) = match (known, mark) {
        (Some(found), Some(mark)) => (Place::Known, of_device(mark, &found.account)),
        _ => (Place::Stranger, of_address(email)),
    };
    let hash = found.as_ref().and_then(|found| found.password_hash.clone());
    // Also without a hash, so that this takes as long.
    let is_right = app
        .passwords
        .check(place, guesser, password, hash.clone())
        .await?;
    match (is_right, found, hash) {
        (true, Some(found), Some(hash)) => Ok((found.account, hash)),
        _ => Err(login_failed()),
    }
}

/// Of the account too: whoever gets into one account must not clear the count for another one that way.
pub fn of_device(mark: &DeviceMark, account: &AccountId) -> Guesser {
    Guesser::new(&format!("{} {account}", mark.0))
}

/// All spellings of an address count together, or each of them would be a way around the wait.
pub fn of_address(typed: &str) -> Guesser {
    Guesser::new(&address(typed).unwrap_or_else(|| typed.trim().to_lowercase()))
}

/// A password that somebody wants to have from now on.
pub fn new_password(password: &Password, email: &str, name: &str) -> Result<Normalised, Failure> {
    let password = normalise(password)
        .ok_or_else(|| Failure::invalid("a password needs 15 to 128 characters"))?;
    if password.is_too_easy(email, name) {
        return Err(Failure::new(
            ErrorCode::WeakPassword,
            "this password is too easy to guess",
        ));
    }
    Ok(password)
}

/// Logs the device in for whoever knows the password.
async fn enter_with_password(
    app: &App,
    email: &str,
    password: &Password,
    device: &Device,
) -> Result<Entered, Failure> {
    let (account, verified) = check_password(app, email, password, device.browser.as_ref()).await?;
    let ttl = app.config.login_ttl;
    let entered = app.store.log_in(&account, &verified, device, ttl).await?;
    entered.ok_or_else(login_failed)
}

async fn log_in(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Result<Json<LoginRequest>, JsonRejection>,
) -> Result<impl IntoResponse, Failure> {
    let LoginRequest { email, password } = body(request)?;
    let device = this_browser(&app, &headers);
    let entered = enter_with_password(&app, &email, &password, &device).await?;
    Ok(welcome(&app, entered))
}

async fn log_in_app_by_password(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Result<Json<AppPasswordLoginRequest>, JsonRejection>,
) -> Result<Json<AppLoginResponse>, Failure> {
    outside_of_pages(&app.config, &headers)?;
    let AppPasswordLoginRequest {
        email,
        password,
        mark,
    } = body(request)?;
    let device = this_app(&headers, mark);
    let entered = enter_with_password(&app, &email, &password, &device).await?;
    Ok(welcome_app(&app, entered))
}

async fn log_out(
    State(app): State<Arc<App>>,
    who: Credentials,
) -> Result<impl IntoResponse, Failure> {
    if let Some(login) = &who.login {
        app.store.log_out(login).await?;
        app.roles_changed.notify_one();
    }
    let gone = set_cookie(&app.config, "login", "", Duration::ZERO);
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, gone)]))
}

async fn own_account(who: LoggedIn) -> Json<Account> {
    Json(who.account)
}

async fn rename_oneself(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    request: Result<Json<UpdateOwnAccountRequest>, JsonRejection>,
) -> Result<Json<Account>, Failure> {
    let display_name = required_name(&body(request)?.display_name)?;
    app.store
        .set_own_name(&who.account.id, &display_name)
        .await?;
    Ok(Json(Account {
        display_name,
        ..who.account
    }))
}

/// Asks for the present password too. Otherwise an open browser or the stolen login of an app would be enough to take
/// the account.
async fn replace_password(
    app: &App,
    who: &LoggedIn,
    current: &Password,
    new: &Password,
    device: &Device,
) -> Result<Entered, Failure> {
    let (email, name) = (&who.account.email, &who.account.display_name);
    let (_, verified) = check_password(app, email, current, device.browser.as_ref()).await?;
    let new = new_password(new, email, name)?;
    let hash = app
        .passwords
        .hash(Place::Known, of_address(email), new)
        .await?;
    let ttl = app.config.login_ttl;
    let changed = app
        .store
        .change_password(&who.login, &verified, &hash, device, ttl)
        .await?;
    let entered = changed.map_err(|refusal| match refusal {
        PasswordRefusal::LoginEnded => Failure::no_login(),
        PasswordRefusal::OutOfDate => login_failed(),
    })?;
    tell_of_new_password(app, &entered.account);
    Ok(entered)
}

async fn change_password(
    State(app): State<Arc<App>>,
    InBrowser(who): InBrowser,
    headers: HeaderMap,
    request: Result<Json<ChangePasswordRequest>, JsonRejection>,
) -> Result<impl IntoResponse, Failure> {
    let ChangePasswordRequest { current, new } = body(request)?;
    let device = this_browser(&app, &headers);
    let entered = replace_password(&app, &who, &current, &new, &device).await?;
    Ok(welcome(&app, entered))
}

async fn change_password_in_app(
    State(app): State<Arc<App>>,
    InApp(who): InApp,
    headers: HeaderMap,
    request: Result<Json<AppChangePasswordRequest>, JsonRejection>,
) -> Result<Json<AppLoginResponse>, Failure> {
    let AppChangePasswordRequest { current, new, mark } = body(request)?;
    let device = this_app(&headers, mark);
    let entered = replace_password(&app, &who, &current, &new, &device).await?;
    Ok(welcome_app(&app, entered))
}

async fn logins(State(app): State<Arc<App>>, who: LoggedIn) -> Result<Json<LoginList>, Failure> {
    let logins = app.store.logins(&who.account.id, &who.login).await?;
    Ok(Json(LoginList { logins }))
}

async fn end_login(
    State(app): State<Arc<App>>,
    who: LoggedIn,
    Path(login): Path<String>,
) -> Result<StatusCode, Failure> {
    if !app
        .store
        .end_login(&who.account.id, &LoginId(login))
        .await?
    {
        return Err(Failure::new(ErrorCode::NotFound, "no such login"));
    }
    app.roles_changed.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

async fn end_other_logins(
    State(app): State<Arc<App>>,
    who: LoggedIn,
) -> Result<StatusCode, Failure> {
    app.store
        .end_other_logins(&who.account.id, &who.login)
        .await?;
    app.roles_changed.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

async fn read_password_link(
    State(app): State<Arc<App>>,
    request: Result<Json<PasswordLinkRequest>, JsonRejection>,
) -> Result<Json<PasswordLinkInfo>, Failure> {
    let link = app.store.password_link(&body(request)?.token).await?;
    Ok(Json(link.ok_or_else(link_is_over)?))
}

async fn use_password_link(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Result<Json<SetPasswordRequest>, JsonRejection>,
) -> Result<impl IntoResponse, Failure> {
    let SetPasswordRequest { token, password } = body(request)?;
    // A password that is refused does not use the link up.
    let link = app.store.password_link(&token).await?;
    let link = link.ok_or_else(link_is_over)?;
    let password = new_password(&password, &link.email, &link.display_name)?;
    let hash = app
        .passwords
        .hash(Place::Known, of_address(&link.email), password)
        .await?;
    let device = this_browser(&app, &headers);
    let ttl = app.config.login_ttl;
    let entered = app
        .store
        .use_password_link(&token, &hash, &device, ttl)
        .await?;
    let entered = entered.ok_or_else(link_is_over)?;
    has_another_password(&app, &entered);
    Ok(welcome(&app, entered))
}

/// After somebody has set a password without the one before.
pub fn has_another_password(app: &App, entered: &Entered) {
    let Account { id, email, .. } = &entered.account;
    // Wrong ones from before say nothing about the new password.
    app.passwords.forgive(of_address(email));
    app.passwords.forgive(of_device(&entered.browser, id));
    tell_of_new_password(app, &entered.account);
}

/// Not every time if it happens again and again.
fn tell_of_new_password(app: &App, account: &Account) {
    if app.limits.tell_of_new_password(&account.id, Instant::now()) {
        send_news(app, &account.email, &Letter::PasswordChanged);
    }
}

/// The command `admin-link`: the page on which the administrator with this address sets a password. Makes the account
/// if there is none, and shuts everybody out of it who is in.
pub async fn admin_link(
    store: &Store,
    web_origin: &str,
    typed: &str,
    has_mail: bool,
) -> anyhow::Result<String> {
    let email = known_address(typed)?;
    if store.account_with(&email).await?.is_none() {
        // What an account has already is good enough, but a new one gets an address that a mail can reach.
        mail_address(typed, has_mail).context("no mail could reach this address")?;
    }
    let name = email.split('@').next().unwrap_or_default();
    let name: String = name.chars().take(MAX_NAME_CHARS).collect();
    let token = store.admin_link(&email, &name).await?;
    Ok(password_link_url(web_origin, &token))
}

/// The command `password-link`: the page on which the person with this address sets a new password. Shuts everybody
/// out of the account who is in, and makes nobody an administrator.
pub async fn password_link(store: &Store, web_origin: &str, typed: &str) -> anyhow::Result<String> {
    let email = known_address(typed)?;
    let Some(account) = store.account_with(&email).await? else {
        let moved = store.moved_from(&email).await?;
        if moved.is_empty() {
            bail!("no account has this address, and nothing was changed");
        }
        // Somebody else may have changed it, so whoever runs the server decides whose it is.
        bail!(
            "no account has this address any more, and nothing was changed. Within the last 30 days it was given up by \
             the account that has this address now: {}. If the person did not change it, give the old one back with \
             set-address PRESENT NEW, and otherwise use the new one here",
            moved.join(", ")
        );
    };
    let token = match store.make_password_link(&account).await? {
        Ok(token) => token,
        Err(AccountRefusal::Unknown) => bail!("the account is gone"),
        Err(AccountRefusal::Stopped) => {
            bail!(
                "this account is stopped, and nothing was changed. Start it again on the page /accounts first"
            )
        }
    };
    Ok(password_link_url(web_origin, &token))
}

/// The command `set-address`: gives an account another address and shuts everybody out of it who is in. Gives back what
/// the person does next.
pub async fn set_address(
    store: &Store,
    present: &str,
    new: &str,
    has_mail: bool,
) -> anyhow::Result<String> {
    let present = known_address(present)?;
    let new = mail_address(new, has_mail).context("no mail could reach the new address")?;
    ensure!(
        present != new,
        "both are the same address, and nothing was changed"
    );
    let moved = match store.set_address(&present, &new).await? {
        Ok(moved) => moved,
        Err(MovingRefusal::Unknown) => {
            bail!("no account has this address, and nothing was changed")
        }
        Err(MovingRefusal::Taken) => {
            bail!("another account has the new address, and nothing was changed")
        }
    };
    let start = match moved.is_stopped {
        true => "The account is stopped, so start it again on the page /accounts first. Then ",
        false => "",
    };
    let next = match moved.is_proven && has_mail {
        true => {
            "the person sets a new password with パスワードを忘れた方はこちら on the login page, because this account had proven \
             the address before"
        }
        false => {
            "make a link with password-link and this address, with which the person sets a new password"
        }
    };
    Ok(format!(
        "The account has the address {new} now, and nobody is logged in to it any more. Next: {start}{next}."
    ))
}

fn known_address(typed: &str) -> anyhow::Result<String> {
    address(typed).context("this is no mail address")
}

/// The part after `#` never reaches a server, so it is in no log, and a chat program that looks at the page
/// first cannot use it up.
fn password_link_url(web_origin: &str, token: &PasswordLinkToken) -> String {
    format!("{web_origin}/password#{}", token.0)
}

async fn accounts(
    State(app): State<Arc<App>>,
    _: Administrator,
) -> Result<Json<AccountList>, Failure> {
    let accounts = app.store.accounts().await?;
    Ok(Json(AccountList { accounts }))
}

async fn update_account(
    State(app): State<Arc<App>>,
    Administrator(who): Administrator,
    Path(account): Path<String>,
    headers: HeaderMap,
    request: Result<Json<UpdateAccountRequest>, JsonRejection>,
) -> Result<Json<ManagedAccount>, Failure> {
    let account = AccountId(account);
    let UpdateAccountRequest {
        disabled,
        is_admin,
        current_password,
        mark,
    } = body(request)?;
    if account == who.account.id && (disabled == Some(true) || is_admin == Some(false)) {
        // Nobody else may be there to take it back. So there is always an administrator.
        return Err(Failure::new(
            ErrorCode::Conflict,
            "nobody can stop their own account or give their own role away",
        ));
    }
    if is_admin == Some(true) {
        // Whoever has only stolen a login could make an account of their own an administrator, and that would outlast
        // the login.
        let password = current_password
            .ok_or_else(|| Failure::invalid("this needs the present password of whoever asks"))?;
        let mark = mark_of(&app, &headers, mark);
        check_password(&app, &who.account.email, &password, mark.as_ref()).await?;
    }
    let updated = app
        .store
        .update_account(&who.login, &account, disabled, is_admin)
        .await??;
    app.roles_changed.notify_one();
    Ok(Json(updated))
}

async fn web_address(State(app): State<Arc<App>>) -> Json<WebAddress> {
    Json(WebAddress {
        origin: app.config.web_origin.clone(),
    })
}

const CODE_TTL: Duration = Duration::from_secs(60);

/// Desktop apps that somebody has let in in their browser and that have not fetched their login yet. A restart of
/// the server forgets them, which costs one more press.
#[derive(Default)]
pub struct AppCodes(Mutex<HashMap<String, Approval>>);

struct Approval {
    challenge: String,
    /// Of the browser. The app gets nothing if this has ended meanwhile.
    login: LoginToken,
    given: Instant,
}

impl AppCodes {
    fn give(&self, challenge: String, login: LoginToken, now: Instant) -> AppLoginCode {
        let code = new_token();
        let approval = Approval {
            challenge,
            login,
            given: now,
        };
        let mut codes = self.codes();
        codes.retain(|_, approval| now.duration_since(approval.given) < CODE_TTL);
        codes.insert(code.clone(), approval);
        AppLoginCode(code)
    }

    /// Uses the code up, also if the verifier is wrong.
    fn take(
        &self,
        code: &AppLoginCode,
        verifier: &AppLoginVerifier,
        now: Instant,
    ) -> Option<LoginToken> {
        let approval = self.codes().remove(&code.0)?;
        let is_fresh = now.duration_since(approval.given) < CODE_TTL;
        (is_fresh && challenge_of(verifier) == approval.challenge).then_some(approval.login)
    }

    fn codes(&self) -> std::sync::MutexGuard<'_, HashMap<String, Approval>> {
        self.0
            .lock()
            .expect("nothing panics while holding the codes")
    }
}

fn challenge_of(verifier: &AppLoginVerifier) -> String {
    let hash = Sha256::digest(&verifier.0);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn approve_app(
    State(app): State<Arc<App>>,
    InBrowser(who): InBrowser,
    request: Result<Json<AppLoginRequest>, JsonRejection>,
) -> Result<Json<AppLoginApproval>, Failure> {
    let challenge = body(request)?.challenge;
    let is_hex = |c: u8| matches!(c, b'0'..=b'9' | b'a'..=b'f');
    if challenge.len() != 64 || !challenge.bytes().all(is_hex) {
        return Err(Failure::invalid("challenge needs 64 hex digits"));
    }
    let code = app.app_codes.give(challenge, who.login, Instant::now());
    Ok(Json(AppLoginApproval { code }))
}

async fn log_in_app(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    request: Result<Json<AppLoginTokenRequest>, JsonRejection>,
) -> Result<Json<AppLoginResponse>, Failure> {
    let AppLoginTokenRequest {
        code,
        verifier,
        mark,
    } = body(request)?;
    let refused = || Failure::new(ErrorCode::NotFound, "this code does not work");
    let approved_by = app.app_codes.take(&code, &verifier, Instant::now());
    let approved_by = approved_by.ok_or_else(refused)?;
    let device = this_app(&headers, mark);
    let ttl = app.config.login_ttl;
    let entered = app.store.log_in_app(&approved_by, &device, ttl).await?;
    Ok(welcome_app(&app, entered.ok_or_else(refused)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_one_at_sign_and_nothing_that_cannot_be_seen() {
        assert_eq!(
            address(" Sanka.A@Example.COM\n").as_deref(),
            Some("sanka.a@example.com")
        );
        for typed in [
            "",
            "@",
            "a@",
            "@example.com",
            "a@b@example.com",
            "a b@example.com",
            "a@exam\u{200B}ple.com",
            "a\0@example.com",
            &format!("{}@example.com", "a".repeat(243)),
        ] {
            assert_eq!(address(typed), None, "{typed:?}");
        }
        assert!(address(&format!("{}@example.com", "a".repeat(242))).is_some());
    }

    #[test]
    fn spellings_of_a_domain_are_one_address() {
        for (typed, expected) in [
            ("a@例え.test", "a@xn--r8jz45g.test"),
            ("a@xn--r8jz45g.test", "a@xn--r8jz45g.test"),
            ("a@例え。test", "a@xn--r8jz45g.test"),
            (" A@Example.COM. ", "a@example.com"),
            ("a@example.com。", "a@example.com"),
            ("a@ｅxample.com", "a@example.com"),
            ("a@localhost", "a@localhost"),
            ("さとう@example.com", "さとう@example.com"),
            // Before the @ too: composed and not, in full and in half width.
            ("\u{304C}@example.com", "\u{304C}@example.com"),
            ("\u{304B}\u{3099}@example.com", "\u{304C}@example.com"),
            ("ｶﾞ@example.com", "ガ@example.com"),
            ("Ｓａｎｋａ．Ａ＋１@example.com", "sanka.a+1@example.com"),
            // The capital letters in it are none before.
            ("\u{2121}@example.com", "tel@example.com"),
            ("\u{1F139}\u{30C}@example.com", "\u{1F0}@example.com"),
            // It would have a second @ or a space, so it stays as it is.
            ("a＠b@example.com", "a＠b@example.com"),
            ("a\u{A8}@example.com", "a\u{A8}@example.com"),
            // Not a domain, so they stay as they are.
            ("a@EXAMPLE.com..", "a@example.com.."),
            ("a@.", "a@."),
            ("a@1", "a@1"),
            ("a@127.0.0.1", "a@127.0.0.1"),
            ("a@127.0.0.1.", "a@127.0.0.1."),
            ("a@[::1]", "a@[::1]"),
            ("a@example.com:25", "a@example.com:25"),
            ("a@example.com/x", "a@example.com/x"),
        ] {
            assert_eq!(address(typed).as_deref(), Some(expected), "{typed:?}");
            // Otherwise the server would change it again at each start.
            assert_eq!(address(expected).as_deref(), Some(expected), "{typed:?}");
        }
    }

    #[test]
    fn an_address_is_shown_as_people_write_it() {
        for (stored, shown) in [
            ("a@xn--r8jz45g.test", "a@例え.test"),
            ("さとう@xn--r8jz45g.test", "さとう@例え.test"),
            ("a@example.com", "a@example.com"),
            ("a@localhost", "a@localhost"),
            ("a@127.0.0.1", "a@127.0.0.1"),
            ("a@[::1]", "a@[::1]"),
            ("a@.", "a@."),
            ("a@xn--a.test", "a@xn--a.test"),
            ("no address", "no address"),
        ] {
            assert_eq!(readable(stored), shown);
        }
    }

    #[test]
    fn a_new_address_can_be_reached_by_a_mail() {
        for typed in [
            "a@例え.test",
            "A+1@Example.com.",
            "Ｓａｎｋａ@example.com",
            "a%41@example.com",
            "a.b@example.com",
        ] {
            for has_mail in [true, false] {
                let expected = address(typed);
                assert_eq!(mail_address(typed, has_mail), expected, "{typed:?}");
                assert_eq!(address_of_ones_own(typed, has_mail), expected, "{typed:?}");
            }
        }
        // These are only a name to log in with, on a server that sends nothing.
        for typed in ["さとう@example.com", "a＠b@example.com"] {
            assert_eq!(mail_address(typed, true), None, "{typed:?}");
            assert!(mail_address(typed, false).is_some(), "{typed:?}");
        }
        // A mail can reach them, but nobody can choose them.
        for typed in ["a@localhost", "root@mailhost.", "a@examplecom", "a@例え"] {
            for has_mail in [true, false] {
                assert_eq!(mail_address(typed, has_mail), address(typed), "{typed:?}");
                assert_eq!(address_of_ones_own(typed, has_mail), None, "{typed:?}");
            }
        }
        let long = format!("a@{}.test", "例え".repeat(100));
        for typed in [
            "a",
            "a@",
            "a@1",
            "a@127.0.0.1",
            "a@[127.0.0.1]",
            "a@.",
            "a@example.com..",
            "a@example.com:25",
            "a@example.com/x",
            "a@example..com",
            "a@-example.com",
            "a@ex%41mple.com",
            "a@example%2Ecom",
            "a..b@example.com",
            ".a@example.com",
            "a,b@example.com",
            "a<b@example.com",
            &long,
        ] {
            for has_mail in [true, false] {
                assert_eq!(mail_address(typed, has_mail), None, "{typed:?}");
                assert_eq!(address_of_ones_own(typed, has_mail), None, "{typed:?}");
            }
        }
    }

    #[test]
    fn a_name_can_be_seen_and_reads_the_way_it_is_written() {
        for name in ["参加者A", "  参加者 A ", "שלום", "👩\u{200D}👧 ❤\u{FE0F}"] {
            assert_eq!(required_name(name).ok().as_deref(), Some(name.trim()));
        }
        let long = "あ".repeat(65);
        for name in [
            "",
            " \u{3000}",
            "\u{200B} \u{AD}\u{3000}",
            "\u{3164}\u{2800}",
            "\u{FFA0}",
            "a\nb",
            "\u{202E}B者加参",
            "参加\u{2067}者B",
            &long,
        ] {
            assert!(required_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_browser_is_called_by_words_of_ours() {
        let label = |sent: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::USER_AGENT, HeaderValue::from_str(sent).unwrap());
            super::label(&headers)
        };
        let mac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)";
        let webkit = "AppleWebKit/537.36 (KHTML, like Gecko)";
        for (sent, expected) in [
            (format!("{mac} {webkit} Chrome/140.0.0.0 Safari/537.36"), "Chrome / macOS"),
            (format!("{mac} AppleWebKit/605.1.15 Version/26.0 Safari/605.1.15"), "Safari / macOS"),
            (
                format!("Mozilla/5.0 (Windows NT 10.0) {webkit} Chrome/140.0 Safari/537.36 Edg/140.0"),
                "Edge / Windows",
            ),
            ("Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0".into(), "Firefox / Linux"),
            (
                format!("Mozilla/5.0 (Linux; Android 16) {webkit} Chrome/140.0 Mobile Safari/537.36"),
                "Chrome / Android",
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) CriOS/140.0 Mobile Safari/604.1".into(),
                "Chrome / iPhone",
            ),
            ("Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) Version/18.0 Safari/604.1".into(), "Safari / iPad"),
            ("<b>someone</b>".into(), "ブラウザ"),
            (String::new(), "ブラウザ"),
        ] {
            assert_eq!(label(&sent), expected, "{sent}");
        }
        assert_eq!(super::label(&HeaderMap::new()), "ブラウザ");
    }

    #[test]
    fn a_code_works_once_for_a_minute_and_with_its_verifier() {
        let codes = AppCodes::default();
        let verifier = AppLoginVerifier("ab".repeat(32));
        let login = LoginToken("cd".repeat(32));
        let now = Instant::now();
        let give = || codes.give(challenge_of(&verifier), login.clone(), now);

        let code = give();
        assert_eq!(codes.take(&code, &verifier, now), Some(login.clone()));
        assert_eq!(codes.take(&code, &verifier, now), None);

        let code = give();
        let wrong = AppLoginVerifier("00".repeat(32));
        assert_eq!(codes.take(&code, &wrong, now), None);
        assert_eq!(codes.take(&code, &verifier, now), None, "it is used up");

        let code = give();
        let last = now + CODE_TTL - Duration::from_millis(1);
        assert_eq!(codes.take(&code, &verifier, last), Some(login.clone()));
        let code = give();
        assert_eq!(codes.take(&code, &verifier, now + CODE_TTL), None);

        // What nobody has fetched does not stay.
        let (_, _) = (give(), give());
        codes.give(challenge_of(&verifier), login.clone(), now + CODE_TTL);
        assert_eq!(codes.codes().len(), 1);
        assert_eq!(
            challenge_of(&AppLoginVerifier("abc".into())),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
