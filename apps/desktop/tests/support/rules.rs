//! What the server refuses, and to whom. The fake server has to give the same answers as the real one, so both get the
//! same questions: the fake one in `tests/ui.rs`, the real one in `tests/live/accounts.rs`.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{Backend, MeetingChange, RecordingRequest, RoomAccess};
use clowdermeet_protocol::{
    AccountId, EntryAnswer, EntryDecision, ErrorCode, GuestEntry, InviteToken, ParticipantId,
    RecordingAccess, RemovalRequest, RequestToken, Role, RoomId,
};

/// Somebody in the call of a meeting whose guest entry is `ask`. It is not being recorded.
pub struct Seat<'a> {
    pub backend: &'a dyn Backend,
    pub role: Role,
    pub access: RoomAccess,
    pub invite: InviteToken,
    /// The host is in the call too, and may be the same person.
    pub host: ParticipantId,
}

impl Seat<'_> {
    /// Changes nothing but the link, if the role is enough for that.
    pub async fn follows_the_rules(self) {
        self.about_the_meeting().await;
        self.about_coming_in().await;
        self.about_the_link().await;
    }

    async fn about_the_meeting(&self) {
        let is_logged_in = self.backend.account().await.is_ok();
        // Whatever the session is, only a login gives more than a guest's role.
        let if_role = |is_enough: bool, otherwise| match is_enough {
            _ if !is_logged_in => Some(ErrorCode::LoginRequired),
            true => otherwise,
            false => Some(ErrorCode::Forbidden),
        };
        let lets_in = self.role.can_manage_entry();
        let is_host = self.role.can_change_recording_access();
        let nobody = || AccountId("nobody".into());
        let invite = MeetingChange::Invite {
            account: nobody(),
            co_host: false,
        };
        for (change, refusal) in [
            (
                MeetingChange::GuestEntry(GuestEntry::Ask),
                if_role(lets_in, None),
            ),
            (invite, if_role(is_host, Some(ErrorCode::InvalidRequest))),
            (MeetingChange::Uninvite(nobody()), if_role(is_host, None)),
            (
                MeetingChange::RecordingAccess(RecordingAccess::Hosts),
                if_role(is_host, None),
            ),
        ] {
            let answer = self.backend.change(self.room(), change.clone()).await;
            self.expect(&change, answer, refusal);
        }
        let elsewhere = RoomId("elsewhere".into());
        let answer = self.backend.meeting(elsewhere).await;
        self.expect("another meeting", answer, if_role(false, None));

        let answer = self.backend.requests(self.room()).await;
        self.expect("who asks to come in", answer, if_role(lets_in, None));
        let decision = EntryDecision {
            requests: Vec::new(),
            let_in: true,
        };
        let answer = self.backend.answer(self.room(), decision).await;
        self.expect("letting in", answer, if_role(lets_in, None));
        for (person, refusal) in [
            (self.host.clone(), ErrorCode::Forbidden),
            (ParticipantId("nobody".into()), ErrorCode::NotFound),
        ] {
            let removal = RemovalRequest {
                participant_id: person,
                guest_entry: None,
            };
            let answer = self.backend.remove(self.room(), removal).await;
            self.expect("taking out", answer, if_role(lets_in, Some(refusal)));
        }

        // The session is enough for a guest to be known here.
        let refusal = (!self.role.can_control_recording()).then_some(ErrorCode::Forbidden);
        let stopping = self
            .backend
            .record(self.access.clone(), RecordingRequest::Stop);
        self.expect("recording", stopping.await, refusal);
        let role = self.backend.identify(self.access.clone()).await;
        assert_eq!(role, Ok(self.role));
    }

    async fn about_coming_in(&self) {
        let is_guest = self.role == Role::Guest;
        let longest = "あ".repeat(64);
        let too_long = Some(ErrorCode::InvalidRequest);
        let asking = self.ask(&format!("{longest}い")).await;
        self.expect("asking with a name that is too long", asking, too_long);
        let asking = self.ask(&longest).await;
        if let Ok(request) = &asking {
            assert_eq!(self.check(request).await, Ok(EntryAnswer::Waiting));
            let withdrawing = self.backend.withdraw(self.invite.clone(), request.clone());
            assert_eq!(withdrawing.await, Ok(()));
            assert_eq!(self.check(request).await, Ok(EntryAnswer::Ended));
        }
        let refusal = (!is_guest).then_some(ErrorCode::Conflict);
        self.expect("asking", asking, refusal);

        let made_up = RequestToken("made-up".into());
        let expected = match is_guest {
            true => EntryAnswer::Ended,
            false => EntryAnswer::LetIn {
                recording_active: false,
            },
        };
        assert_eq!(self.check(&made_up).await, Ok(expected), "{:?}", self.role);
        if is_guest {
            assert_eq!(self.join(&made_up).await, ErrorCode::MustAsk);
        }
    }

    async fn about_the_link(&self) {
        let change = MeetingChange::NewLink;
        let answer = self.backend.change(self.room(), change).await;
        let is_replaced = answer.is_ok();
        assert_eq!(is_replaced, self.role.can_manage_entry(), "{answer:?}");
        let looking = self.backend.invite(self.invite.clone()).await;
        if !is_replaced {
            assert_eq!(looking.map(|info| info.role), Ok(self.role));
            return;
        }
        let gone = Some(ErrorCode::NotFound);
        self.expect("the old link", looking, gone);
        self.expect("asking with it", self.ask("参加者F").await, gone);
        let request = RequestToken("made-up".into());
        self.expect("checking with it", self.check(&request).await, gone);
        assert_eq!(self.join(&request).await, ErrorCode::NotFound);
        let withdrawing = self.backend.withdraw(self.invite.clone(), request);
        self.expect("withdrawing with it", withdrawing.await, gone);
    }

    fn room(&self) -> RoomId {
        self.access.room.clone()
    }

    async fn ask(&self, name: &str) -> Result<RequestToken, Failure> {
        self.backend.ask(self.invite.clone(), name.into()).await
    }

    async fn check(&self, request: &RequestToken) -> Result<EntryAnswer, Failure> {
        let (invite, request) = (self.invite.clone(), request.clone());
        self.backend.check(invite, request).await
    }

    /// Why it does not work.
    async fn join(&self, request: &RequestToken) -> ErrorCode {
        let (invite, request) = (self.invite.clone(), Some(request.clone()));
        let joining = self.backend.join(invite, "参加者F".into(), request, false);
        match joining.await.map_err(|not_joined| not_joined.failure) {
            Err(Failure::Refused(code)) => code,
            Err(failure) => panic!("{failure}"),
            Ok(_) => panic!("{:?} came in", self.role),
        }
    }

    #[track_caller]
    fn expect<T>(
        &self,
        what: impl std::fmt::Debug,
        answer: Result<T, Failure>,
        refusal: Option<ErrorCode>,
    ) {
        let answer = answer.map(|_| ());
        let expected = refusal.map_or(Ok(()), |code| Err(Failure::Refused(code)));
        assert_eq!(answer, expected, "{what:?} as {:?}", self.role);
    }
}
