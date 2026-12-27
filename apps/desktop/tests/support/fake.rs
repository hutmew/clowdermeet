//! A server that exists only in this process, for everything that the UI can ask of it. It has one account, the
//! meetings of that account and one link, and it follows the rules of the real one: whoever is not logged in is a
//! guest, guest entry decides how guests come in, and the role decides the rest. `rules` holds both to them.
//!
//! What it knows is in public fields, which a test changes at any time. `fails` and `never_answers` bring trouble to
//! one question, and the lists at the end say what has been asked.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::{pending, ready};
use std::ops::Range;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use clowdermeet_desktop::api::{Failure, Piece, ServerClock};
use clowdermeet_desktop::backend::{
    Backend, By, Entry, FileOf, FileStream, Joined, LoginAttempt, LostCall, MeetingChange,
    NewLogin, NotJoined, RecordingRequest, RecordingsOf, Reply, RoomAccess,
};
use clowdermeet_desktop::call::{
    Call, CallControl, CallState, Camera, Choices, Command, Connection, DeviceChoice, EndReason,
    Inbox, Member, Microphone, Refusal, Refused, Voice,
};
use clowdermeet_desktop::playback::SoundSink;
use clowdermeet_protocol::{
    Account, AccountId, AppLoginResponse, CreateAccountRequest, CreateAccountResponse,
    CreateRoomRequest, DeviceMark, EntryAnswer, EntryDecision, EntryRequest, EntryRequestId,
    ErrorCode, GuestEntry, InviteInfo, InviteToken, InvitedPerson, LinkReplaced, LoginEntry,
    LoginId, LoginKind, LoginToken, ManagedAccount, Meeting, MeetingControl, MeetingList,
    ParticipantId, Password, PasswordLink, Person, RecordedVideo, RecordingAccess, RecordingFile,
    RecordingFileKind, RecordingId, RecordingList, RecordingState, RecordingSummary,
    RemovalRequest, RequestToken, Role, RoomId, SessionToken, UnixMillis, UpdateAccountRequest,
};
use futures_util::future::LocalBoxFuture;
use reqwest::Url;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::{mpsc, watch};

/// Five minutes ahead of this Mac.
pub const SERVER_CLOCK: ServerClock = ServerClock { ahead_ms: 300_000 };
/// The first one that somebody gets here. The next ones have a number after it.
pub const LOGIN: &str = "login-of-a";
/// By this the server knows this Mac again. It gives it with every login.
pub const MARK: &str = "mark-of-this-mac";
/// Of 参加者A, at the beginning.
pub const PASSWORD: &str = "seven grey herons";

pub struct FakeServer {
    /// For what goes on after its question.
    me: Weak<Self>,
    pub offers_login: Cell<bool>,
    /// Requests carry a login, and it works. False also ends it behind the back of the app.
    pub is_logged_in: Cell<bool>,
    /// Belongs to 参加者A.
    pub account: RefCell<Account>,
    pub password: RefCell<String>,
    /// All other accounts. `people` and `managed` make them.
    pub others: RefCell<Vec<ManagedAccount>>,
    /// Where 参加者A is logged in.
    pub logins: RefCell<Vec<LoginEntry>>,
    /// With `set_role` that of the link and the call comes in and goes. Its id is `room()`.
    pub meetings: RefCell<Vec<Meeting>>,

    /// Of the meeting to which the link leads.
    title: RefCell<String>,
    /// What the account is there.
    role: Cell<Role>,
    /// The one that its link has at the moment.
    invite: RefCell<InviteToken>,
    /// What becomes of our own request while guest entry is `ask`.
    pub entry: Cell<EntryAnswer>,
    /// That request. None once it was used or taken back, and after a new link.
    own_request: RefCell<Option<RequestToken>>,
    /// Somebody has taken us out of the call, and our session has ended with it.
    was_taken_out: Cell<bool>,
    /// Whoever is about to come in holds one more of it.
    entering: Rc<()>,
    /// While this is false, whoever the server has let in is still on the way into the call.
    pub is_connected: watch::Sender<bool>,

    /// Who asks to come in, during the call.
    pub requests: RefCell<Vec<EntryRequest>>,
    /// Guest entry and the recording are those of the meeting too. The name of ourselves is the one with which we
    /// join, unless it is set.
    pub call: watch::Sender<CallState>,
    /// Where a recording plays during the call.
    pub sound: RefCell<Option<Arc<dyn SoundSink>>>,
    pub record: RefCell<Result<RecordingState, Failure>>,
    pub clock: ServerClock,

    /// Of the meeting of the link. `recorded` makes one.
    pub recordings: RefCell<Vec<RecordingSummary>>,
    /// What is in a file, by its name. Without this it is as long as the list says, and all zeros.
    pub contents: RefCell<HashMap<String, Vec<u8>>>,
    /// After so many bytes of an answer the connection is gone.
    pub breaks_off_after: Cell<Option<u64>>,
    /// After so many bytes nothing comes any more. The rest of each answer can be sent with `standing_still`.
    pub stands_still_after: Cell<Option<u64>>,
    pub standing_still: RefCell<Vec<mpsc::Sender<Piece>>>,

    browser: watch::Sender<Option<Result<(), Failure>>>,
    /// How many logins there have been.
    login_count: Cell<usize>,
    new_logins: RefCell<Vec<mpsc::UnboundedSender<NewLogin>>>,
    inbox: RefCell<Option<Inbox>>,
    troubles: RefCell<HashMap<Question, Trouble>>,

    questions: RefCell<Vec<Question>>,
    /// The names with which somebody asked to come in, and joined.
    pub asked_as: RefCell<Vec<String>>,
    pub joined_as: RefCell<Vec<String>>,
    /// The request that each `join` brought along.
    pub joined_with: RefCell<Vec<Option<RequestToken>>>,
    /// What each `join` had on.
    pub choices: RefCell<Vec<Choices>>,
    /// The same of the last `join` or `rejoin`, with what has changed since.
    live_choices: RefCell<Option<watch::Receiver<Choices>>>,
    pub rejoined: RefCell<Vec<LostCall>>,
    pub created: RefCell<Vec<CreateRoomRequest>>,
    pub changed: RefCell<Vec<(RoomId, MeetingChange)>>,
    pub answered: RefCell<Vec<EntryDecision>>,
    pub removed: RefCell<Vec<RemovalRequest>>,
    pub recorded: RefCell<Vec<RecordingRequest>>,
    /// The mark of the last time, which the app has brought along.
    pub mark: RefCell<Option<DeviceMark>>,
    pub changed_accounts: RefCell<Vec<(AccountId, UpdateAccountRequest)>>,
    pub asked_for: RefCell<Vec<(FileOf, Range<u64>)>>,
    pub said_goodbye: Rc<Cell<bool>>,
}

/// One for each function of `Backend`, and `Call` for the way into the call after the server has let somebody in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Question {
    StartLogin,
    LogIn,
    ResumeLogin,
    LogOut,
    Account,
    Rename,
    ChangePassword,
    Logins,
    EndLogin,
    EndOtherLogins,
    WebAddress,
    Accounts,
    CreateAccount,
    ChangeAccount,
    PasswordLink,
    Meetings,
    People,
    Create,
    Meeting,
    Change,
    Invite,
    Ask,
    Check,
    Withdraw,
    Join,
    Rejoin,
    Call,
    Identify,
    Requests,
    Answer,
    Remove,
    Record,
    Recordings,
    File,
}

type Answer = LocalBoxFuture<'static, Result<Joined, NotJoined>>;

struct Trouble {
    /// How often the question still gets its answer.
    good_answers: usize,
    /// None for silence.
    failure: Option<Failure>,
}

impl FakeServer {
    /// With guest entry `open`. Whoever is more than a guest is logged in from the start.
    pub fn new(role: Role) -> Rc<Self> {
        let account = Account {
            id: AccountId("account-a".into()),
            email: "a@example.com".into(),
            display_name: "参加者A".into(),
            is_admin: false,
        };
        let ourselves = Member {
            id: ParticipantId("us".into()),
            name: String::new(),
            role: Role::Guest,
            is_self: true,
            voice: Voice::Quiet,
            camera: None,
            screen: None,
        };
        let server = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            offers_login: Cell::new(true),
            is_logged_in: Cell::new(role != Role::Guest),
            account: RefCell::new(account),
            password: RefCell::new(PASSWORD.into()),
            others: RefCell::new(["b", "c", "d"].map(person).map(managed).into()),
            logins: RefCell::new(vec![
                LoginEntry {
                    current: true,
                    ..login_entry("app", LoginKind::App)
                },
                login_entry("browser", LoginKind::Browser),
            ]),
            meetings: Default::default(),
            title: RefCell::new("定例ミーティング".into()),
            role: Cell::new(Role::Guest),
            invite: RefCell::new(token_in(&link("room"))),
            entry: Cell::new(EntryAnswer::Waiting),
            own_request: Default::default(),
            was_taken_out: Cell::new(false),
            entering: Default::default(),
            is_connected: watch::Sender::new(true),
            requests: Default::default(),
            call: watch::Sender::new(CallState {
                connection: Connection::Online,
                microphone: Microphone::On,
                members: vec![ourselves],
                recording: Some(RecordingState::Idle),
                guest_entry: GuestEntry::Open,
                recording_access: RecordingAccess::Hosts,
                camera: Camera::Off,
                sharing: false,
                signal: 4,
                devices: DeviceChoice::default(),
                microphone_failure: None,
                refused: None,
            }),
            sound: Default::default(),
            record: RefCell::new(Ok(RecordingState::Starting)),
            clock: SERVER_CLOCK,
            recordings: Default::default(),
            contents: Default::default(),
            breaks_off_after: Default::default(),
            stands_still_after: Default::default(),
            standing_still: Default::default(),
            browser: watch::Sender::new(None),
            login_count: Default::default(),
            new_logins: Default::default(),
            inbox: Default::default(),
            troubles: Default::default(),
            questions: Default::default(),
            asked_as: Default::default(),
            joined_as: Default::default(),
            joined_with: Default::default(),
            choices: Default::default(),
            live_choices: Default::default(),
            rejoined: Default::default(),
            created: Default::default(),
            changed: Default::default(),
            answered: Default::default(),
            removed: Default::default(),
            recorded: Default::default(),
            mark: Default::default(),
            changed_accounts: Default::default(),
            asked_for: Default::default(),
            said_goodbye: Default::default(),
        });
        server.set_role(role);
        server
    }

    pub fn fails(&self, question: Question, failure: Failure) {
        self.fails_after(0, question, failure);
    }

    /// The first ones still get their answer.
    pub fn fails_after(&self, good_answers: usize, question: Question, failure: Failure) {
        let trouble = Trouble {
            good_answers,
            failure: Some(failure),
        };
        self.troubles.borrow_mut().insert(question, trouble);
    }

    pub fn never_answers(&self, question: Question) {
        let trouble = Trouble {
            good_answers: 0,
            failure: None,
        };
        self.troubles.borrow_mut().insert(question, trouble);
    }

    pub fn answers_again(&self, question: Question) {
        self.troubles.borrow_mut().remove(&question);
    }

    /// How often this was asked.
    pub fn times(&self, question: Question) -> usize {
        let questions = self.questions.borrow();
        questions.iter().filter(|asked| **asked == question).count()
    }

    /// The person has allowed it in the browser.
    pub fn browser_logs_in(&self) {
        self.browser.send_replace(Some(Ok(())));
    }

    pub fn browser_fails(&self, failure: Failure) {
        self.browser.send_replace(Some(Err(failure)));
    }

    /// The answer to a password that was sent before, for a `log_in` that has not got one.
    pub fn password_was_right(&self) {
        self.let_log_in(By::Password);
    }

    /// Whether somebody waits for the browser. False again once the attempt was given up.
    pub fn waits_for_browser(&self) -> bool {
        self.browser.receiver_count() > 0
    }

    /// Whether somebody still waits for a `join` or a `rejoin` that has not got its answer.
    pub fn waits_to_come_in(&self) -> bool {
        Rc::strong_count(&self.entering) > 1
    }

    /// The host puts the account on the list, changes its mark or takes it off. A call shows it at once. The page of
    /// the meeting begins anew, with nobody else on the list.
    pub fn set_role(&self, role: Role) {
        self.role.set(role);
        let mut meetings = self.meetings.borrow_mut();
        meetings.retain(|meeting| meeting.room_id != room());
        if role != Role::Guest {
            let title = self.title.borrow();
            let mut meeting = meeting(&room().0, &title, role, self.guest_entry());
            meeting.recording_access = self.call.borrow().recording_access;
            meetings.insert(0, meeting);
        }
        drop(meetings);
        self.count_requests();
        self.update_own_role();
    }

    pub fn set_title(&self, title: &str) {
        self.title.replace(title.into());
        let mut meetings = self.meetings.borrow_mut();
        for meeting in meetings.iter_mut().filter(|one| one.room_id == room()) {
            meeting.title = title.into();
        }
    }

    /// Our role at this moment, as the server works it out. Without the login it is a guest's.
    pub fn own_role(&self) -> Role {
        match self.is_logged_in.get() {
            true => self.role.get(),
            false => Role::Guest,
        }
    }

    pub fn guest_entry(&self) -> GuestEntry {
        self.call.borrow().guest_entry
    }

    /// Whoever waits is let in, or sent away.
    pub fn set_guest_entry(&self, guest_entry: GuestEntry) {
        self.call.send_modify(|call| call.guest_entry = guest_entry);
        self.change_own_meeting(|control| control.guest_entry = guest_entry);
        if guest_entry != GuestEntry::Ask {
            self.requests.borrow_mut().clear();
            self.count_requests();
        }
        if guest_entry == GuestEntry::Closed {
            self.own_request.take();
        }
    }

    /// Who may see the recordings, on the page of the meeting and in the call.
    pub fn set_recording_access(&self, access: RecordingAccess) {
        self.call.send_modify(|call| call.recording_access = access);
        let mut meetings = self.meetings.borrow_mut();
        for meeting in meetings.iter_mut().filter(|one| one.room_id == room()) {
            meeting.recording_access = access;
        }
    }

    /// Somebody asks to come in. The id is the name.
    pub fn asks_to_come_in(&self, name: &str, account_name: Option<&str>) {
        self.requests.borrow_mut().push(EntryRequest {
            id: EntryRequestId(name.into()),
            display_name: name.into(),
            account_name: account_name.map(Into::into),
            asked_at: UnixMillis(0),
        });
        self.count_requests();
    }

    pub fn set_recording(&self, recording: RecordingState) {
        self.call
            .send_modify(|call| call.recording = Some(recording));
    }

    /// Another guest, who says nothing. The id is the name.
    pub fn let_in_another(&self, name: &str) {
        self.let_in_somebody(name, Role::Guest);
    }

    pub fn let_in_somebody(&self, name: &str, role: Role) {
        let member = Member {
            id: ParticipantId(name.into()),
            name: name.into(),
            role,
            is_self: false,
            voice: Voice::Quiet,
            camera: None,
            screen: None,
        };
        self.call.send_modify(|call| call.members.push(member));
    }

    /// Everybody else is quiet.
    pub fn let_speak(&self, id: &str) {
        self.call.send_modify(|call| {
            for member in &mut call.members {
                member.voice = match member.id.0 == id {
                    true => Voice::Speaking,
                    false => Voice::Quiet,
                };
            }
        });
    }

    pub fn end_call(&self, reason: EndReason) {
        self.was_taken_out.set(reason == EndReason::Removed);
        self.call
            .send_modify(|call| call.connection = Connection::Ended(reason));
    }

    pub fn next_command(&self) -> Option<Command> {
        self.inbox.borrow_mut().as_mut()?.commands.try_recv().ok()
    }

    /// Whether the app has left the call that it got last: by saying so, or by letting go of it. What it has said
    /// before that is forgotten.
    pub fn is_left(&self) -> bool {
        let mut inbox = self.inbox.borrow_mut();
        let inbox = inbox.as_mut().expect("somebody was in the call");
        loop {
            match inbox.commands.try_recv() {
                Ok(Command::Leave) | Err(TryRecvError::Disconnected) => return true,
                Err(TryRecvError::Empty) => return false,
                Ok(_) => {}
            }
        }
    }

    /// Somebody has just tried this, and it does not work.
    pub fn refuses(&self, what: Refusal) {
        self.call.send_modify(|call| {
            let number = call.refused.map_or(1, |last| last.number + 1);
            call.refused = Some(Refused { number, what });
        });
    }

    /// How loud our microphone is in the call, from 0 to 1.
    pub fn set_level(&self, level: f32) {
        let inbox = self.inbox.borrow();
        let inbox = inbox.as_ref().expect("somebody is in the call");
        inbox.level.send_replace(level);
    }

    /// Whether anybody wants to know that.
    pub fn measures_the_level(&self) -> bool {
        let inbox = self.inbox.borrow();
        inbox
            .as_ref()
            .is_some_and(|inbox| inbox.level.receiver_count() > 0)
    }

    /// Counts the question and answers it, unless there is trouble with it.
    fn reply<T: 'static>(
        &self,
        question: Question,
        answer: impl FnOnce() -> Result<T, Failure>,
    ) -> Reply<T> {
        match self.trouble(question) {
            None => Box::pin(ready(answer())),
            Some(Some(failure)) => Box::pin(ready(Err(failure))),
            Some(None) => Box::pin(pending()),
        }
    }

    fn trouble(&self, question: Question) -> Option<Option<Failure>> {
        self.questions.borrow_mut().push(question);
        let mut troubles = self.troubles.borrow_mut();
        let trouble = troubles.get_mut(&question)?;
        if trouble.good_answers > 0 {
            trouble.good_answers -= 1;
            return None;
        }
        Some(trouble.failure.clone())
    }

    /// For what only works with a login.
    fn for_account<T>(&self, answer: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
        match self.is_logged_in.get() {
            true => answer(),
            false => Err(Failure::Refused(ErrorCode::LoginRequired)),
        }
    }

    /// For what only administrators do.
    fn for_admin<T>(&self, answer: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
        self.for_account(|| match self.account.borrow().is_admin {
            true => Ok(()),
            false => Err(Failure::Refused(ErrorCode::Forbidden)),
        })?;
        answer()
    }

    /// For the recordings of a meeting. The role comes with the login, or with the session.
    fn for_recordings<T>(
        &self,
        room_id: &RoomId,
        session: Option<&SessionToken>,
        answer: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let is_logged_in = self.is_logged_in.get();
        let is_inside = session == Some(&access().session) && !self.was_taken_out.get();
        let right = match self.find_meeting(room_id) {
            Ok(meeting) if is_logged_in => Some((meeting.role, meeting.recording_access)),
            _ if is_inside && *room_id == room() => {
                Some((self.own_role(), self.call.borrow().recording_access))
            }
            _ => None,
        };
        match right {
            Some((role, access)) if role.can_see_recordings(access) => answer(),
            None if !is_logged_in && !is_inside => Err(Failure::Refused(ErrorCode::Unauthorized)),
            _ => Err(Failure::Refused(ErrorCode::Forbidden)),
        }
    }

    /// Puts a login in place, as `Api` does, and tells about it.
    fn let_log_in(&self, by: By) -> Account {
        let number = self.login_count.get() + 1;
        self.login_count.set(number);
        self.is_logged_in.set(true);
        let login = match number {
            1 => LOGIN.into(),
            _ => format!("{LOGIN}-{number}"),
        };
        let account = self.account.borrow().clone();
        let answer = AppLoginResponse {
            login_token: LoginToken(login),
            account: account.clone(),
            mark: DeviceMark(MARK.into()),
        };
        self.new_logins.borrow_mut().retain(|listener| {
            let answer = answer.clone();
            listener.send(NewLogin { answer, by }).is_ok()
        });
        account
    }

    /// The one of 参加者A, as administrators see it.
    fn own_managed(&self) -> ManagedAccount {
        let account = self.account.borrow();
        ManagedAccount {
            id: account.id.clone(),
            email: account.email.clone(),
            display_name: account.display_name.clone(),
            is_admin: account.is_admin,
            disabled: false,
            has_password: true,
        }
    }

    /// Another account has this address or name.
    fn is_taken(&self, but: Option<&AccountId>, email: &str, name: &str) -> bool {
        let others = self.others.borrow();
        let own = self.own_managed();
        let mut all = others.iter().chain([&own]);
        all.any(|one| Some(&one.id) != but && (one.email == email || one.display_name == name))
    }

    /// For what also takes a role in the meeting. Only the login gives one here, whatever session comes along.
    fn for_role<T>(
        &self,
        room: &RoomId,
        may: impl FnOnce(Role) -> bool,
        answer: impl FnOnce(Role) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.for_account(|| {
            let role = self.find_meeting(room)?.role;
            match may(role) {
                true => answer(role),
                false => Err(Failure::Refused(ErrorCode::Forbidden)),
            }
        })
    }

    /// For what is asked with the link.
    fn for_link<T>(
        &self,
        invite: &InviteToken,
        answer: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let is_known = *self.invite.borrow() == *invite;
        match is_known {
            true => answer(),
            false => Err(Failure::Refused(ErrorCode::NotFound)),
        }
    }

    /// For what is asked with the session.
    fn for_session<T>(&self, answer: impl FnOnce() -> Result<T, Failure>) -> Result<T, Failure> {
        match self.was_taken_out.get() {
            true => Err(Failure::Refused(ErrorCode::Unauthorized)),
            false => answer(),
        }
    }

    /// What it takes to come in with our role: guest entry is for guests only.
    fn own_entry(&self) -> GuestEntry {
        match self.own_role() {
            Role::Guest => self.guest_entry(),
            Role::Host | Role::CoHost | Role::Invited => GuestEntry::Open,
        }
    }

    fn is_own_request(&self, request: &RequestToken) -> bool {
        self.own_request.borrow().as_ref() == Some(request)
    }

    fn admit(
        &self,
        invite: &InviteToken,
        display_name: String,
        request: Option<RequestToken>,
        choices: &Choices,
        knows_of_recording: bool,
    ) -> Answer {
        self.choices.borrow_mut().push(choices.clone());
        self.joined_as.borrow_mut().push(display_name.clone());
        self.joined_with.borrow_mut().push(request.clone());
        match self.trouble(Question::Join) {
            None => {}
            Some(None) => return self.never_come_in(),
            Some(Some(failure)) => return Box::pin(ready(Err(failure.into()))),
        }
        let was_let_in = request.is_some_and(|request| self.is_own_request(&request))
            && matches!(self.entry.get(), EntryAnswer::LetIn { .. });
        let admission = self.for_link(invite, || {
            proper_name(&display_name)?;
            match self.own_entry() {
                GuestEntry::Closed => Err(Failure::Refused(ErrorCode::EntryClosed)),
                GuestEntry::Ask if !was_let_in => Err(Failure::Refused(ErrorCode::MustAsk)),
                GuestEntry::Ask | GuestEntry::Open => Ok(()),
            }
        });
        if let Err(failure) = admission {
            return Box::pin(ready(Err(failure.into())));
        }
        if was_let_in {
            self.own_request.take();
        }
        self.was_taken_out.set(false);
        self.call.send_if_modified(|call| {
            let ourselves = call.members.iter_mut().find(|member| member.is_self);
            if let Some(ourselves) = ourselves.filter(|us| us.name.is_empty()) {
                ourselves.name = display_name;
            }
            false
        });
        let lost = LostCall {
            access: access(),
            choices: choices.clone(),
            stay: None,
        };
        self.let_in(lost, knows_of_recording)
    }

    fn admit_again(&self, lost: LostCall, knows_of_recording: bool) -> Answer {
        self.rejoined.borrow_mut().push(lost.clone());
        let refusal = match self.trouble(Question::Rejoin) {
            Some(None) => return self.never_come_in(),
            Some(Some(failure)) => Err(failure),
            None => self.for_session(|| Ok(())),
        };
        match refusal {
            Ok(()) => self.let_in(lost, knows_of_recording),
            Err(failure) => Box::pin(ready(Err(NotJoined::after_rejoin(failure, lost)))),
        }
    }

    /// `choices_now` tells what somebody changes meanwhile.
    fn on_the_way(&self, choices: Choices, answer: Answer) -> Entry {
        let (sender, choices) = watch::channel(choices);
        self.live_choices.replace(Some(choices));
        Entry {
            answer,
            choices: sender,
        }
    }

    /// What somebody who is on their way in, or has just come in, has on.
    pub fn choices_now(&self) -> Choices {
        let choices = self.live_choices.borrow();
        let choices = choices.as_ref().expect("somebody has joined");
        choices.borrow().clone()
    }

    fn never_come_in(&self) -> Answer {
        let entering = self.entering.clone();
        Box::pin(async move {
            let _entering = entering;
            pending().await
        })
    }

    fn is_recording(&self) -> bool {
        let call = self.call.borrow();
        call.recording
            .as_ref()
            .is_some_and(RecordingState::is_active)
    }

    /// Whoever comes in, once the server has allowed it. `lost` is what remains if the call does not work.
    fn let_in(&self, lost: LostCall, knows_of_recording: bool) -> Answer {
        if self.is_recording() && !knows_of_recording {
            let (failure, lost) = (Failure::Recorded, Some(lost));
            return Box::pin(ready(Err(NotJoined { failure, lost })));
        }
        match self.trouble(Question::Call) {
            None => {}
            Some(None) => return self.never_come_in(),
            Some(Some(failure)) => {
                let lost = Some(lost);
                return Box::pin(ready(Err(NotJoined { failure, lost })));
            }
        }
        self.update_own_role();
        let (control, inbox) = CallControl::new(self.sound.borrow().clone());
        self.inbox.replace(Some(inbox));
        let joined = Joined {
            room_title: self.title.borrow().clone(),
            role: self.own_role(),
            logged_in_as: self.logged_in_as(),
            access: lost.access,
            clock: self.clock,
            stay: lost.stay,
            call: Call {
                control,
                state: self.call.subscribe(),
            },
        };
        let entering = self.entering.clone();
        let mut is_connected = self.is_connected.subscribe();
        Box::pin(async move {
            let _entering = entering;
            // Fails only if the server is gone, and then nobody waits.
            let _ = is_connected.wait_for(|is_connected| *is_connected).await;
            Ok(joined)
        })
    }

    fn logged_in_as(&self) -> Option<String> {
        let account = self.account.borrow();
        self.is_logged_in
            .get()
            .then(|| account.display_name.clone())
    }

    fn update_own_role(&self) {
        let role = self.own_role();
        self.call.send_if_modified(|call| {
            let ourselves = call.members.iter_mut().find(|member| member.is_self);
            ourselves.is_some_and(|us| std::mem::replace(&mut us.role, role) != role)
        });
    }

    fn find_meeting(&self, room: &RoomId) -> Result<Meeting, Failure> {
        let meetings = self.meetings.borrow();
        let found = meetings.iter().find(|meeting| meeting.room_id == *room);
        found.cloned().ok_or(Failure::Refused(ErrorCode::Forbidden))
    }

    fn change_own_meeting(&self, change: impl FnOnce(&mut MeetingControl)) {
        let mut meetings = self.meetings.borrow_mut();
        let own = meetings
            .iter_mut()
            .find(|meeting| meeting.room_id == room());
        if let Some(control) = own.and_then(|own| own.control.as_mut()) {
            change(control);
        }
    }

    fn count_requests(&self) {
        let waiting = self.requests.borrow().len() as u32;
        self.change_own_meeting(|control| control.waiting = waiting);
    }

    /// The host alone, but for how guests come in.
    fn may_change(change: &MeetingChange) -> fn(Role) -> bool {
        match change {
            MeetingChange::GuestEntry(_) | MeetingChange::NewLink => Role::can_manage_entry,
            MeetingChange::Invite { .. }
            | MeetingChange::Uninvite(_)
            | MeetingChange::RecordingAccess(_) => Role::can_change_recording_access,
        }
    }

    fn change_meeting(&self, room_id: &RoomId, change: MeetingChange) {
        let mut meetings = self.meetings.borrow_mut();
        let Some(meeting) = meetings
            .iter_mut()
            .find(|meeting| meeting.room_id == *room_id)
        else {
            return;
        };
        let control = meeting.control.as_mut();
        match (change, control) {
            (MeetingChange::GuestEntry(guest_entry), Some(control)) => {
                control.guest_entry = guest_entry;
                drop(meetings);
                if *room_id == room() {
                    self.set_guest_entry(guest_entry);
                }
            }
            (MeetingChange::Invite { account, co_host }, Some(control)) => {
                let others = self.others.borrow();
                let person = others.iter().find(|person| person.id == account);
                let invited = &mut control.invited;
                match invited.iter_mut().find(|one| one.person.id == account) {
                    Some(one) => one.co_host = co_host,
                    None => invited.extend(
                        person
                            .map(as_person)
                            .map(|person| InvitedPerson { person, co_host }),
                    ),
                }
            }
            (MeetingChange::Uninvite(account), Some(control)) => {
                control.invited.retain(|one| one.person.id != account);
            }
            (MeetingChange::NewLink, Some(control)) => {
                let account = self.account.borrow();
                control.link_replaced = Some(LinkReplaced {
                    by: Person {
                        id: account.id.clone(),
                        display_name: account.display_name.clone(),
                    },
                    at: self.clock.now(),
                });
                meeting.url = link(&format!("{}-new", meeting.room_id));
                if *room_id == room() {
                    // What the old link gave ends with it.
                    self.invite.replace(token_in(&meeting.url));
                    self.own_request.take();
                    self.requests.borrow_mut().clear();
                    control.waiting = 0;
                }
            }
            (MeetingChange::RecordingAccess(access), _) => {
                meeting.recording_access = access;
                drop(meetings);
                if *room_id == room() {
                    self.set_recording_access(access);
                }
            }
            (_, None) => {}
        }
    }
}

impl Backend for FakeServer {
    fn offers_login(&self) -> bool {
        self.offers_login.get()
    }

    fn start_login(&self) -> Reply<LoginAttempt> {
        self.browser.send_replace(None);
        let mut browser = self.browser.subscribe();
        let (me, count) = (self.me.clone(), self.login_count.get());
        let login = async move {
            let came_back = browser.wait_for(Option::is_some).await;
            let outcome = came_back.expect("the server is still there").clone();
            outcome.expect("we waited for it")?;
            let server = me.upgrade().expect("the server is still there");
            match server.login_count.get() == count {
                true => Ok(server.let_log_in(By::Browser)),
                // Somebody was faster with their password.
                false => Err(Failure::OtherLogin),
            }
        };
        self.reply(Question::StartLogin, || {
            if !self.offers_login() {
                return Err(Failure::NotEncrypted);
            }
            Ok(LoginAttempt {
                page: address("app-login#port=50000&challenge=c4a11e"),
                login: Box::pin(login),
            })
        })
    }

    fn new_logins(&self) -> mpsc::UnboundedReceiver<NewLogin> {
        let (sender, news) = mpsc::unbounded_channel();
        self.new_logins.borrow_mut().push(sender);
        news
    }

    fn log_in(&self, email: String, password: Password) -> Reply<Account> {
        self.reply(Question::LogIn, || {
            if !self.offers_login() {
                return Err(Failure::NotEncrypted);
            }
            let is_right = email.trim().to_lowercase() == self.account.borrow().email
                && password.0 == *self.password.borrow();
            match is_right {
                true => Ok(self.let_log_in(By::Password)),
                false => Err(Failure::Refused(ErrorCode::LoginFailed)),
            }
        })
    }

    fn resume_mark(&self, mark: DeviceMark) {
        self.mark.replace(Some(mark));
    }

    fn has_login(&self) -> bool {
        self.is_logged_in.get()
    }

    fn resume_login(&self, _: LoginToken) -> Reply<Account> {
        self.reply(Question::ResumeLogin, || {
            self.is_logged_in.set(true);
            Ok(self.account.borrow().clone())
        })
    }

    fn log_out(&self) -> Reply<()> {
        self.is_logged_in.set(false);
        self.reply(Question::LogOut, || Ok(()))
    }

    fn account(&self) -> Reply<Account> {
        self.reply(Question::Account, || {
            self.for_account(|| Ok(self.account.borrow().clone()))
        })
    }

    fn rename(&self, display_name: String) -> Reply<Account> {
        self.reply(Question::Rename, || {
            self.for_account(|| {
                let name = proper_name(&display_name)?;
                let id = self.account.borrow().id.clone();
                if self.is_taken(Some(&id), "", &name) {
                    return Err(Failure::Refused(ErrorCode::Conflict));
                }
                self.account.borrow_mut().display_name = name;
                Ok(self.account.borrow().clone())
            })
        })
    }

    fn change_password(&self, current: Password, new: Password) -> Reply<Account> {
        self.reply(Question::ChangePassword, || {
            if !self.offers_login() {
                return Err(Failure::NotEncrypted);
            }
            self.for_account(|| {
                if current.0 != *self.password.borrow() {
                    return Err(Failure::Refused(ErrorCode::LoginFailed));
                }
                let letters: Vec<char> = new.0.chars().collect();
                if !(15..=128).contains(&letters.len()) {
                    return Err(Failure::Refused(ErrorCode::InvalidRequest));
                }
                let different: HashSet<&char> = letters.iter().collect();
                if different.len() < 6 {
                    return Err(Failure::Refused(ErrorCode::WeakPassword));
                }
                self.password.replace(new.0.clone());
                self.logins.borrow_mut().retain(|login| login.current);
                Ok(self.let_log_in(By::NewPassword))
            })
        })
    }

    fn logins(&self) -> Reply<Vec<LoginEntry>> {
        self.reply(Question::Logins, || {
            self.for_account(|| Ok(self.logins.borrow().clone()))
        })
    }

    fn end_login(&self, login: LoginId) -> Reply<()> {
        self.reply(Question::EndLogin, || {
            self.for_account(|| {
                let mut logins = self.logins.borrow_mut();
                let before = logins.len();
                logins.retain(|one| one.id != login);
                match logins.len() < before {
                    true => Ok(()),
                    false => Err(Failure::Refused(ErrorCode::NotFound)),
                }
            })
        })
    }

    fn end_other_logins(&self) -> Reply<()> {
        self.reply(Question::EndOtherLogins, || {
            self.for_account(|| {
                self.logins.borrow_mut().retain(|login| login.current);
                Ok(())
            })
        })
    }

    fn web_address(&self) -> Reply<Url> {
        self.reply(Question::WebAddress, || Ok(address("")))
    }

    fn accounts(&self) -> Reply<Vec<ManagedAccount>> {
        self.reply(Question::Accounts, || {
            self.for_admin(|| {
                let others = self.others.borrow();
                Ok([self.own_managed()]
                    .iter()
                    .chain(&*others)
                    .cloned()
                    .collect())
            })
        })
    }

    fn create_account(&self, account: CreateAccountRequest) -> Reply<CreateAccountResponse> {
        self.reply(Question::CreateAccount, || {
            self.for_admin(|| {
                let email = proper_address(&account.email)?;
                let display_name = proper_name(&account.display_name)?;
                if self.is_taken(None, &email, &display_name) {
                    return Err(Failure::Refused(ErrorCode::Conflict));
                }
                let mut others = self.others.borrow_mut();
                let account = ManagedAccount {
                    id: AccountId(format!("new-account-{}", others.len())),
                    email,
                    display_name,
                    is_admin: false,
                    disabled: false,
                    has_password: false,
                };
                others.push(account.clone());
                Ok(CreateAccountResponse {
                    password_link: password_link(&account.id),
                    account,
                })
            })
        })
    }

    fn change_account(&self, id: AccountId, change: UpdateAccountRequest) -> Reply<ManagedAccount> {
        let entry = (id.clone(), change.clone());
        self.changed_accounts.borrow_mut().push(entry);
        self.reply(Question::ChangeAccount, || {
            self.for_admin(|| {
                let email = proper_address(&change.email)?;
                let display_name = proper_name(&change.display_name)?;
                let is_own = self.account.borrow().id == id;
                let is_taken = self.is_taken(Some(&id), &email, &display_name);
                if is_own {
                    if change.disabled || is_taken {
                        return Err(Failure::Refused(ErrorCode::Conflict));
                    }
                    let mut account = self.account.borrow_mut();
                    account.email = email;
                    account.display_name = display_name;
                    drop(account);
                    return Ok(self.own_managed());
                }
                let mut others = self.others.borrow_mut();
                let account = others.iter_mut().find(|account| account.id == id);
                let account = account.ok_or(Failure::Refused(ErrorCode::NotFound))?;
                if is_taken {
                    return Err(Failure::Refused(ErrorCode::Conflict));
                }
                account.email = email;
                account.display_name = display_name;
                account.disabled = change.disabled;
                Ok(account.clone())
            })
        })
    }

    fn password_link(&self, id: AccountId) -> Reply<PasswordLink> {
        self.reply(Question::PasswordLink, || {
            self.for_admin(|| {
                if self.account.borrow().id == id {
                    return Err(Failure::Refused(ErrorCode::Conflict));
                }
                let mut others = self.others.borrow_mut();
                let account = others.iter_mut().find(|account| account.id == id);
                let account = account.ok_or(Failure::Refused(ErrorCode::NotFound))?;
                if account.disabled {
                    return Err(Failure::Refused(ErrorCode::Conflict));
                }
                account.has_password = false;
                Ok(password_link(&id))
            })
        })
    }

    fn meetings(&self, count: usize) -> Reply<MeetingList> {
        self.reply(Question::Meetings, || {
            self.for_account(|| {
                let meetings = self.meetings.borrow();
                Ok(MeetingList {
                    meetings: meetings.iter().take(count).cloned().collect(),
                    more: meetings.len() > count,
                })
            })
        })
    }

    fn people(&self) -> Reply<Vec<Person>> {
        self.reply(Question::People, || {
            self.for_account(|| {
                let others = self.others.borrow();
                let active = others.iter().filter(|account| !account.disabled);
                Ok(active.map(as_person).collect())
            })
        })
    }

    fn create(&self, request: CreateRoomRequest) -> Reply<Meeting> {
        self.created.borrow_mut().push(request.clone());
        self.reply(Question::Create, || {
            self.for_account(|| {
                let id = format!("created-{}", self.created.borrow().len());
                let mut created = meeting(&id, &request.title, Role::Host, request.guest_entry);
                created.recording_access = request.recording_access;
                self.meetings.borrow_mut().insert(0, created);
                for invited in request.invited {
                    let change = MeetingChange::Invite {
                        account: invited.account_id,
                        co_host: invited.co_host,
                    };
                    self.change_meeting(&RoomId(id.clone()), change);
                }
                self.find_meeting(&RoomId(id))
            })
        })
    }

    fn meeting(&self, room: RoomId) -> Reply<Meeting> {
        self.reply(Question::Meeting, || {
            self.for_account(|| self.find_meeting(&room))
        })
    }

    fn change(&self, room: RoomId, change: MeetingChange) -> Reply<Meeting> {
        let entry = (room.clone(), change.clone());
        self.changed.borrow_mut().push(entry);
        self.reply(Question::Change, || {
            self.for_role(&room, Self::may_change(&change), |_| {
                if let MeetingChange::Invite { account, .. } = &change
                    && !self.others.borrow().iter().any(|one| one.id == *account)
                {
                    return Err(Failure::Refused(ErrorCode::InvalidRequest));
                }
                self.change_meeting(&room, change);
                self.find_meeting(&room)
            })
        })
    }

    fn invite(&self, invite: InviteToken) -> Reply<InviteInfo> {
        self.reply(Question::Invite, || {
            self.for_link(&invite, || {
                let entry = self.own_entry();
                Ok(InviteInfo {
                    room_title: self.title.borrow().clone(),
                    role: self.own_role(),
                    entry,
                    recording_active: (entry == GuestEntry::Open).then(|| self.is_recording()),
                    logged_in_as: self.logged_in_as(),
                })
            })
        })
    }

    fn ask(&self, invite: InviteToken, display_name: String) -> Reply<RequestToken> {
        self.asked_as.borrow_mut().push(display_name.clone());
        self.reply(Question::Ask, || {
            proper_name(&display_name)?;
            self.for_link(&invite, || match self.own_entry() {
                GuestEntry::Open => Err(Failure::Refused(ErrorCode::Conflict)),
                GuestEntry::Closed => Err(Failure::Refused(ErrorCode::EntryClosed)),
                GuestEntry::Ask => {
                    let number = self.asked_as.borrow().len();
                    let request = RequestToken(format!("request-{number}"));
                    self.own_request.replace(Some(request.clone()));
                    Ok(request)
                }
            })
        })
    }

    fn check(&self, invite: InviteToken, request: RequestToken) -> Reply<EntryAnswer> {
        self.reply(Question::Check, || {
            self.for_link(&invite, || {
                Ok(match self.own_entry() {
                    GuestEntry::Open => EntryAnswer::LetIn {
                        recording_active: self.is_recording(),
                    },
                    GuestEntry::Closed => EntryAnswer::Closed,
                    GuestEntry::Ask if self.is_own_request(&request) => self.entry.get(),
                    GuestEntry::Ask => EntryAnswer::Ended,
                })
            })
        })
    }

    fn withdraw(&self, invite: InviteToken, request: RequestToken) -> Reply<()> {
        self.reply(Question::Withdraw, || {
            self.for_link(&invite, || {
                self.own_request.borrow_mut().take_if(|own| *own == request);
                Ok(())
            })
        })
    }

    fn join(
        &self,
        invite: InviteToken,
        display_name: String,
        request: Option<RequestToken>,
        choices: Choices,
        knows_of_recording: bool,
    ) -> Entry {
        let answer = self.admit(&invite, display_name, request, &choices, knows_of_recording);
        self.on_the_way(choices, answer)
    }

    fn rejoin(&self, lost: LostCall, knows_of_recording: bool) -> Entry {
        let choices = lost.choices.clone();
        let answer = self.admit_again(lost, knows_of_recording);
        self.on_the_way(choices, answer)
    }

    fn identify(&self, _: RoomAccess) -> Reply<Role> {
        self.reply(Question::Identify, || {
            self.for_session(|| {
                self.update_own_role();
                Ok(self.own_role())
            })
        })
    }

    fn requests(&self, room: RoomId) -> Reply<Vec<EntryRequest>> {
        self.reply(Question::Requests, || {
            self.for_role(&room, Role::can_manage_entry, |_| {
                Ok(self.requests.borrow().clone())
            })
        })
    }

    fn answer(&self, room: RoomId, decision: EntryDecision) -> Reply<Vec<EntryRequest>> {
        self.answered.borrow_mut().push(decision.clone());
        self.reply(Question::Answer, || {
            self.for_role(&room, Role::can_manage_entry, |_| {
                let mut requests = self.requests.borrow_mut();
                requests.retain(|request| !decision.requests.contains(&request.id));
                let left = requests.clone();
                drop(requests);
                self.count_requests();
                Ok(left)
            })
        })
    }

    fn remove(&self, room: RoomId, removal: RemovalRequest) -> Reply<Meeting> {
        self.removed.borrow_mut().push(removal.clone());
        self.reply(Question::Remove, || {
            self.for_role(&room, Role::can_manage_entry, |role| {
                let id = &removal.participant_id;
                let theirs = {
                    let call = self.call.borrow();
                    let member = call.members.iter().find(|member| member.id == *id);
                    member.map(|member| member.role)
                };
                match theirs {
                    None => return Err(Failure::Refused(ErrorCode::NotFound)),
                    Some(theirs) if !role.can_remove(theirs) => {
                        return Err(Failure::Refused(ErrorCode::Forbidden));
                    }
                    Some(_) => {}
                }
                self.call
                    .send_modify(|call| call.members.retain(|member| member.id != *id));
                if let Some(guest_entry) = removal.guest_entry {
                    self.set_guest_entry(guest_entry);
                }
                self.find_meeting(&room)
            })
        })
    }

    fn record(&self, _: RoomAccess, request: RecordingRequest) -> Reply<RecordingState> {
        self.recorded.borrow_mut().push(request);
        self.reply(Question::Record, || {
            match self.own_role().can_control_recording() {
                true => self.record.borrow().clone(),
                false => Err(Failure::Refused(ErrorCode::Forbidden)),
            }
        })
    }

    fn recordings(&self, of: RecordingsOf) -> Reply<RecordingList> {
        self.reply(Question::Recordings, || {
            self.for_recordings(&of.room, of.session.as_ref(), || {
                let is_known = of.room == room();
                let recordings = is_known.then(|| self.recordings.borrow().clone());
                Ok(RecordingList {
                    recordings: recordings.unwrap_or_default(),
                })
            })
        })
    }

    fn file(&self, of: FileOf, part: Range<u64>) -> Reply<FileStream> {
        self.asked_for.borrow_mut().push((of.clone(), part.clone()));
        self.reply(Question::File, || {
            let missing = || Failure::Refused(ErrorCode::NotFound);
            let recordings = self.recordings.borrow();
            let recording = recordings.iter().find(|one| one.id == of.recording);
            let recording = recording.ok_or_else(missing)?;
            self.for_recordings(&room(), of.session.as_ref(), || {
                let mut files = recording.files.iter();
                let file = files.find(|file| file.name == of.name);
                let file = file.ok_or_else(missing)?;
                let bytes = match self.contents.borrow().get(&of.name) {
                    Some(content) => {
                        let part = part.start as usize..part.end as usize;
                        content.get(part).map(Into::into)
                    }
                    None => (part.end <= file.size_bytes)
                        .then(|| vec![0; (part.end - part.start) as usize]),
                };
                let mut bytes: Vec<u8> = bytes.ok_or(Failure::UnreadableAnswer)?;
                let (pieces, stream) = FileStream::new(part.end - part.start);
                if let Some(most) = self.breaks_off_after.get() {
                    bytes.truncate(most as usize);
                }
                let still = self.stands_still_after.get();
                if let Some(most) = still {
                    bytes.truncate(most as usize);
                }
                let sent = pieces.try_send(Ok(bytes));
                sent.expect("there is room for one");
                if still.is_some() {
                    self.standing_still.borrow_mut().push(pieces);
                }
                Ok(stream)
            })
        })
    }

    fn leave(&self) -> LocalBoxFuture<'static, ()> {
        let said_goodbye = self.said_goodbye.clone();
        Box::pin(async move { said_goodbye.set(true) })
    }
}

/// The meeting of the link and the call.
pub fn room() -> RoomId {
    RoomId("room".into())
}

pub fn access() -> RoomAccess {
    RoomAccess {
        room: room(),
        session: SessionToken("session".into()),
    }
}

/// `person("b")` is 参加者B with the account `account-b`.
pub fn person(letter: &str) -> Person {
    Person {
        id: AccountId(format!("account-{letter}")),
        display_name: format!("参加者{}", letter.to_uppercase()),
    }
}

/// The account of `person`, with a password.
pub fn managed(person: Person) -> ManagedAccount {
    let letter = person.id.0.trim_start_matches("account-");
    ManagedAccount {
        email: format!("{letter}@example.com"),
        id: person.id,
        display_name: person.display_name,
        is_admin: false,
        disabled: false,
        has_password: true,
    }
}

fn as_person(account: &ManagedAccount) -> Person {
    Person {
        id: account.id.clone(),
        display_name: account.display_name.clone(),
    }
}

/// Used by the server's clock at this moment, and not the current one.
pub fn login_entry(id: &str, kind: LoginKind) -> LoginEntry {
    let used = SERVER_CLOCK.now();
    LoginEntry {
        id: LoginId(id.into()),
        kind,
        label: match kind {
            LoginKind::App => "clowdermeet アプリ".into(),
            LoginKind::Browser => "Chrome / macOS".into(),
        },
        created_at: used,
        last_used_at: used,
        current: false,
    }
}

/// A recording of 参加者A and 参加者B with a video, of 18 minutes. The names of its files begin with the id.
pub fn recorded(id: &str, started_at: UnixMillis) -> RecordingSummary {
    let file = |name: &str, size_bytes, kind| RecordingFile {
        name: format!("{id}-{name}"),
        size_bytes,
        kind,
    };
    let of = |letter: &str| RecordingFileKind::ParticipantAudio {
        participant_id: ParticipantId(letter.into()),
        display_name: person(letter).display_name,
    };
    RecordingSummary {
        id: RecordingId(id.into()),
        video: RecordedVideo::Complete,
        started_at,
        ended_at: UnixMillis(started_at.0 + 18 * 60 * 1000),
        interrupted: false,
        files: vec![
            file("video.mp4", 48_000_000, RecordingFileKind::CompositeVideo),
            file("mixed.wav", 24_000_000, RecordingFileKind::MixedAudio),
            file("a.wav", 12_000_000, of("a")),
            file("b.wav", 12_000_000, of("b")),
            file("manifest.json", 2_000, RecordingFileKind::Manifest),
        ],
    }
}

fn password_link(account: &AccountId) -> PasswordLink {
    PasswordLink {
        url: address(&format!("password#{}", account.0)).into(),
    }
}

/// Nobody is in it or invited to it. 参加者A is the host, or 参加者B if the role is another one.
pub fn meeting(id: &str, title: &str, role: Role, guest_entry: GuestEntry) -> Meeting {
    let host = person(if role == Role::Host { "a" } else { "b" });
    let used = SERVER_CLOCK.now();
    Meeting {
        room_id: RoomId(id.into()),
        title: title.into(),
        url: link(id),
        created_at: used,
        last_used_at: used,
        role,
        host,
        recording_access: RecordingAccess::Hosts,
        people_inside: 0,
        control: role.can_manage_entry().then(|| MeetingControl {
            guest_entry,
            invited: Vec::new(),
            link_replaced: None,
            waiting: 0,
        }),
    }
}

/// The link of the meeting with this id. Like one of the server it ends in 64 digits.
pub fn link(id: &str) -> String {
    let digits: String = id.bytes().map(|byte| format!("{byte:02x}")).collect();
    address(&format!("join/{digits:0>64}")).into()
}

/// As long as `crates/server` allows it.
fn proper_name(name: &str) -> Result<String, Failure> {
    let name = name.trim();
    match name.chars().count() {
        1..=64 => Ok(name.into()),
        _ => Err(Failure::Refused(ErrorCode::InvalidRequest)),
    }
}

fn proper_address(email: &str) -> Result<String, Failure> {
    let email = email.trim().to_lowercase();
    match email.split_once('@') {
        Some((who, place)) if !who.is_empty() && !place.is_empty() => Ok(email),
        _ => Err(Failure::Refused(ErrorCode::InvalidRequest)),
    }
}

/// What a link leads to.
pub fn token_in(link: &str) -> InviteToken {
    InviteToken::from_link(link).expect("a whole link")
}

fn address(path: &str) -> Url {
    let site: Url = "https://meet.example.com".parse().expect("a valid address");
    site.join(path).expect("a valid path")
}
