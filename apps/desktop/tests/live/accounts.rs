//! Logging in, the meetings of an account, and who comes in how.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{LoginAttempt, MeetingChange, NotJoined, Reply};
use clowdermeet_desktop::ui::account::Page;
use clowdermeet_protocol::{
    CreateRoomRequest, EntryAnswer, EntryDecision, EntryRequest, ErrorCode, GuestEntry, Meeting,
    MeetingControl, RecordingAccess, RemovalRequest, RequestToken,
};
use reqwest::StatusCode;

use super::support::rules::Seat;
use super::support::stack::{Browser, go_back};
use super::*;

const RECORDING: RecordingRequest = RecordingRequest::Start(RecordingMode::Audio);

fn refused<T>(code: ErrorCode) -> Result<T, Failure> {
    Err(Failure::Refused(code))
}

impl Client {
    async fn create(&self, invited: Vec<InvitedAccount>, guest_entry: GuestEntry) -> Meeting {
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

    async fn change(&self, room: &RoomId, change: MeetingChange) -> Result<Meeting, Failure> {
        self.backend.change(room.clone(), change).await
    }

    async fn set_guest_entry(&self, room: &RoomId, guest_entry: GuestEntry) {
        let changed = self.change(room, MeetingChange::GuestEntry(guest_entry));
        let changed = changed.await.unwrap();
        assert_eq!(changed.control.unwrap().guest_entry, guest_entry);
    }

    async fn is_not_let_in(&self, invite: &InviteToken, request: Option<&RequestToken>) -> Failure {
        let answer = self
            .backend
            .join(invite.clone(), "参加者B".into(), request.cloned(), false);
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
        let login = login.await.unwrap();
        assert_eq!(login.account, browser.account);
        assert_eq!(app.backend.account().await, Ok(browser.account.clone()));
        assert!(go_back(&page, "late").await.is_err(), "still listening");

        let next = &app_at_the_next_start.backend;
        let account = next.resume_login(login.login_token).await;
        assert_eq!(account, Ok(browser.account.clone()));

        // The pages that the app leaves to the browser are there.
        let room = app.create(Vec::new(), GuestEntry::Ask).await.room_id;
        let site = app.backend.web_address().await.unwrap();
        for page in [Page::Recordings(room), Page::Settings, Page::Accounts] {
            let address = page.address(&site, &browser.account.id);
            let shown = reqwest::get(address).await.unwrap();
            assert_eq!(shown.status(), StatusCode::OK, "{page:?}");
        }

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
        let to_invite = host.backend.people().await.unwrap();
        for account in &list {
            assert!(
                to_invite
                    .iter()
                    .any(|person| person.id == account.account_id)
            );
        }
        let ourselves = host.backend.account().await.unwrap();
        assert!(to_invite.iter().all(|person| person.id != ourselves.id));

        let earlier = host.create(Vec::new(), GuestEntry::Closed).await;
        let created = host.create(list.clone(), GuestEntry::Ask).await;
        assert_eq!(
            (created.role, &created.host.id),
            (Role::Host, &ourselves.id)
        );
        assert_eq!(control_of(&created).guest_entry, GuestEntry::Ask);
        let on_list = control_of(&created).invited.iter();
        let mut on_list: Vec<_> = on_list
            .map(|one| (one.person.id.clone(), one.co_host))
            .collect();
        let mut expected: Vec<_> = list
            .into_iter()
            .map(|account| (account.account_id, account.co_host))
            .collect();
        for list in [&mut on_list, &mut expected] {
            list.sort_by(|(one, _), (other, _)| one.0.cmp(&other.0));
        }
        assert_eq!(on_list, expected);

        let list_of = async |client: &Client| client.backend.meetings(20).await.unwrap();
        // The last used first.
        let hosts = list_of(&host).await;
        assert_eq!(hosts.meetings, [created.clone(), earlier.clone()]);
        assert!(!hosts.more);
        assert!(host.backend.meetings(1).await.unwrap().more);
        assert_eq!(list_of(&co_host).await.meetings[0].role, Role::CoHost);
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
        let account = invited.log_in(false).await.account_id;
        let meeting = host.create(Vec::new(), GuestEntry::Open).await;
        let (room, invite) = (&meeting.room_id, &invite_of(&meeting));
        let mut guests_view = guest.join(invite, "参加者B").await;
        assert_eq!(
            guests_view.call.state.borrow().guest_entry,
            GuestEntry::Open
        );

        // What the lobby shows to somebody who is not on the list, and to somebody who is.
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
            muted: false,
        };
        let back = guest.backend.rejoin(lost, true).await;
        let mut guests_view = back.map_err(|not_joined| not_joined.failure).unwrap();

        // Onto the list, with the mark, without it, and off again.
        let put = |co_host| MeetingChange::Invite {
            account: account.clone(),
            co_host,
        };
        for (change, role, entry) in [
            (put(false), Role::Invited, GuestEntry::Open),
            (put(true), Role::CoHost, GuestEntry::Open),
            (put(false), Role::Invited, GuestEntry::Open),
            (
                MeetingChange::Uninvite(account.clone()),
                Role::Guest,
                GuestEntry::Closed,
            ),
            (put(true), Role::CoHost, GuestEntry::Open),
        ] {
            host.change(room, change).await.unwrap();
            let recording = (entry == GuestEntry::Open).then_some(false);
            assert_eq!(door(&invited, invite).await, Ok((role, entry, recording)));
        }

        // The answer to this one does not come with the meeting, so the app asks for it.
        let everyone = MeetingChange::RecordingAccess(RecordingAccess::Everyone);
        let changed = host.change(room, everyone.clone()).await.unwrap();
        assert_eq!(changed.recording_access, RecordingAccess::Everyone);

        // A co-host changes who comes in, and nothing else.
        for change in [everyone, MeetingChange::Uninvite(account.clone())] {
            let changed = invited.change(room, change).await;
            assert_eq!(changed, refused(ErrorCode::Forbidden));
        }
        invited.set_guest_entry(room, GuestEntry::Open).await;
        let replaced = invited.change(room, MeetingChange::NewLink).await.unwrap();
        let by = &control_of(&replaced).link_replaced.as_ref().unwrap().by;
        assert_eq!(by.id, account);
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
        let account = login.await.unwrap().account.id;
        let role = person.backend.identify(access.clone()).await;
        assert_eq!(role, Ok(Role::Guest));

        // From here on the call follows the list by itself.
        let put = |co_host| MeetingChange::Invite {
            account: account.clone(),
            co_host,
        };
        let stop = RecordingRequest::Stop;
        for (change, role) in [
            (put(true), Role::CoHost),
            (put(false), Role::Invited),
            (MeetingChange::Uninvite(account.clone()), Role::Guest),
            (put(true), Role::CoHost),
        ] {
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
        let list = vec![InvitedAccount {
            account_id: login.account.id.clone(),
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
        let answer = guest
            .backend
            .join(invite.clone(), name, Some(request.clone()), false);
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
            muted: false,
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
            account: account.account_id,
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
        let granted = watch::Sender::new(Permission::Granted).subscribe();
        let leave = watch::Sender::new(());
        let leaving = leave.subscribe();
        let call = call::connect(&joined, AudioMode::Synthetic, false, granted, leaving).await;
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

        // The lobby tries this next, because the connection was lost, and then says that it is over.
        let lost = LostCall {
            access,
            muted: false,
        };
        let back = guest.backend.rejoin(lost, true).await.err().unwrap();
        assert_eq!(back, Failure::Refused(ErrorCode::Unauthorized).into());
        assert!(!is_back.is_finished(), "somebody has seen them again");
        host.backend.leave().await;
    });
}
