//! What the UI can ask for. The UI only sees the trait, so that it can be tested without a server.

use std::future::{Future, ready};

use clowdermeet_protocol::{
    Account, AccountId, AppLoginResponse, CreateRoomRequest, EntryAnswer, EntryDecision,
    EntryRequest, ErrorCode, GuestEntry, InviteInfo, InviteToken, JoinResponse, LoginToken,
    Meeting, MeetingList, Person, RecordingAccess, RecordingMode, RecordingState, RemovalRequest,
    RequestToken, Role, RoomId, SessionToken,
};
use futures_util::future::LocalBoxFuture;
use reqwest::Url;
use tokio::sync::{oneshot, watch};
use tokio::task::{JoinError, JoinSet};

use crate::api::{Api, EndedLogin, Failure, ServerClock};
use crate::call::{self, AudioMode, Call, CallError};
use crate::login::{self, Listener};
use crate::permission::{Permission, ask_for_microphone};

/// The question goes out at once, and it goes on if this is dropped.
pub type Reply<T> = LocalBoxFuture<'static, Result<T, Failure>>;

/// The server does not give a longer list of meetings than this.
pub const MOST_MEETINGS: usize = 500;

pub trait Backend {
    /// False if anybody on the way to the server could read a login. Then `start_login` and `resume_login` fail
    /// with `Failure::NotEncrypted`, whose text says so.
    fn offers_login(&self) -> bool;
    /// Gets ready for the browser to come back with a login. Opens nothing by itself.
    fn start_login(&self) -> Reply<LoginAttempt>;
    /// Goes on with the login of the last time. Every request carries it from this call on, and goes on doing so
    /// unless the server does not know it: `login_required`.
    fn resume_login(&self, login: LoginToken) -> Reply<Account>;
    /// Ends the login. No request carries it from this call on, whatever the answer is.
    fn log_out(&self) -> Reply<()>;
    /// Whose login the requests carry. Refused with `login_required` without one that works.
    fn account(&self) -> Reply<Account>;
    /// Where the pages for the browser are. It is always http or https.
    fn web_address(&self) -> Reply<Url>;

    /// Those of the account, the last used first, `MOST_MEETINGS` at most.
    fn meetings(&self, count: usize) -> Reply<MeetingList>;
    /// Everybody whom the account can invite.
    fn people(&self) -> Reply<Vec<Person>>;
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
    /// Ends every call and resolves once the others can see that we are gone.
    fn leave(&self) -> LocalBoxFuture<'static, ()>;
}

/// Somebody is about to log in in their browser.
pub struct LoginAttempt {
    /// The page to open.
    pub page: Url,
    /// Ends when the browser comes back, or after five minutes with `Failure::LoginTooLate`. From then on every
    /// request carries the new login, and one from before has ended. Dropping it gives up and closes the port.
    pub login: Reply<AppLoginResponse>,
}

/// One change of a meeting. Each is saved by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetingChange {
    GuestEntry(GuestEntry),
    /// Puts somebody on the list of invited people, or changes their mark.
    Invite {
        account: AccountId,
        co_host: bool,
    },
    Uninvite(AccountId),
    RecordingAccess(RecordingAccess),
    /// The old link stops working.
    NewLink,
}

/// How coming into a call ends. If this is dropped before the server has let us in, it ends there: nobody is asked
/// for the microphone, and nobody in the call sees us. A connection that is under way goes on, and the call ends as
/// soon as there is one.
pub type Entry = LocalBoxFuture<'static, Result<Joined, NotJoined>>;

pub struct Joined {
    pub room_title: String,
    /// The one at this moment. Later our own `Member` has it.
    pub role: Role,
    /// Name of the account, if the server knows our login.
    pub logged_in_as: Option<String>,
    pub access: RoomAccess,
    pub clock: ServerClock,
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
    /// Whoever had muted themselves must not be on air when they come back.
    pub muted: bool,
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
    audio: AudioMode,
    /// Each call holds a receiver until it is over, from the moment when somebody asks to join. A
    /// change tells them all to end.
    calls: watch::Sender<()>,
}

impl Online {
    pub fn new(runtime: tokio::runtime::Handle, api: Api, audio: AudioMode) -> Self {
        Self {
            runtime,
            api,
            audio,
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
        muted: bool,
        knows_of_recording: bool,
    ) -> Entry {
        let audio = self.audio;
        let leave = self.calls.subscribe();
        let (wanted, given_up) = oneshot::channel::<()>();
        let entering = self.run(async move {
            let (joined, clock) = tokio::select! {
                biased;
                // Nobody is there any more to hear it.
                _ = given_up => return Err(Failure::from(CallError::Other).into()),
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
                    muted,
                }),
            };
            if joined.recording.is_active() && !knows_of_recording {
                return Err(not_joined(Failure::Recorded));
            }
            let permission = match audio {
                AudioMode::Devices => ask_for_microphone(),
                AudioMode::Synthetic => watch::Sender::new(Permission::Granted).subscribe(),
            };
            let call = call::connect(&joined, audio, muted, permission, leave).await;
            let call = call.map_err(|error| not_joined(error.into()))?;
            Ok(Joined {
                room_title: joined.room_title,
                role: joined.role,
                logged_in_as: joined.logged_in_as,
                access,
                clock,
                call,
            })
        });
        Box::pin(async move {
            let _wanted = wanted;
            entering.await
        })
    }
}

fn ended_early(error: JoinError) -> Failure {
    tracing::error!(%error, "background work ended early");
    CallError::Other.into()
}

fn refuse<T: 'static>(failure: Failure) -> Reply<T> {
    Box::pin(ready(Err(failure)))
}

/// Nobody waits for the answer. The person can also end the login in the browser, in their settings.
async fn end_login(api: Api, login: EndedLogin) {
    if let Err(error) = api.end_login(login).await {
        tracing::warn!(%error, "the server still knows the old login");
    }
}

impl Backend for Online {
    fn offers_login(&self) -> bool {
        self.api.keeps_secrets()
    }

    fn start_login(&self) -> Reply<LoginAttempt> {
        if !self.offers_login() {
            return refuse(Failure::NotEncrypted);
        }
        let api = self.api.clone();
        let opening: Reply<_> = self.run(async move {
            let pages = api.web_address().await?;
            let listener = Listener::open().await.map_err(|error| {
                tracing::error!(%error, "the browser has no way back to us");
                Failure::from(CallError::Other)
            })?;
            Ok((listener.page(&pages), listener))
        });
        let (api, runtime) = (self.api.clone(), self.runtime.clone());
        Box::pin(async move {
            let (page, listener) = opening.await?;
            // Ends its work when it is dropped, other than a task that was only spawned.
            let mut waiting = JoinSet::new();
            waiting.spawn_on(listener.wait(api.clone(), login::TIME_LIMIT), &runtime);
            let login = async move {
                let answer = waiting.join_next().await.expect("it was spawned just now");
                let login = answer.unwrap_or_else(|error| Err(ended_early(error)))?;
                if let Some(old) = api.log_in(&login.login_token)? {
                    runtime.spawn(end_login(api, old));
                }
                Ok(login)
            };
            Ok(LoginAttempt {
                page,
                login: Box::pin(login),
            })
        })
    }

    fn resume_login(&self, login: LoginToken) -> Reply<Account> {
        if let Err(failure) = self.api.log_in(&login) {
            return refuse(failure);
        }
        let api = self.api.clone();
        self.run(async move {
            let account = api.account().await;
            if account == Err(Failure::Refused(ErrorCode::LoginRequired)) {
                api.forget_login(&login);
            }
            account
        })
    }

    fn log_out(&self) -> Reply<()> {
        let Some(login) = self.api.log_out() else {
            return Box::pin(ready(Ok(())));
        };
        let api = self.api.clone();
        self.run(async move { api.end_login(login).await })
    }

    fn account(&self) -> Reply<Account> {
        let api = self.api.clone();
        self.run(async move { api.account().await })
    }

    fn web_address(&self) -> Reply<Url> {
        let api = self.api.clone();
        self.run(async move { api.web_address().await })
    }

    fn meetings(&self, count: usize) -> Reply<MeetingList> {
        let api = self.api.clone();
        self.run(async move { api.meetings(count.min(MOST_MEETINGS)).await })
    }

    fn people(&self) -> Reply<Vec<Person>> {
        let api = self.api.clone();
        self.run(async move { api.people().await })
    }

    fn create(&self, meeting: CreateRoomRequest) -> Reply<Meeting> {
        let api = self.api.clone();
        self.run(async move { api.create(&meeting).await })
    }

    fn meeting(&self, room: RoomId) -> Reply<Meeting> {
        let api = self.api.clone();
        self.run(async move { api.meeting(&room).await })
    }

    fn change(&self, room: RoomId, change: MeetingChange) -> Reply<Meeting> {
        let api = self.api.clone();
        self.run(async move {
            match change {
                MeetingChange::GuestEntry(guest_entry) => {
                    api.set_guest_entry(&room, guest_entry).await
                }
                MeetingChange::Invite { account, co_host } => {
                    api.invite_account(&room, &account, co_host).await
                }
                MeetingChange::Uninvite(account) => api.uninvite_account(&room, &account).await,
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
        let api = self.api.clone();
        self.run(async move { api.invite(&invite).await })
    }

    fn ask(&self, invite: InviteToken, display_name: String) -> Reply<RequestToken> {
        let api = self.api.clone();
        self.run(async move { api.ask(&invite, display_name).await })
    }

    fn check(&self, invite: InviteToken, request: RequestToken) -> Reply<EntryAnswer> {
        let api = self.api.clone();
        self.run(async move { api.check(&invite, request).await })
    }

    fn withdraw(&self, invite: InviteToken, request: RequestToken) -> Reply<()> {
        let api = self.api.clone();
        self.run(async move { api.withdraw(&invite, request).await })
    }

    fn join(
        &self,
        invite: InviteToken,
        display_name: String,
        request: Option<RequestToken>,
        knows_of_recording: bool,
    ) -> Entry {
        let api = self.api.clone();
        let admission = async move { Ok(api.join(&invite, display_name, request).await?) };
        self.enter(admission, false, knows_of_recording)
    }

    fn rejoin(&self, lost: LostCall, knows_of_recording: bool) -> Entry {
        let api = self.api.clone();
        let muted = lost.muted;
        let admission = async move {
            let RoomAccess { room, session } = &lost.access;
            let admitted = api.rejoin(room, session).await;
            admitted.map_err(|failure| NotJoined::after_rejoin(failure, lost))
        };
        self.enter(admission, muted, knows_of_recording)
    }

    fn identify(&self, access: RoomAccess) -> Reply<Role> {
        let api = self.api.clone();
        self.run(async move {
            // Its token for the media room stays unused. Connecting with it would end the call that we are in.
            let (joined, _) = api.rejoin(&access.room, &access.session).await?;
            Ok(joined.role)
        })
    }

    fn requests(&self, room: RoomId) -> Reply<Vec<EntryRequest>> {
        let api = self.api.clone();
        self.run(async move { api.requests(&room).await })
    }

    fn answer(&self, room: RoomId, decision: EntryDecision) -> Reply<Vec<EntryRequest>> {
        let api = self.api.clone();
        self.run(async move { api.answer_requests(&room, &decision).await })
    }

    fn remove(&self, room: RoomId, removal: RemovalRequest) -> Reply<Meeting> {
        let api = self.api.clone();
        self.run(async move { api.remove(&room, &removal).await })
    }

    fn record(&self, access: RoomAccess, request: RecordingRequest) -> Reply<RecordingState> {
        let api = self.api.clone();
        self.run(async move {
            let RoomAccess { room, session } = &access;
            match request {
                RecordingRequest::Start(mode) => api.start_recording(room, session, mode).await,
                RecordingRequest::Stop => api.stop_recording(room, session).await,
            }
        })
    }

    fn leave(&self) -> LocalBoxFuture<'static, ()> {
        self.calls.send_replace(());
        let calls = self.calls.clone();
        Box::pin(async move { calls.closed().await })
    }
}
