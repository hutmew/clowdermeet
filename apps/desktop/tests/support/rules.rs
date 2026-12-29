//! What the server refuses, and to whom. The fake server has to give the same answers as the real one, so both get the
//! same questions: the fake one in `tests/ui/pages.rs`, the real one in `tests/live/accounts.rs`.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{
    AccountChange, Backend, FileOf, MeetingChange, RecordingRequest, RecordingsOf, RoomAccess,
    ServiceChange, ServiceKind, ServicesOf, TextsOf,
};
use clowdermeet_desktop::call::Choices;
use clowdermeet_protocol::{
    AccountId, Correction, CorrectionRequest, EntryAnswer, EntryDecision, ErrorCode, GuestEntry,
    InviteToken, InvitedId, LineId, LoginId, MakeTranscriptRequest, NewSpeech, ParticipantId,
    Password, RecordingAccess, RecordingId, RemovalRequest, RequestToken, Role, RoomId,
    SessionToken, SpeechService, TextOrder, TextService, TextServices,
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
        self.about_services().await;
        self.about_recordings().await;
        self.about_texts().await;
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
        let nobody = || InvitedId("nobody".into());
        let invite = MeetingChange::Invite {
            email: "nobody".into(),
            co_host: false,
        };
        let mark = MeetingChange::CoHost {
            id: nobody(),
            co_host: true,
        };
        let not_there = || if_role(is_host, Some(ErrorCode::NotFound));
        for (change, refusal) in [
            (
                MeetingChange::GuestEntry(GuestEntry::Ask),
                if_role(lets_in, None),
            ),
            (invite, if_role(is_host, Some(ErrorCode::InvalidRequest))),
            (mark, not_there()),
            (MeetingChange::Uninvite(nobody()), not_there()),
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
        // There is always an administrator.
        for change in [AccountChange::Stop, AccountChange::TakeRoleAway] {
            let changing = self.backend.change_account(own.clone(), change, None);
            self.expect(change, changing.await, conflict);
        }
        let nobody = AccountId("nobody".into());
        let unknown = for_admin(Some(ErrorCode::NotFound));
        let stopping = self
            .backend
            .change_account(nobody, AccountChange::Stop, None);
        self.expect("stopping nobody", stopping.await, unknown);
    }

    /// Everybody has their own, and those of the whole server are for administrators.
    async fn about_services(&self) {
        let account = self.backend.account().await;
        for of in [ServicesOf::Own, ServicesOf::Everybody] {
            let for_them = |otherwise| match &account {
                Err(_) => Some(ErrorCode::LoginRequired),
                Ok(account) if of == ServicesOf::Everybody && !account.is_admin => {
                    Some(ErrorCode::Forbidden)
                }
                Ok(_) => otherwise,
            };
            let services = self.backend.services(of).await;
            self.expect((of, "the services"), services, for_them(None));
            let wrong = || Password("not the password of anybody".into());
            // Only Azure has resources.
            let new = NewSpeech {
                service: SpeechService::ElevenLabs,
                resource: Some("elsewhere".into()),
                key: None,
                hours_per_day: None,
            };
            let change = ServiceChange::Speech(Some(new));
            let setting = self.backend.set_service(of, change, wrong()).await;
            let invalid = for_them(Some(ErrorCode::InvalidRequest));
            self.expect((of, "a setting that makes no sense"), setting, invalid);
            let change = ServiceChange::Speech(None);
            let removing = self.backend.set_service(of, change, wrong()).await;
            let refused = for_them(Some(ErrorCode::LoginFailed));
            self.expect((of, "a password that is wrong"), removing, refused);
            let trying = self.backend.try_key(of, ServiceKind::Summary).await;
            let missing = for_them(Some(ErrorCode::NotFound));
            self.expect((of, "a key that nobody has saved"), trying, missing);
        }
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

    /// Only the hosts may have something sent to a service, change what came back, or delete it. They hear that there is no
    /// such recording, and the others not even that. `tests/ui/fake_texts.rs` has what the server says about one that is
    /// there.
    async fn about_texts(&self) {
        let of = |session| TextsOf {
            room: self.room(),
            recording: RecordingId("nothing".into()),
            session,
        };
        let session = Some(self.access.session.clone());
        let file = self.backend.transcript_file(of(session.clone()), 540).await;
        let missing = Some(ErrorCode::NotFound);
        self.expect("the text of no recording", file, missing);
        let is_logged_in = self.backend.account().await.is_ok();
        let shown = TextServices {
            speech: TextService {
                name: "a service".into(),
                outside: true,
            },
            summary: None,
        };
        let order = MakeTranscriptRequest {
            terms: Vec::new(),
            summary: false,
            replace: false,
            shown: shown.clone(),
        };
        let another = TextOrder { shown };
        let correction = CorrectionRequest {
            lines: vec![Correction {
                id: LineId(1),
                text: "カエル".into(),
                was: "帰る".into(),
            }],
        };
        for session in [session, None] {
            let refusal = match is_logged_in || session.is_some() {
                true if self.role.can_control_recording() => ErrorCode::NotFound,
                true => ErrorCode::Forbidden,
                false => ErrorCode::Unauthorized,
            };
            let (of, backend) = (|| of(session.clone()), self.backend);
            let refused = Some(refusal);
            let reading = backend.transcript(of()).await;
            self.expect("a transcript", reading, refused);
            let making = backend.make_transcript(of(), order.clone()).await;
            self.expect("making a transcript", making, refused);
            let again = backend.retry_transcript(of(), another.clone()).await;
            self.expect("going on with it", again, refused);
            let correcting = backend.correct_lines(of(), correction.clone()).await;
            self.expect("correcting it", correcting, refused);
            let summing_up = backend.make_summary(of(), another.clone()).await;
            self.expect("making a summary", summing_up, refused);
            for (what, answer) in [
                ("stopping a transcript", backend.stop_transcript(of())),
                ("deleting a transcript", backend.delete_transcript(of())),
                ("stopping a summary", backend.stop_summary(of())),
                ("deleting a summary", backend.delete_summary(of())),
            ] {
                self.expect(what, answer.await, refused);
            }
        }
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
