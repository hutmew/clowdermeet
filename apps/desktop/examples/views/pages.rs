//! The dashboard, and what somebody does from there with their meetings.

use clowdermeet_protocol::{InvitedPerson, LinkReplaced, MAX_INVITED};

use super::account::scroll;
use super::register::leave;
use super::support::fake::{invited, known, meeting, person};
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
            invite_some(view);
            view.focus("invite-email");
            view.act(|window, cx| window.input("d@example.com", cx));
            leave(view);
            view.act(|window, cx| scroll("create-page", 300., window, cx));
        }),
        ("create-people-own", |view| {
            view.press(&["new-meeting"]);
            invite(view, |window, cx| window.input("a@example.com", cx));
        }),
        ("create-people-again", |view| {
            invite_some(view);
            invite(view, |window, cx| window.input("C@example.com", cx));
        }),
        ("create-people-no-address", |view| {
            view.press(&["new-meeting"]);
            invite(view, |window, cx| window.input("d@", cx));
        }),
        // Only without mail the server says so.
        ("create-people-unknown", |view| {
            view.server.sends_mail.set(false);
            view.press(&["new-meeting"]);
            invite(view, |window, cx| window.input("f@example.com", cx));
            view.press(&["create"]);
            leave(view);
        }),
        ("create-people-limit", |view| {
            view.server.sends_mail.set(false);
            let too_often = Failure::TooOften {
                wait_seconds: 40 * 60,
            };
            view.server.fails(Question::Create, too_often);
            view.press(&["new-meeting"]);
            invite(view, |window, cx| window.input("f@example.com", cx));
            view.press(&["create"]);
            leave(view);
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
        ("create-people-loading", |view| {
            view.server.never_answers(Question::People);
            view.press(&["new-meeting"]);
        }),
        ("create-alone", |view| {
            view.server.known.borrow_mut().clear();
            view.press(&["new-meeting"]);
        }),
        ("create-added", |view| {
            has_texts(view);
            invite_some(view);
            view.press(&["guest-entry-open", "recording-access-everyone"]);
            leave(view);
            view.act(|window, cx| scroll("create-page", 600., window, cx));
        }),
        ("meeting", |view| view.press(&["settings-room"])),
        ("meeting-created", |view| {
            view.press(&["new-meeting", "create"]);
        }),
        ("meeting-co-host", |view| {
            as_co_host(&view.server);
            change_invited(&view.server, |invited| {
                invited.extend(["d", "e"].map(nobody_knows));
            });
            view.press(&["settings-room"]);
            view.act(|window, cx| scroll("meeting-page", 360., window, cx));
        }),
        // Their addresses belong to others by now. Nobody has met the last one here.
        ("meeting-moved", |view| {
            change_invited(&view.server, |invited| {
                invited[1].email = None;
                invited.push(nobody_knows("d"));
            });
            view.press(&["settings-room"]);
            view.act(|window, cx| scroll("meeting-page", 460., window, cx));
        }),
        ("meeting-new-link", |view| {
            view.press(&["settings-room", "new-link"]);
        }),
        ("meeting-failed", |view| {
            view.server.fails(Question::Change, Failure::Unreachable);
            view.press(&["settings-room", "guest-entry-open"]);
        }),
        ("meeting-many", |view| {
            has_texts(view);
            view.call.recording_access = RecordingAccess::Everyone;
            many_people(view);
            invite_everybody(&view.server);
            view.press(&["settings-room"]);
        }),
        ("meeting-full", |view| {
            let everybody = (1..=MAX_INVITED).map(|number| known(&format!("f-{number}")));
            view.server.known.replace(everybody.collect());
            invite_everybody(&view.server);
            view.press(&["settings-room"]);
            view.act(|window, cx| scroll("meeting-page", 460., window, cx));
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

/// The server makes transcripts, so whoever may see the recordings may read those too.
fn has_texts(view: &mut View) {
    view.call.text_services = Some(support::fake::transcripts::services());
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
    control.invited = vec![invited("b", true), invited("c", false)];
}

pub fn as_co_host(server: &FakeServer) {
    server.set_role(Role::CoHost);
    fill_settings(server);
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are a co-host");
    control.invited[0] = invited("a", true);
    for one in &mut control.invited {
        // Co-hosts see no addresses.
        one.email = None;
    }
    control.link_replaced = Some(LinkReplaced {
        by: person("b"),
        at: UnixMillis(1_773_032_400_000),
    });
}

/// Somebody who is known, and two whom nobody has met here yet.
fn invite_some(view: &mut View) {
    let known = ["b", "e", "f", "g"].map(known);
    view.server.known.replace(known.into());
    view.press(&["new-meeting", "add-person", "add-b@example.com"]);
    view.press(&["co-host-b@example.com"]);
    invite(view, |window, cx| window.input("c@example.com", cx));
    invite(view, |window, cx| {
        window.input("very.long.address.of.somebody@example.com", cx);
    });
}

fn invite(view: &mut View, type_it: fn(&mut Window, &mut App)) {
    view.focus("invite-email");
    view.act(type_it);
    view.press(&["invite-add"]);
    leave(view);
}

fn change_invited(server: &FakeServer, change: impl FnOnce(&mut Vec<InvitedPerson>)) {
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut();
    change(&mut control.expect("we may change it").invited);
}

/// Without a name and without an address.
fn nobody_knows(letter: &str) -> InvitedPerson {
    InvitedPerson {
        email: None,
        display_name: None,
        ..invited(letter, false)
    }
}

/// More than fit into a list.
fn many_people(view: &mut View) {
    let mut people = view.server.known.borrow_mut();
    people.extend(["e", "f"].map(known));
    people.extend((1..=20).map(|number| known(&format!("f-{number}"))));
}

fn invite_everybody(server: &FakeServer) {
    let people = server.known.borrow().clone();
    let mut meetings = server.meetings.borrow_mut();
    let control = meetings[0].control.as_mut().expect("we are the host");
    let letters = people
        .iter()
        .map(|one| one.email.split('@').next().unwrap_or_default());
    let everybody = letters.enumerate();
    control.invited = everybody
        .map(|(at, letter)| invited(letter, at < 10))
        .collect();
}
