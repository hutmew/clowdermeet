//! What the UI can ask for. The UI only sees the trait, so that it can be tested without a server.

use std::future::Future;

use clowdermeet_protocol::{
    InviteInfo, InviteToken, JoinResponse, RecordingMode, RecordingState, Role, RoomId,
    SessionToken,
};
use futures_util::future::LocalBoxFuture;
use tokio::sync::watch;

use crate::api::{Api, Failure, ServerClock};
use crate::call::{self, AudioMode, Call, CallError};
use crate::permission::{Permission, ask_for_microphone};

pub type Reply<T> = LocalBoxFuture<'static, Result<T, Failure>>;

pub trait Backend {
    fn invite(&self, invite: InviteToken) -> Reply<InviteInfo>;
    fn join(&self, invite: InviteToken, display_name: String) -> Reply<Joined>;
    /// Comes back as the same participant, and a recording goes on in the same audio file.
    fn rejoin(&self, lost: LostCall) -> Reply<Joined>;
    fn record(&self, access: RoomAccess, request: RecordingRequest) -> Reply<RecordingState>;
    /// Ends every call and resolves once the others can see that we are gone.
    fn leave(&self) -> LocalBoxFuture<'static, ()>;
}

pub struct Joined {
    pub room_title: String,
    pub role: Role,
    pub access: RoomAccess,
    pub clock: ServerClock,
    pub call: Call,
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

    fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, Failure>> + Send + 'static,
    ) -> Reply<T> {
        let work = self.runtime.spawn(work);
        Box::pin(async move {
            work.await.unwrap_or_else(|error| {
                tracing::error!(%error, "background work ended early");
                Err(CallError::Other.into())
            })
        })
    }

    /// `admission` is the question to the server that lets us in.
    fn enter(
        &self,
        admission: impl Future<Output = Result<(JoinResponse, ServerClock), Failure>> + Send + 'static,
        muted: bool,
    ) -> Reply<Joined> {
        let audio = self.audio;
        let leave = self.calls.subscribe();
        self.run(async move {
            let (joined, clock) = admission.await?;
            let permission = match audio {
                AudioMode::Devices => ask_for_microphone(),
                AudioMode::Synthetic => watch::Sender::new(Permission::Granted).subscribe(),
            };
            let call = call::connect(&joined, audio, muted, permission, leave).await?;
            Ok(Joined {
                room_title: joined.room_title,
                role: joined.role,
                access: RoomAccess {
                    room: joined.room_id,
                    session: joined.session_token,
                },
                clock,
                call,
            })
        })
    }
}

impl Backend for Online {
    fn invite(&self, invite: InviteToken) -> Reply<InviteInfo> {
        let api = self.api.clone();
        self.run(async move { api.invite(&invite).await })
    }

    fn join(&self, invite: InviteToken, display_name: String) -> Reply<Joined> {
        let api = self.api.clone();
        self.enter(async move { api.join(&invite, display_name).await }, false)
    }

    fn rejoin(&self, lost: LostCall) -> Reply<Joined> {
        let api = self.api.clone();
        let RoomAccess { room, session } = lost.access;
        let admission = async move { api.rejoin(&room, &session).await };
        self.enter(admission, lost.muted)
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
