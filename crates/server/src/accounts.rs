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

use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use clowdermeet_protocol::{
    Account, AccountId, AccountList, AppChangePasswordRequest, AppLoginApproval, AppLoginCode,
    AppLoginRequest, AppLoginResponse, AppLoginTokenRequest, AppLoginVerifier,
    AppPasswordLoginRequest, ChangePasswordRequest, CreateAccountRequest, CreateAccountResponse,
    DeviceMark, ErrorCode, LoginId, LoginKind, LoginList, LoginRequest, LoginToken, ManagedAccount,
    Password, PasswordLink, PasswordLinkInfo, PasswordLinkRequest, PasswordLinkToken, PeopleList,
    SetPasswordRequest, UpdateAccountRequest, UpdateOwnAccountRequest, WebAddress,
};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::http::{
    Administrator, Credentials, Failure, InApp, InBrowser, LoggedIn, Path, body, cookie,
    cookie_name, login_in_cookie, login_in_header, outside_of_pages, text,
};
use crate::passwords::{Guesser, Normalised, Place, TooMany, normalise};
use crate::store::{AccountRefusal, Device, Entered, PasswordRefusal, new_token};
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
        .route("/api/accounts", get(accounts).post(create_account))
        .route("/api/accounts/{account_id}", put(update_account))
        .route(
            "/api/accounts/{account_id}/password-link",
            post(make_password_link),
        )
        .route("/api/web-address", get(web_address))
        .route("/api/app-logins", post(approve_app))
        .route("/api/app-logins/token", post(log_in_app))
        .route(
            "/api/app-logins/password",
            post(log_in_app_by_password).put(change_password_in_app),
        )
        .route("/api/people", get(people))
}

impl From<TooMany> for Failure {
    fn from(_: TooMany) -> Self {
        Self::new(ErrorCode::TooManyAttempts, "wait before the next attempt")
    }
}

impl From<AccountRefusal> for Failure {
    fn from(refusal: AccountRefusal) -> Self {
        match refusal {
            AccountRefusal::Unknown => Self::new(ErrorCode::NotFound, "no such account"),
            AccountRefusal::Taken => Self::new(
                ErrorCode::Conflict,
                "another account has this address or a name that looks the same",
            ),
            AccountRefusal::Stopped => Self::new(ErrorCode::Conflict, "the account is stopped"),
        }
    }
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

/// An address in the form in which accounts have it, or None if it is none.
pub fn address(typed: &str) -> Option<String> {
    let address = typed.trim().to_lowercase();
    let (name, host) = address.split_once('@')?;
    let is_fine = !name.is_empty()
        && !host.is_empty()
        && !host.contains('@')
        && address.chars().count() <= MAX_ADDRESS_CHARS
        && !address
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || shows_nothing(c));
    is_fine.then_some(address)
}

fn required_address(typed: &str) -> Result<String, Failure> {
    address(typed).ok_or_else(|| {
        Failure::invalid(format!(
            "email needs one @ with something on both sides, no spaces and at most {MAX_ADDRESS_CHARS} characters"
        ))
    })
}

/// The name of an account. One that is typed for a single meeting proves nothing, and is taken as it is.
fn required_name(typed: &str) -> Result<String, Failure> {
    let name = text(typed, "display_name", MAX_NAME_CHARS)?;
    if name.chars().any(turns_text_around) {
        return Err(Failure::invalid(
            "display_name has a character that changes the direction of the text",
        ));
    }
    if name_key(&name).is_empty() {
        return Err(Failure::invalid("nothing of display_name can be seen"));
    }
    Ok(name)
}

/// What Unicode calls Bidi_Control. With one of these a name can read like another one that has other letters,
/// and so another key.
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

/// The same for all names that look the same, because people pick whom they invite by the name alone. Empty if
/// there is nothing to see.
pub fn name_key(name: &str) -> String {
    // First, because one between two characters keeps them from becoming one.
    let visible = name.chars().filter(|c| !shows_nothing(*c));
    let key = visible.nfkc().collect::<String>().to_lowercase();
    key.split_whitespace().collect::<Vec<_>>().join(" ")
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
fn this_browser(app: &App, headers: &HeaderMap) -> Device {
    Device {
        kind: LoginKind::Browser,
        label: label(headers),
        replaces: login_in_cookie(&app.config, headers),
        browser: cookie(headers, &cookie_name(&app.config, "browser")).map(DeviceMark),
    }
}

/// The same for the desktop app. It has no cookies, so its mark comes in the body.
fn this_app(headers: &HeaderMap, mark: Option<DeviceMark>) -> Device {
    Device {
        kind: LoginKind::App,
        label: APP_LABEL.to_owned(),
        replaces: login_in_header(headers),
        browser: mark,
    }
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
fn welcome(app: &App, entered: Entered) -> impl IntoResponse + use<> {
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
fn welcome_app(app: &App, entered: Entered) -> Json<AppLoginResponse> {
    app.roles_changed.notify_one();
    Json(AppLoginResponse {
        login_token: entered.login,
        account: entered.account,
        mark: entered.browser,
    })
}

/// The account that has this password, and the hash with which it was compared. Every wrong one is counted.
async fn check_password(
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
fn of_device(mark: &DeviceMark, account: &AccountId) -> Guesser {
    Guesser::new(&format!("{} {account}", mark.0))
}

fn of_address(typed: &str) -> Guesser {
    Guesser::new(&typed.trim().to_lowercase())
}

/// A password that somebody wants to have from now on.
fn new_password(password: &Password, email: &str, name: &str) -> Result<Normalised, Failure> {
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
        .await??;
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
    changed.map_err(|refusal| match refusal {
        PasswordRefusal::LoginEnded => Failure::no_login(),
        PasswordRefusal::OutOfDate => login_failed(),
    })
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
    // Wrong ones from before say nothing about the new password.
    app.passwords.forgive(of_address(&entered.account.email));
    app.passwords
        .forgive(of_device(&entered.browser, &entered.account.id));
    Ok(welcome(&app, entered))
}

fn password_link(app: &App, token: &PasswordLinkToken) -> PasswordLink {
    PasswordLink {
        url: password_link_url(&app.config.web_origin, token),
    }
}

/// The part after `#` never reaches a server, so it is in no log, and a chat program that looks at the page
/// first cannot use it up.
pub fn password_link_url(web_origin: &str, token: &PasswordLinkToken) -> String {
    format!("{web_origin}/password#{}", token.0)
}

async fn accounts(
    State(app): State<Arc<App>>,
    _: Administrator,
) -> Result<Json<AccountList>, Failure> {
    let accounts = app.store.accounts().await?;
    Ok(Json(AccountList { accounts }))
}

async fn create_account(
    State(app): State<Arc<App>>,
    _: Administrator,
    request: Result<Json<CreateAccountRequest>, JsonRejection>,
) -> Result<Json<CreateAccountResponse>, Failure> {
    let request = body(request)?;
    let email = required_address(&request.email)?;
    let name = required_name(&request.display_name)?;
    let (account, token) = app.store.create_account(&email, &name).await??;
    Ok(Json(CreateAccountResponse {
        account,
        password_link: password_link(&app, &token),
    }))
}

async fn update_account(
    State(app): State<Arc<App>>,
    Administrator(who): Administrator,
    Path(account): Path<String>,
    request: Result<Json<UpdateAccountRequest>, JsonRejection>,
) -> Result<Json<ManagedAccount>, Failure> {
    let account = AccountId(account);
    let request = body(request)?;
    let email = required_address(&request.email)?;
    let name = required_name(&request.display_name)?;
    if request.disabled && account == who.account.id {
        // Nobody else may be there to resume it.
        return Err(Failure::new(
            ErrorCode::Conflict,
            "nobody can stop their own account",
        ));
    }
    let updated = app
        .store
        .update_account(&account, &email, &name, request.disabled)
        .await??;
    app.roles_changed.notify_one();
    Ok(Json(updated))
}

async fn make_password_link(
    State(app): State<Arc<App>>,
    Administrator(who): Administrator,
    Path(account): Path<String>,
) -> Result<Json<PasswordLink>, Failure> {
    let account = AccountId(account);
    if account == who.account.id {
        // Otherwise an open browser or the stolen login of an app would be enough to set a new password without
        // knowing the present one.
        return Err(Failure::new(
            ErrorCode::Conflict,
            "nobody can make a password link for their own account",
        ));
    }
    let token = app.store.make_password_link(&account).await??;
    // Its logins have ended.
    app.roles_changed.notify_one();
    Ok(Json(password_link(&app, &token)))
}

async fn people(State(app): State<Arc<App>>, who: LoggedIn) -> Result<Json<PeopleList>, Failure> {
    let people = app.store.people(&who.account.id).await?;
    Ok(Json(PeopleList { people }))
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
    fn names_that_look_the_same_have_the_same_key() {
        for (name, other) in [
            ("参加者A", "参加者Ａ"),
            ("参加者A", "参加者a"),
            ("参加者A", "参加\u{200B}者A"),
            ("参加者 A", "  参加者\u{3000} \tA "),
            ("ｶﾞｯｺｳ", "ガッコウ"),
            ("参加者A", "\u{FEFF}参加者A\u{FE0F}\u{202E}"),
            ("参加者A", "参加者A\u{3164}\u{FFA0}\u{2800}\u{34F}\u{E0100}"),
            ("ガッコウ", "カ\u{3099}ッコウ"),
            ("ガッコウ", "カ\u{200B}\u{3099}ッコウ"),
        ] {
            assert_eq!(name_key(name), name_key(other), "{other:?}");
        }
        assert_ne!(name_key("参加者A"), name_key("参加者B"));
        assert_ne!(name_key("参加者A"), name_key("参加者 A"));
        assert_eq!(name_key("\u{200B} \u{AD}\u{3000}"), "");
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
