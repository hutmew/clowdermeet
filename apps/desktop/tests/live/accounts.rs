//! Logging in, the meetings of an account, and who comes in how.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{AccountChange, LoginAttempt, MeetingChange, NotJoined, Reply};
use clowdermeet_protocol::{
    Account, CreateRoomRequest, EntryAnswer, EntryDecision, EntryRequest, ErrorCode, GuestEntry,
    InvitedPerson, KnownPerson, LoginKind, MailCode, Meeting, MeetingControl, Password,
    RecordingAccess, RegisteringChange, RegisteringOffer, RegistrationLinkToken, RemovalRequest,
    RequestToken, WhoMayRegister,
};
use reqwest::StatusCode;

use super::support::rules::Seat;
use super::support::stack::{Browser, ServerWithMail, go_back, link_of, new_address};
use super::*;

const RECORDING: RecordingRequest = RecordingRequest::Start(RecordingMode::Audio);

const PASSWORD: &str = "a quiet river in the rain";
const ANOTHER: &str = "seven paper lanterns at dusk";
const WRONG: &str = "neither of the two of them";

fn refused<T>(code: ErrorCode) -> Result<T, Failure> {
    Err(Failure::Refused(code))
}

impl Client {
    async fn create(&self, invited: Vec<InvitedAddress>, guest_entry: GuestEntry) -> Meeting {
        let request = CreateRoomRequest {
            title: "定例ミーティング".into(),
            invited,
            guest_entry,
            recording_access: RecordingAccess::Hosts,
        };
        self.backend.create(request).await.unwrap()
    }

    /// Logs in with an account that nobody has used before.
    async fn become_somebody(&self) {
        self.log_in(false).await;
    }

    /// As an administrator who has another password than the others.
    async fn become_administrator(&self) -> Account {
        let link = link_of("admin-link", &new_address());
        let account = Browser::set_password(&link, ANOTHER).await.account;
        self.enter(&account.email, ANOTHER).await.unwrap()
    }

    /// Somebody who is no administrator registers in a browser with `PASSWORD`, by a link from us.
    async fn brings_somebody(&self) -> Account {
        let link = self.backend.make_registration_link(1).await.unwrap().url;
        Browser::register(&link, "参加者F", PASSWORD).await.account
    }

    /// With address and password.
    async fn enter(&self, email: &str, password: &str) -> Result<Account, Failure> {
        let password = Password(password.into());
        self.backend.log_in(email.into(), password).await
    }

    async fn change_password(&self, current: &str, new: &str) -> Result<Account, Failure> {
        let [current, new] = [current, new].map(|password| Password(password.into()));
        self.backend.change_password(current, new).await
    }

    async fn change(&self, room: &RoomId, change: MeetingChange) -> Result<Meeting, Failure> {
        self.backend.change(room.clone(), change).await
    }

    async fn set_guest_entry(&self, room: &RoomId, guest_entry: GuestEntry) {
        let changed = self.change(room, MeetingChange::GuestEntry(guest_entry));
        let changed = changed.await.unwrap();
        assert_eq!(changed.control.unwrap().guest_entry, guest_entry);
    }

    async fn is_not_let_in(&self, invite: &InviteToken, request: Option<&RequestToken>) -> Failure {
        let (invite, name) = (invite.clone(), String::from("参加者B"));
        let choices = Choices::default();
        let answer = self
            .backend
            .join(invite, name, request.cloned(), choices, false);
        let NotJoined { failure, lost } = answer.await.err().expect("they have to stay outside");
        assert_eq!(lost, None);
        failure
    }

    async fn ask(&self, invite: &InviteToken, name: &str) -> RequestToken {
        self.backend.ask(invite.clone(), name.into()).await.unwrap()
    }

    fn check(&self, invite: &InviteToken, request: &RequestToken) -> Reply<EntryAnswer> {
        self.backend.check(invite.clone(), request.clone())
    }

    async fn requests(&self, room: &RoomId) -> Vec<EntryRequest> {
        self.backend.requests(room.clone()).await.unwrap()
    }

    /// Answers the only request, and returns it.
    async fn answer(&self, room: &RoomId, let_in: bool) -> EntryRequest {
        let requests = self.requests(room).await;
        let [request] = &requests[..] else {
            panic!("{requests:?}");
        };
        let decision = EntryDecision {
            requests: vec![request.id.clone()],
            let_in,
        };
        let left = self.backend.answer(room.clone(), decision).await;
        assert_eq!(left, Ok(Vec::new()));
        request.clone()
    }

    async fn take_out(
        &self,
        room: &RoomId,
        person: &Joined,
        guest_entry: Option<GuestEntry>,
    ) -> Result<Meeting, Failure> {
        let removal = RemovalRequest {
            participant_id: own_id(person),
            guest_entry,
        };
        self.backend.remove(room.clone(), removal).await
    }
}

fn invite_of(meeting: &Meeting) -> InviteToken {
    InviteToken::from_link(&meeting.url).unwrap()
}

fn control_of(meeting: &Meeting) -> &MeetingControl {
    meeting.control.as_ref().expect("a host or co-host asked")
}

fn own_id(person: &Joined) -> ParticipantId {
    person.call.state.borrow().members[0].id.clone()
}

fn role_of(state: &CallState, person: &ParticipantId) -> Option<Role> {
    let mut members = state.members.iter();
    let member = members.find(|member| member.id == *person)?;
    Some(member.role)
}

/// In the views of all of them.
async fn until_all_see(views: &mut [&mut Joined], person: &ParticipantId, role: Role) {
    for view in views {
        until(view, &format!("the role {role:?}"), |state| {
            role_of(state, person) == Some(role)
        })
        .await;
    }
}

/// For what the server only learns from the media server.
async fn eventually<T: std::fmt::Debug>(
    what: &str,
    probe: impl AsyncFn() -> T,
    reached: impl Fn(&T) -> bool,
) -> T {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let found = probe().await;
        if reached(&found) {
            return found;
        }
        assert!(Instant::now() < end, "{what}: {found:?}");
        sleep(Duration::from_millis(200)).await;
    }
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_browser_brings_a_login_to_the_app() {
    let _alone = alone();
    let [app, app_at_the_next_start] = [Client::new(), Client::new()];
    app.runtime.block_on(async {
        let browser = Browser::log_in().await;
        let mut news = app.backend.new_logins();
        let attempt = app.backend.start_login().await.unwrap();
        let LoginAttempt { page, login } = attempt;
        assert_eq!(page.path(), "/app-login");
        let shown = reqwest::get(page.clone()).await.unwrap();
        assert_eq!(shown.status(), StatusCode::OK);

        // Any page in the browser can come up with a code of its own.
        let wrong = go_back(&page, "made-up").await.unwrap();
        assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
        let account = app.backend.account().await;
        assert_eq!(account, refused(ErrorCode::LoginRequired));

        let right = browser.allow(&page).await.unwrap();
        assert_eq!(right.status(), StatusCode::OK);
        let text = right.text().await.unwrap();
        assert!(text.contains("ログインしました。アプリに戻ってください。"));
        assert_eq!(login.await, Ok(browser.account.clone()));
        assert_eq!(app.backend.account().await, Ok(browser.account.clone()));
        assert!(go_back(&page, "late").await.is_err(), "still listening");

        let next = &app_at_the_next_start.backend;
        let kept = news.recv().await.unwrap().answer;
        let account = next.resume_login(kept.login_token).await;
        assert_eq!(account, Ok(browser.account.clone()));

        app.backend.log_out().await.unwrap();
        assert_eq!(next.account().await, refused(ErrorCode::LoginRequired));
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_new_meeting_is_in_the_list_of_everybody_who_belongs_to_it() {
    let _alone = alone();
    let [host, co_host, invited, stranger] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        for client in [&host, &stranger] {
            client.become_somebody().await;
        }
        let list = vec![co_host.log_in(true).await, invited.log_in(false).await];
        let ourselves = host.backend.account().await.unwrap();
        // Nobody finds others here before they have invited them.
        assert_eq!(host.backend.people().await, Ok(Vec::new()));

        let earlier = host.create(Vec::new(), GuestEntry::Closed).await;
        let created = host.create(list.clone(), GuestEntry::Ask).await;
        assert_eq!(
            (created.role, &created.host.id),
            (Role::Host, &ourselves.id)
        );
        assert_eq!(control_of(&created).guest_entry, GuestEntry::Ask);
        // The host sees whom they have typed, and no name before somebody has been here.
        let is_it = |person: &InvitedPerson, wanted: &InvitedAddress| {
            person.email.as_ref() == Some(&wanted.email)
                && person.co_host == wanted.co_host
                && person.display_name.is_none()
        };
        let on_list = &control_of(&created).invited;
        assert_eq!(on_list.len(), 2);
        assert!(
            list.iter()
                .all(|wanted| on_list.iter().any(|one| is_it(one, wanted))),
            "{on_list:?}"
        );
        let mut people = host.backend.people().await.unwrap();
        let mut expected: Vec<_> = list
            .iter()
            .map(|one| KnownPerson {
                email: one.email.clone(),
                display_name: None,
            })
            .collect();
        for people in [&mut people, &mut expected] {
            people.sort_by(|one, other| one.email.cmp(&other.email));
        }
        assert_eq!(people, expected);
        assert_eq!(stranger.backend.people().await, Ok(Vec::new()));

        let list_of = async |client: &Client| client.backend.meetings(20).await.unwrap();
        // The last used first.
        let hosts = list_of(&host).await;
        assert_eq!(hosts.meetings, [created.clone(), earlier.clone()]);
        assert!(!hosts.more);
        assert!(host.backend.meetings(1).await.unwrap().more);
        let theirs = &list_of(&co_host).await.meetings[0];
        assert_eq!(theirs.role, Role::CoHost);
        // Not the addresses, which are nobody's business but the host's.
        let mut on_list = control_of(theirs).invited.iter();
        assert!(on_list.all(|one| one.email.is_none()));
        let [theirs] = &list_of(&invited).await.meetings[..] else {
            panic!("only this one is theirs");
        };
        assert_eq!((theirs.role, &theirs.control), (Role::Invited, &None));
        assert_eq!(list_of(&stranger).await.meetings, []);
        let looking = stranger.backend.meeting(created.room_id.clone()).await;
        assert_eq!(looking, refused(ErrorCode::Forbidden));

        // Whoever comes in is counted, and brings the meeting to the top.
        host.join(&invite_of(&earlier), "参加者A").await;
        let hosts = eventually(
            "somebody is inside",
            async || list_of(&host).await.meetings,
            |meetings| meetings[0].people_inside == 1,
        );
        let hosts = hosts.await;
        assert_eq!(hosts[0].room_id, earlier.room_id);
        assert_eq!(hosts[1].room_id, created.room_id);
        host.backend.leave().await;
    });
}

/// The tests of the windows rely on a fake server, which has to pass the same as this one.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn everybody_may_do_what_their_role_allows() {
    let _alone = alone();
    let [host, co_host, invited, stranger, guest] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        host.become_somebody().await;
        stranger.become_somebody().await;
        let list = vec![co_host.log_in(true).await, invited.log_in(false).await];
        let meeting = host.create(list, GuestEntry::Open).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let everybody = [
            (&guest, "参加者E", Role::Guest),
            (&stranger, "参加者D", Role::Guest),
            (&invited, "参加者C", Role::Invited),
            (&co_host, "参加者B", Role::CoHost),
            (&host, "参加者A", Role::Host),
        ];
        let mut inside = Vec::new();
        for (client, name, role) in everybody {
            inside.push((client, role, client.join(invite, name).await));
        }
        let [.., (_, _, hosts_view)] = &inside[..] else {
            panic!("the host is inside");
        };
        let hosts_id = own_id(hosts_view);
        host.set_guest_entry(room, GuestEntry::Ask).await;
        for (client, role, view) in &inside {
            // The co-host makes another link.
            let meeting = host.backend.meeting(room.clone()).await.unwrap();
            let seat = Seat {
                backend: &client.backend,
                role: *role,
                access: view.access.clone(),
                invite: invite_of(&meeting),
                host: hosts_id.clone(),
            };
            seat.follows_the_rules().await;
        }
        for (client, ..) in everybody {
            client.backend.leave().await;
        }
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_settings_of_a_meeting_decide_who_comes_in() {
    let _alone = alone();
    let [host, invited, guest, stranger] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        host.become_somebody().await;
        let email = invited.log_in(false).await.email;
        let meeting = host.create(Vec::new(), GuestEntry::Open).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let mut guests_view = guest.join(invite, "参加者B").await;
        assert_eq!(
            guests_view.call.state.borrow().guest_entry,
            GuestEntry::Open
        );

        // What the page before joining shows to somebody who is not on the list, and to somebody who is.
        let door = async |client: &Client, invite: &InviteToken| {
            let info = client.backend.invite(invite.clone()).await;
            info.map(|info| (info.role, info.entry, info.recording_active))
        };
        for (guest_entry, refusal) in [
            (GuestEntry::Ask, ErrorCode::MustAsk),
            (GuestEntry::Closed, ErrorCode::EntryClosed),
        ] {
            host.set_guest_entry(room, guest_entry).await;
            // It is not said whether the meeting is being recorded.
            let outside = Ok((Role::Guest, guest_entry, None));
            assert_eq!(door(&stranger, invite).await, outside);
            let failure = stranger.is_not_let_in(invite, None).await;
            assert_eq!(failure, Failure::Refused(refusal));
            until(&mut guests_view, "guest entry for those inside", |state| {
                state.guest_entry == guest_entry
            })
            .await;
        }
        let asking = stranger.backend.ask(invite.clone(), "参加者C".into()).await;
        assert_eq!(asking, refused(ErrorCode::EntryClosed));

        // Whoever was inside comes back without asking.
        guest.backend.leave().await;
        let lost = LostCall {
            access: guests_view.access.clone(),
            choices: Choices::default(),
            stay: None,
        };
        let back = guest.backend.rejoin(lost, true).await;
        let mut guests_view = back.map_err(|not_joined| not_joined.failure).unwrap();

        // Onto the list, with the mark, without it, and off again.
        let put = |co_host| MeetingChange::Invite {
            // The same address in capital letters.
            email: email.to_uppercase(),
            co_host,
        };
        let shows = async |role, entry| {
            let recording = (entry == GuestEntry::Open).then_some(false);
            assert_eq!(door(&invited, invite).await, Ok((role, entry, recording)));
        };
        let changed = host.change(room, put(false)).await.unwrap();
        shows(Role::Invited, GuestEntry::Open).await;
        let id = control_of(&changed).invited[0].id.clone();
        for (co_host, role) in [(true, Role::CoHost), (false, Role::Invited)] {
            let id = id.clone();
            let change = MeetingChange::CoHost { id, co_host };
            host.change(room, change).await.unwrap();
            shows(role, GuestEntry::Open).await;
        }
        host.change(room, MeetingChange::Uninvite(id))
            .await
            .unwrap();
        shows(Role::Guest, GuestEntry::Closed).await;
        let changed = host.change(room, put(true)).await.unwrap();
        shows(Role::CoHost, GuestEntry::Open).await;
        let id = control_of(&changed).invited[0].id.clone();

        // The answer to this one does not come with the meeting, so the app asks for it.
        let everyone = MeetingChange::RecordingAccess(RecordingAccess::Everyone);
        let changed = host.change(room, everyone.clone()).await.unwrap();
        assert_eq!(changed.recording_access, RecordingAccess::Everyone);

        // A co-host changes who comes in, and nothing else.
        for change in [everyone, put(false), MeetingChange::Uninvite(id)] {
            let changed = invited.change(room, change).await;
            assert_eq!(changed, refused(ErrorCode::Forbidden));
        }
        invited.set_guest_entry(room, GuestEntry::Open).await;
        let replaced = invited.change(room, MeetingChange::NewLink).await.unwrap();
        let by = &control_of(&replaced).link_replaced.as_ref().unwrap().by;
        assert_eq!(by.id, invited.backend.account().await.unwrap().id);
        assert_eq!(door(&stranger, invite).await, refused(ErrorCode::NotFound));
        let invite = &invite_of(&replaced);
        let open = Ok((Role::Guest, GuestEntry::Open, Some(false)));
        assert_eq!(door(&stranger, invite).await, open);
        until(&mut guests_view, "guests come in again", |state| {
            state.guest_entry == GuestEntry::Open
        })
        .await;
        guest.backend.leave().await;
    });
}

/// The connection, and with it the sound, goes on through every change.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_new_role_shows_during_the_call() {
    let _alone = alone();
    let [host, person] = [Client::new(), Client::new()];
    host.runtime.block_on(async {
        host.become_somebody().await;
        let meeting = host.create(Vec::new(), GuestEntry::Open).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let mut hosts_view = host.join(invite, "参加者A").await;
        let mut own_view = person.join(invite, "参加者B").await;
        let ourselves = own_id(&own_view);
        let mut views = [&mut hosts_view, &mut own_view];
        until_all_see(&mut views, &ourselves, Role::Guest).await;
        let [hosts_view, own_view] = views;
        let mut state = own_view.call.state.clone();
        let interrupted = tokio::spawn(async move {
            let offline = |state: &CallState| state.connection != Connection::Online;
            let _ = state.wait_for(offline).await;
        });
        host.record(&hosts_view.access, RECORDING).await;
        let access = own_view.access.clone();
        let refusal = person.backend.record(access.clone(), RECORDING).await;
        assert_eq!(refusal, refused(ErrorCode::Forbidden));

        // An account without a place in the meeting changes nothing.
        let browser = Browser::log_in().await;
        let LoginAttempt { page, login } = person.backend.start_login().await.unwrap();
        let back = browser.allow(&page).await.unwrap();
        assert_eq!(back.status(), StatusCode::OK);
        let email = login.await.unwrap().email;
        let role = person.backend.identify(access.clone()).await;
        assert_eq!(role, Ok(Role::Guest));

        // From here on the call follows the list by itself.
        let stop = RecordingRequest::Stop;
        for (mark, role) in [
            (Some(true), Role::CoHost),
            (Some(false), Role::Invited),
            (None, Role::Guest),
            (Some(true), Role::CoHost),
        ] {
            let now = host.backend.meeting(room.clone()).await.unwrap();
            let on_list = control_of(&now).invited.first().map(|one| one.id.clone());
            let change = match (mark, on_list) {
                (Some(co_host), None) => MeetingChange::Invite {
                    email: email.clone(),
                    co_host,
                },
                (Some(co_host), Some(id)) => MeetingChange::CoHost { id, co_host },
                (None, id) => MeetingChange::Uninvite(id.expect("they are on the list")),
            };
            host.change(room, change).await.unwrap();
            until_all_see(&mut [&mut *hosts_view, &mut *own_view], &ourselves, role).await;
            let answer = person.backend.requests(room.clone()).await;
            let stopping = person.backend.record(access.clone(), stop);
            if role.can_manage_entry() {
                assert_eq!(answer, Ok(Vec::new()));
                assert_eq!(stopping.await, Ok(RecordingState::Idle));
                let again = person.backend.record(access.clone(), RECORDING);
                again.await.unwrap();
            } else {
                assert_eq!(answer, refused(ErrorCode::Forbidden));
                assert_eq!(stopping.await, refused(ErrorCode::Forbidden));
            }
        }

        // The login ends in the browser. Whoever was in the call stays in it, as a guest.
        browser.end_all_other_logins().await;
        until_all_see(
            &mut [&mut *hosts_view, &mut *own_view],
            &ourselves,
            Role::Guest,
        )
        .await;
        let answer = person.backend.requests(room.clone()).await;
        assert_eq!(answer, refused(ErrorCode::LoginRequired));
        assert!(!interrupted.is_finished(), "the call was interrupted");
        assert_eq!(own_id(own_view), ourselves);
        until(hosts_view, "they are heard", hears_somebody).await;
        person.backend.leave().await;
        host.record(&hosts_view.access, stop).await;
        host.backend.leave().await;
    });
}

/// Somebody who was in the call before the login, with the login of an account that is on the list.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_logs_in_during_the_call_gets_their_place() {
    let _alone = alone();
    let [host, person, account_of_the_person] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        let login = log_in().await;
        host.become_somebody().await;
        let list = vec![InvitedAddress {
            email: login.account.email.clone(),
            co_host: true,
        }];
        let meeting = host.create(list, GuestEntry::Open).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let mut hosts_view = host.join(invite, "参加者A").await;
        let mut own_view = person.join(invite, "参加者B").await;
        let ourselves = own_id(&own_view);
        host.record(&hosts_view.access, RECORDING).await;
        until(&mut hosts_view, "the guest is heard", hears_somebody).await;
        sleep(Duration::from_secs(1)).await;

        let backend = &person.backend;
        backend
            .resume_login(login.login_token.clone())
            .await
            .unwrap();
        let role = backend.identify(own_view.access.clone()).await;
        assert_eq!(role, Ok(Role::CoHost));
        let mut views = [&mut hosts_view, &mut own_view];
        until_all_see(&mut views, &ourselves, Role::CoHost).await;
        sleep(Duration::from_secs(2)).await;
        host.record(&hosts_view.access, RecordingRequest::Stop)
            .await;
        // One file, without a gap at the moment of the login.
        let silence = Recorded::of(room).longest_silence("参加者B");
        assert!(silence < Duration::from_millis(500), "{silence:?}");

        // A second device of the same account is somebody of their own.
        let other = &account_of_the_person;
        other.backend.resume_login(login.login_token).await.unwrap();
        let second = other.join(invite, "参加者B").await;
        assert_eq!(second.role, Role::CoHost);
        assert_ne!(own_id(&second), ourselves);
        until(&mut own_view, "both devices", |state| {
            state.members.len() == 3
        })
        .await;
        for client in [&other, &&person, &&host] {
            client.backend.leave().await;
        }
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_asks_is_let_in_and_can_be_taken_out_again() {
    let _alone = alone();
    let [host, guest] = [Client::new(), Client::new()];
    host.runtime.block_on(async {
        host.become_somebody().await;
        let meeting = host.create(Vec::new(), GuestEntry::Ask).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let mut hosts_view = host.join(invite, "参加者A").await;
        host.record(&hosts_view.access, RECORDING).await;

        let request = &guest.ask(invite, "参加者C").await;
        assert_eq!(guest.check(invite, request).await, Ok(EntryAnswer::Waiting));
        // Waiting is not enough.
        let must_ask = Failure::Refused(ErrorCode::MustAsk);
        assert_eq!(guest.is_not_let_in(invite, Some(request)).await, must_ask);
        let waiting = host.backend.meeting(room.clone()).await.unwrap();
        assert_eq!(control_of(&waiting).waiting, 1);

        let asked = host.answer(room, true).await;
        assert_eq!(
            (&*asked.display_name, asked.account_name),
            ("参加者C", None)
        );
        let let_in = EntryAnswer::LetIn {
            recording_active: true,
        };
        assert_eq!(guest.check(invite, request).await, Ok(let_in));
        // As if the recording had begun just now. The request is used by then, and the session leads in.
        let name = "参加者D".into();
        let (invite_again, request_again) = (invite.clone(), Some(request.clone()));
        let choices = Choices::default();
        let answer = guest
            .backend
            .join(invite_again, name, request_again, choices, false);
        let NotJoined { failure, lost } = answer.await.err().expect("nobody has told them");
        assert_eq!(failure, Failure::Recorded);
        assert_eq!(hosts_view.call.state.borrow().members.len(), 1);
        let answer = guest.backend.rejoin(lost.unwrap(), true).await;
        let mut guests_view = answer.map_err(|not_joined| not_joined.failure).unwrap();
        assert_eq!(guests_view.role, Role::Guest);
        // The host has decided by the name in the request.
        until(
            &mut hosts_view,
            "the guest is there",
            |state| matches!(state.members.as_slice(), [_, guest] if guest.name == "参加者C"),
        )
        .await;
        assert_eq!(guest.is_not_let_in(invite, Some(request)).await, must_ask);

        host.take_out(room, &guests_view, None).await.unwrap();
        until(&mut guests_view, "taken out", |state| {
            state.connection == Connection::Ended(EndReason::Removed)
        })
        .await;
        until(&mut hosts_view, "the guest is gone", |state| {
            state.members.len() == 1
        })
        .await;
        // There is no way back but to ask again.
        let lost = LostCall {
            access: guests_view.access.clone(),
            choices: Choices::default(),
            stay: None,
        };
        let back = guest.backend.rejoin(lost, true).await.err().unwrap();
        assert_eq!(back, Failure::Refused(ErrorCode::Unauthorized).into());
        assert_eq!(guest.is_not_let_in(invite, None).await, must_ask);
        let request = &guest.ask(invite, "参加者C").await;
        assert_eq!(guest.check(invite, request).await, Ok(EntryAnswer::Waiting));

        host.record(&hosts_view.access, RecordingRequest::Stop)
            .await;
        host.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_is_refused_or_shut_out_stays_outside() {
    let _alone = alone();
    let [host, invited, guest] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        host.become_somebody().await;
        let account = invited.log_in(false).await;
        let meeting = host.create(Vec::new(), GuestEntry::Ask).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let must_ask = Failure::Refused(ErrorCode::MustAsk);

        let request = &guest.ask(invite, "参加者B").await;
        host.answer(room, false).await;
        assert_eq!(guest.check(invite, request).await, Ok(EntryAnswer::Refused));
        assert_eq!(guest.is_not_let_in(invite, Some(request)).await, must_ask);

        // Somebody who takes the request back is not in the list any more.
        let request = &guest.ask(invite, "参加者B").await;
        assert_eq!(host.requests(room).await.len(), 1);
        let withdrawing = guest.backend.withdraw(invite.clone(), request.clone());
        withdrawing.await.unwrap();
        assert_eq!(host.requests(room).await, []);
        assert_eq!(guest.is_not_let_in(invite, Some(request)).await, must_ask);

        // The account of somebody who is logged in stands beside the name that they have typed.
        let request = &guest.ask(invite, "参加者B").await;
        let of_the_account = &invited.ask(invite, "参加者D").await;
        let name = invited.backend.account().await.unwrap().display_name;
        let requests = host.requests(room).await;
        let shown = requests
            .iter()
            .map(|request| (&*request.display_name, request.account_name.as_deref()));
        let shown: Vec<_> = shown.collect();
        assert_eq!(shown, [("参加者B", None), ("参加者D", Some(&*name))]);

        // Shut out while they wait. Whoever is put on the list comes in all the same.
        host.set_guest_entry(room, GuestEntry::Closed).await;
        assert_eq!(guest.check(invite, request).await, Ok(EntryAnswer::Closed));
        let closed = Failure::Refused(ErrorCode::EntryClosed);
        assert_eq!(guest.is_not_let_in(invite, Some(request)).await, closed);
        let put = MeetingChange::Invite {
            email: account.email,
            co_host: false,
        };
        host.change(room, put).await.unwrap();
        let let_in = Ok(EntryAnswer::LetIn {
            recording_active: false,
        });
        assert_eq!(invited.check(invite, of_the_account).await, let_in);
        assert_eq!(invited.join(invite, "参加者D").await.role, Role::Invited);

        // Whoever waits when the door opens is in, also if it closes for others a moment later.
        host.set_guest_entry(room, GuestEntry::Ask).await;
        let request = &guest.ask(invite, "参加者B").await;
        host.set_guest_entry(room, GuestEntry::Open).await;
        host.set_guest_entry(room, GuestEntry::Ask).await;
        assert_eq!(guest.check(invite, request).await, let_in);
        for client in [&guest, &invited] {
            client.backend.leave().await;
        }
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn taking_out_an_invited_person_takes_them_off_the_list() {
    let _alone = alone();
    let [host, co_host, invited] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        host.become_somebody().await;
        let list = vec![co_host.log_in(true).await, invited.log_in(false).await];
        let meeting = host.create(list, GuestEntry::Open).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let co_hosts_view = co_host.join(invite, "参加者C").await;
        let mut view = invited.join(invite, "参加者D").await;

        // That would change the list of the host.
        let refusal = co_host.take_out(room, &view, None).await;
        assert_eq!(refusal, refused(ErrorCode::Forbidden));
        let refusal = invited.take_out(room, &co_hosts_view, None).await;
        assert_eq!(refusal, refused(ErrorCode::Forbidden));

        let left = host.take_out(room, &view, Some(GuestEntry::Ask)).await;
        let left = left.unwrap();
        let control = control_of(&left);
        assert_eq!(control.guest_entry, GuestEntry::Ask);
        assert!(matches!(&control.invited[..], [other] if other.co_host));
        until(&mut view, "taken out", |state| {
            state.connection == Connection::Ended(EndReason::Removed)
        })
        .await;
        assert_eq!(invited.backend.meetings(20).await.unwrap().meetings, []);
        let door = invited.backend.invite(invite.clone()).await.unwrap();
        assert_eq!((door.role, door.entry), (Role::Guest, GuestEntry::Ask));
        co_host.backend.leave().await;
    });
}

/// Their client goes on trying by itself, and the media server still knows them.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_is_taken_out_without_a_connection_does_not_slip_back_in() {
    let _alone = alone();
    let [host, guest] = [Client::new(), Client::new()];
    host.runtime.block_on(async {
        host.become_somebody().await;
        let meeting = host.create(Vec::new(), GuestEntry::Open).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let mut hosts_view = host.join(invite, "参加者A").await;
        let api = Api::new(server().parse().unwrap()).unwrap();
        let (mut joined, clock) = api.join(invite, "参加者B".into(), None).await.unwrap();
        let (url, way) = way_to(&joined.livekit_url).await;
        joined.livekit_url = url;
        let leave = watch::Sender::new(());
        let call = connect(&joined, Permissions::granted(), leave.subscribe()).await;
        let access = RoomAccess {
            room: room.clone(),
            session: joined.session_token.clone(),
        };
        let mut guests_view = Joined {
            room_title: joined.room_title,
            role: joined.role,
            logged_in_as: joined.logged_in_as,
            access: access.clone(),
            clock,
            stay: None,
            call: call.unwrap(),
        };
        until(&mut hosts_view, "the guest is heard", hears_somebody).await;

        way.send_replace(Way::Closed);
        until(&mut guests_view, "no connection", |state| {
            state.connection == Connection::Reconnecting
        })
        .await;
        let ask = Some(GuestEntry::Ask);
        host.take_out(room, &guests_view, ask).await.unwrap();
        until(&mut hosts_view, "the guest is gone", |state| {
            state.members.len() == 1
        })
        .await;
        let mut state = hosts_view.call.state.clone();
        let is_back = tokio::spawn(async move {
            let _ = state.wait_for(|state| state.members.len() > 1).await;
        });
        way.send_replace(Way::Open);
        until(&mut guests_view, "it is over", |state| {
            state.connection == Connection::Ended(EndReason::ConnectionLost)
        })
        .await;

        // The app tries this next, because the connection was lost, and then says that it is over.
        let lost = LostCall {
            access,
            choices: Choices::default(),
            stay: None,
        };
        let back = guest.backend.rejoin(lost, true).await.err().unwrap();
        assert_eq!(back, Failure::Refused(ErrorCode::Unauthorized).into());
        assert!(!is_back.is_finished(), "somebody has seen them again");
        host.backend.leave().await;
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn a_password_brings_a_login_to_the_app() {
    let _alone = alone();
    let [administrator, app, app_at_the_next_start] = std::array::from_fn(|_| Client::new());
    app.runtime.block_on(async {
        administrator.become_somebody().await;
        let account = administrator.brings_somebody().await;
        let mut news = app.backend.new_logins();
        for (email, password) in [
            (&*account.email, WRONG),
            ("nobody@example.com", PASSWORD),
            ("no address", PASSWORD),
        ] {
            let answer = app.enter(email, password).await;
            assert_eq!(answer, refused(ErrorCode::LoginFailed), "{email}");
        }
        assert!(!app.backend.has_login());

        // An address is the same in capital letters.
        let email = format!(" {} ", account.email.to_uppercase());
        assert_eq!(app.enter(&email, PASSWORD).await, Ok(account.clone()));
        assert_eq!(app.backend.account().await, Ok(account.clone()));

        let kept = news.recv().await.unwrap().answer;
        assert!(news.try_recv().is_err(), "a wrong password was a login");
        let next = &app_at_the_next_start.backend;
        assert_eq!(next.resume_login(kept.login_token).await, Ok(account));
        app.backend.log_out().await.unwrap();
        assert_eq!(next.account().await, refused(ErrorCode::LoginRequired));
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn another_password_ends_the_other_logins_during_a_call() {
    let _alone = alone();
    let [host, first, second] = std::array::from_fn(|_| Client::new());
    host.runtime.block_on(async {
        host.become_somebody().await;
        let account = host.brings_somebody().await;
        for app in [&first, &second] {
            app.enter(&account.email, PASSWORD).await.unwrap();
        }
        let invited = InvitedAddress {
            email: account.email.clone(),
            co_host: true,
        };
        let meeting = host.create(vec![invited], GuestEntry::Open).await;
        let invite = &invite_of(&meeting);
        let mut hosts_view = host.join(invite, "参加者A").await;
        let mut own_view = second.join(invite, "参加者B").await;
        let ourselves = own_id(&own_view);
        let mut views = [&mut hosts_view, &mut own_view];
        until_all_see(&mut views, &ourselves, Role::CoHost).await;

        for (current, new, code) in [
            (WRONG, ANOTHER, ErrorCode::LoginFailed),
            (PASSWORD, "too short", ErrorCode::InvalidRequest),
            (PASSWORD, "aaaaaaaaaaaaaaaaaaaa", ErrorCode::WeakPassword),
        ] {
            assert_eq!(first.change_password(current, new).await, refused(code));
        }
        assert_eq!(second.backend.account().await, Ok(account.clone()));

        let changed = first.change_password(PASSWORD, ANOTHER).await;
        assert_eq!(changed, Ok(account.clone()));
        assert_eq!(first.backend.account().await, Ok(account.clone()));
        let logins = first.backend.logins().await.unwrap();
        let logins: Vec<_> = logins.iter().map(|one| (one.kind, one.current)).collect();
        assert_eq!(logins, [(LoginKind::App, true)]);

        // The other one stays in the call, as a guest.
        until_all_see(&mut views, &ourselves, Role::Guest).await;
        let [_, own_view] = views;
        assert_eq!(own_view.call.state.borrow().connection, Connection::Online);
        let answer = second.backend.account().await;
        assert_eq!(answer, refused(ErrorCode::LoginRequired));
        let answer = second.enter(&account.email, PASSWORD).await;
        assert_eq!(answer, refused(ErrorCode::LoginFailed));
        second.enter(&account.email, ANOTHER).await.unwrap();
        let role = second.backend.identify(own_view.access.clone()).await;
        assert_eq!(role, Ok(Role::CoHost));
        for client in [&second, &host] {
            client.backend.leave().await;
        }
    });
}

/// By its mark the server tells the app of the owner from everybody else who types this address.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn strangers_with_wrong_passwords_do_not_keep_the_owner_out() {
    let _alone = alone();
    let [administrator, app, app_at_the_next_start, stranger] =
        std::array::from_fn(|_| Client::new());
    app.runtime.block_on(async {
        administrator.become_somebody().await;
        let account = administrator.brings_somebody().await;
        let mut news = app.backend.new_logins();
        app.enter(&account.email, PASSWORD).await.unwrap();
        let kept = news.recv().await.unwrap().answer;
        app.backend.log_out().await.unwrap();

        let mut wrong = 0;
        while stranger.enter(&account.email, WRONG).await == refused(ErrorCode::LoginFailed) {
            wrong += 1;
            assert!(wrong < 10, "nothing stops them");
        }
        // Also with the right one.
        let too_many = refused(ErrorCode::TooManyAttempts);
        assert_eq!(stranger.enter(&account.email, PASSWORD).await, too_many);

        // The login has ended, and the mark is still good, also after the next start.
        assert_eq!(
            app.enter(&account.email, PASSWORD).await,
            Ok(account.clone())
        );
        let next = &app_at_the_next_start;
        next.backend.resume_mark(kept.mark);
        assert_eq!(
            next.enter(&account.email, PASSWORD).await,
            Ok(account.clone())
        );
        // That helps nobody else.
        assert_eq!(stranger.enter(&account.email, PASSWORD).await, too_many);
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn people_look_after_their_own_account() {
    let _alone = alone();
    let [administrator, app, other_app] = std::array::from_fn(|_| Client::new());
    app.runtime.block_on(async {
        administrator.become_somebody().await;
        // Registering has logged a browser in.
        let account = administrator.brings_somebody().await;
        for app in [&other_app, &app] {
            app.enter(&account.email, PASSWORD).await.unwrap();
        }

        let renamed = app.backend.rename("参加者E".into()).await.unwrap();
        assert_eq!(renamed.display_name, "参加者E");
        assert_eq!(app.backend.account().await, Ok(renamed.clone()));
        // Others can have the same name.
        let other = administrator.backend.rename("参加者E".into()).await;
        assert_eq!(other.unwrap().display_name, "参加者E");
        let answer = app.backend.rename("   ".into()).await;
        assert_eq!(answer, refused(ErrorCode::InvalidRequest));
        assert_eq!(app.backend.account().await, Ok(renamed));

        let logins = app.backend.logins().await.unwrap();
        let [own, others, browser] = &logins[..] else {
            panic!("{logins:?}");
        };
        assert_eq!((own.kind, own.current), (LoginKind::App, true));
        assert_eq!((others.kind, others.current), (LoginKind::App, false));
        assert_eq!(browser.kind, LoginKind::Browser);

        app.backend.end_login(others.id.clone()).await.unwrap();
        let answer = other_app.backend.account().await;
        assert_eq!(answer, refused(ErrorCode::LoginRequired));
        let again = app.backend.end_login(others.id.clone()).await;
        assert_eq!(again, refused(ErrorCode::NotFound));
        assert_eq!(app.backend.logins().await.unwrap().len(), 2);
        app.backend.end_other_logins().await.unwrap();
        let logins = app.backend.logins().await.unwrap();
        assert!(matches!(&logins[..], [left] if left.current), "{logins:?}");
    });
}

/// On a server that sends no mail, where nobody has to type a code.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn whoever_has_a_link_registers_in_the_app() {
    let _alone = alone();
    let [administrator, person, other] = std::array::from_fn(|_| Client::new());
    administrator.runtime.block_on(async {
        administrator.become_somebody().await;
        let backend = &administrator.backend;
        let options = person.backend.login_options().await.unwrap();
        assert_eq!(options.registering, RegisteringOffer::Link);
        assert!(!options.mail);

        let made = backend.make_registration_link(1).await.unwrap();
        let link = RegistrationLinkToken::from_link(&made.url);
        let email = new_address();
        let start = async |link: Option<RegistrationLinkToken>| {
            person.backend.start_registering(email.clone(), link).await
        };
        assert_eq!(start(None).await, refused(ErrorCode::LinkNeeded));
        let made_up = RegistrationLinkToken("made-up".into());
        assert_eq!(start(Some(made_up)).await, refused(ErrorCode::NotFound));
        let started = start(link.clone()).await.unwrap();
        assert!(!started.needs_code);

        let mut news = person.backend.new_logins();
        let password = || Password(PASSWORD.into());
        let register = person
            .backend
            .register(started.proof, "参加者F".into(), password());
        let account = register.await.unwrap();
        assert_eq!((&account.email, account.is_admin), (&email, false));
        // It is the login of this app, as after a password.
        assert_eq!(person.backend.account().await, Ok(account.clone()));
        assert_eq!(news.recv().await.unwrap().answer.account, account);

        // The link was for one person. Whoever holds on to it is not told more.
        let links = backend.registration_links().await.unwrap();
        assert!(links.iter().all(|one| one.id != made.link.id));
        let late = other.backend.start_registering(new_address(), link).await;
        assert_eq!(late, refused(ErrorCode::NotFound));

        // An administrator ends another one before anybody has used it.
        let made = backend.make_registration_link(10).await.unwrap();
        let link = RegistrationLinkToken::from_link(&made.url);
        backend.end_registration_link(made.link.id).await.unwrap();
        let late = other.backend.start_registering(new_address(), link).await;
        assert_eq!(late, refused(ErrorCode::NotFound));

        // Nobody can prove who they are without a mail. So there is no other password.
        let answer = other.backend.start_password_reset(email).await;
        assert_eq!(answer, refused(ErrorCode::MailUnavailable));

        // Another address only needs the password.
        let new = new_address();
        let start = async |current: Option<&str>| {
            let current = current.map(|password| Password(password.into()));
            person.backend.start_new_email(new.clone(), current).await
        };
        assert_eq!(start(None).await, refused(ErrorCode::InvalidRequest));
        assert_eq!(start(Some(WRONG)).await, refused(ErrorCode::LoginFailed));
        let started = start(Some(PASSWORD)).await.unwrap();
        assert!(!started.needs_code);
        let changed = person.backend.finish_new_email(started.proof, None).await;
        assert_eq!(changed.unwrap().email, new);
        assert_eq!(person.backend.account().await.unwrap().email, new);
    });
}

/// On a server that sends mail, to a receiver of ours.
#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn the_codes_from_the_mails_open_and_change_an_account() {
    let _alone = alone();
    let runtime = Runtime::new().unwrap();
    let server = runtime.block_on(ServerWithMail::start());
    let [administrator, app, other_app] = std::array::from_fn(|_| Client::of(&server.address));
    // The last of so many mails to this address.
    let code = async |email: &str, number: usize| {
        let mail = server.mail.wait_for(email, number).await;
        MailCode(mail.code().expect("a mail with a code"))
    };
    runtime.block_on(async {
        let link = server.link_of("admin-link", &new_address());
        let account = Browser::set_password(&link, ANOTHER).await.account;
        administrator.enter(&account.email, ANOTHER).await.unwrap();
        let link = administrator.backend.make_registration_link(1).await;
        let link = RegistrationLinkToken::from_link(&link.unwrap().url);
        assert!(app.backend.login_options().await.unwrap().mail);

        // Registering.
        let email = new_address();
        let started = app.backend.start_registering(email.clone(), link).await;
        let started = started.unwrap();
        assert!(started.needs_code);
        let proof = || started.proof.clone();
        let (name, password) = (String::from("参加者F"), || Password(PASSWORD.into()));
        let early = app.backend.register(proof(), name.clone(), password());
        assert_eq!(early.await, refused(ErrorCode::NotFound));
        let right = code(&email, 1).await;
        let wrong = match right.0.as_str() {
            "00000000" => "00000001",
            _ => "00000000",
        };
        let wrong = app.backend.prove(proof(), MailCode(wrong.into())).await;
        assert_eq!(wrong, refused(ErrorCode::CodeWrong));
        app.backend.prove(proof(), right).await.unwrap();
        let account = app.backend.register(proof(), name, password()).await;
        let account = account.unwrap();
        assert_eq!((&account.email, account.email_proven), (&email, true));
        assert_eq!(app.backend.account().await, Ok(account.clone()));

        // Another password for whoever has forgotten it. The other app is out.
        other_app.enter(&email, PASSWORD).await.unwrap();
        let started = app.backend.start_password_reset(email.clone()).await;
        let proof = started.unwrap().proof;
        let right = code(&email, 2).await;
        app.backend.prove(proof.clone(), right).await.unwrap();
        let changed = app.backend.reset_password(proof, Password(ANOTHER.into()));
        assert_eq!(changed.await, Ok(account.clone()));
        assert_eq!(app.backend.account().await, Ok(account));
        let answer = other_app.backend.account().await;
        assert_eq!(answer, refused(ErrorCode::LoginRequired));
        let answer = other_app.enter(&email, PASSWORD).await;
        assert_eq!(answer, refused(ErrorCode::LoginFailed));

        // Another address. Until the code is there nothing changes.
        let new = new_address();
        let current = Some(Password(ANOTHER.into()));
        let started = app.backend.start_new_email(new.clone(), current).await;
        let proof = started.unwrap().proof;
        let right = code(&new, 1).await;
        assert_eq!(app.backend.account().await.unwrap().email, email);
        let changed = app.backend.finish_new_email(proof, Some(right)).await;
        let changed = changed.unwrap();
        assert_eq!((&changed.email, changed.email_proven), (&new, true));
        other_app.enter(&new, ANOTHER).await.unwrap();

        // The old one has heard of the password and of the address, and has no code for either.
        for number in [3, 4] {
            assert_eq!(server.mail.wait_for(&email, number).await.code(), None);
        }
        let count = |address: &str| server.mail.to(address).len();
        assert_eq!([count(&email), count(&new)], [4, 1]);
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn an_administrator_decides_who_may_register() {
    let _alone = alone();
    let [administrator, person] = [Client::new(), Client::new()];
    administrator.runtime.block_on(async {
        administrator.become_somebody().await;
        let backend = &administrator.backend;
        let made = backend.make_registration_link(1).await.unwrap();
        let link = RegistrationLinkToken::from_link(&made.url);
        let start = async || {
            let link = link.clone();
            person.backend.start_registering(new_address(), link).await
        };
        let set = async |who| {
            let domains = Vec::new();
            backend
                .set_registering(RegisteringChange { who, domains })
                .await
        };
        // Whoever reads these answers sees all of them, because a wrong one must not keep the other tests out.
        let closed = set(WhoMayRegister::Nobody).await;
        let while_closed = (start().await, person.backend.login_options().await);
        let without_mail = set(WhoMayRegister::Anybody).await;
        let opened = set(WhoMayRegister::Link).await;
        assert_eq!(closed.unwrap().who, WhoMayRegister::Nobody);
        assert_eq!(while_closed.0, refused(ErrorCode::RegisteringClosed));
        let offer = while_closed.1.unwrap().registering;
        assert_eq!(offer, RegisteringOffer::Closed);
        assert_eq!(without_mail, refused(ErrorCode::InvalidRequest));
        assert_eq!(opened, backend.registering().await);
        start().await.unwrap();
    });
}

#[test]
#[ignore = "needs scripts/with-stack.sh --server"]
fn an_administrator_looks_after_the_accounts() {
    let _alone = alone();
    let [administrator, person] = [Client::new(), Client::new()];
    administrator.runtime.block_on(async {
        let ourselves = administrator.become_administrator().await;
        let backend = &administrator.backend;
        let account = administrator.brings_somebody().await;
        let in_the_list = async || {
            let accounts = backend.accounts().await.unwrap();
            let mut accounts = accounts.into_iter();
            accounts.find(|one| one.id == account.id).unwrap()
        };
        let there = in_the_list().await;
        assert!(!there.is_admin && !there.disabled && there.has_password);
        let logged_in = person.enter(&account.email, PASSWORD).await;
        assert_eq!(logged_in, Ok(account.clone()));

        // Nothing of this is for others.
        let theirs = &person.backend;
        let is_shut_out = async || {
            let forbidden = ErrorCode::Forbidden;
            assert_eq!(theirs.accounts().await, refused(forbidden));
            let id = account.id.clone();
            let change = theirs.change_account(id, AccountChange::Resume, None);
            assert_eq!(change.await, refused(forbidden));
            assert_eq!(theirs.registering().await, refused(forbidden));
            let anybody = RegisteringChange {
                who: WhoMayRegister::Link,
                domains: Vec::new(),
            };
            let change = theirs.set_registering(anybody).await;
            assert_eq!(change, refused(forbidden));
            assert_eq!(theirs.registration_links().await, refused(forbidden));
            let made = theirs.make_registration_link(1).await;
            assert_eq!(made, refused(forbidden));
        };
        is_shut_out().await;

        let invited = InvitedAddress {
            email: account.email.clone(),
            co_host: false,
        };
        let meeting = administrator.create(vec![invited], GuestEntry::Open).await;
        let mut view = person.join(&invite_of(&meeting), "参加者B").await;
        let their_id = own_id(&view);
        until_all_see(&mut [&mut view], &their_id, Role::Invited).await;

        // Stopped. That ends the logins and the password at once. The call goes on.
        let change = async |change, by: Option<&str>| {
            let by = by.map(|password| Password(password.into()));
            backend.change_account(account.id.clone(), change, by).await
        };
        let stopped = change(AccountChange::Stop, None).await.unwrap();
        assert!(stopped.disabled && !stopped.has_password);
        assert_eq!(in_the_list().await, stopped);
        until_all_see(&mut [&mut view], &their_id, Role::Guest).await;
        assert_eq!(view.call.state.borrow().connection, Connection::Online);
        assert_eq!(theirs.account().await, refused(ErrorCode::LoginRequired));

        // Whoever comes back needs a new password. On this server it takes a link from its command.
        let resumed = change(AccountChange::Resume, None).await.unwrap();
        assert!(!resumed.disabled && !resumed.has_password);
        let answer = person.enter(&account.email, PASSWORD).await;
        assert_eq!(answer, refused(ErrorCode::LoginFailed));
        Browser::set_password(&link_of("password-link", &account.email), ANOTHER).await;
        person.enter(&account.email, ANOTHER).await.unwrap();
        let role = theirs.identify(view.access.clone()).await;
        assert_eq!(role, Ok(Role::Invited));
        until_all_see(&mut [&mut view], &their_id, Role::Invited).await;
        theirs.leave().await;

        // Somebody at a computer that was left open does not know the password.
        let make = AccountChange::MakeAdministrator;
        for (by, code) in [
            (None, ErrorCode::InvalidRequest),
            (Some(WRONG), ErrorCode::LoginFailed),
        ] {
            assert_eq!(change(make, by).await, refused(code));
        }
        is_shut_out().await;
        assert!(change(make, Some(ANOTHER)).await.unwrap().is_admin);
        let made = theirs.make_registration_link(1).await.unwrap();
        // Their links go with the role.
        change(AccountChange::TakeRoleAway, None).await.unwrap();
        is_shut_out().await;
        let links = backend.registration_links().await.unwrap();
        assert!(links.iter().all(|one| one.id != made.link.id));

        // Administrators cannot shut themselves out.
        for change in [AccountChange::Stop, AccountChange::TakeRoleAway] {
            let change = backend.change_account(ourselves.id.clone(), change, None);
            assert_eq!(change.await, refused(ErrorCode::Conflict));
        }
        assert_eq!(backend.account().await, Ok(ourselves.clone()));
    });
}
