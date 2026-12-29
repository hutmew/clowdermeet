//! The HTTP calls to our own server.

mod files;
mod logins;
mod texts;

use std::net::IpAddr;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use clowdermeet_protocol::{
    Account, AccountId, AccountList, ApiError, AppChangePasswordRequest,
    AppFinishPasswordResetRequest, AppFinishRegistrationRequest, AppLoginCode, AppLoginResponse,
    AppLoginTokenRequest, AppLoginVerifier, AppPasswordLoginRequest, CodeRequest, Corrected,
    CorrectionRequest, CreateRoomRequest, DeviceMark, EntryAnswer, EntryDecision, EntryRequest,
    EntryRequestCreated, EntryRequestForm, EntryRequestList, EntryRequestProof, ErrorCode,
    FinishNewEmailRequest, GuestEntry, GuestEntrySetting, InviteInfo, InviteToken, InvitedAddress,
    InvitedId, InvitedSetting, JoinRequest, JoinResponse, KeyTest, KnownPerson, LOGIN_HEADER,
    LoginEntry, LoginId, LoginList, LoginOptions, LoginToken, MailCode, MakeTranscriptRequest,
    ManagedAccount, Meeting, MeetingList, NewEmailRequest, NewRegistrationLink, Password,
    PasswordResetRequest, PeopleList, ProofRequest, ProofStarted, ProofToken, RecordingAccess,
    RecordingAccessSetting, RecordingList, RecordingMode, RecordingState, RecordingTexts,
    RegisteringChange, RegisteringSettings, RegistrationLinkCreated, RegistrationLinkEntry,
    RegistrationLinkId, RegistrationLinkList, RegistrationLinkToken, RegistrationRequest,
    RejoinRequest, RemovalRequest, RequestToken, RoomId, ServiceSettings, SessionToken,
    SpeechChange, StartRecordingRequest, SummaryChange, TextOrder, Transcript, UnixMillis,
    UpdateAccountRequest, UpdateOwnAccountRequest, WebAddress,
};
use reqwest::header::{DATE, HeaderMap, RANGE};
use reqwest::{Client, ClientBuilder, Method, RequestBuilder, Response, Url, redirect};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::from_slice;
use tokio::sync::mpsc;

use crate::call::CallError;
pub use files::{FileOf, FileStream, Piece, RecordingsOf};
use logins::{Asker, Held, Logins, Refused};
pub use logins::{By, EndedLogin, NewLogin};
pub use texts::{TextFile, TextsOf};

/// The server holds its answer to a stop while the files are written, for up to two minutes.
const RECORDING_PATIENCE: Duration = Duration::from_secs(150);

/// This app says to whom audio and words may go, before joining and in the call. The server writes that down.
const NAMES_SERVICES: bool = true;

/// Why something the person asked for did not happen. The text is shown to them.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    #[error("{}", refusal(*.0))]
    Refused(ErrorCode),
    /// Too many mails, or too many starts without one.
    #[error("{}", mail_too_often(*.wait_seconds))]
    TooOften { wait_seconds: u32 },
    /// Nobody here has this address, and the server sends no mail.
    #[error("{}", crate::ui::words::meeting::unknown_person(.0))]
    AddressUnknown(String),
    #[error("サーバーに接続できません。サーバーが起動しているか確認して、もう一度お試しください。")]
    Unreachable,
    /// Something answers that is not our server.
    #[error("{}", Self::Unreachable)]
    UnreadableAnswer,
    #[error(
        "このサーバーとの通信は暗号化されていないため、ログインできません。ゲストとして参加できます。"
    )]
    NotEncrypted,
    #[error("時間切れです。もう一度「ブラウザでログイン」を押してください。")]
    LoginTooLate,
    /// Somebody else has logged in since this was asked for, so it was not done.
    #[error("{}", refusal(ErrorCode::Conflict))]
    OtherLogin,
    #[error("この会議は録画中です。参加すると、あなたの音声と映像も記録されます。")]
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
            "この会議への参加は終わっています。参加してから24時間が過ぎたか、招待リンクが新しくなったか、ホストか共同ホストが退出させたためです。もう一度参加したいときは、招待してくれた人に確認してください。"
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
            "ログインの試行が続いたため、今は受け付けていません。1分ほど待ってからお試しください。続くときは、サーバーの管理者に連絡してください。"
        }
        ErrorCode::CodeWrong => {
            "確認コードが違います。何度か送ったときは、最後に届いたメールのコードを入力してください。"
        }
        ErrorCode::CodeOver => {
            "間違いが続いたため、この確認コードは使えなくなりました。「もう一度送る」で新しいコードを受け取ってください。"
        }
        ErrorCode::RegisteringClosed => "このサーバーでは、新しい登録を受け付けていません。",
        ErrorCode::LinkNeeded => {
            "登録には登録用リンクが要ります。受け取ったリンクを貼り付けてください。"
        }
        ErrorCode::AddressNotAllowed => {
            "このメールアドレスでは登録できません。登録用リンクを受け取っているときは、そのリンクを貼り付けてください。"
        }
        ErrorCode::AddressTaken => {
            "このメールアドレスのアカウントはもうあります。ログインしてください。"
        }
        ErrorCode::KeyOfAnother => {
            "この API キーは、ほかのサービスのもののようです。サービスとキーを確認してください。"
        }
        ErrorCode::SecretUnreadable => {
            "サーバーにある、API キーを守るためのファイルを読めないため、保存できません。サーバーを運用する人に連絡してください。"
        }
        // It comes with how long to wait: see `Failure::TooOften`.
        ErrorCode::TooOften => mail_too_often(0),
        ErrorCode::MailUnavailable => {
            "サーバーが今メールを送れません。しばらく待ってから、もう一度お試しください。続くときは、サーバーの管理者に連絡してください。"
        }
        // The second one comes with the address, see `Failure::AddressUnknown`. Without it the server has made a mistake.
        ErrorCode::Internal | ErrorCode::AddressUnknown => {
            "サーバーでエラーが起きました。もう一度お試しください。"
        }
        ErrorCode::Unavailable => {
            "通話または録画の仕組みが応答していません。少し待ってからもう一度お試しください。"
        }
    }
}

/// On a server that sends mail.
fn mail_too_often(wait_seconds: u32) -> &'static str {
    match Wait::of(wait_seconds) {
        Wait::Minute => {
            "メールの送信が続いたため、今は送れません。1分ほど待ってから、もう一度お試しください。"
        }
        Wait::Hour => {
            "メールの送信が続いたため、今は送れません。1時間ほど待ってから、もう一度お試しください。"
        }
        Wait::Day => "メールの送信が続いたため、今は送れません。明日、もう一度お試しください。",
    }
}

/// How long somebody has to wait, as people say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Minute,
    Hour,
    Day,
}

impl Wait {
    pub fn of(seconds: u32) -> Self {
        match seconds {
            0..=120 => Self::Minute,
            121..=7200 => Self::Hour,
            _ => Self::Day,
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
    http: Client,
    /// For the files of recordings, which take as long as they take.
    files: Client,
    server: Url,
    /// The clones share them, so logging in and out counts for all of them.
    logins: Arc<Logins>,
    /// In whose name this one asks. None for whoever is logged in when a question goes out.
    asker: Option<Asker>,
}

impl Api {
    pub fn new(server: Url) -> reqwest::Result<Self> {
        let is_here = is_this_computer(&server);
        let client = || {
            // When a redirect leads to another host, reqwest takes `Authorization` off, but not our own header.
            let client = Client::builder().redirect(redirect::Policy::none());
            match is_here {
                // Nothing of it may leave this computer, not even to a proxy from the environment.
                true => client.no_proxy(),
                false => client,
            }
        };
        let for_files = |client: ClientBuilder| {
            client
                .connect_timeout(Duration::from_secs(10))
                .read_timeout(Duration::from_secs(30))
        };
        Ok(Self {
            http: client().timeout(Duration::from_secs(30)).build()?,
            files: for_files(client()).build()?,
            server,
            logins: Arc::default(),
            asker: None,
        })
    }

    /// For everything that leads to a login or has a password in it. Refuses before anything is sent if anybody on the
    /// way could read it.
    fn need_secrecy(&self) -> Result<(), Failure> {
        match self.keeps_secrets() {
            true => Ok(()),
            false => Err(Failure::NotEncrypted),
        }
    }

    /// Whoever is logged in now asks with this one. If they have logged out by the time when a question goes out, or
    /// somebody else has logged in, it does not go out.
    pub fn as_of_now(&self) -> Self {
        Self {
            asker: Some(self.logins.asker()),
            ..self.clone()
        }
    }

    /// Whether nobody between us and the server could read a login.
    pub fn keeps_secrets(&self) -> bool {
        self.server.scheme() == "https" || is_this_computer(&self.server)
    }

    /// Goes on with the login of the last time. Every request carries it from now on.
    pub fn resume_login(&self, login: &LoginToken) -> Result<(), Failure> {
        self.need_secrecy()?;
        match self.logins.resume(login) {
            true => Ok(()),
            false => Err(Failure::Refused(ErrorCode::LoginRequired)),
        }
    }

    /// The one of the last time. It goes along when somebody logs in, unless there is a newer one.
    pub fn resume_mark(&self, mark: DeviceMark) {
        self.logins.resume_mark(mark);
    }

    /// Whether requests carry a login. One that the server does not know any more is not there.
    pub fn has_login(&self) -> bool {
        self.logins.is_there()
    }

    /// Tells about every login from now on that somebody has got here.
    pub fn new_logins(&self) -> mpsc::UnboundedReceiver<NewLogin> {
        self.logins.listen()
    }

    /// From now on requests go without a login. The server knows the old one until `end_login`.
    pub fn log_out(&self) -> Option<EndedLogin> {
        self.logins.take()
    }

    pub async fn end_login(&self, EndedLogin(login): EndedLogin) -> Result<(), Failure> {
        let request = self.http.post(self.url(&["logout"]));
        ask(request.header(LOGIN_HEADER, login)).await?;
        Ok(())
    }

    pub async fn log_in(&self, email: String, password: Password) -> Result<Account, Failure> {
        let request = self.request(Method::POST, &["app-logins", "password"]);
        self.change_login(By::Password, request, |mark| AppPasswordLoginRequest {
            email,
            password,
            mark,
        })
        .await
    }

    /// Gives a login of our own for the code with which the browser came back.
    pub async fn finish_login(
        &self,
        code: AppLoginCode,
        verifier: AppLoginVerifier,
    ) -> Result<Account, Failure> {
        let request = self.request(Method::POST, &["app-logins", "token"]);
        self.change_login(By::Browser, request, |mark| AppLoginTokenRequest {
            code,
            verifier,
            mark,
        })
        .await
    }

    /// What the pages for people without a login have to know about the server.
    pub async fn login_options(&self) -> Result<LoginOptions, Failure> {
        self.answer(self.request(Method::GET, &["login"])).await
    }

    /// The first step of a new account.
    pub async fn start_registering(
        &self,
        email: String,
        link: Option<RegistrationLinkToken>,
    ) -> Result<ProofStarted, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::POST, &["registrations"]);
        self.answer(request.json(&RegistrationRequest { email, link }))
            .await
    }

    /// The first step of a new password for whoever has forgotten theirs.
    pub async fn start_password_reset(&self, email: String) -> Result<ProofStarted, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::POST, &["password-resets"]);
        let mark = self.logins.mark();
        self.answer(request.json(&PasswordResetRequest { email, mark }))
            .await
    }

    pub async fn prove(&self, proof: ProofToken, code: MailCode) -> Result<(), Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::POST, &["proofs", "code"]);
        self.done(request.json(&CodeRequest { proof, code })).await
    }

    /// Another mail with a new code. The one before it stops working.
    pub async fn send_code_again(&self, proof: ProofToken) -> Result<(), Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::POST, &["proofs", "mail"]);
        let mark = self.logins.mark();
        self.done(request.json(&ProofRequest { proof, mark })).await
    }

    /// Makes the account and logs in to it.
    pub async fn register(
        &self,
        proof: ProofToken,
        display_name: String,
        password: Password,
    ) -> Result<Account, Failure> {
        let request = self.request(Method::POST, &["app-logins", "registration"]);
        self.change_login(By::Proof, request, |mark| AppFinishRegistrationRequest {
            proof,
            display_name,
            password,
            mark,
        })
        .await
    }

    /// Sets the password and logs in with it. All other logins of the account end.
    pub async fn reset_password(
        &self,
        proof: ProofToken,
        password: Password,
    ) -> Result<Account, Failure> {
        let request = self.request(Method::POST, &["app-logins", "password-reset"]);
        self.change_login(By::Proof, request, |mark| AppFinishPasswordResetRequest {
            proof,
            password,
            mark,
        })
        .await
    }

    /// All other logins of the account end.
    pub async fn change_password(
        &self,
        current: Password,
        new: Password,
    ) -> Result<Account, Failure> {
        let request = self.request(Method::PUT, &["app-logins", "password"]);
        self.change_login(By::NewPassword, request, |mark| AppChangePasswordRequest {
            current,
            new,
            mark,
        })
        .await
    }

    /// The new login is in place when this returns. Whoever stops waiting for it does not stop it: once the question is
    /// sent, the server may have a new login that nobody else knows.
    async fn change_login<Body: Serialize>(
        &self,
        by: By,
        request: RequestBuilder,
        body: impl FnOnce(Option<DeviceMark>) -> Body,
    ) -> Result<Account, Failure> {
        self.need_secrecy()?;
        let (turn, present) = self.logins.take_turn(&self.asker()).await?;
        if by == By::NewPassword && present.is_none() {
            return Err(Failure::Refused(ErrorCode::LoginRequired));
        }
        let request = request.json(&body(self.logins.mark()));
        let api = self.clone();
        let changing = tokio::spawn(async move {
            let answer = ask(with_login(request, present.as_ref())).await;
            let answer = match answer {
                Ok(answer) => read::<AppLoginResponse>(answer).await,
                Err(failure) => Err(failure),
            };
            if let (Err(failure), Some(used)) = (&answer, &present)
                && is_over(failure)
            {
                drop(turn);
                api.logins.refused(used).await;
                return Err(failure.clone());
            }
            let answer = answer?;
            let account = answer.account.clone();
            let unwanted = api.logins.put(answer, by, present.as_ref())?;
            drop(turn);
            match unwanted {
                None => Ok(account),
                Some(login) => {
                    api.end_login(login).await?;
                    Err(Failure::Refused(ErrorCode::LoginRequired))
                }
            }
        });
        changing.await.unwrap_or_else(|error| {
            tracing::error!(%error, "changing the login broke off");
            Err(CallError::Other.into())
        })
    }

    pub async fn account(&self) -> Result<Account, Failure> {
        let asker = self.asker();
        let account: Account = self.answer(self.request(Method::GET, &["account"])).await?;
        self.logins.is_of(&asker, &account.id);
        Ok(account)
    }

    pub async fn rename(&self, display_name: String) -> Result<Account, Failure> {
        let request = self.request(Method::PUT, &["account"]);
        self.answer(request.json(&UpdateOwnAccountRequest { display_name }))
            .await
    }

    /// The first step of another address, or of a proof for the present one.
    pub async fn start_new_email(
        &self,
        email: String,
        current_password: Option<Password>,
    ) -> Result<ProofStarted, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::POST, &["account", "email"]);
        let new_email = NewEmailRequest {
            email,
            current_password,
            mark: self.logins.mark(),
        };
        self.answer(request.json(&new_email)).await
    }

    /// The account has the address from now on.
    pub async fn finish_new_email(
        &self,
        proof: ProofToken,
        code: Option<MailCode>,
    ) -> Result<Account, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::PUT, &["account", "email"]);
        self.answer(request.json(&FinishNewEmailRequest { proof, code }))
            .await
    }

    /// Where the account is logged in, the last used first.
    pub async fn logins(&self) -> Result<Vec<LoginEntry>, Failure> {
        let request = self.request(Method::GET, &["account", "logins"]);
        let LoginList { logins } = self.answer(request).await?;
        Ok(logins)
    }

    /// Ends the login of another device.
    pub async fn end_other_login(&self, login: &LoginId) -> Result<(), Failure> {
        let request = self.request(Method::DELETE, &["account", "logins", &login.0]);
        self.done(request).await
    }

    /// Ends all but ours.
    pub async fn end_other_logins(&self) -> Result<(), Failure> {
        self.done(self.request(Method::DELETE, &["account", "logins"]))
            .await
    }

    /// The services for the texts of the own meetings. Every change answers with all of it.
    pub async fn own_services(&self) -> Result<ServiceSettings, Failure> {
        let request = self.request(Method::GET, &["account", "text-services"]);
        self.answer(request).await
    }

    /// The mark of the device goes along by itself, here and wherever a service is set.
    pub async fn set_own_speech(&self, change: SpeechChange) -> Result<ServiceSettings, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::PUT, &["account", "text-services", "speech"]);
        let mark = self.logins.mark();
        self.answer(request.json(&SpeechChange { mark, ..change }))
            .await
    }

    pub async fn set_own_summary(&self, change: SummaryChange) -> Result<ServiceSettings, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::PUT, &["account", "text-services", "summary"]);
        let mark = self.logins.mark();
        self.answer(request.json(&SummaryChange { mark, ..change }))
            .await
    }

    /// The key that is saved. The server asks the service, and waits up to 20 seconds for it.
    pub async fn try_own_speech(&self) -> Result<KeyTest, Failure> {
        let parts = ["account", "text-services", "speech", "test"];
        self.answer(self.request(Method::POST, &parts)).await
    }

    pub async fn try_own_summary(&self) -> Result<KeyTest, Failure> {
        let parts = ["account", "text-services", "summary", "test"];
        self.answer(self.request(Method::POST, &parts)).await
    }

    /// The services for the texts of all meetings here.
    pub async fn services(&self) -> Result<ServiceSettings, Failure> {
        self.answer(self.request(Method::GET, &["text-services"]))
            .await
    }

    pub async fn set_speech(&self, change: SpeechChange) -> Result<ServiceSettings, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::PUT, &["text-services", "speech"]);
        let mark = self.logins.mark();
        self.answer(request.json(&SpeechChange { mark, ..change }))
            .await
    }

    pub async fn set_summary(&self, change: SummaryChange) -> Result<ServiceSettings, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::PUT, &["text-services", "summary"]);
        let mark = self.logins.mark();
        self.answer(request.json(&SummaryChange { mark, ..change }))
            .await
    }

    /// As `try_own_speech`.
    pub async fn try_speech(&self) -> Result<KeyTest, Failure> {
        let request = self.request(Method::POST, &["text-services", "speech", "test"]);
        self.answer(request).await
    }

    pub async fn try_summary(&self) -> Result<KeyTest, Failure> {
        let request = self.request(Method::POST, &["text-services", "summary", "test"]);
        self.answer(request).await
    }

    pub async fn accounts(&self) -> Result<Vec<ManagedAccount>, Failure> {
        let request = self.request(Method::GET, &["accounts"]);
        let AccountList { accounts } = self.answer(request).await?;
        Ok(accounts)
    }

    /// The mark of the device goes along by itself.
    pub async fn change_account(
        &self,
        id: &AccountId,
        change: UpdateAccountRequest,
    ) -> Result<ManagedAccount, Failure> {
        self.need_secrecy()?;
        let request = self.request(Method::PUT, &["accounts", &id.0]);
        let mark = self.logins.mark();
        self.answer(request.json(&UpdateAccountRequest { mark, ..change }))
            .await
    }

    /// Who may register.
    pub async fn registering(&self) -> Result<RegisteringSettings, Failure> {
        self.answer(self.request(Method::GET, &["registering"]))
            .await
    }

    pub async fn set_registering(
        &self,
        change: &RegisteringChange,
    ) -> Result<RegisteringSettings, Failure> {
        let request = self.request(Method::PUT, &["registering"]);
        self.answer(request.json(change)).await
    }

    /// Those that work, the newest first.
    pub async fn registration_links(&self) -> Result<Vec<RegistrationLinkEntry>, Failure> {
        let request = self.request(Method::GET, &["registration-links"]);
        let RegistrationLinkList { links } = self.answer(request).await?;
        Ok(links)
    }

    /// The server cannot repeat its address.
    pub async fn make_registration_link(
        &self,
        max_uses: u32,
    ) -> Result<RegistrationLinkCreated, Failure> {
        let request = self.request(Method::POST, &["registration-links"]);
        self.answer(request.json(&NewRegistrationLink { max_uses }))
            .await
    }

    pub async fn end_registration_link(&self, link: &RegistrationLinkId) -> Result<(), Failure> {
        let request = self.request(Method::DELETE, &["registration-links", &link.0]);
        self.done(request).await
    }

    /// Those that have been stopped.
    pub async fn recordings(&self, of: &RecordingsOf) -> Result<RecordingList, Failure> {
        let request = self.request(Method::GET, &["rooms", &of.room.0, "recordings"]);
        self.answer(with_session(request, of.session.as_ref()))
            .await
    }

    /// The bytes of this part of a file. The server looks all the time whether we may still have them.
    pub async fn file(&self, of: &FileOf, part: Range<u64>) -> Result<FileStream, Failure> {
        if part.is_empty() {
            let (_, nothing) = FileStream::new(0);
            return Ok(nothing);
        }
        let url = self.url(&["recordings", &of.recording.0, "files", &of.name]);
        let request = self.files.get(url);
        let request = request.header(RANGE, format!("bytes={}-{}", part.start, part.end - 1));
        let answer = self
            .send(with_session(request, of.session.as_ref()))
            .await?;
        FileStream::read(answer, &part)
    }

    /// What was said in a recording, and its summary. It answers too if nobody has had them made yet.
    pub async fn transcript(&self, of: &TextsOf) -> Result<Transcript, Failure> {
        self.answer(self.texts(Method::GET, of, &["transcript"]))
            .await
    }

    /// Has one made. What comes back is how it stands with the recording then.
    pub async fn make_transcript(
        &self,
        of: &TextsOf,
        order: &MakeTranscriptRequest,
    ) -> Result<RecordingTexts, Failure> {
        let request = self.texts(Method::POST, of, &["transcript"]);
        self.answer(request.json(order)).await
    }

    /// Goes on with one that has failed, or tries again what is missing in one that is there.
    pub async fn retry_transcript(
        &self,
        of: &TextsOf,
        order: &TextOrder,
    ) -> Result<RecordingTexts, Failure> {
        let request = self.texts(Method::POST, of, &["transcript", "retry"]);
        self.answer(request.json(order)).await
    }

    /// Ends what is being made, and throws away what has failed.
    pub async fn stop_transcript(&self, of: &TextsOf) -> Result<(), Failure> {
        self.done(self.texts(Method::DELETE, of, &["transcript", "making"]))
            .await
    }

    /// With its summary, and with whatever is being made.
    pub async fn delete_transcript(&self, of: &TextsOf) -> Result<(), Failure> {
        self.done(self.texts(Method::DELETE, of, &["transcript"]))
            .await
    }

    pub async fn correct_lines(
        &self,
        of: &TextsOf,
        corrections: &CorrectionRequest,
    ) -> Result<Corrected, Failure> {
        let request = self.texts(Method::PUT, of, &["transcript", "lines"]);
        self.answer(request.json(corrections)).await
    }

    pub async fn make_summary(
        &self,
        of: &TextsOf,
        order: &TextOrder,
    ) -> Result<RecordingTexts, Failure> {
        let request = self.texts(Method::POST, of, &["summary"]);
        self.answer(request.json(order)).await
    }

    /// Ends the one that is being made, or throws away that it has failed.
    pub async fn stop_summary(&self, of: &TextsOf) -> Result<(), Failure> {
        self.done(self.texts(Method::DELETE, of, &["summary", "making"]))
            .await
    }

    pub async fn delete_summary(&self, of: &TextsOf) -> Result<(), Failure> {
        self.done(self.texts(Method::DELETE, of, &["summary"]))
            .await
    }

    /// Both as one text, to be saved. `utc_offset` is how many minutes the clock of whoever saves it is ahead of UTC.
    pub async fn transcript_file(
        &self,
        of: &TextsOf,
        utc_offset: i32,
    ) -> Result<TextFile, Failure> {
        let mut url = self.url(&["recordings", &of.recording.0, "transcript.txt"]);
        url.query_pairs_mut()
            .append_pair("utc_offset", &utc_offset.to_string());
        let request = with_session(self.http.get(url), of.session.as_ref());
        TextFile::read(self.send(request).await?).await
    }

    /// Where the pages for the browser are.
    pub async fn web_address(&self) -> Result<Url, Failure> {
        let request = self.request(Method::GET, &["web-address"]);
        let WebAddress { origin } = self.answer(request).await?;
        match Url::parse(&origin) {
            Ok(address) if matches!(address.scheme(), "http" | "https") => Ok(address),
            _ => {
                tracing::warn!(origin, "the server names an address that is not a web page");
                Err(Failure::UnreadableAnswer)
            }
        }
    }

    /// Whom the account has invited before.
    pub async fn people(&self) -> Result<Vec<KnownPerson>, Failure> {
        let PeopleList { people } = self.answer(self.request(Method::GET, &["people"])).await?;
        Ok(people)
    }

    pub async fn meetings(&self, count: usize) -> Result<MeetingList, Failure> {
        let mut url = self.url(&["rooms"]);
        url.query_pairs_mut()
            .append_pair("count", &count.to_string());
        self.answer(self.http.get(url)).await
    }

    pub async fn create(&self, meeting: &CreateRoomRequest) -> Result<Meeting, Failure> {
        self.answer(self.request(Method::POST, &["rooms"]).json(meeting))
            .await
    }

    pub async fn meeting(&self, room: &RoomId) -> Result<Meeting, Failure> {
        self.answer(self.request(Method::GET, &["rooms", &room.0]))
            .await
    }

    /// Puts somebody on the list of invited people.
    pub async fn invite_address(
        &self,
        room: &RoomId,
        address: &InvitedAddress,
    ) -> Result<Meeting, Failure> {
        let request = self.request(Method::POST, &["rooms", &room.0, "invited"]);
        self.answer(request.json(address)).await
    }

    pub async fn set_co_host(
        &self,
        room: &RoomId,
        invited: &InvitedId,
        co_host: bool,
    ) -> Result<Meeting, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "invited", &invited.0]);
        self.answer(request.json(&InvitedSetting { co_host })).await
    }

    pub async fn uninvite(&self, room: &RoomId, invited: &InvitedId) -> Result<Meeting, Failure> {
        let parts = ["rooms", &room.0, "invited", &invited.0];
        self.answer(self.request(Method::DELETE, &parts)).await
    }

    pub async fn set_guest_entry(
        &self,
        room: &RoomId,
        guest_entry: GuestEntry,
    ) -> Result<Meeting, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "guest-entry"]);
        self.answer(request.json(&GuestEntrySetting { guest_entry }))
            .await
    }

    pub async fn set_recording_access(
        &self,
        room: &RoomId,
        recording_access: RecordingAccess,
    ) -> Result<RecordingAccess, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "recording-access"]);
        let setting = RecordingAccessSetting { recording_access };
        let RecordingAccessSetting { recording_access } =
            self.answer(request.json(&setting)).await?;
        Ok(recording_access)
    }

    /// Gives the meeting a new link. The old one stops working.
    pub async fn replace_invite(&self, room: &RoomId) -> Result<Meeting, Failure> {
        self.answer(self.request(Method::POST, &["rooms", &room.0, "invite"]))
            .await
    }

    /// Who asks to come in.
    pub async fn requests(&self, room: &RoomId) -> Result<Vec<EntryRequest>, Failure> {
        let request = self.request(Method::GET, &["rooms", &room.0, "requests"]);
        let EntryRequestList { requests } = self.answer(request).await?;
        Ok(requests)
    }

    /// Lets people in or refuses them. Returns who still asks.
    pub async fn answer_requests(
        &self,
        room: &RoomId,
        decision: &EntryDecision,
    ) -> Result<Vec<EntryRequest>, Failure> {
        let request = self.request(Method::POST, &["rooms", &room.0, "requests", "answer"]);
        let EntryRequestList { requests } = self.answer(request.json(decision)).await?;
        Ok(requests)
    }

    /// Takes somebody out of the call.
    pub async fn remove(
        &self,
        room: &RoomId,
        removal: &RemovalRequest,
    ) -> Result<Meeting, Failure> {
        let request = self.request(Method::POST, &["rooms", &room.0, "removals"]);
        self.answer(request.json(removal)).await
    }

    pub async fn invite(&self, invite: &InviteToken) -> Result<InviteInfo, Failure> {
        self.answer(self.request(Method::GET, &["invites", &invite.0]))
            .await
    }

    /// Asks to come in.
    pub async fn ask(
        &self,
        invite: &InviteToken,
        display_name: String,
    ) -> Result<RequestToken, Failure> {
        let asking = self.request(Method::POST, &["invites", &invite.0, "requests"]);
        let form = EntryRequestForm { display_name };
        let EntryRequestCreated { request } = self.answer(asking.json(&form)).await?;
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
        self.answer(self.request(Method::POST, &parts).json(&proof))
            .await
    }

    /// Takes a request back.
    pub async fn withdraw(
        &self,
        invite: &InviteToken,
        request: RequestToken,
    ) -> Result<(), Failure> {
        let parts = ["invites", &invite.0, "requests", "withdraw"];
        let proof = EntryRequestProof { request };
        self.done(self.request(Method::POST, &parts).json(&proof))
            .await
    }

    /// `request` is the one of somebody who was let in.
    pub async fn join(
        &self,
        invite: &InviteToken,
        display_name: String,
        request: Option<RequestToken>,
    ) -> Result<(JoinResponse, ServerClock), Failure> {
        let joining = self.request(Method::POST, &["invites", &invite.0, "join"]);
        self.admission(joining.json(&JoinRequest {
            display_name,
            request,
            names_services: NAMES_SERVICES,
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
        let request = request.json(&RejoinRequest {
            names_services: NAMES_SERVICES,
        });
        self.admission(request.bearer_auth(&session.0)).await
    }

    pub async fn start_recording(
        &self,
        room: &RoomId,
        session: &SessionToken,
        mode: RecordingMode,
    ) -> Result<RecordingState, Failure> {
        let request = self.request(Method::PUT, &["rooms", &room.0, "recording"]);
        self.answer(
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
        self.answer(request.timeout(RECORDING_PATIENCE).bearer_auth(&session.0))
            .await
    }

    fn request(&self, method: Method, parts: &[&str]) -> RequestBuilder {
        self.http.request(method, self.url(parts))
    }

    /// For the texts of one recording.
    fn texts(&self, method: Method, of: &TextsOf, parts: &[&str]) -> RequestBuilder {
        let recording = ["rooms", &of.room.0, "recordings", &of.recording.0];
        let request = self.request(method, &[&recording, parts].concat());
        with_session(request, of.session.as_ref())
    }

    fn asker(&self) -> Asker {
        self.asker.clone().unwrap_or_else(|| self.logins.asker())
    }

    /// Sends it with the login of whoever asks.
    async fn send(&self, request: RequestBuilder) -> Result<Response, Failure> {
        let once_more = request.try_clone();
        let used = self.logins.admit(&self.asker()).await?;
        let answer = ask(with_login(request, used.as_ref())).await;
        let (Err(failure), Some(used)) = (&answer, used) else {
            return answer;
        };
        if !is_over(failure) {
            return answer;
        }
        let (request, login) = match (self.logins.refused(&used).await, once_more) {
            (Refused::Over, _) => return answer,
            (Refused::Again(login), Some(request)) => (request, login),
            (Refused::Again(_), None) | (Refused::OtherPerson, _) => {
                return Err(Failure::OtherLogin);
            }
        };
        // What was refused has changed nothing.
        let answer = ask(with_login(request, Some(&login))).await;
        match &answer {
            Err(failure) if is_over(failure) => match self.logins.refused(&login).await {
                Refused::Over => answer,
                Refused::Again(_) | Refused::OtherPerson => Err(Failure::OtherLogin),
            },
            _ => answer,
        }
    }

    async fn answer<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, Failure> {
        read(self.send(request).await?).await
    }

    /// For requests to which the server answers nothing but that it has done it.
    async fn done(&self, request: RequestBuilder) -> Result<(), Failure> {
        self.send(request).await?;
        Ok(())
    }

    async fn admission(
        &self,
        request: RequestBuilder,
    ) -> Result<(JoinResponse, ServerClock), Failure> {
        let response = self.send(request).await?;
        let clock = ServerClock::read(response.headers()).unwrap_or_default();
        Ok((read(response).await?, clock))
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

fn with_login(request: RequestBuilder, login: Option<&Held>) -> RequestBuilder {
    match login {
        Some(login) => request.header(LOGIN_HEADER, &login.header),
        None => request,
    }
}

fn with_session(request: RequestBuilder, session: Option<&SessionToken>) -> RequestBuilder {
    match session {
        Some(session) => request.bearer_auth(&session.0),
        None => request,
    }
}

/// The server does not know the login.
fn is_over(failure: &Failure) -> bool {
    *failure == Failure::Refused(ErrorCode::LoginRequired)
}

fn is_this_computer(server: &Url) -> bool {
    let Some(host) = server.host_str() else {
        return false;
    };
    let address = host.trim_matches(['[', ']']).parse::<IpAddr>();
    host == "localhost" || address.is_ok_and(|address| address.is_loopback())
}

fn unreachable(error: reqwest::Error) -> Failure {
    // The address holds the invite, which works like a password.
    tracing::warn!(error = %error.without_url(), "the server did not answer");
    Failure::Unreachable
}

/// Sends it as it is. Returns the answer if that is no refusal.
async fn ask(request: RequestBuilder) -> Result<Response, Failure> {
    let response = request.send().await.map_err(unreachable)?;
    if response.status().is_success() {
        return Ok(response);
    }
    let body = response.bytes().await.map_err(unreachable)?;
    match from_slice::<ApiError>(&body) {
        Ok(error) => {
            tracing::warn!(code = ?error.code, message = error.message, "the server refused");
            Err(match (error.code, error.wait_seconds, error.email) {
                (ErrorCode::TooOften, Some(wait_seconds), _) => Failure::TooOften { wait_seconds },
                (ErrorCode::AddressUnknown, _, Some(email)) => Failure::AddressUnknown(email),
                (code, ..) => Failure::Refused(code),
            })
        }
        Err(_) => Err(unreadable()),
    }
}

fn unreadable() -> Failure {
    tracing::warn!("the answer did not come from a clowdermeet server");
    Failure::UnreadableAnswer
}

async fn read<T: DeserializeOwned>(response: Response) -> Result<T, Failure> {
    let body = response.bytes().await.map_err(unreachable)?;
    from_slice(&body).map_err(|_| unreadable())
}
