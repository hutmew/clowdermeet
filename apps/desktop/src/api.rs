//! The HTTP calls to our own server.

use std::net::IpAddr;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use clowdermeet_protocol::{
    Account, AccountId, ApiError, AppLoginCode, AppLoginResponse, AppLoginTokenRequest,
    AppLoginVerifier, CreateRoomRequest, EntryAnswer, EntryDecision, EntryRequest,
    EntryRequestCreated, EntryRequestForm, EntryRequestList, EntryRequestProof, ErrorCode,
    GuestEntry, GuestEntrySetting, InviteInfo, InviteToken, InvitedSetting, JoinRequest,
    JoinResponse, LOGIN_HEADER, LoginToken, Meeting, MeetingList, PeopleList, Person,
    RecordingAccess, RecordingAccessSetting, RecordingMode, RecordingState, RemovalRequest,
    RequestToken, RoomId, SessionToken, StartRecordingRequest, UnixMillis, WebAddress,
};
use reqwest::header::{DATE, HeaderMap, HeaderValue};
use reqwest::{Method, RequestBuilder, Response, Url, redirect};
use serde_json::from_slice;

use crate::call::CallError;

/// The server holds its answer to a stop while the files are written, for up to two minutes.
const RECORDING_PATIENCE: Duration = Duration::from_secs(150);

/// Why something the person asked for did not happen. The text is shown to them.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    #[error("{}", refusal(*.0))]
    Refused(ErrorCode),
    #[error("サーバーに接続できません。サーバーが起動しているか確認して、もう一度お試しください。")]
    Unreachable,
    #[error("サーバーの応答を読み取れません。")]
    UnreadableAnswer,
    #[error(
        "このサーバーとの通信は暗号化されていないため、ログインできません。ゲストとして参加できます。"
    )]
    NotEncrypted,
    #[error("時間切れです。もう一度「ログイン」を押してください。")]
    LoginTooLate,
    #[error("録画中です。参加すると、あなたの音声も記録されます。")]
    Recorded,
    #[error(transparent)]
    NoCall(#[from] CallError),
}

fn refusal(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::InvalidRequest => "入力内容を確認してください。",
        ErrorCode::WeakPassword => {
            "このパスワードは推測されやすいため使えません。ほかでは使っていない、長いものにしてください。"
        }
        ErrorCode::Unauthorized => {
            "このミーティングへの参加は終わっています。参加してから24時間が過ぎたか、招待リンクが新しくなったか、ホストか共同ホストが退出させたためです。もう一度参加したいときは、招待してくれた人に確認してください。"
        }
        ErrorCode::LoginRequired => "ログインしてください。",
        ErrorCode::LoginFailed => "メールアドレスかパスワードが違います。",
        ErrorCode::MustAsk => "参加にはホストの許可が必要です。",
        ErrorCode::EntryClosed => "招待された人だけが参加できます。",
        ErrorCode::Forbidden => "この操作は許可されていません。",
        ErrorCode::NotFound => "見つかりません。リンクが正しいか確認してください。",
        ErrorCode::Conflict => "今はこの操作ができません。少し待ってからもう一度お試しください。",
        ErrorCode::WaitingFull => {
            "参加のリクエストが多いため、今は受け付けられません。少し待ってから、もう一度お試しください。"
        }
        ErrorCode::TooManyAttempts => {
            "ログインの試行が続いたため、今は受け付けていません。1分ほど待ってからお試しください。続くときは管理者に連絡してください。"
        }
        ErrorCode::Internal => "サーバーでエラーが起きました。もう一度お試しください。",
        ErrorCode::Unavailable => {
            "通話または録画の仕組みが応答していません。少し待ってからもう一度お試しください。"
        }
    }
}

/// The clock that the start times of recordings are on. This Mac's may not match it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerClock {
    pub ahead_ms: i64,
}

impl ServerClock {
    /// `headers` are those of an answer that has just arrived.
    fn read(headers: &HeaderMap) -> Option<Self> {
        let sent_at = httpdate::parse_http_date(headers.get(DATE)?.to_str().ok()?).ok()?;
        let ms = |time| UnixMillis::from(time).0 as i64;
        // The header is cut to whole seconds, so the middle of that second is the best guess.
        let ahead_ms = ms(sent_at) + 500 - ms(SystemTime::now());
        Some(Self { ahead_ms })
    }

    pub fn now(self) -> UnixMillis {
        let here = UnixMillis::from(SystemTime::now()).0;
        UnixMillis(here.saturating_add_signed(self.ahead_ms))
    }
}

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    server: Url,
    /// Goes along with every request. The clones share it, so logging in and out counts for all of them.
    login: Arc<RwLock<Option<HeaderValue>>>,
}

impl Api {
    pub fn new(server: Url) -> reqwest::Result<Self> {
        let mut http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            // When a redirect leads to another host, reqwest takes `Authorization` off, but not our own header.
            .redirect(redirect::Policy::none());
        if is_this_computer(&server) {
            // Nothing of it may leave this computer, not even to a proxy from the environment.
            http = http.no_proxy();
        }
        Ok(Self {
            http: http.build()?,
            server,
            login: Arc::default(),
        })
    }

    /// Whether nobody between us and the server could read a login.
    pub fn keeps_secrets(&self) -> bool {
        self.server.scheme() == "https" || is_this_computer(&self.server)
    }

    /// From now on the login goes along with every request. Returns the one before.
    pub fn log_in(&self, login: &LoginToken) -> Result<Option<EndedLogin>, Failure> {
        if !self.keeps_secrets() {
            return Err(Failure::NotEncrypted);
        }
        // What cannot be a header is none of the server's logins.
        let mut login = HeaderValue::from_str(&login.0)
            .map_err(|_| Failure::Refused(ErrorCode::LoginRequired))?;
        login.set_sensitive(true);
        Ok(self.change_login(Some(login)))
    }

    /// From now on requests go without a login. The server knows the old one until `end_login`.
    pub fn log_out(&self) -> Option<EndedLogin> {
        self.change_login(None)
    }

    /// Unless another login has taken its place meanwhile.
    pub fn forget_login(&self, login: &LoginToken) {
        let mut present = self.login.write().unwrap_or_else(PoisonError::into_inner);
        present.take_if(|present| *present == login.0.as_str());
    }

    fn change_login(&self, login: Option<HeaderValue>) -> Option<EndedLogin> {
        let mut present = self.login.write().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *present, login).map(EndedLogin)
    }

    pub async fn end_login(&self, EndedLogin(login): EndedLogin) -> Result<(), Failure> {
        let request = self.http.post(self.url(&["logout"]));
        done(request.header(LOGIN_HEADER, login)).await
    }

    pub async fn account(&self) -> Result<Account, Failure> {
        answer(self.request(Method::GET, &["account"])).await
    }

    /// Where the pages for the browser are.
    pub async fn web_address(&self) -> Result<Url, Failure> {
        let request = self.request(Method::GET, &["web-address"]);
        let WebAddress { origin } = answer(request).await?;
        match Url::parse(&origin) {
            Ok(address) if matches!(address.scheme(), "http" | "https") => Ok(address),
            _ => {
                tracing::warn!(origin, "the server names an address that is not a web page");
                Err(Failure::UnreadableAnswer)
            }
        }
    }

    /// Gives a login of our own for the code with which the browser came back.
    pub async fn finish_login(
        &self,
        code: AppLoginCode,
        verifier: AppLoginVerifier,
    ) -> Result<AppLoginResponse, Failure> {
        let request = self.request(Method::POST, &["app-logins", "token"]);
        answer(request.json(&AppLoginTokenRequest { code, verifier })).await
    }

    pub async fn people(&self) -> Result<Vec<Person>, Failure> {
        let PeopleList { people } = answer(self.request(Method::GET, &["people"])).await?;
        Ok(people)
    }

    pub async fn meetings(&self, count: usize) -> Result<MeetingList, Failure> {
        let mut url = self.url(&["rooms"]);
        url.query_pairs_mut()
            .append_pair("count", &count.to_string());
        answer(self.request_to(Method::GET, url)).await
    }

    pub async fn create(&self, meeting: &CreateRoomRequest) -> Result<Meeting, Failure> {
        answer(self.request(Method::POST, &["rooms"]).json(meeting)).await
    }

    pub async fn meeting(&self, room: &RoomId) -> Result<Meeting, Failure> {
        answer(self.request(Method::GET, &["rooms", &room.0])).await
    }

    /// Puts somebody on the list of invited people, or changes their mark.
    pub async fn invite_account(
        &self,
        room: &RoomId,
        account: &AccountId,
        co_host: bool,
    ) -> Result<Meeting, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "invited", &account.0]);
        answer(request.json(&InvitedSetting { co_host })).await
    }

    pub async fn uninvite_account(
        &self,
        room: &RoomId,
        account: &AccountId,
    ) -> Result<Meeting, Failure> {
        let parts = ["rooms", &room.0, "invited", &account.0];
        answer(self.request(Method::DELETE, &parts)).await
    }

    pub async fn set_guest_entry(
        &self,
        room: &RoomId,
        guest_entry: GuestEntry,
    ) -> Result<Meeting, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "guest-entry"]);
        answer(request.json(&GuestEntrySetting { guest_entry })).await
    }

    pub async fn set_recording_access(
        &self,
        room: &RoomId,
        recording_access: RecordingAccess,
    ) -> Result<RecordingAccess, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "recording-access"]);
        let setting = RecordingAccessSetting { recording_access };
        let RecordingAccessSetting { recording_access } = answer(request.json(&setting)).await?;
        Ok(recording_access)
    }

    /// Gives the meeting a new link. The old one stops working.
    pub async fn replace_invite(&self, room: &RoomId) -> Result<Meeting, Failure> {
        answer(self.request(Method::POST, &["rooms", &room.0, "invite"])).await
    }

    /// Who asks to come in.
    pub async fn requests(&self, room: &RoomId) -> Result<Vec<EntryRequest>, Failure> {
        let request = self.request(Method::GET, &["rooms", &room.0, "requests"]);
        let EntryRequestList { requests } = answer(request).await?;
        Ok(requests)
    }

    /// Lets people in or refuses them. Returns who still asks.
    pub async fn answer_requests(
        &self,
        room: &RoomId,
        decision: &EntryDecision,
    ) -> Result<Vec<EntryRequest>, Failure> {
        let request = self.request(Method::POST, &["rooms", &room.0, "requests", "answer"]);
        let EntryRequestList { requests } = answer(request.json(decision)).await?;
        Ok(requests)
    }

    /// Takes somebody out of the call.
    pub async fn remove(
        &self,
        room: &RoomId,
        removal: &RemovalRequest,
    ) -> Result<Meeting, Failure> {
        let request = self.request(Method::POST, &["rooms", &room.0, "removals"]);
        answer(request.json(removal)).await
    }

    pub async fn invite(&self, invite: &InviteToken) -> Result<InviteInfo, Failure> {
        answer(self.request(Method::GET, &["invites", &invite.0])).await
    }

    /// Asks to come in.
    pub async fn ask(
        &self,
        invite: &InviteToken,
        display_name: String,
    ) -> Result<RequestToken, Failure> {
        let asking = self.request(Method::POST, &["invites", &invite.0, "requests"]);
        let form = EntryRequestForm { display_name };
        let EntryRequestCreated { request } = answer(asking.json(&form)).await?;
        Ok(request)
    }

    /// What has become of a request. Also tells the server that somebody still waits.
    pub async fn check(
        &self,
        invite: &InviteToken,
        request: RequestToken,
    ) -> Result<EntryAnswer, Failure> {
        let parts = ["invites", &invite.0, "requests", "check"];
        let proof = EntryRequestProof { request };
        answer(self.request(Method::POST, &parts).json(&proof)).await
    }

    /// Takes a request back.
    pub async fn withdraw(
        &self,
        invite: &InviteToken,
        request: RequestToken,
    ) -> Result<(), Failure> {
        let parts = ["invites", &invite.0, "requests", "withdraw"];
        let proof = EntryRequestProof { request };
        done(self.request(Method::POST, &parts).json(&proof)).await
    }

    /// `request` is the one of somebody who was let in.
    pub async fn join(
        &self,
        invite: &InviteToken,
        display_name: String,
        request: Option<RequestToken>,
    ) -> Result<(JoinResponse, ServerClock), Failure> {
        let joining = self.request(Method::POST, &["invites", &invite.0, "join"]);
        admission(joining.json(&JoinRequest {
            display_name,
            request,
        }))
        .await
    }

    /// Comes back as the participant to whom the session belongs, with the role that the login gives now.
    pub async fn rejoin(
        &self,
        room: &RoomId,
        session: &SessionToken,
    ) -> Result<(JoinResponse, ServerClock), Failure> {
        let request = self.request(Method::POST, &["rooms", &room.0, "rejoin"]);
        admission(request.bearer_auth(&session.0)).await
    }

    pub async fn start_recording(
        &self,
        room: &RoomId,
        session: &SessionToken,
        mode: RecordingMode,
    ) -> Result<RecordingState, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "recording"]);
        answer(
            request
                .timeout(RECORDING_PATIENCE)
                .bearer_auth(&session.0)
                .json(&StartRecordingRequest { mode }),
        )
        .await
    }

    pub async fn stop_recording(
        &self,
        room: &RoomId,
        session: &SessionToken,
    ) -> Result<RecordingState, Failure> {
        let request = self.request(Method::DELETE, &["rooms", &room.0, "recording"]);
        answer(request.timeout(RECORDING_PATIENCE).bearer_auth(&session.0)).await
    }

    fn request(&self, method: Method, parts: &[&str]) -> RequestBuilder {
        self.request_to(method, self.url(parts))
    }

    fn request_to(&self, method: Method, url: Url) -> RequestBuilder {
        let login = self.login.read().unwrap_or_else(PoisonError::into_inner);
        let request = self.http.request(method, url);
        match &*login {
            Some(login) => request.header(LOGIN_HEADER, login),
            None => request,
        }
    }

    /// The parts are escaped, because an invite is whatever somebody pasted.
    fn url(&self, parts: &[&str]) -> Url {
        let mut url = self.server.clone();
        url.path_segments_mut()
            .expect("the server address is checked when the app starts")
            .pop_if_empty()
            .push("api")
            .extend(parts);
        url
    }
}

/// A login that requests no longer carry, but that the server still knows.
pub struct EndedLogin(HeaderValue);

fn is_this_computer(server: &Url) -> bool {
    let Some(host) = server.host_str() else {
        return false;
    };
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>();
    host == "localhost" || address.is_ok_and(|address| address.is_loopback())
}

async fn admission(request: RequestBuilder) -> Result<(JoinResponse, ServerClock), Failure> {
    let response = send(request).await?;
    let clock = ServerClock::read(response.headers()).unwrap_or_default();
    Ok((read(response).await?, clock))
}

async fn answer<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> Result<T, Failure> {
    read(send(request).await?).await
}

/// For requests to which the server answers nothing but that it has done it.
async fn done(request: RequestBuilder) -> Result<(), Failure> {
    accepted(send(request).await?).await?;
    Ok(())
}

fn unreachable(error: reqwest::Error) -> Failure {
    // The address holds the invite, which works like a password.
    tracing::warn!(error = %error.without_url(), "the server did not answer");
    Failure::Unreachable
}

async fn send(request: RequestBuilder) -> Result<Response, Failure> {
    request.send().await.map_err(unreachable)
}

async fn read<T: serde::de::DeserializeOwned>(response: Response) -> Result<T, Failure> {
    let body = accepted(response).await?;
    from_slice(body.as_ref()).map_err(|_| Failure::UnreadableAnswer)
}

/// The body of an answer that is no refusal.
async fn accepted(response: Response) -> Result<impl AsRef<[u8]>, Failure> {
    let succeeded = response.status().is_success();
    let body = response.bytes().await.map_err(unreachable)?;
    if succeeded {
        return Ok(body);
    }
    match from_slice::<ApiError>(&body) {
        Ok(error) => {
            tracing::warn!(code = ?error.code, message = error.message, "the server refused");
            Err(Failure::Refused(error.code))
        }
        Err(_) => Err(Failure::UnreadableAnswer),
    }
}
