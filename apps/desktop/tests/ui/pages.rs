//! The pages outside of the call, and the way from each to the others. The ways to an account and to a new password have a
//! file of their own.

mod aside;

use std::rc::Rc;

use clowdermeet_desktop::api::{Failure, Wait};
use clowdermeet_desktop::backend::{Backend as _, LostCall, MeetingChange};
use clowdermeet_desktop::call::{CallError, Choices, EndReason, Equipment};
use clowdermeet_desktop::ui::create::Create;
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::words::registering::{start, too_often_without_mail};
use clowdermeet_desktop::ui::{AppView, Prefill, first_size, home, menu, words};
use clowdermeet_protocol::{
    CreateRoomRequest, EntryAnswer, ErrorCode, GuestEntry, InvitedAddress, InvitedId,
    InvitedPerson, ParticipantId, RecordingAccess, RecordingMode, Role, RoomId,
};
use futures_util::FutureExt as _;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, OwnedMenuItem, Pixels, Role as Aria, ScrollDelta,
    SharedString, TestAppContext, point, px,
};

use super::support::fake::transcripts::services;
use super::support::fake::{FakeServer, Question, access, invited, known, link, meeting, token_in};
use super::support::mac::Mac;
use super::support::rules::Seat;
use super::*;

/// Otherwise the tests here would say little about the app in front of the real one.
#[test]
fn the_fake_server_has_the_rules_of_the_real_one() {
    for (role, is_logged_in) in [
        (Role::Guest, false),
        (Role::Guest, true),
        (Role::Invited, true),
        (Role::CoHost, true),
        (Role::Host, true),
    ] {
        let server = FakeServer::new(role);
        server.is_logged_in.set(is_logged_in);
        server.set_guest_entry(GuestEntry::Ask);
        let host = if role == Role::Host { "us" } else { "host" };
        if role != Role::Host {
            server.let_in_somebody(host, Role::Host);
        }
        let seat = Seat {
            backend: &*server,
            role,
            access: access(),
            invite: token_in(&link("room")),
            host: ParticipantId(host.into()),
        };
        let asking = seat.follows_the_rules();
        asking.now_or_never().expect("it answers at once");
    }

    // Whoever was taken out has no session any more, until they come in anew.
    let server = FakeServer::new(Role::Guest);
    let lost = LostCall {
        access: access(),
        choices: Choices::default(),
        stay: None,
    };
    let come_back = || {
        let back = server.rejoin(lost.clone(), false).now_or_never().unwrap();
        let role = server.identify(access()).now_or_never().unwrap();
        (back.map(|_| ()).map_err(|not| not.failure), role)
    };
    assert_eq!(come_back(), (Ok(()), Ok(Role::Guest)));
    server.end_call(EndReason::Removed);
    let ended = || Failure::Refused(ErrorCode::Unauthorized);
    assert_eq!(come_back(), (Err(ended()), Err(ended())));
    let invite = token_in(&link("room"));
    let joining = server.join(invite, "参加者E".into(), None, Choices::default(), false);
    assert!(joining.now_or_never().unwrap().is_ok());
    assert_eq!(come_back(), (Ok(()), Ok(Role::Guest)));
}

/// As `main` does it.
#[gpui_kit::test]
fn the_app_menu_leads_to_the_source(cx: &mut TestAppContext) {
    let mac = Mac::new(cx);
    cx.update(|cx| menu::set_up(mac.outside.clone(), cx));
    let menus = cx.update(|cx| cx.get_menus()).unwrap();
    let source = menus[0].items.iter().find_map(|item| match item {
        OwnedMenuItem::Action { name, action, .. } if name == "ソースコード" => Some(action),
        _ => None,
    });
    cx.update(|cx| cx.dispatch_action(&**source.expect("the menu has the item")));
    assert_eq!(
        *mac.pages.borrow(),
        ["https://github.com/hutmew/clowdermeet"]
    );
}

/// Whoever uses the app over a network has to find it, wherever they are.
#[gpui_kit::test]
fn every_page_leads_to_the_source(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_home(cx, &server);
    // It stands at the end of the page.
    cx.simulate_window_resize(window, size(px(1440.), px(1200.)));
    for way in [
        "home",
        "new-meeting",
        "settings-room",
        "recordings-room",
        "join-room",
    ] {
        if way != "home" {
            click(cx, window, way);
        }
        click(cx, window, "source");
        let page = mac.pages.take();
        assert_eq!(page, ["https://github.com/hutmew/clowdermeet"], "{way}");
        click(cx, window, "brand");
    }
}

#[gpui_kit::test]
fn closing_the_window_says_goodbye_before_the_app_quits(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, meeting) = open_room(cx, &server);
    let gone = meeting.downgrade();
    drop(meeting);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(gone.upgrade().is_none());

    cx.update(|cx| cx.shutdown());
    assert!(server.said_goodbye.get());
}

#[gpui_kit::test]
fn whoever_was_logged_in_starts_on_the_dashboard(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_home(cx, &server);
    assert_eq!(
        label(cx, window, "account").as_deref(),
        Some("アカウント：参加者A")
    );
    assert!(is_shown(cx, window, "meeting-room"));
    assert!(mac.keeps_a_login());
    // Nothing comes to the front by itself, and nothing opens.
    assert_eq!(mac.times_in_front.get(), 0);
    assert!(mac.pages.borrow().is_empty());
}

#[gpui_kit::test]
fn without_a_login_the_app_starts_where_somebody_logs_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
    assert!(is_shown(cx, window, "login-page"));
    assert!(!is_shown(cx, window, "home") && !is_shown(cx, window, "account"));
    assert!(!is_shown(cx, window, "login-ended"));
    assert_eq!(server.times(Question::Meetings), 0);

    // Somebody who only has a link needs no login.
    click(cx, window, "by-link");
    assert!(is_shown(cx, window, "link-page"));
    click(cx, window, "to-login");
    assert!(is_shown(cx, window, "login-page"));
    log_in_by_browser(cx, window, &server);
    assert!(is_shown(cx, window, "home-page"));
}

/// Anybody on the way could read a login, so none is offered.
#[gpui_kit::test]
fn over_an_open_line_the_app_starts_with_the_link(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.offers_login.set(false);
    // Not even one from before is used.
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    assert!(is_shown(cx, window, "link-page") && is_shown(cx, window, "no-login"));
    // The keyboard is where the link goes.
    type_text(cx, window, &link("room"));
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "prejoin"));
    for id in ["home", "to-login", "login"] {
        assert!(!is_shown(cx, window, id), "{id}");
    }
    click(cx, window, "brand");
    assert!(is_shown(cx, window, "link-page"));
}

#[gpui_kit::test]
fn a_link_leads_to_the_page_before_joining_also_with_a_login(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, with_link());
    assert_eq!(
        label(cx, window, "logged-in-as").as_deref(),
        Some("参加者Aさんでログイン中")
    );
    // The name of the account is filled in, so one click is enough.
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);
    assert!(is_shown(cx, window, "leave"));
}

#[gpui_kit::test]
fn the_dashboard_waits_for_a_server_that_is_away(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    for question in [Question::ResumeLogin, Question::Account, Question::Meetings] {
        server.fails(question, Failure::Unreachable);
    }
    let (window, mac) = open_home(cx, &server);
    assert!(is_shown(cx, window, "home-problem"));
    // Whether they are an administrator, only the server can say.
    server.account.borrow_mut().is_admin = true;
    click(cx, window, "account");
    assert!(is_shown(cx, window, "logout") && !is_shown(cx, window, "accounts"));
    press(cx, window, "escape");

    server.answers_again(Question::Account);
    server.answers_again(Question::Meetings);
    click(cx, window, "reload");
    assert!(is_shown(cx, window, "meeting-room"));
    wait(cx, home::ASK_AGAIN.as_secs());
    click(cx, window, "account");
    assert!(is_shown(cx, window, "accounts"));
    assert!(mac.keeps_a_login());
}

#[gpui_kit::test]
fn a_login_that_ends_leads_back_to_the_same_page(cx: &mut TestAppContext) {
    let pages: [(&str, &[&str]); 6] = [
        ("home-page", &[]),
        ("create-page", &["new-meeting"]),
        ("meeting-page", &["settings-room"]),
        ("records-page", &["recordings-room"]),
        ("settings-page", &["account", "settings"]),
        ("accounts-page", &["account", "accounts"]),
    ];
    for (page, way) in pages {
        let server = FakeServer::new(Role::Host);
        server.account.borrow_mut().is_admin = true;
        let mac = Mac::with_login(cx);
        let (window, app_login) = {
            let shared = cx.update(|cx| shared(&server, &mac, cx));
            let login = shared.login.clone();
            let (window, _app) = open(cx, |window, cx| {
                cx.new(|cx| AppView::new(shared, Prefill::default(), window, cx))
            });
            (window, login)
        };
        cx.simulate_window_resize(window, first_size());
        for id in way {
            click(cx, window, id);
        }
        assert!(is_shown(cx, window, page), "{page}");

        // Another device has ended it, and some answer says so.
        server.is_logged_in.set(false);
        app_login.update(cx, |login, cx| login.look_again(cx));
        cx.run_until_parked();
        assert!(!is_shown(cx, window, page), "{page}");
        let why = Failure::Refused(ErrorCode::LoginRequired).to_string();
        assert_eq!(label(cx, window, "login-ended"), Some(why));
        assert!(!mac.keeps_a_login());

        log_in_by_browser(cx, window, &server);
        assert!(is_shown(cx, window, page), "{page}");
        assert!(mac.keeps_a_login());

        // The next one is no administrator, and has no place in the meeting.
        server.is_logged_in.set(false);
        app_login.update(cx, |login, cx| login.look_again(cx));
        cx.run_until_parked();
        server.account.borrow_mut().is_admin = false;
        server.set_role(Role::Guest);
        log_in_by_browser(cx, window, &server);
        let is_theirs = !matches!(page, "meeting-page" | "records-page" | "accounts-page");
        assert_eq!(!is_shown(cx, window, "page-forbidden"), is_theirs, "{page}");
    }
}

/// From each page the bar leads to the first one.
#[gpui_kit::test]
fn the_name_of_the_app_leads_home(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().is_admin = true;
    let (window, _mac) = open_home(cx, &server);
    assert_eq!(
        label(cx, window, "brand").as_deref(),
        Some("clowdermeet  ホーム")
    );
    let ways: [&[&str]; 6] = [
        &["new-meeting"],
        &["settings-room"],
        &["recordings-room"],
        &["account", "settings"],
        &["account", "accounts"],
        &["join-room"],
    ];
    for way in ways {
        for back in ["brand", "home"] {
            for id in way {
                click(cx, window, id);
            }
            assert!(!is_shown(cx, window, "home-page"), "{way:?}");
            click(cx, window, back);
            assert!(is_shown(cx, window, "home-page"), "{way:?} {back}");
        }
    }
    click(cx, window, "account");
    click(cx, window, "logout");
    assert!(is_shown(cx, window, "login-page"));
    // They have done it themselves.
    assert!(!is_shown(cx, window, "login-ended"));
    click(cx, window, "brand");
    assert!(is_shown(cx, window, "login-page"));
}

/// Every end but a lost connection leads to the page after the call.
#[gpui_kit::test]
fn a_call_leads_to_the_page_after_it(cx: &mut TestAppContext) {
    for reason in [
        EndReason::WeLeft,
        EndReason::Removed,
        EndReason::RoomClosed,
        EndReason::JoinedElsewhere,
    ] {
        let server = FakeServer::new(Role::Host);
        let (window, _mac) = open_call(cx, &server);
        server.end_call(reason);
        assert!(is_shown(cx, window, "ended-page"), "{reason:?}");
        click(cx, window, "join-again");
        assert!(is_shown(cx, window, "prejoin"), "{reason:?}");
        click(cx, window, "home");
        assert!(is_shown(cx, window, "home-page"), "{reason:?}");
    }

    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_call(cx, &server);
    server.fails(Question::Rejoin, Failure::Unreachable);
    server.end_call(EndReason::ConnectionLost);
    assert!(is_shown(cx, window, "returning-page"));
    click(cx, window, "give-up");
    assert!(is_shown(cx, window, "prejoin"));
}

/// The other windows of the app, by the order in which they were opened.
fn other_windows(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<AnyWindowHandle> {
    cx.run_until_parked();
    let mut windows = cx.windows();
    windows.retain(|other| *other != window);
    windows
}

#[gpui_kit::test]
fn the_app_opens_beside_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_call(cx, &server);
    click(cx, window, "brand");
    assert!(is_shown(cx, window, "leave"));
    let others = other_windows(cx, window);
    let [second] = others[..] else {
        panic!("{} windows", others.len());
    };
    assert!(is_shown(cx, second, "home-page"));
    // It opens once.
    click(cx, window, "brand");
    assert_eq!(other_windows(cx, window), [second]);

    // Whoever is in a call cannot come into another one.
    click(cx, second, "join-room");
    assert_eq!(
        label(cx, second, "other-call").as_deref(),
        Some(words::entry::OTHER_CALL)
    );
    click(cx, second, "join");
    press(cx, second, "enter");
    assert_eq!(server.joined_as.borrow().len(), 1);
    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "ended-page") && !is_shown(cx, second, "other-call"));

    // Logging out in one of them counts in both.
    assert!(is_shown(cx, window, "home"));
    click(cx, second, "home");
    click(cx, second, "account");
    click(cx, second, "logout");
    assert!(!mac.keeps_a_login());
    assert!(!is_shown(cx, window, "home") && is_shown(cx, window, "to-login"));
}

#[gpui_kit::test]
fn either_window_can_be_closed(cx: &mut TestAppContext) {
    let close = |window: AnyWindowHandle, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    };
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "brand");
    let second = other_windows(cx, window)[0];
    close(second, cx);
    assert!(is_shown(cx, window, "leave"));

    click(cx, window, "brand");
    let second = other_windows(cx, window)[0];
    click(cx, second, "join-room");
    assert!(is_shown(cx, second, "other-call"));
    close(window, cx);
    // The call has ended with its window.
    assert!(!is_shown(cx, second, "other-call"));
    server.joined_as.take();
    click(cx, second, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);
    assert!(is_shown(cx, second, "leave"));
}

#[gpui_kit::test]
fn the_dashboard_offers_what_the_role_allows(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mut shared = meeting("shared", "振り返り", Role::Invited, GuestEntry::Open);
    shared.recording_access = RecordingAccess::Everyone;
    server.meetings.borrow_mut().extend([
        meeting("co", "進捗確認", Role::CoHost, GuestEntry::Open),
        meeting("invited", "準備", Role::Invited, GuestEntry::Open),
        shared,
    ]);
    server.set_guest_entry(GuestEntry::Ask);
    server.asks_to_come_in("参加者B", None);
    server.meetings.borrow_mut()[0].people_inside = 4;
    let (window, mac) = open_home(cx, &server);
    let line = label(cx, window, "meeting-room").unwrap();
    assert!(
        line.starts_with("定例ミーティング　通話中 4人　リクエスト 1件　ホスト・"),
        "{line}"
    );
    let line = label(cx, window, "meeting-co").unwrap();
    assert!(
        line.starts_with("進捗確認　ホスト：参加者B・共同ホスト・"),
        "{line}"
    );
    for id in ["join-room", "join-co", "join-invited", "join-shared"] {
        assert!(is_shown(cx, window, id), "{id}");
    }
    for (id, allowed) in [
        ("recordings-room", true),
        ("recordings-co", true),
        ("recordings-invited", false),
        ("recordings-shared", true),
        ("copy-room", true),
        ("copy-co", true),
        ("copy-shared", false),
        ("settings-room", true),
        ("settings-co", true),
        ("settings-shared", false),
    ] {
        assert_eq!(is_shown(cx, window, id), allowed, "{id}");
    }

    click(cx, window, "copy-co");
    assert_eq!(*mac.copied.borrow(), [link("co")]);
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("リンクをコピーしました")
    );
    click(cx, window, "recordings-shared");
    assert!(is_shown(cx, window, "records-page"));
    // Nothing of this needs the browser.
    assert!(mac.pages.borrow().is_empty());
}

#[gpui_kit::test]
fn only_administrators_get_to_the_accounts(cx: &mut TestAppContext) {
    for is_admin in [false, true] {
        let server = FakeServer::new(Role::Host);
        server.account.borrow_mut().is_admin = is_admin;
        let (window, _mac) = open_home(cx, &server);
        click(cx, window, "account");
        assert_eq!(is_shown(cx, window, "accounts"), is_admin);
        if is_admin {
            click(cx, window, "accounts");
            assert_eq!(
                label(cx, window, "title").as_deref(),
                Some("アカウント管理")
            );
        }
    }
}

#[gpui_kit::test]
fn the_dashboard_stays_up_to_date(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_home(cx, &server);
    assert!(is_shown(cx, window, "home-empty"));
    server.set_role(Role::Invited);
    wait(cx, home::ASK_AGAIN.as_secs());
    assert!(is_shown(cx, window, "meeting-room") && !is_shown(cx, window, "home-empty"));

    server.fails(Question::Meetings, Failure::Unreachable);
    wait(cx, home::ASK_AGAIN.as_secs());
    // What is known stays, with a word about it.
    assert!(is_shown(cx, window, "home-stale") && is_shown(cx, window, "meeting-room"));
    server.answers_again(Question::Meetings);
    wait(cx, home::ASK_AGAIN.as_secs());
    assert!(!is_shown(cx, window, "home-stale"));

    let many = (0..25).map(|at| {
        let id = format!("many-{at}");
        meeting(&id, "週次", Role::Invited, GuestEntry::Open)
    });
    server.meetings.borrow_mut().extend(many);
    wait(cx, home::ASK_AGAIN.as_secs());
    let count = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find_all_by_role(Aria::ListItem).len()
        })
        .unwrap()
    };
    assert_eq!(count(cx), 20);
    // Below it is only the way to the source. The keyboard brings it into sight.
    press(cx, window, "shift-tab");
    press(cx, window, "shift-tab");
    assert!(has_focus(cx, window, "more-meetings"));
    press(cx, window, "enter");
    assert_eq!(count(cx), 26);
    assert!(!is_shown(cx, window, "more-meetings"));
}

#[gpui_kit::test]
fn a_meeting_is_joined_from_the_dashboard(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "join-room");
    cx.run_until_parked();
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));
    click(cx, window, "join-room");
    cx.run_until_parked();
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);

    server.end_call(EndReason::WeLeft);
    assert!(is_shown(cx, window, "ended-page"));
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));
}

/// The one from the command line is for whoever has no account with a name.
#[gpui_kit::test]
fn from_the_dashboard_somebody_joins_with_the_name_of_the_account(cx: &mut TestAppContext) {
    let named = |start: Prefill| Prefill {
        name: Some("参加者E".into()),
        ..start
    };
    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, named(Prefill::default()));
    click(cx, window, "join-room");
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者A"]);

    let server = FakeServer::new(Role::Guest);
    let window = open_app(cx, &server, &Mac::new(cx), named(Prefill::default()));
    click(cx, window, "by-link");
    type_text(cx, window, &link("room"));
    click(cx, window, "join-by-link");
    click(cx, window, "join");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
}

#[gpui_kit::test]
fn a_link_is_joined_from_the_dashboard(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "join-by-link");
    // Nothing was typed, and now the keyboard is where it goes.
    assert!(is_shown(cx, window, "missing"));
    type_text(cx, window, "明日の会議");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "link-problem").as_deref(),
        Some("招待リンクが無効です。送信者に確認してください。")
    );
    let whole = link("room");
    for text in no_links() {
        press(cx, window, "cmd-a");
        type_text(cx, window, &text);
        assert!(!is_shown(cx, window, "link-problem"));
        press(cx, window, "enter");
        assert_eq!(
            label(cx, window, "link-problem").as_deref(),
            Some(words::NO_LINK),
            "{text}"
        );
        assert!(is_shown(cx, window, "home-page"), "{text}");
    }
    // Without the server nobody can tell whose link it is.
    press(cx, window, "cmd-a");
    type_text(cx, window, &whole);
    server.fails(Question::WebAddress, Failure::Unreachable);
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "link-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert_eq!(server.times(Question::Invite), 0);
    server.answers_again(Question::WebAddress);
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "prejoin") && is_shown(cx, window, "join"));
}

/// What people paste that is no link into a meeting of this server. The last ones have a token in them, which is a
/// secret of somebody.
fn no_links() -> Vec<String> {
    let whole = link("room");
    let token = whole.rsplit('/').next().unwrap();
    vec![
        "明日の会議".into(),
        whole[..whole.len() - 1].into(),
        whole.to_uppercase(),
        whole.replace("/join/", "/join/a/"),
        token.into(),
        format!("明日の会議/{token}"),
        format!("https://meet.example.com/{token}"),
        whole.replace("https:", "ftp:"),
        format!("{whole} よろしくお願いします"),
        format!("https://other.example.net/join/{token}"),
        // Another program on the same computer.
        format!("https://meet.example.com:8443/join/{token}"),
        format!("http://meet.example.com/join/{token}"),
    ]
}

#[gpui_kit::test]
fn the_page_for_a_link_takes_only_those_of_its_server(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
    click(cx, window, "by-link");
    let paste = |cx: &mut TestAppContext, text: &str| {
        press(cx, window, "cmd-a");
        type_text(cx, window, text);
        press(cx, window, "enter");
    };
    for text in no_links() {
        paste(cx, &text);
        assert_eq!(
            label(cx, window, "link-problem").as_deref(),
            Some(words::NO_LINK),
            "{text}"
        );
        assert!(is_shown(cx, window, "link-page"), "{text}");
    }
    server.fails(Question::WebAddress, Failure::Unreachable);
    paste(cx, &link("room"));
    assert_eq!(
        label(cx, window, "link-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert_eq!(server.times(Question::Invite), 0);
    server.answers_again(Question::WebAddress);
    // As it comes out of an address bar or a mail.
    paste(cx, &format!(" {}/?x=1#y ", link("room")));
    assert!(is_shown(cx, window, "prejoin") && is_shown(cx, window, "name"));
}

/// The answer to the first one must not count for the second one.
#[gpui_kit::test]
fn whoever_goes_on_typing_has_not_joined(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    server.never_answers(Question::WebAddress);
    click(cx, window, "link");
    type_text(cx, window, &link("room"));
    press(cx, window, "enter");
    assert_eq!(server.times(Question::WebAddress), 1);
    assert!(is_shown(cx, window, "home-page"));
    type_text(cx, window, "0");
    server.answers_again(Question::WebAddress);
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "link-problem") && is_shown(cx, window, "home-page"));
}

#[gpui_kit::test]
fn a_meeting_is_created_with_everything_that_was_chosen(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "new-meeting");
    // The title that stands there is selected, so typing replaces it.
    type_text(cx, window, "企画会議");
    for id in [
        "add-b@example.com",
        "add-c@example.com",
        "add-d@example.com",
    ] {
        click(cx, window, "add-person");
        click(cx, window, id);
    }
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("3 / 100")
    );
    click(cx, window, "co-host-c@example.com");
    click(cx, window, "uninvite-b@example.com");
    // Whoever is on the list is not offered again, and whoever is taken off is.
    click(cx, window, "add-person");
    assert!(is_shown(cx, window, "add-b@example.com"));
    assert!(!is_shown(cx, window, "add-c@example.com"));
    press(cx, window, "escape");
    assert!(is_on(cx, window, "guest-entry-ask"));
    click(cx, window, "guest-entry-closed");
    click(cx, window, "recording-access-everyone");
    // The button is half below the window. The keyboard brings it into sight.
    press(cx, window, "tab");
    assert!(has_focus(cx, window, "create"));
    press(cx, window, "enter");

    let invited = |email: &str, co_host| InvitedAddress {
        email: email.into(),
        co_host,
    };
    assert_eq!(
        *server.created.borrow(),
        [CreateRoomRequest {
            title: "企画会議".into(),
            invited: vec![
                invited("c@example.com", true),
                invited("d@example.com", false),
            ],
            guest_entry: GuestEntry::Closed,
            recording_access: RecordingAccess::Everyone,
        }]
    );
    assert!(is_shown(cx, window, "meeting-page") && is_shown(cx, window, "created"));
    assert_eq!(label(cx, window, "title").as_deref(), Some("企画会議"));
    assert!(is_on(cx, window, "guest-entry-closed"));
    assert!(is_on(cx, window, "co-host-c"));
    click(cx, window, "home");
    assert!(is_shown(cx, window, "meeting-created-1"));
    // The hint about sending the link was for the moment after creating.
    click(cx, window, "settings-created-1");
    assert!(is_shown(cx, window, "meeting-page") && !is_shown(cx, window, "created"));
}

#[gpui_kit::test]
fn a_title_is_needed_and_enter_creates(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "new-meeting");
    press(cx, window, "backspace");
    click(cx, window, "create");
    assert!(is_shown(cx, window, "missing"));
    assert!(server.created.borrow().is_empty());
    // The keyboard is in the title again.
    type_text(cx, window, "企画会議");
    assert!(!is_shown(cx, window, "missing"));
    press(cx, window, "enter");
    assert_eq!(server.created.borrow().len(), 1);
    assert!(is_shown(cx, window, "meeting-page"));
}

#[gpui_kit::test]
fn a_japanese_title_is_composed_before_enter_creates(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let shared = cx.update(|cx| shared(&server, &mac, cx));
    let (window, create) = open(cx, |window, cx| {
        cx.new(|cx| Create::new(shared, window, cx))
    });
    let title = create.read_with(cx, |create, _| create.title_input().clone());
    with_ime(cx, window, &title, |ime, cx| {
        for kana in ["きかく", "きかくかいぎ"] {
            let end = kana.chars().count();
            ime.compose_text(None, kana, Some(end..end), cx);
        }
        ime.compose_text(None, "企画会議", Some(0..4), cx);
        assert_eq!(ime.marked_text_range(cx), Some(0..4));
    });
    press(cx, window, "enter");
    assert!(server.created.borrow().is_empty());
    with_ime(cx, window, &title, |ime, cx| {
        ime.commit_text("企画会議", cx)
    });
    press(cx, window, "enter");
    assert_eq!(server.created.borrow()[0].title, "企画会議");
}

#[gpui_kit::test]
fn nothing_is_lost_when_creating_does_not_work(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.fails(Question::People, Failure::Unreachable);
    let (window, _mac) = open_home(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1200.)));
    click(cx, window, "new-meeting");
    assert!(is_shown(cx, window, "people-problem") && !is_shown(cx, window, "add-person"));
    // Somebody whose address they know can still be invited.
    assert!(is_shown(cx, window, "invite-email"));
    server.answers_again(Question::People);
    click(cx, window, "people-again");
    click(cx, window, "add-person");
    click(cx, window, "add-b@example.com");

    let failures = [
        (
            Failure::Refused(ErrorCode::Internal),
            "ミーティングを作成できませんでした。もう一度お試しください。",
        ),
        (
            Failure::Unreachable,
            "サーバーに接続できません。サーバーが起動しているか確認して、もう一度お試しください。",
        ),
        (
            Failure::Refused(ErrorCode::Forbidden),
            "この操作は許可されていません。",
        ),
    ];
    for (failure, text) in failures {
        server.fails(Question::Create, failure);
        click(cx, window, "create");
        assert_eq!(label(cx, window, "create-problem").as_deref(), Some(text));
    }
    // The server does not say which one it is, and only an address can be wrong.
    let invalid = Failure::Refused(ErrorCode::InvalidRequest);
    server.fails(Question::Create, invalid);
    click(cx, window, "create");
    assert_eq!(
        label(cx, window, "invite-problem").as_deref(),
        Some(start::NO_ADDRESS)
    );
    assert!(!is_shown(cx, window, "create-problem"));
    server.answers_again(Question::Create);
    click(cx, window, "create");
    let created = server.created.borrow();
    assert_eq!(created.len(), 5);
    assert!(created.iter().all(|one| *one == created[0]));
    assert_eq!(created[0].title, "参加者Aさんのミーティング");
    drop(created);
    assert!(is_shown(cx, window, "meeting-page"));
}

fn invite(cx: &mut TestAppContext, window: AnyWindowHandle, address: &str) {
    type_into(cx, window, "invite-email", address);
    press(cx, window, "enter");
}

#[gpui_kit::test]
fn people_are_invited_by_their_address(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1400.)));
    click(cx, window, "new-meeting");
    assert_eq!(
        label(cx, window, "invite-about").as_deref(),
        Some(words::meeting::NO_ACCOUNT_NEEDED)
    );
    // Nothing is typed yet, and Return does not make the meeting.
    click(cx, window, "invite-email");
    press(cx, window, "enter");
    click(cx, window, "invite-add");
    assert!(has_focus(cx, window, "invite-email") && !is_shown(cx, window, "invite-problem"));
    assert_eq!(server.times(Question::Create), 0);

    invite(cx, window, " New@Example.com ");
    assert_eq!(
        label(cx, window, "invited-new@example.com").as_deref(),
        Some("new@example.com")
    );
    // The field is there for the next one.
    assert_eq!(value(cx, window, "invite-email"), "");
    assert!(has_focus(cx, window, "invite-email"));
    // Whoever was invited before has a name.
    type_text(cx, window, "b@example.com");
    click(cx, window, "invite-add");
    assert_eq!(
        label(cx, window, "invited-b@example.com").as_deref(),
        Some("参加者B　b@example.com")
    );
    for (typed, why) in [
        ("A@example.com", words::meeting::OWN_ADDRESS),
        ("NEW@example.com", words::meeting::INVITED_ALREADY),
        ("d@", start::NO_ADDRESS),
    ] {
        invite(cx, window, typed);
        assert_eq!(label(cx, window, "invite-problem").as_deref(), Some(why));
        assert_eq!(value(cx, window, "invite-email"), typed);
        // It was about another one.
        type_text(cx, window, "x");
        assert!(!is_shown(cx, window, "invite-problem"));
    }
    invite(cx, window, "new@example.com");
    click(cx, window, "uninvite-b@example.com");
    assert!(!is_shown(cx, window, "invite-problem"));
    // Somebody from before can have an address that no mail reaches.
    invite(cx, window, "参加者@example.com");
    assert!(!is_shown(cx, window, "invite-problem"));
    assert_eq!(value(cx, window, "invite-email"), "");
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("2 / 100")
    );
}

/// Otherwise there would be a meeting without somebody who was typed, and nothing would say so.
#[gpui_kit::test]
fn an_address_that_is_still_in_the_field_is_invited(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1400.)));
    click(cx, window, "new-meeting");
    type_into(cx, window, "invite-email", "new@");
    click(cx, window, "create");
    assert_eq!(server.times(Question::Create), 0);
    assert_eq!(
        label(cx, window, "invite-problem").as_deref(),
        Some(start::NO_ADDRESS)
    );
    assert!(has_focus(cx, window, "invite-email"));
    type_into(cx, window, "invite-email", "new@example.com");
    click(cx, window, "create");
    let created = server.created.borrow();
    assert_eq!(created.len(), 1);
    let expected = InvitedAddress {
        email: "new@example.com".into(),
        co_host: false,
    };
    assert_eq!(created[0].invited, [expected]);
}

#[gpui_kit::test]
fn without_mail_only_accounts_can_be_invited(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.sends_mail.set(false);
    let (window, _mac) = open_home(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1400.)));
    click(cx, window, "new-meeting");
    assert_eq!(
        label(cx, window, "invite-about").as_deref(),
        Some(words::meeting::ONLY_ACCOUNTS)
    );
    type_into(cx, window, "invite-email", "new@example.com");
    click(cx, window, "create");
    let unknown = words::meeting::unknown_person("new@example.com");
    assert_eq!(label(cx, window, "invite-problem"), Some(unknown));
    assert!(!is_shown(cx, window, "create-problem") && !is_shown(cx, window, "meeting-page"));
    assert!(has_focus(cx, window, "invite-email"));
    // It is on the list, and the meeting can be made without it.
    click(cx, window, "uninvite-new@example.com");
    assert!(!is_shown(cx, window, "invite-problem"));
    click(cx, window, "create");
    assert!(is_shown(cx, window, "meeting-page"));
}

#[gpui_kit::test]
fn a_refused_address_goes_back_into_the_field(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, _mac) = open_home(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1400.)));
    click(cx, window, "settings-room");
    invite(cx, window, "new@example.com");
    let invited_now = || {
        let meetings = server.meetings.borrow();
        let control = meetings[0].control.as_ref().unwrap();
        let emails = control.invited.iter().map(|one| one.email.clone().unwrap());
        emails.collect::<Vec<_>>()
    };
    assert_eq!(invited_now(), ["new@example.com"]);
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("1 / 100")
    );

    server.sends_mail.set(false);
    server.holds_back(Question::Change);
    invite(cx, window, "Other@example.com");
    // What was changed since then has nothing to do with it.
    click(cx, window, "guest-entry-closed");
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("2 / 100")
    );
    server.lets_go();
    let unknown = words::meeting::unknown_person("other@example.com");
    assert_eq!(label(cx, window, "invite-problem"), Some(unknown));
    server.lets_go();
    assert_eq!(value(cx, window, "invite-email"), "Other@example.com");
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("1 / 100")
    );
    assert!(is_on(cx, window, "guest-entry-closed") && !is_shown(cx, window, "change-problem"));
    assert_eq!(server.guest_entry(), GuestEntry::Closed);
    assert_eq!(invited_now(), ["new@example.com"]);

    // Something else is wrong now, and that is said where all of it is said.
    type_into(cx, window, "invite-email", "b@example.com");
    server.fails(Question::Change, Failure::Unreachable);
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "change-problem") && !is_shown(cx, window, "invite-problem"));
    assert_eq!(value(cx, window, "invite-email"), "b@example.com");
    // Whoever was chosen from the list was not typed.
    type_into(cx, window, "invite-email", " ");
    let wait_seconds = 50;
    server.fails(Question::Change, Failure::TooOften { wait_seconds });
    click(cx, window, "add-person");
    click(cx, window, "add-b@example.com");
    assert_eq!(
        label(cx, window, "invite-problem").as_deref(),
        Some(too_often_without_mail(Wait::Minute))
    );
    assert_eq!(value(cx, window, "invite-email"), " ");
}

/// The server knows nobody by the address that stands in place of an id until it has given one.
#[gpui_kit::test]
fn what_was_changed_about_a_refused_person_goes_nowhere(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.sends_mail.set(false);
    let (window, _mac) = open_home(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1400.)));
    click(cx, window, "settings-room");
    for change in ["co-host-new@example.com", "uninvite-new@example.com"] {
        server.holds_back(Question::Change);
        let before = server.times(Question::Change);
        invite(cx, window, "new@example.com");
        click(cx, window, change);
        click(cx, window, "guest-entry-closed");
        server.lets_go();
        let unknown = words::meeting::unknown_person("new@example.com");
        assert_eq!(label(cx, window, "invite-problem"), Some(unknown));
        assert!(!is_shown(cx, window, "change-problem"), "{change}");
        assert!(is_on(cx, window, "guest-entry-closed"));
        assert_eq!(server.times(Question::Change), before + 2, "{change}");
        click(cx, window, "guest-entry-open");
    }
}

/// Somebody else may have the address that was typed for them.
#[gpui_kit::test]
fn whoever_has_changed_their_address_stays_on_the_list(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let moved = |letter: &str, display_name| InvitedPerson {
        id: InvitedId(format!("moved-{letter}")),
        email: None,
        display_name,
        co_host: false,
    };
    let control = |server: &FakeServer, invited| {
        let mut meetings = server.meetings.borrow_mut();
        meetings[0].control.as_mut().unwrap().invited = invited;
    };
    let people = vec![moved("c", Some("参加者C".into())), moved("d", None)];
    control(&server, people);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    assert_eq!(
        label(cx, window, "invited-moved-c").as_deref(),
        Some("参加者C　今は別のメールアドレスを使っています")
    );
    assert_eq!(
        label(cx, window, "invited-moved-d").as_deref(),
        Some(words::meeting::MOVED_PERSON)
    );
    assert_eq!(
        label(cx, window, "uninvite-moved-d").as_deref(),
        Some("メールアドレスを変更した人を外す")
    );
    // Their old address is free for somebody else.
    invite(cx, window, "c@example.com");
    assert!(!is_shown(cx, window, "invite-problem"));
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("3 / 100")
    );
    click(cx, window, "uninvite-moved-d");
    assert!(!is_shown(cx, window, "invited-moved-d"));
}

/// Whatever had the keyboard is gone.
#[gpui_kit::test]
fn the_keyboard_goes_on_where_people_are_added(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.known.replace(vec![known("b")]);
    let (window, _mac) = open_home(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1400.)));
    click(cx, window, "new-meeting");
    click(cx, window, "add-person");
    click(cx, window, "add-b@example.com");
    assert!(!is_shown(cx, window, "add-person") && has_focus(cx, window, "invite-email"));
    type_text(cx, window, "new@example.com");
    press(cx, window, "enter");
    click(cx, window, "uninvite-new@example.com");
    assert!(has_focus(cx, window, "invite-email"));
    click(cx, window, "uninvite-b@example.com");
    assert!(has_focus(cx, window, "add-person"));
}

#[gpui_kit::test]
fn nobody_can_be_invited_beyond_the_most(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let everybody = (0..101).map(|at| format!("f-{at}"));
    *server.known.borrow_mut() = everybody.clone().map(|letter| known(&letter)).collect();
    let everybody = everybody.take(100).enumerate();
    let everybody = everybody.map(|(at, letter)| invited(&letter, at < 10));
    let control = server.meetings.borrow_mut()[0]
        .control
        .as_mut()
        .map(|control| {
            control.invited = everybody.collect();
        });
    assert!(control.is_some());
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    assert!(is_shown(cx, window, "invited-full") && is_shown(cx, window, "co-hosts-full"));
    assert!(!is_shown(cx, window, "invite-email") && !is_shown(cx, window, "add-person"));
    // Another mark would be one too many. Those that are there can be taken away.
    click(cx, window, "co-host-f-0");
    assert!(!is_shown(cx, window, "co-hosts-full"));
    click(cx, window, "uninvite-f-1");
    assert!(!is_shown(cx, window, "invited-full"));
    assert_eq!(
        label(cx, window, "invited-count").as_deref(),
        Some("99 / 100")
    );
    invite(cx, window, "new@example.com");
    assert!(is_shown(cx, window, "invited-full") && !is_shown(cx, window, "invite-email"));
}

#[gpui_kit::test]
fn the_host_changes_the_meeting_on_its_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    click(cx, window, "guest-entry-closed");
    assert!(is_on(cx, window, "guest-entry-closed"));
    click(cx, window, "add-person");
    click(cx, window, "add-b@example.com");
    click(cx, window, "co-host-b");
    click(cx, window, "uninvite-b");
    click(cx, window, "recording-access-everyone");
    let id = InvitedId("b".into());
    let expected = [
        MeetingChange::GuestEntry(GuestEntry::Closed),
        MeetingChange::Invite {
            email: "b@example.com".into(),
            co_host: false,
        },
        MeetingChange::CoHost {
            id: id.clone(),
            co_host: true,
        },
        MeetingChange::Uninvite(id),
        MeetingChange::RecordingAccess(RecordingAccess::Everyone),
    ];
    let room = RoomId("room".into());
    assert_eq!(
        *server.changed.borrow(),
        expected.map(|change| (room.clone(), change))
    );

    click(cx, window, "copy-link");
    click(cx, window, "new-link");
    assert!(is_shown(cx, window, "new-link-question"));
    click(cx, window, "new-link-cancel");
    assert!(!is_shown(cx, window, "new-link-question"));
    assert_eq!(server.changed.borrow().len(), 5);
    click(cx, window, "new-link");
    click(cx, window, "new-link-confirm");
    assert!(!is_shown(cx, window, "new-link-question"));
    let replaced = label(cx, window, "link-replaced").unwrap();
    assert!(
        replaced.ends_with("に参加者Aさんが招待リンクを作り直しました。前のリンクは使えません。"),
        "{replaced}"
    );
    click(cx, window, "copy-link");
    assert_eq!(*mac.copied.borrow(), [link("room"), link("room-new")]);
    click(cx, window, "recordings-room");
    assert!(is_shown(cx, window, "records-page"));
    click(cx, window, "home");
    click(cx, window, "settings-room");
    click(cx, window, "join-room");
    cx.run_until_parked();
    assert!(is_shown(cx, window, "prejoin") && is_shown(cx, window, "join"));
}

#[gpui_kit::test]
fn a_co_host_changes_only_who_comes_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.meetings.borrow_mut()[0]
        .control
        .as_mut()
        .unwrap()
        .invited = vec![
        InvitedPerson {
            email: None,
            ..invited("a", true)
        },
        // Has never been in a meeting here. The server says that somebody is there, and nothing about them.
        InvitedPerson {
            email: None,
            display_name: None,
            ..invited("d", false)
        },
    ];
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    assert!(is_shown(cx, window, "invited-a") && is_shown(cx, window, "new-link"));
    assert_eq!(
        label(cx, window, "invited-a").as_deref(),
        Some("参加者A　共同ホスト")
    );
    assert!(!is_shown(cx, window, "invited-d"));
    assert_eq!(
        label(cx, window, "not-yet-here"),
        Some(words::meeting::not_yet_here(1))
    );
    for id in [
        "invite-email",
        "invite-add",
        "add-person",
        "co-host-a",
        "uninvite-a",
        "recording-access-everyone",
    ] {
        assert!(!is_shown(cx, window, id), "{id}");
    }
    click(cx, window, "guest-entry-ask");
    assert_eq!(server.guest_entry(), GuestEntry::Ask);
    // Nobody but the host may ask for the accounts.
    assert_eq!(server.times(Question::People), 0);
}

#[gpui_kit::test]
fn a_change_that_does_not_work_is_taken_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    server.fails(Question::Change, Failure::Unreachable);
    click(cx, window, "guest-entry-open");
    assert_eq!(
        label(cx, window, "change-problem").as_deref(),
        Some("変更できませんでした。もう一度お試しください。")
    );
    assert!(is_on(cx, window, "guest-entry-ask"));
    click(cx, window, "new-link");
    assert_eq!(
        label(cx, window, "question-text").as_deref(),
        Some(words::meeting::NEW_LINK_TEXT)
    );
    click(cx, window, "new-link-confirm");
    assert!(is_shown(cx, window, "new-link-question") && is_shown(cx, window, "dialog-problem"));
    server.answers_again(Question::Change);
    click(cx, window, "new-link-confirm");
    assert!(!is_shown(cx, window, "new-link-question") && is_shown(cx, window, "link-replaced"));
    click(cx, window, "guest-entry-open");
    assert!(!is_shown(cx, window, "change-problem") && is_on(cx, window, "guest-entry-open"));
}

/// The server may have saved a change although its answer never came.
#[gpui_kit::test]
fn after_a_failure_the_page_finds_out_what_was_saved(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_guest_entry(GuestEntry::Ask);
    let (window, mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    let goes_away = || {
        for question in [Question::Change, Question::Meeting] {
            server.fails(question, Failure::Unreachable);
        }
    };
    let comes_back = |cx: &mut TestAppContext| {
        for question in [Question::Change, Question::Meeting] {
            server.answers_again(question);
        }
        wait(cx, 5);
    };

    goes_away();
    click(cx, window, "guest-entry-open");
    assert!(is_on(cx, window, "guest-entry-ask") && is_shown(cx, window, "change-problem"));
    server.set_guest_entry(GuestEntry::Open);
    // It goes on asking until there is an answer.
    wait(cx, 11);
    assert!(is_on(cx, window, "guest-entry-ask"));
    comes_back(cx);
    assert!(is_on(cx, window, "guest-entry-open") && !is_shown(cx, window, "change-problem"));
    let asked = server.times(Question::Meeting);
    wait(cx, 11);
    assert_eq!(server.times(Question::Meeting), asked);

    goes_away();
    click(cx, window, "new-link");
    click(cx, window, "new-link-confirm");
    assert!(is_shown(cx, window, "dialog-problem"));
    server.meetings.borrow_mut()[0].url = link("room-new");
    comes_back(cx);
    assert!(!is_shown(cx, window, "new-link-question"));
    click(cx, window, "copy-link");
    assert_eq!(*mac.copied.borrow(), [link("room-new")]);

    // Something else has changed, and this was not saved.
    goes_away();
    click(cx, window, "guest-entry-closed");
    server.meetings.borrow_mut()[0].recording_access = RecordingAccess::Everyone;
    comes_back(cx);
    assert!(is_on(cx, window, "recording-access-everyone"));
    assert!(is_on(cx, window, "guest-entry-open") && is_shown(cx, window, "change-problem"));
}

/// Before anybody chooses that everybody may see the recordings, they read that the texts go with them.
#[gpui_kit::test]
fn the_access_covers_the_texts_where_there_are_some(cx: &mut TestAppContext) {
    const RECORDINGS: &str =
        "参加した人は、このミーティングのすべての録画を見たり保存したりできます。";
    const TEXTS: &str = "発言録と要約があれば、それも読めます。";
    for has_texts in [false, true] {
        let server = FakeServer::new(Role::Host);
        server.set_text_services(has_texts.then(services));
        let expected = match has_texts {
            true => format!("{RECORDINGS}{TEXTS}"),
            false => RECORDINGS.to_owned(),
        };
        for page in ["new-meeting", "settings-room"] {
            let (window, _mac) = open_home(cx, &server);
            click(cx, window, page);
            assert!(!is_shown(cx, window, "recording-access-hint"), "{page}");
            click(cx, window, "recording-access-everyone");
            let hint = label(cx, window, "recording-access-hint");
            assert_eq!(hint.as_ref(), Some(&expected), "{page}");
        }
    }
    // A service that is gone leaves what it has made. A new meeting has nothing from before.
    let server = FakeServer::new(Role::Host);
    server.set_text_services(Some(services()));
    server.has_transcript("recording");
    server.set_text_services(None);
    for (page, has_texts) in [("settings-room", true), ("new-meeting", false)] {
        let (window, _mac) = open_home(cx, &server);
        click(cx, window, page);
        click(cx, window, "recording-access-everyone");
        let hint = label(cx, window, "recording-access-hint").unwrap();
        assert_eq!(hint.ends_with(TEXTS), has_texts, "{page}: {hint}");
    }
}

#[gpui_kit::test]
fn whoever_loses_the_meeting_loses_its_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "settings-room");
    server.set_role(Role::Invited);
    click(cx, window, "guest-entry-ask");
    assert!(is_shown(cx, window, "page-forbidden"));
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some("このページは表示できません")
    );
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));
}

/// As `main` opens it, on a screen that is high enough.
#[gpui_kit::test]
fn the_first_window_shows_all_of_the_first_pages(cx: &mut TestAppContext) {
    const LONG: &str =
        "来年度のホーム画面リニューアルに向けた先行公開の対象と日程を決める臨時の打ち合わせ";
    type Act = fn(&FakeServer, AnyWindowHandle, &mut TestAppContext);
    let too_long: Option<SharedString> = Some(words::entry::AWAY_TOO_LONG.into());
    let states: [(&str, Option<SharedString>, Act); 7] = [
        ("nothing yet", None, |_, _, _| {}),
        ("away for too long", too_long.clone(), |server, _, cx| {
            server.set_recording(recording(RecordingMode::Video, None));
            wait(cx, 5);
        }),
        ("joining fails", None, |server, window, cx| {
            server.set_recording(recording(RecordingMode::Video, None));
            server.fails(Question::Join, CallError::Other.into());
            wait(cx, 5);
            click(cx, window, "join");
        }),
        ("waiting for long", None, |server, window, cx| {
            server.set_guest_entry(GuestEntry::Ask);
            wait(cx, 5);
            click(cx, window, "ask");
            wait(cx, 200);
        }),
        (
            "waiting without a connection",
            None,
            |server, window, cx| {
                server.set_guest_entry(GuestEntry::Ask);
                wait(cx, 5);
                click(cx, window, "ask");
                wait(cx, 200);
                server.fails(Question::Check, Failure::Unreachable);
                wait(cx, 5);
            },
        ),
        ("let in, and joining fails", None, |server, window, cx| {
            server.set_guest_entry(GuestEntry::Ask);
            server.entry.set(EntryAnswer::LetIn {
                recording_active: true,
            });
            wait(cx, 5);
            click(cx, window, "ask");
            wait(cx, 5);
            server.fails(Question::Join, CallError::Other.into());
            click(cx, window, "join");
        }),
        ("closed", too_long, |server, _, cx| {
            server.set_guest_entry(GuestEntry::Closed);
            wait(cx, 5);
        }),
    ];
    for (state, problem, act) in states {
        let server = FakeServer::new(Role::Guest);
        server.set_title(LONG);
        let prefill = Prefill {
            name: Some("参加者E".into()),
            problem,
            ..with_link()
        };
        let window = open_first(cx, &server, &Mac::new(cx), prefill);
        act(&server, window, cx);
        let hidden = scrolls_by(cx, window, "prejoin", "title");
        assert_eq!(hidden, px(0.), "{state}");
    }

    let server = FakeServer::new(Role::Host);
    server.set_title(LONG);
    for number in 1..=4 {
        let id = format!("another-{number}");
        let another = meeting(&id, "進捗の共有", Role::Host, GuestEntry::Ask);
        server.meetings.borrow_mut().push(another);
    }
    let mac = Mac::with_login(cx);
    let window = open_first(cx, &server, &mac, Prefill::default());
    click(cx, window, "link");
    type_text(cx, window, "リンクではない");
    click(cx, window, "join-by-link");
    server.fails(Question::Meetings, Failure::Unreachable);
    wait(cx, 10);
    assert_eq!(scrolls_by(cx, window, "home-page", "new-meeting"), px(0.));
}

fn open_first(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
    start: Prefill,
) -> AnyWindowHandle {
    let shared = cx.update(|cx| shared(server, mac, cx));
    cx.update(gpui_kit::init);
    let _app = cx.update(|cx| clowdermeet_desktop::ui::open(shared, start, cx));
    cx.run_until_parked();
    let window = *cx.windows().last().expect("it has opened a window");
    cx.simulate_window_resize(window, first_size());
    cx.run_until_parked();
    window
}

/// How far `inside` moves when somebody scrolls the page to its end.
fn scrolls_by(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    page: &'static str,
    inside: &'static str,
) -> Pixels {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let before = window.find(inside).bounds().top();
        let far = ScrollDelta::Pixels(point(px(0.), px(-5000.)));
        window.scroll(page, far, cx);
        window.render_frame(cx);
        before - window.find(inside).bounds().top()
    })
    .unwrap()
}

/// A run in the background must not touch what belongs to the person in front of this Mac.
#[gpui_kit::test]
fn copying_reaches_the_clipboard_only_for_somebody_in_front(cx: &mut TestAppContext) {
    let quiet = Equipment::Synthetic(Default::default());
    let server = "http://127.0.0.1:8787".parse().unwrap();
    let copy = |outside: Outside, cx: &mut TestAppContext| {
        cx.update(|cx| (outside.copy)("https://meet.example.com/join/room".into(), cx));
        cx.read_from_clipboard().and_then(|item| item.text())
    };
    assert_eq!(copy(Outside::in_background(quiet, None), cx), None);
    assert_eq!(
        copy(Outside::of_this_mac(&server, quiet, None), cx).as_deref(),
        Some("https://meet.example.com/join/room")
    );
}
