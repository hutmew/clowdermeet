//! The dashboard, and what somebody does from there with their meetings.

use clowdermeet_protocol::{InvitedPerson, LinkReplaced, Person};

use super::support::fake::{managed, meeting, person};
use super::*;

pub fn part() -> Part {
    let views: Vec<(&str, Change)> = vec![
        ("home", |_| {}),
        ("home-empty", |view| {
            view.server.meetings.borrow_mut().clear();
        }),
        ("home-loading", |view| {
            view.server.never_answers(Question::Meetings);
        }),
        ("home-unreachable", |view| {
            view.server.fails(Question::Meetings, Failure::Unreachable);
        }),
        ("home-stale", |view| {
            view.server
                .fails_after(1, Question::Meetings, Failure::Unreachable);
            // Until it asks again.
            view.wait(Duration::from_secs(10));
        }),
        ("home-menu", |view| {
            view.server.account.borrow_mut().is_admin = true;
            view.press(&["account"]);
        }),
        ("home-many", |view| {
            let title = "来年度のホーム画面リニューアルに向けた先行公開の対象と日程を決める臨時の打ち合わせ";
            let mut meetings = view.server.meetings.borrow_mut();
            meetings[0].title = title.into();
            for number in 1..=20 {
                let title = format!("進捗の共有 {number}");
                let id = format!("another-{number}");
                meetings.push(meeting(&id, &title, Role::Host, GuestEntry::Ask));
            }
        }),
        ("home-no-link", |view| {
            view.focus("link");
            view.act(|window, cx| window.input("これはリンクではありません", cx));
            view.press(&["join-by-link"]);
        }),
        ("create", |view| view.press(&["new-meeting"])),
        ("create-people", |view| {
            view.press(&[
                "new-meeting",
                "add-person",
                "add-account-b",
                "add-person",
                "add-account-c",
                "co-host-account-b",
                "recording-access-everyone",
            ]);
        }),
        ("create-people-menu", |view| {
            many_people(view);
            view.press(&["new-meeting", "add-person"]);
        }),
        ("create-error", |view| {
            view.server.fails(Question::Create, Failure::Unreachable);
            view.press(&["new-meeting", "create"]);
        }),
        ("create-people-failed", |view| {
            view.server.fails(Question::People, Failure::Unreachable);
            view.press(&["new-meeting"]);
        }),
        ("create-nobody", |view| {
            view.server.others.borrow_mut().clear();
            view.press(&["new-meeting"]);
        }),
        ("meeting", |view| view.press(&["settings-room"])),
        ("meeting-created", |view| {
            view.press(&["new-meeting", "create"]);
        }),
        ("meeting-co-host", |view| {
            as_co_host(&view.server);
            view.press(&["settings-room"]);
        }),
        ("meeting-new-link", |view| {
            view.press(&["settings-room", "new-link"]);
        }),
        ("meeting-failed", |view| {
            view.server.fails(Question::Change, Failure::Unreachable);
            view.press(&["settings-room", "guest-entry-open"]);
        }),
        ("meeting-many", |view| {
            many_people(view);
            invite_everybody(&view.server);
            view.press(&["settings-room"]);
        }),
    ];
    Part { start, views }
}

/// The dashboard.
fn start() -> View {
    let mut view = View::new(Prefill::default());
    view.call.guest_entry = GuestEntry::Ask;
    fill_dashboard(&view.server);
    view
}

/// The meeting of the call is the first one, and there are some others.
pub fn fill_dashboard(server: &FakeServer) {
    server.set_guest_entry(GuestEntry::Ask);
    server.asks_to_come_in("参加者E", None);
    fill_settings(server);
    // By the clock of a Mac in Japan: 14:00 on the 9th of March.
    const FIRST: u64 = 1_773_032_400_000;
    const HOUR: u64 = 60 * 60 * 1000;
    let mut meetings = server.meetings.borrow_mut();
    meetings[0].people_inside = 4;
    let mut others = [
        meeting(
            "review",
            "ホーム画面のレビュー",
            Role::CoHost,
            GuestEntry::Ask,
        ),
        meeting("weekly", "週次の進捗確認", Role::Host, GuestEntry::Closed),
        meeting("release", "先行公開の準備", Role::Invited, GuestEntry::Ask),
        meeting(
            "retrospective",
            "四半期の振り返り",
            Role::Invited,
            GuestEntry::Ask,
        ),
    ];
    others[2].recording_access = RecordingAccess::Everyone;
    meetings.extend(others);
    let ago = [0, 27, 72, 170, 24 * 200];
    for (meeting, hours) in meetings.iter_mut().zip(ago) {
        meeting.last_used_at = UnixMillis(FIRST - hours * HOUR);
    }
}

/// 参加者B is a co-host and 参加者C is invited.
pub fn fill_settings(server: &FakeServer) {
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are the host");
    control.invited = [("b", true), ("c", false)]
        .map(|(letter, co_host)| InvitedPerson {
            person: person(letter),
            co_host,
        })
        .into();
}

pub fn as_co_host(server: &FakeServer) {
    server.set_role(Role::CoHost);
    fill_settings(server);
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are a co-host");
    control.invited[0].person = person("a");
    control.link_replaced = Some(LinkReplaced {
        by: person("b"),
        at: UnixMillis(1_773_032_400_000),
    });
}

/// More than fit into a list.
fn many_people(view: &mut View) {
    let mut accounts = view.server.others.borrow_mut();
    accounts.extend(["e", "f"].map(person).map(managed));
    accounts.extend((1..=20).map(|number| managed(person(&format!("f-{number}")))));
}

fn invite_everybody(server: &FakeServer) {
    let accounts = server.others.borrow().clone();
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are the host");
    control.invited = accounts
        .into_iter()
        .enumerate()
        .map(|(at, account)| InvitedPerson {
            person: Person {
                id: account.id,
                display_name: account.display_name,
            },
            co_host: at < 10,
        })
        .collect();
}
