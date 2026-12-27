//! What the server refuses, and to whom. The fake server has to give the same answers as the real one, so both get the
//! same questions: the fake one in `tests/ui/pages.rs`, the real one in `tests/live/accounts.rs`.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{
    Backend, FileOf, MeetingChange, RecordingRequest, RecordingsOf, RoomAccess,
};
use clowdermeet_desktop::call::Choices;
use clowdermeet_protocol::{
    AccountId, CreateAccountRequest, EntryAnswer, EntryDecision, ErrorCode, GuestEntry,
    InviteToken, LoginId, ParticipantId, Password, RecordingAccess, RecordingId, RemovalRequest,
    RequestToken, Role, RoomId, SessionToken, UpdateAccountRequest,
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
        self.about_the_account().await;
        self.about_the_accounts().await;
        self.about_recordings().await;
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

    async fn about_the_account(&self) {
        let is_logged_in = self.backend.account().await.is_ok();
        assert_eq!(self.backend.has_login(), is_logged_in);
        let for_account = |otherwise| match is_logged_in {
            true => otherwise,
            false => Some(ErrorCode::LoginRequired),
        };
        let empty = self.backend.rename(" ".into()).await;
        self.expect(
            "a name of nothing",
            empty,
            for_account(Some(ErrorCode::InvalidRequest)),
        );
        let logins = self.backend.logins().await;
        if let Ok(logins) = &logins {
            let current = logins.iter().filter(|login| login.current);
            assert_eq!(current.count(), 1, "{logins:?}");
        }
        self.expect("the logins", logins, for_account(None));
        let ending = self.backend.end_login(LoginId("nobody".into())).await;
        let gone = for_account(Some(ErrorCode::NotFound));
        self.expect("a login that has ended", ending, gone);
        let [wrong, new] = ["not the password of anybody", "nine quiet otters swim"]
            .map(|text| Password(text.into()));
        let changing = self.backend.change_password(wrong, new).await;
        let refused = for_account(Some(ErrorCode::LoginFailed));
        self.expect("a password that is wrong", changing, refused);
    }

    /// Only an administrator gets further than this.
    async fn about_the_accounts(&self) {
        let account = self.backend.account().await;
        let own = account.as_ref().map(|account| account.id.clone());
        let own = own.unwrap_or(AccountId("nobody".into()));
        let for_admin = |otherwise| match &account {
            Err(_) => Some(ErrorCode::LoginRequired),
            Ok(account) if !account.is_admin => Some(ErrorCode::Forbidden),
            Ok(_) => otherwise,
        };
        let conflict = for_admin(Some(ErrorCode::Conflict));
        let accounts = self.backend.accounts().await;
        self.expect("the accounts", accounts, for_admin(None));
        let nobody = CreateAccountRequest {
            email: "nobody".into(),
            display_name: "参加者F".into(),
        };
        let invalid = for_admin(Some(ErrorCode::InvalidRequest));
        let creating = self.backend.create_account(nobody).await;
        self.expect("an account without an address", creating, invalid);
        // Nobody can lock themselves out, or give themselves another password without the present one.
        let stopping = UpdateAccountRequest {
            email: "a@example.com".into(),
            display_name: "参加者A".into(),
            disabled: true,
        };
        let changing = self.backend.change_account(own.clone(), stopping).await;
        self.expect("stopping the own account", changing, conflict);
        let link = self.backend.password_link(own).await;
        self.expect("a password link for the own account", link, conflict);
        let unknown = for_admin(Some(ErrorCode::NotFound));
        let link = self.backend.password_link(AccountId("nobody".into())).await;
        self.expect("a password link for nobody", link, unknown);
    }

    /// Only the hosts may see them.
    async fn about_recordings(&self) {
        let is_logged_in = self.backend.account().await.is_ok();
        let may_see = self.role.can_see_recordings(RecordingAccess::Hosts);
        let refusal = (!may_see).then_some(ErrorCode::Forbidden);
        let of = |room, session| self.backend.recordings(RecordingsOf { room, session });
        let session = Some(self.access.session.clone());
        let list = of(self.room(), session.clone()).await;
        self.expect("the recordings", list, refusal);
        // Somebody who is not in the call. Then only the login counts.
        for nobody in [None, Some(SessionToken("made-up".into()))] {
            let refusal = match is_logged_in {
                true => refusal,
                false => Some(ErrorCode::Unauthorized),
            };
            let list = of(self.room(), nobody).await;
            self.expect("the recordings from outside", list, refusal);
        }
        let elsewhere = of(RoomId("elsewhere".into()), session.clone()).await;
        let forbidden = Some(ErrorCode::Forbidden);
        self.expect("the recordings of another meeting", elsewhere, forbidden);
        let of = FileOf {
            recording: RecordingId("nothing".into()),
            name: "mixed.wav".into(),
            session,
        };
        let file = self.backend.file(of, 0..1).await;
        self.expect("a file of no recording", file, Some(ErrorCode::NotFound));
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
        let (name, choices) = ("参加者F".into(), Choices::default());
        let joining = self.backend.join(invite, name, request, choices, false);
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
