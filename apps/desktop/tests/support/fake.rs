//! A server that exists only in this process, for everything that the UI can ask of it. It has one account, the
//! meetings of that account and one link, and it follows the rules of the real one: whoever is not logged in is a
//! guest, guest entry decides how guests come in, and the role decides the rest. `rules` holds both to them.
//!
//! What it knows is in public fields, which a test changes at any time. `fails` and `never_answers` bring trouble to
//! one question, and the lists at the end say what has been asked.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::{pending, ready};
use std::rc::Rc;

use clowdermeet_desktop::api::{Failure, ServerClock};
use clowdermeet_desktop::backend::{
    Backend, Entry, Joined, LoginAttempt, LostCall, MeetingChange, NotJoined, RecordingRequest,
    Reply, RoomAccess,
};
use clowdermeet_desktop::call::{
    Call, CallControl, CallState, Command, Connection, EndReason, Member, Microphone, Voice,
};
use clowdermeet_protocol::{
    Account, AccountId, AppLoginResponse, CreateRoomRequest, EntryAnswer, EntryDecision,
    EntryRequest, EntryRequestId, ErrorCode, GuestEntry, InviteInfo, InviteToken, InvitedPerson,
    LinkReplaced, LoginToken, Meeting, MeetingControl, MeetingList, ParticipantId, Person,
    RecordingAccess, RecordingState, RemovalRequest, RequestToken, Role, RoomId, SessionToken,
    UnixMillis,
};
use futures_util::future::LocalBoxFuture;
use reqwest::Url;
use tokio::sync::{mpsc, watch};

/// Five minutes ahead of this Mac.
pub const SERVER_CLOCK: ServerClock = ServerClock { ahead_ms: 300_000 };
/// The one that every login gets here.
pub const LOGIN: &str = "login-of-a";

pub struct FakeServer {
    pub offers_login: Cell<bool>,
    pub is_logged_in: Rc<Cell<bool>>,
    /// Belongs to 参加者A.
    pub account: RefCell<Account>,
    /// Everybody else with an account.
    pub people: RefCell<Vec<Person>>,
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

    /// Who asks to come in, during the call.
    pub requests: RefCell<Vec<EntryRequest>>,
    /// Guest entry and the recording are those of the meeting too. The name of ourselves is the one with which we
    /// join, unless it is set.
    pub call: watch::Sender<CallState>,
    pub record: RefCell<Result<RecordingState, Failure>>,
    pub clock: ServerClock,

    browser: watch::Sender<Option<Result<(), Failure>>>,
    commands: RefCell<Option<mpsc::UnboundedReceiver<Command>>>,
    troubles: RefCell<HashMap<Question, Trouble>>,

    questions: RefCell<Vec<Question>>,
    /// The names with which somebody asked to come in, and joined.
    pub asked_as: RefCell<Vec<String>>,
    pub joined_as: RefCell<Vec<String>>,
    /// The request that each `join` brought along.
    pub joined_with: RefCell<Vec<Option<RequestToken>>>,
    pub rejoined: RefCell<Vec<LostCall>>,
    pub created: RefCell<Vec<CreateRoomRequest>>,
    pub changed: RefCell<Vec<(RoomId, MeetingChange)>>,
    pub answered: RefCell<Vec<EntryDecision>>,
    pub removed: RefCell<Vec<RemovalRequest>>,
    pub recorded: RefCell<Vec<RecordingRequest>>,
    pub said_goodbye: Rc<Cell<bool>>,
}

/// One for each function of `Backend`, and `Call` for the way into the call after the server has let somebody in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Question {
    StartLogin,
    ResumeLogin,
    LogOut,
    Account,
    WebAddress,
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
}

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
            video: None,
        };
        let server = Rc::new(Self {
            offers_login: Cell::new(true),
            is_logged_in: Rc::new(Cell::new(role != Role::Guest)),
            account: RefCell::new(account),
            people: RefCell::new(vec![person("b"), person("c"), person("d")]),
            meetings: Default::default(),
            title: RefCell::new("定例ミーティング".into()),
            role: Cell::new(Role::Guest),
            invite: RefCell::new(token_in(&link("room"))),
            entry: Cell::new(EntryAnswer::Waiting),
            own_request: Default::default(),
            was_taken_out: Cell::new(false),
            entering: Default::default(),
            requests: Default::default(),
            call: watch::Sender::new(CallState {
                connection: Connection::Online,
                microphone: Microphone::On,
                members: vec![ourselves],
                recording: Some(RecordingState::Idle),
                guest_entry: GuestEntry::Open,
            }),
            record: RefCell::new(Ok(RecordingState::Starting)),
            clock: SERVER_CLOCK,
            browser: watch::Sender::new(None),
            commands: Default::default(),
            troubles: Default::default(),
            questions: Default::default(),
            asked_as: Default::default(),
            joined_as: Default::default(),
            joined_with: Default::default(),
            rejoined: Default::default(),
            created: Default::default(),
            changed: Default::default(),
            answered: Default::default(),
            removed: Default::default(),
            recorded: Default::default(),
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

    /// Whether somebody waits for the browser. False again once the attempt was given up.
    pub fn waits_for_browser(&self) -> bool {
        self.browser.receiver_count() > 0
    }

    /// Whether somebody still waits for a `join` or a `rejoin` that never gets its answer.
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
            meetings.insert(0, meeting(&room().0, &title, role, self.guest_entry()));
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
            video: None,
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
        self.commands.borrow_mut().as_mut()?.try_recv().ok()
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

    fn never_come_in(&self) -> Entry {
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
    fn let_in(&self, lost: LostCall, knows_of_recording: bool) -> Entry {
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
        let (control, commands) = CallControl::new();
        self.commands.replace(Some(commands));
        Box::pin(ready(Ok(Joined {
            room_title: self.title.borrow().clone(),
            role: self.own_role(),
            logged_in_as: self.logged_in_as(),
            access: lost.access,
            clock: self.clock,
            call: Call {
                control,
                state: self.call.subscribe(),
            },
        })))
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
                let people = self.people.borrow();
                let person = people.iter().find(|person| person.id == account);
                let invited = &mut control.invited;
                match invited.iter_mut().find(|one| one.person.id == account) {
                    Some(one) => one.co_host = co_host,
                    None => invited.extend(
                        person
                            .cloned()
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
            (MeetingChange::RecordingAccess(access), _) => meeting.recording_access = access,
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
        let is_logged_in = self.is_logged_in.clone();
        let account = self.account.borrow().clone();
        let login = async move {
            let came_back = browser.wait_for(Option::is_some).await;
            let outcome = came_back.expect("the server is still there").clone();
            outcome.expect("we waited for it")?;
            is_logged_in.set(true);
            Ok(AppLoginResponse {
                login_token: LoginToken(LOGIN.into()),
                account,
            })
        };
        self.reply(Question::StartLogin, || {
            Ok(LoginAttempt {
                page: address("app-login#port=50000&challenge=c4a11e"),
                login: Box::pin(login),
            })
        })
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

    fn web_address(&self) -> Reply<Url> {
        self.reply(Question::WebAddress, || Ok(address("")))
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
            self.for_account(|| Ok(self.people.borrow().clone()))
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
                    && !self.people.borrow().iter().any(|one| one.id == *account)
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
            check_name(&display_name)?;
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
        knows_of_recording: bool,
    ) -> Entry {
        self.joined_as.borrow_mut().push(display_name.clone());
        self.joined_with.borrow_mut().push(request.clone());
        match self.trouble(Question::Join) {
            None => {}
            Some(None) => return self.never_come_in(),
            Some(Some(failure)) => return Box::pin(ready(Err(failure.into()))),
        }
        let was_let_in = request.is_some_and(|request| self.is_own_request(&request))
            && matches!(self.entry.get(), EntryAnswer::LetIn { .. });
        let admission = self.for_link(&invite, || {
            check_name(&display_name)?;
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
            muted: false,
        };
        self.let_in(lost, knows_of_recording)
    }

    fn rejoin(&self, lost: LostCall, knows_of_recording: bool) -> Entry {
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
fn check_name(name: &str) -> Result<(), Failure> {
    match name.trim().chars().count() {
        1..=64 => Ok(()),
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
