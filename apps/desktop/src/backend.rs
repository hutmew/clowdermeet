//! What the UI can ask for. The UI only sees the trait, so that it can be tested without a server.

use std::future::{Future, ready};
use std::ops::Range;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use clowdermeet_protocol::{
    Account, AccountId, Corrected, CorrectionRequest, CreateRoomRequest, DeviceMark, EntryAnswer,
    EntryDecision, EntryRequest, ErrorCode, GuestEntry, InviteInfo, InviteToken, InvitedAddress,
    InvitedId, JoinResponse, KeyTestResult, KnownPerson, LoginEntry, LoginId, LoginOptions,
    LoginToken, MailCode, MakeTranscriptRequest, ManagedAccount, Meeting, MeetingList, NewSpeech,
    NewSummary, Password, ProofStarted, ProofToken, RecordingAccess, RecordingList, RecordingMode,
    RecordingState, RecordingTexts, RegisteringChange, RegisteringSettings,
    RegistrationLinkCreated, RegistrationLinkEntry, RegistrationLinkId, RegistrationLinkToken,
    RemovalRequest, RequestToken, Role, RoomId, ServiceSettings, SessionToken, SpeechChange,
    SummaryChange, TextOrder, Transcript, UpdateAccountRequest,
};
use futures_util::future::LocalBoxFuture;
use reqwest::Url;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinError, JoinSet};

use crate::api::{Api, Failure, ServerClock};
pub use crate::api::{By, FileOf, FileStream, NewLogin, RecordingsOf, TextFile, TextsOf};
use crate::call::{self, Call, CallError, Choices, Equipment, Permissions};
use crate::login::{self, Listener};

/// The question goes out at once, and it goes on if this is dropped.
pub type Reply<T> = LocalBoxFuture<'static, Result<T, Failure>>;

/// The server does not give a longer list of meetings than this.
pub const MOST_MEETINGS: usize = 500;

pub trait Backend {
    /// False if anybody on the way to the server could read a login. Then everything that leads to a login fails with
    /// `Failure::NotEncrypted`, whose text says so, and before anything is sent.
    fn offers_login(&self) -> bool;
    /// Tells about every login from now on that somebody has got here, by whichever way. Requests carry it by then, and
    /// the one from before has ended. Nobody else tells about it: a way that somebody has given up can still lead to one.
    fn new_logins(&self) -> mpsc::UnboundedReceiver<NewLogin>;
    /// Logs in with a password. Of several who do that at once, the browser included, the first one counts, and the
    /// others end with `Failure::OtherLogin`.
    fn log_in(&self, email: String, password: Password) -> Reply<Account>;
    /// Gets ready for the browser to come back with a login. Opens nothing by itself.
    fn start_login(&self) -> Reply<LoginAttempt>;
    /// Goes on with the login of the last time. Every request carries it from this call on, and goes on doing so
    /// unless the server does not know it: `login_required`.
    fn resume_login(&self, login: LoginToken) -> Reply<Account>;
    /// By this the server knows that the account has logged in on this computer before. It goes along when somebody
    /// logs in, unless there is a newer one.
    fn resume_mark(&self, mark: DeviceMark);
    /// Whether requests carry a login. After `login_required` they do not, unless somebody has logged in meanwhile.
    fn has_login(&self) -> bool;
    /// Ends the login. No request carries it from this call on, whatever the answer is.
    fn log_out(&self) -> Reply<()>;
    /// Whose login the requests carry. Refused with `login_required` without one that works.
    fn account(&self) -> Reply<Account>;
    /// Gives the own account another name.
    fn rename(&self, display_name: String) -> Reply<Account>;
    /// All other logins of the account end. Refused with `login_failed` if `current` is wrong.
    fn change_password(&self, current: Password, new: Password) -> Reply<Account>;
    /// Where the account is logged in, the last used first.
    fn logins(&self) -> Reply<Vec<LoginEntry>>;
    /// Refused with `not_found` if it has ended already.
    fn end_login(&self, login: LoginId) -> Reply<()>;
    fn end_other_logins(&self) -> Reply<()>;
    /// Where the pages for the browser are. It is always http or https.
    fn web_address(&self) -> Reply<Url>;

    /// What the pages for people without a login have to know about the server.
    fn login_options(&self) -> Reply<LoginOptions>;
    /// The first step of a new account. The answer is the same for every address, whether somebody has it or not. Where
    /// it says `needs_code`, a mail with a code is under way, and `prove` comes before `register`.
    fn start_registering(
        &self,
        email: String,
        link: Option<RegistrationLinkToken>,
    ) -> Reply<ProofStarted>;
    /// The first step for whoever has forgotten their password. `reset_password` is the last one.
    fn start_password_reset(&self, email: String) -> Reply<ProofStarted>;
    /// Refused with `code_wrong`, the fifth time and after it with `code_over`, and with `not_found` when the proof is
    /// over.
    fn prove(&self, proof: ProofToken, code: MailCode) -> Reply<()>;
    /// Another mail with a new code. The one before it stops working.
    fn send_code_again(&self, proof: ProofToken) -> Reply<()>;
    /// Makes the account. This and the next one log in, as `log_in` does, and `new_logins` tells about them as about
    /// every other login.
    fn register(
        &self,
        proof: ProofToken,
        display_name: String,
        password: Password,
    ) -> Reply<Account>;
    fn reset_password(&self, proof: ProofToken, password: Password) -> Reply<Account>;
    /// The first step of another address for the own account. With the present address it proves that one, and only then
    /// `current` may be missing.
    fn start_new_email(&self, email: String, current: Option<Password>) -> Reply<ProofStarted>;
    /// `code` is missing only if `start_new_email` has said that none is needed.
    fn finish_new_email(&self, proof: ProofToken, code: Option<MailCode>) -> Reply<Account>;

    /// Which services make the texts of recordings. The next three are `forbidden` with `ServicesOf::Everybody` for
    /// whoever is no administrator.
    fn services(&self, of: ServicesOf) -> Reply<ServiceSettings>;
    /// `by` is the present password of whoever asks, and refused with `login_failed` if it is wrong. A new setting is
    /// refused with `conflict` if what counts is set elsewhere, and with `key_of_another` if its key cannot be one of
    /// this service.
    fn set_service(
        &self,
        of: ServicesOf,
        change: ServiceChange,
        by: Password,
    ) -> Reply<ServiceSettings>;
    /// What the service says to the key that is saved. Refused with `not_found` if there is none that can be opened.
    fn try_key(&self, of: ServicesOf, kind: ServiceKind) -> Reply<KeyTestResult>;

    /// All accounts. This and the next six are for administrators, and `forbidden` for everybody else.
    fn accounts(&self) -> Reply<Vec<ManagedAccount>>;
    /// `by` is the present password of whoever asks. It is needed for making somebody an administrator, and refused with
    /// `login_failed` if it is wrong.
    fn change_account(
        &self,
        account: AccountId,
        change: AccountChange,
        by: Option<Password>,
    ) -> Reply<ManagedAccount>;
    /// Who may register.
    fn registering(&self) -> Reply<RegisteringSettings>;
    fn set_registering(&self, change: RegisteringChange) -> Reply<RegisteringSettings>;
    /// Those that work, the newest first.
    fn registration_links(&self) -> Reply<Vec<RegistrationLinkEntry>>;
    /// `max_uses` is 1, 10 or 100. Nobody can ask for the address of the link again.
    fn make_registration_link(&self, max_uses: u32) -> Reply<RegistrationLinkCreated>;
    fn end_registration_link(&self, link: RegistrationLinkId) -> Reply<()>;

    /// Those of the account, the last used first, `MOST_MEETINGS` at most.
    fn meetings(&self, count: usize) -> Reply<MeetingList>;
    /// Whom the account has invited before, the last one first. It can invite everybody else too, by their address.
    fn people(&self) -> Reply<Vec<KnownPerson>>;
    fn create(&self, meeting: CreateRoomRequest) -> Reply<Meeting>;
    fn meeting(&self, room: RoomId) -> Reply<Meeting>;
    /// Returns the meeting as it is afterwards. After a failure ask for it again: the change may have been saved.
    fn change(&self, room: RoomId, change: MeetingChange) -> Reply<Meeting>;

    fn invite(&self, invite: InviteToken) -> Reply<InviteInfo>;
    /// Asks to come in.
    fn ask(&self, invite: InviteToken, display_name: String) -> Reply<RequestToken>;
    /// What has become of the request. Without this for 2 minutes the server drops it.
    fn check(&self, invite: InviteToken, request: RequestToken) -> Reply<EntryAnswer>;
    /// Takes the request back.
    fn withdraw(&self, invite: InviteToken, request: RequestToken) -> Reply<()>;
    /// `request` is the one of somebody who was let in. It is good for one time. Dropping the answer turns back.
    ///
    /// Nobody comes into a recording without having read about it. If there is one and the person does not know of
    /// it, this ends with `Failure::Recorded` before anything is connected, and `rejoin` goes on from there.
    fn join(
        &self,
        invite: InviteToken,
        display_name: String,
        request: Option<RequestToken>,
        choices: Choices,
        knows_of_recording: bool,
    ) -> Entry;
    /// Comes back as the same participant, and a recording goes on in the same audio file.
    fn rejoin(&self, lost: LostCall, knows_of_recording: bool) -> Entry;
    /// After logging in or out during a call: the server works out our role again, while the call goes on as it is.
    /// Our own `Member` changes a moment later, and that is what counts.
    fn identify(&self, access: RoomAccess) -> Reply<Role>;

    /// Who asks to come in, the first one first.
    fn requests(&self, room: RoomId) -> Reply<Vec<EntryRequest>>;
    /// Returns who still asks.
    fn answer(&self, room: RoomId, decision: EntryDecision) -> Reply<Vec<EntryRequest>>;
    /// Takes somebody out of the call.
    fn remove(&self, room: RoomId, removal: RemovalRequest) -> Reply<Meeting>;
    fn record(&self, access: RoomAccess, request: RecordingRequest) -> Reply<RecordingState>;
    /// Those that have been stopped, in no order.
    fn recordings(&self, of: RecordingsOf) -> Reply<RecordingList>;
    /// The bytes of this part of a file. The stream can be read from any thread.
    fn file(&self, of: FileOf, part: Range<u64>) -> Reply<FileStream>;

    /// What was said in a recording, and its summary. This and `transcript_file` are for whoever may see the recordings,
    /// and everything else about them for the host and the co-hosts. It answers too if there is nothing to read yet.
    fn transcript(&self, of: TextsOf) -> Reply<Transcript>;
    /// This, `retry_transcript` and `make_summary` send something to a service, and cost money. Each is refused with
    /// `conflict` if the services are not those any more that were shown to the person, or if the texts are in another
    /// state than the person saw: the list of recordings has both then. `Failure::TooOften` if there were too many.
    fn make_transcript(&self, of: TextsOf, order: MakeTranscriptRequest) -> Reply<RecordingTexts>;
    /// Goes on with one that has failed, or tries again what is missing in one that is there.
    fn retry_transcript(&self, of: TextsOf, order: TextOrder) -> Reply<RecordingTexts>;
    /// Ends what is being made, and throws away what has failed. One from before stays.
    fn stop_transcript(&self, of: TextsOf) -> Reply<()>;
    /// With its summary, and with whatever is being made.
    fn delete_transcript(&self, of: TextsOf) -> Reply<()>;
    /// Whatever somebody else has changed in the meantime stays as it is, and the answer says so.
    fn correct_lines(&self, of: TextsOf, corrections: CorrectionRequest) -> Reply<Corrected>;
    fn make_summary(&self, of: TextsOf, order: TextOrder) -> Reply<RecordingTexts>;
    /// Ends the one that is being made, or throws away that it has failed. One from before stays.
    fn stop_summary(&self, of: TextsOf) -> Reply<()>;
    fn delete_summary(&self, of: TextsOf) -> Reply<()>;
    /// The transcript and the summary as one text, to be saved. `utc_offset` is how many minutes the clock of whoever
    /// saves it is ahead of UTC, for the times in it.
    fn transcript_file(&self, of: TextsOf, utc_offset: i32) -> Reply<TextFile>;

    /// Ends every call and resolves once the others can see that we are gone.
    fn leave(&self) -> LocalBoxFuture<'static, ()>;
}

/// Somebody is about to log in in their browser.
pub struct LoginAttempt {
    /// The page to open.
    pub page: Url,
    /// Ends when the browser comes back, or after five minutes with `Failure::LoginTooLate`. Dropping it gives up and
    /// closes the port. If the browser has just come back, it can still lead to a login: see `Backend::new_logins`.
    pub login: Reply<Account>,
}

/// Whose meetings a service is set for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServicesOf {
    /// Those that the account hosts.
    Own,
    /// All meetings here.
    Everybody,
}

/// The two that it takes to get texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServiceKind {
    Speech,
    Summary,
}

/// Another setting for one of them. None removes what is saved, with its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceChange {
    Speech(Option<NewSpeech>),
    Summary(Option<NewSummary>),
}

impl ServiceChange {
    pub fn kind(&self) -> ServiceKind {
        match self {
            Self::Speech(_) => ServiceKind::Speech,
            Self::Summary(_) => ServiceKind::Summary,
        }
    }

    pub fn removes(&self) -> bool {
        matches!(self, Self::Speech(None) | Self::Summary(None))
    }
}

/// One change of an account of somebody else. Each is saved by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountChange {
    /// Nobody can log in to it, and its logins and its password end.
    Stop,
    Resume,
    MakeAdministrator,
    TakeRoleAway,
}

impl AccountChange {
    fn request(self, by: Option<Password>) -> UpdateAccountRequest {
        let (disabled, is_admin) = match self {
            Self::Stop => (Some(true), None),
            Self::Resume => (Some(false), None),
            Self::MakeAdministrator => (None, Some(true)),
            Self::TakeRoleAway => (None, Some(false)),
        };
        UpdateAccountRequest {
            disabled,
            is_admin,
            current_password: by,
            mark: None,
        }
    }
}

/// One change of a meeting. Each is saved by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetingChange {
    GuestEntry(GuestEntry),
    /// Puts somebody on the list of invited people. Refused with `Failure::AddressUnknown` if nobody has the address and
    /// the server sends no mail.
    Invite {
        email: String,
        co_host: bool,
    },
    /// The mark of somebody on the list.
    CoHost {
        id: InvitedId,
        co_host: bool,
    },
    Uninvite(InvitedId),
    RecordingAccess(RecordingAccess),
    /// The old link stops working.
    NewLink,
}

/// Somebody on the way into a call. Resolves to how that ends.
///
/// Whoever drops it does not wait any more. If the server has not let us in by then, it ends there, and nobody in the
/// call sees us. A connection that is under way goes on until the media server can be told that we are gone. In both
/// cases nobody is asked for a device from then on, and none is opened.
pub struct Entry {
    pub answer: LocalBoxFuture<'static, Result<Joined, NotJoined>>,
    /// What somebody has on and has chosen. They can change it until the call stands, and whoever mutes themselves
    /// meanwhile is not on air for a moment.
    pub choices: watch::Sender<Choices>,
}

impl Future for Entry {
    type Output = Result<Joined, NotJoined>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.answer.as_mut().poll(cx)
    }
}

pub struct Joined {
    pub room_title: String,
    /// The one at this moment. Later our own `Member` has it.
    pub role: Role,
    /// Name of the account, if the server knows our login.
    pub logged_in_as: Option<String>,
    pub access: RoomAccess,
    pub clock: ServerClock,
    /// Given for somebody who has come back: how long they have been in the call by then.
    pub stay: Option<Stay>,
    pub call: Call,
}

/// Why we are not in the call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotJoined {
    pub failure: Failure,
    /// The server has let us in, and only the way into the call is missing. The next try has to be `rejoin` with
    /// this: `join` would need a new request. None if there is nothing to come back to, so the next try begins anew.
    pub lost: Option<LostCall>,
}

impl NotJoined {
    /// Tells whether another `rejoin` can work after this one.
    pub fn after_rejoin(failure: Failure, lost: LostCall) -> Self {
        let is_over = matches!(
            failure,
            Failure::Refused(
                ErrorCode::Unauthorized
                    | ErrorCode::Forbidden
                    | ErrorCode::MustAsk
                    | ErrorCode::EntryClosed
            )
        );
        Self {
            failure,
            lost: (!is_over).then_some(lost),
        }
    }
}

impl From<Failure> for NotJoined {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            lost: None,
        }
    }
}

/// Names the room and proves that we are in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomAccess {
    pub room: RoomId,
    pub session: SessionToken,
}

/// What is left of a call whose connection was lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostCall {
    pub access: RoomAccess,
    /// As they were. Whoever had muted themselves must not be on air when they come back.
    pub choices: Choices,
    /// None if the server has let them in and they have never got into the call.
    pub stay: Option<Stay>,
}

/// How long somebody has been in a call. On the clock of the wall, `Outside::now`: the others stand still while the Mac
/// sleeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stay {
    /// Coming back is not joining anew.
    pub since: SystemTime,
    pub last_connected: SystemTime,
}

impl Stay {
    /// Whoever was away for longer than this does not expect to be on air again.
    pub const LONGEST_ABSENCE: Duration = Duration::from_secs(5 * 60);

    pub fn is_over(self, now: SystemTime) -> bool {
        Self::was_away(self.last_connected, now)
    }

    /// Whether so much time lies between the two that nobody expects to be on air now.
    pub fn was_away(since: SystemTime, now: SystemTime) -> bool {
        let away = now.duration_since(since);
        away.is_ok_and(|away| away >= Self::LONGEST_ABSENCE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingRequest {
    /// `Video` during an audio recording adds video to it.
    Start(RecordingMode),
    Stop,
}

/// Does the work on tokio's threads. The UI thread only waits for the result.
pub struct Online {
    runtime: tokio::runtime::Handle,
    api: Api,
    equipment: Equipment,
    /// Each call holds a receiver until it is over, from the moment when somebody asks to join. A
    /// change tells them all to end.
    calls: watch::Sender<()>,
}

impl Online {
    pub fn new(runtime: tokio::runtime::Handle, api: Api, equipment: Equipment) -> Self {
        Self {
            runtime,
            api,
            equipment,
            calls: watch::Sender::new(()),
        }
    }

    fn run<T: Send + 'static, E: From<Failure> + Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, E>> + Send + 'static,
    ) -> LocalBoxFuture<'static, Result<T, E>> {
        let work = self.runtime.spawn(work);
        Box::pin(async move {
            work.await
                .unwrap_or_else(|error| Err(ended_early(error).into()))
        })
    }

    /// `admission` is the question to the server that lets us in.
    fn enter(
        &self,
        admission: impl Future<Output = Result<(JoinResponse, ServerClock), NotJoined>> + Send + 'static,
        choices: Choices,
        stay: Option<Stay>,
        knows_of_recording: bool,
    ) -> Entry {
        let equipment = self.equipment;
        let leave = self.calls.subscribe();
        let (sender, choices) = watch::channel(choices);
        let answer = self.run(async move {
            let (joined, clock) = tokio::select! {
                biased;
                // Nobody is there any more to hear it.
                () = call::given_up(choices.clone()) => {
                    return Err(Failure::from(CallError::Other).into());
                }
                admitted = admission => admitted?,
            };
            let access = RoomAccess {
                room: joined.room_id.clone(),
                session: joined.session_token.clone(),
            };
            let not_joined = |failure| NotJoined {
                failure,
                lost: Some(LostCall {
                    access: access.clone(),
                    choices: choices.borrow().clone(),
                    stay,
                }),
            };
            if joined.recording.is_active() && !knows_of_recording {
                return Err(not_joined(Failure::Recorded));
            }
            let permissions = Permissions::of(equipment);
            let entering = choices.clone();
            let call = call::connect(&joined, equipment, entering, permissions, leave).await;
            let call = call.map_err(|error| not_joined(error.into()))?;
            Ok(Joined {
                room_title: joined.room_title,
                role: joined.role,
                logged_in_as: joined.logged_in_as,
                access,
                clock,
                stay,
                call,
            })
        });
        Entry {
            answer,
            choices: sender,
        }
    }
}

fn ended_early(error: JoinError) -> Failure {
    tracing::error!(%error, "background work ended early");
    CallError::Other.into()
}

fn refuse<T: 'static>(failure: Failure) -> Reply<T> {
    Box::pin(ready(Err(failure)))
}

impl Backend for Online {
    fn offers_login(&self) -> bool {
        self.api.keeps_secrets()
    }

    fn start_login(&self) -> Reply<LoginAttempt> {
        if !self.offers_login() {
            return refuse(Failure::NotEncrypted);
        }
        // If somebody logs in in another way before the browser is back, it is too late.
        let api = self.api.as_of_now();
        let pages = api.clone();
        let opening: Reply<_> = self.run(async move {
            let pages = pages.web_address().await?;
            let listener = Listener::open().await.map_err(|error| {
                tracing::error!(%error, "the browser has no way back to us");
                Failure::from(CallError::Other)
            })?;
            Ok((listener.page(&pages), listener))
        });
        let runtime = self.runtime.clone();
        Box::pin(async move {
            let (page, listener) = opening.await?;
            // Ends its work when it is dropped, other than a task that was only spawned.
            let mut waiting = JoinSet::new();
            waiting.spawn_on(listener.wait(api, login::TIME_LIMIT), &runtime);
            let login = async move {
                let answer = waiting.join_next().await.expect("it was spawned just now");
                answer.unwrap_or_else(|error| Err(ended_early(error)))
            };
            Ok(LoginAttempt {
                page,
                login: Box::pin(login),
            })
        })
    }

    fn resume_login(&self, login: LoginToken) -> Reply<Account> {
        if let Err(failure) = self.api.resume_login(&login) {
            return refuse(failure);
        }
        self.account()
    }

    fn resume_mark(&self, mark: DeviceMark) {
        self.api.resume_mark(mark);
    }

    fn has_login(&self) -> bool {
        self.api.has_login()
    }

    fn new_logins(&self) -> mpsc::UnboundedReceiver<NewLogin> {
        self.api.new_logins()
    }

    fn log_in(&self, email: String, password: Password) -> Reply<Account> {
        let api = self.api.as_of_now();
        self.run(async move { api.log_in(email, password).await })
    }

    fn login_options(&self) -> Reply<LoginOptions> {
        let api = self.api.as_of_now();
        self.run(async move { api.login_options().await })
    }

    fn start_registering(
        &self,
        email: String,
        link: Option<RegistrationLinkToken>,
    ) -> Reply<ProofStarted> {
        let api = self.api.as_of_now();
        self.run(async move { api.start_registering(email, link).await })
    }

    fn start_password_reset(&self, email: String) -> Reply<ProofStarted> {
        let api = self.api.as_of_now();
        self.run(async move { api.start_password_reset(email).await })
    }

    fn prove(&self, proof: ProofToken, code: MailCode) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.prove(proof, code).await })
    }

    fn send_code_again(&self, proof: ProofToken) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.send_code_again(proof).await })
    }

    fn register(
        &self,
        proof: ProofToken,
        display_name: String,
        password: Password,
    ) -> Reply<Account> {
        let api = self.api.as_of_now();
        self.run(async move { api.register(proof, display_name, password).await })
    }

    fn reset_password(&self, proof: ProofToken, password: Password) -> Reply<Account> {
        let api = self.api.as_of_now();
        self.run(async move { api.reset_password(proof, password).await })
    }

    fn start_new_email(&self, email: String, current: Option<Password>) -> Reply<ProofStarted> {
        let api = self.api.as_of_now();
        self.run(async move { api.start_new_email(email, current).await })
    }

    fn finish_new_email(&self, proof: ProofToken, code: Option<MailCode>) -> Reply<Account> {
        let api = self.api.as_of_now();
        self.run(async move { api.finish_new_email(proof, code).await })
    }

    fn log_out(&self) -> Reply<()> {
        let Some(login) = self.api.log_out() else {
            return Box::pin(ready(Ok(())));
        };
        let api = self.api.as_of_now();
        self.run(async move { api.end_login(login).await })
    }

    fn account(&self) -> Reply<Account> {
        let api = self.api.as_of_now();
        self.run(async move { api.account().await })
    }

    fn rename(&self, display_name: String) -> Reply<Account> {
        let api = self.api.as_of_now();
        self.run(async move { api.rename(display_name).await })
    }

    fn change_password(&self, current: Password, new: Password) -> Reply<Account> {
        let api = self.api.as_of_now();
        self.run(async move { api.change_password(current, new).await })
    }

    fn logins(&self) -> Reply<Vec<LoginEntry>> {
        let api = self.api.as_of_now();
        self.run(async move { api.logins().await })
    }

    fn end_login(&self, login: LoginId) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.end_other_login(&login).await })
    }

    fn end_other_logins(&self) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.end_other_logins().await })
    }

    fn web_address(&self) -> Reply<Url> {
        let api = self.api.as_of_now();
        self.run(async move { api.web_address().await })
    }

    fn services(&self, of: ServicesOf) -> Reply<ServiceSettings> {
        let api = self.api.as_of_now();
        self.run(async move {
            match of {
                ServicesOf::Own => api.own_services().await,
                ServicesOf::Everybody => api.services().await,
            }
        })
    }

    fn set_service(
        &self,
        of: ServicesOf,
        change: ServiceChange,
        by: Password,
    ) -> Reply<ServiceSettings> {
        let api = self.api.as_of_now();
        self.run(async move {
            match change {
                ServiceChange::Speech(setting) => {
                    let change = SpeechChange {
                        setting,
                        current_password: by,
                        mark: None,
                    };
                    match of {
                        ServicesOf::Own => api.set_own_speech(change).await,
                        ServicesOf::Everybody => api.set_speech(change).await,
                    }
                }
                ServiceChange::Summary(setting) => {
                    let change = SummaryChange {
                        setting,
                        current_password: by,
                        mark: None,
                    };
                    match of {
                        ServicesOf::Own => api.set_own_summary(change).await,
                        ServicesOf::Everybody => api.set_summary(change).await,
                    }
                }
            }
        })
    }

    fn try_key(&self, of: ServicesOf, kind: ServiceKind) -> Reply<KeyTestResult> {
        let api = self.api.as_of_now();
        self.run(async move {
            let answer = match (of, kind) {
                (ServicesOf::Own, ServiceKind::Speech) => api.try_own_speech().await,
                (ServicesOf::Own, ServiceKind::Summary) => api.try_own_summary().await,
                (ServicesOf::Everybody, ServiceKind::Speech) => api.try_speech().await,
                (ServicesOf::Everybody, ServiceKind::Summary) => api.try_summary().await,
            };
            Ok(answer?.result)
        })
    }

    fn accounts(&self) -> Reply<Vec<ManagedAccount>> {
        let api = self.api.as_of_now();
        self.run(async move { api.accounts().await })
    }

    fn change_account(
        &self,
        account: AccountId,
        change: AccountChange,
        by: Option<Password>,
    ) -> Reply<ManagedAccount> {
        let api = self.api.as_of_now();
        self.run(async move { api.change_account(&account, change.request(by)).await })
    }

    fn registering(&self) -> Reply<RegisteringSettings> {
        let api = self.api.as_of_now();
        self.run(async move { api.registering().await })
    }

    fn set_registering(&self, change: RegisteringChange) -> Reply<RegisteringSettings> {
        let api = self.api.as_of_now();
        self.run(async move { api.set_registering(&change).await })
    }

    fn registration_links(&self) -> Reply<Vec<RegistrationLinkEntry>> {
        let api = self.api.as_of_now();
        self.run(async move { api.registration_links().await })
    }

    fn make_registration_link(&self, max_uses: u32) -> Reply<RegistrationLinkCreated> {
        let api = self.api.as_of_now();
        self.run(async move { api.make_registration_link(max_uses).await })
    }

    fn end_registration_link(&self, link: RegistrationLinkId) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.end_registration_link(&link).await })
    }

    fn meetings(&self, count: usize) -> Reply<MeetingList> {
        let api = self.api.as_of_now();
        self.run(async move { api.meetings(count.min(MOST_MEETINGS)).await })
    }

    fn people(&self) -> Reply<Vec<KnownPerson>> {
        let api = self.api.as_of_now();
        self.run(async move { api.people().await })
    }

    fn create(&self, meeting: CreateRoomRequest) -> Reply<Meeting> {
        let api = self.api.as_of_now();
        self.run(async move { api.create(&meeting).await })
    }

    fn meeting(&self, room: RoomId) -> Reply<Meeting> {
        let api = self.api.as_of_now();
        self.run(async move { api.meeting(&room).await })
    }

    fn change(&self, room: RoomId, change: MeetingChange) -> Reply<Meeting> {
        let api = self.api.as_of_now();
        self.run(async move {
            match change {
                MeetingChange::GuestEntry(guest_entry) => {
                    api.set_guest_entry(&room, guest_entry).await
                }
                MeetingChange::Invite { email, co_host } => {
                    let address = InvitedAddress { email, co_host };
                    api.invite_address(&room, &address).await
                }
                MeetingChange::CoHost { id, co_host } => api.set_co_host(&room, &id, co_host).await,
                MeetingChange::Uninvite(id) => api.uninvite(&room, &id).await,
                MeetingChange::RecordingAccess(access) => {
                    api.set_recording_access(&room, access).await?;
                    // The only change whose answer is not the meeting.
                    api.meeting(&room).await
                }
                MeetingChange::NewLink => api.replace_invite(&room).await,
            }
        })
    }

    fn invite(&self, invite: InviteToken) -> Reply<InviteInfo> {
        let api = self.api.as_of_now();
        self.run(async move { api.invite(&invite).await })
    }

    fn ask(&self, invite: InviteToken, display_name: String) -> Reply<RequestToken> {
        let api = self.api.as_of_now();
        self.run(async move { api.ask(&invite, display_name).await })
    }

    fn check(&self, invite: InviteToken, request: RequestToken) -> Reply<EntryAnswer> {
        let api = self.api.as_of_now();
        self.run(async move { api.check(&invite, request).await })
    }

    fn withdraw(&self, invite: InviteToken, request: RequestToken) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.withdraw(&invite, request).await })
    }

    fn join(
        &self,
        invite: InviteToken,
        display_name: String,
        request: Option<RequestToken>,
        choices: Choices,
        knows_of_recording: bool,
    ) -> Entry {
        let api = self.api.as_of_now();
        let admission = async move { Ok(api.join(&invite, display_name, request).await?) };
        self.enter(admission, choices, None, knows_of_recording)
    }

    fn rejoin(&self, lost: LostCall, knows_of_recording: bool) -> Entry {
        let api = self.api.as_of_now();
        let (choices, stay) = (lost.choices.clone(), lost.stay);
        let admission = async move {
            let RoomAccess { room, session } = &lost.access;
            let admitted = api.rejoin(room, session).await;
            admitted.map_err(|failure| NotJoined::after_rejoin(failure, lost))
        };
        self.enter(admission, choices, stay, knows_of_recording)
    }

    fn identify(&self, access: RoomAccess) -> Reply<Role> {
        let api = self.api.as_of_now();
        self.run(async move {
            // Its token for the media room stays unused. Connecting with it would end the call that we are in.
            let (joined, _) = api.rejoin(&access.room, &access.session).await?;
            Ok(joined.role)
        })
    }

    fn requests(&self, room: RoomId) -> Reply<Vec<EntryRequest>> {
        let api = self.api.as_of_now();
        self.run(async move { api.requests(&room).await })
    }

    fn answer(&self, room: RoomId, decision: EntryDecision) -> Reply<Vec<EntryRequest>> {
        let api = self.api.as_of_now();
        self.run(async move { api.answer_requests(&room, &decision).await })
    }

    fn remove(&self, room: RoomId, removal: RemovalRequest) -> Reply<Meeting> {
        let api = self.api.as_of_now();
        self.run(async move { api.remove(&room, &removal).await })
    }

    fn record(&self, access: RoomAccess, request: RecordingRequest) -> Reply<RecordingState> {
        let api = self.api.as_of_now();
        self.run(async move {
            let RoomAccess { room, session } = &access;
            match request {
                RecordingRequest::Start(mode) => api.start_recording(room, session, mode).await,
                RecordingRequest::Stop => api.stop_recording(room, session).await,
            }
        })
    }

    fn recordings(&self, of: RecordingsOf) -> Reply<RecordingList> {
        let api = self.api.as_of_now();
        self.run(async move { api.recordings(&of).await })
    }

    fn file(&self, of: FileOf, part: Range<u64>) -> Reply<FileStream> {
        let api = self.api.as_of_now();
        self.run(async move { api.file(&of, part).await })
    }

    fn transcript(&self, of: TextsOf) -> Reply<Transcript> {
        let api = self.api.as_of_now();
        self.run(async move { api.transcript(&of).await })
    }

    fn make_transcript(&self, of: TextsOf, order: MakeTranscriptRequest) -> Reply<RecordingTexts> {
        let api = self.api.as_of_now();
        self.run(async move { api.make_transcript(&of, &order).await })
    }

    fn retry_transcript(&self, of: TextsOf, order: TextOrder) -> Reply<RecordingTexts> {
        let api = self.api.as_of_now();
        self.run(async move { api.retry_transcript(&of, &order).await })
    }

    fn stop_transcript(&self, of: TextsOf) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.stop_transcript(&of).await })
    }

    fn delete_transcript(&self, of: TextsOf) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.delete_transcript(&of).await })
    }

    fn correct_lines(&self, of: TextsOf, corrections: CorrectionRequest) -> Reply<Corrected> {
        let api = self.api.as_of_now();
        self.run(async move { api.correct_lines(&of, &corrections).await })
    }

    fn make_summary(&self, of: TextsOf, order: TextOrder) -> Reply<RecordingTexts> {
        let api = self.api.as_of_now();
        self.run(async move { api.make_summary(&of, &order).await })
    }

    fn stop_summary(&self, of: TextsOf) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.stop_summary(&of).await })
    }

    fn delete_summary(&self, of: TextsOf) -> Reply<()> {
        let api = self.api.as_of_now();
        self.run(async move { api.delete_summary(&of).await })
    }

    fn transcript_file(&self, of: TextsOf, utc_offset: i32) -> Reply<TextFile> {
        let api = self.api.as_of_now();
        self.run(async move { api.transcript_file(&of, utc_offset).await })
    }

    fn leave(&self) -> LocalBoxFuture<'static, ()> {
        self.calls.send_replace(());
        let calls = self.calls.clone();
        Box::pin(async move { calls.closed().await })
    }
}
