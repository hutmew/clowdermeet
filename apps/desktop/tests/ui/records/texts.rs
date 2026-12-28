//! What was said in the recordings, as far as the list goes: its row, the way to it and back, having it made, stopping
//! that, and saving it.

use clowdermeet_protocol::{MakingState, TextFailure, TextService, TextServices};

use super::super::support::fake::transcripts::{Written, hole, line, services, summary};
use super::*;

const MAKE: &str = "make-texts-last";
const STOP: &str = "stop-texts-last";
const OPEN: &str = "open-texts-last";
const SAVE: &str = "save-texts-last";
const STATE: &str = "texts-state-last";

const NOT_MADE: &str = "まだ作っていません";
const WAITS: &str = "順番を待っています";

const WAITING: MakingState = MakingState::Waiting;
const WORKING: MakingState = MakingState::Working { percent: 40 };
const FAILED: MakingState = MakingState::Failed {
    reason: TextFailure::ServiceUnavailable,
    again_at: None,
};

/// A server that can make them, with two recordings of which nothing was made yet.
fn server(role: Role) -> Rc<FakeServer> {
    let server = super::server(role);
    server.set_text_services(Some(services()));
    server
}

/// The last recording has so many lines, and maybe something that could not be written.
fn has_lines(server: &FakeServer, lines: u32, has_hole: bool, has_summary: bool) {
    server.change_texts("last", |texts| {
        texts.written = Some(Written {
            by: services().speech.name,
            lines: (1..=lines).map(|id| line(id, "a", 0, "はい。")).collect(),
            holes: has_hole.then(|| hole("a", 0, 60)).into_iter().collect(),
        });
        texts.summary = has_summary.then(summary);
        texts.order = None;
    });
}

/// What stands in the row of the last recording, and which buttons, from left to right.
fn row(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<(String, Vec<&'static str>)> {
    let state = label(cx, window, STATE)?;
    let mut buttons: Vec<_> = look(cx, window, |window| {
        let found = [MAKE, STOP, OPEN, SAVE].into_iter().filter_map(|id| {
            let left = window.try_find(id)?.bounds().left();
            Some((f32::from(left) as i32, id))
        });
        found.collect()
    });
    buttons.sort();
    Some((state, buttons.into_iter().map(|(_, id)| id).collect()))
}

/// For whoever controls the recordings, and for everybody else.
#[gpui_kit::test]
fn each_state_has_its_words_and_its_buttons(cx: &mut TestAppContext) {
    type Row = Option<(&'static str, &'static [&'static str])>;
    type Case = (&'static str, fn(&FakeServer), Row, Row);
    let written: Row = Some(("132件の発言", &[OPEN, SAVE]));
    let cases: [Case; 14] = [
        ("none", |_| {}, Some((NOT_MADE, &[MAKE])), None),
        (
            "waiting",
            |server| server.has_ordered("last", true, WAITING),
            Some((WAITS, &[STOP])),
            Some((WAITS, &[])),
        ),
        (
            "working",
            |server| server.has_ordered("last", true, WORKING),
            Some(("作っています… 40%", &[STOP])),
            Some(("作っています… 40%", &[])),
        ),
        (
            "failed",
            |server| server.has_ordered("last", true, FAILED),
            Some(("作れませんでした", &[OPEN])),
            None,
        ),
        (
            "complete",
            |server| has_lines(server, 132, false, false),
            written,
            written,
        ),
        (
            "with a summary",
            |server| has_lines(server, 132, false, true),
            Some(("要約と132件の発言", &[OPEN, SAVE])),
            Some(("要約と132件の発言", &[OPEN, SAVE])),
        ),
        (
            "nobody has spoken",
            |server| has_lines(server, 0, false, false),
            Some(("話している声が見つかりませんでした", &[OPEN])),
            Some(("話している声が見つかりませんでした", &[OPEN])),
        ),
        (
            "nothing could be written",
            |server| has_lines(server, 0, true, false),
            Some(("一部を文章にできませんでした", &[OPEN])),
            Some(("一部を文章にできませんでした", &[OPEN])),
        ),
        (
            "waits to be made anew",
            |server| {
                has_lines(server, 132, false, false);
                server.has_ordered("last", true, WAITING);
            },
            Some(("作り直す順番を待っています", &[OPEN, STOP, SAVE])),
            written,
        ),
        (
            "is made anew",
            |server| {
                has_lines(server, 132, false, false);
                server.has_ordered("last", true, WORKING);
            },
            Some(("作り直しています… 40%", &[OPEN, STOP, SAVE])),
            written,
        ),
        (
            "was not made anew",
            |server| {
                has_lines(server, 132, false, false);
                server.has_ordered("last", true, FAILED);
            },
            Some(("作り直せませんでした", &[OPEN, SAVE])),
            written,
        ),
        (
            "waits for what is missing",
            |server| {
                has_lines(server, 132, true, false);
                server.has_ordered("last", false, WAITING);
            },
            Some((WAITS, &[OPEN, STOP, SAVE])),
            written,
        ),
        (
            "what is missing is made",
            |server| {
                has_lines(server, 132, true, false);
                server.has_ordered("last", false, WORKING);
            },
            Some(("抜けている部分を作っています… 40%", &[OPEN, STOP, SAVE])),
            written,
        ),
        (
            "what is missing was not made",
            |server| {
                has_lines(server, 132, true, false);
                server.has_ordered("last", false, FAILED);
            },
            written,
            written,
        ),
    ];
    let of_the_host = server(Role::Host);
    let of_the_guest = server(Role::Invited);
    of_the_guest.set_recording_access(RecordingAccess::Everyone);
    let (hosts, _mac) = open_list(cx, &of_the_host);
    let (guests, _mac) = open_list(cx, &of_the_guest);
    for (name, change, for_the_host, for_a_guest) in cases {
        for (server, window, expected) in [
            (&of_the_host, hosts, for_the_host),
            (&of_the_guest, guests, for_a_guest),
        ] {
            server.change_texts("last", |texts| *texts = Default::default());
            change(server);
            // It shows up by itself.
            wait(cx, 5);
            let expected = expected.map(|(state, buttons)| (state.into(), buttons.to_vec()));
            assert_eq!(row(cx, window), expected, "{name}, {:?}", server.own_role());
        }
    }
    let names = [
        (OPEN, "発言録を開く"),
        (SAVE, "発言録を保存"),
        ("texts-last", "発言録"),
    ];
    has_lines(&of_the_host, 1, false, false);
    wait(cx, 5);
    for (id, name) in names {
        assert_eq!(label(cx, hosts, id).as_deref(), Some(name));
    }
}

/// Never more than two buttons and the mark for saving, and the state beside them stays readable, also in the panel.
#[gpui_kit::test]
fn the_row_has_room_for_all_its_buttons_in_the_panel(cx: &mut TestAppContext) {
    for (width, height) in [(1440., 900.), (640., 448.)] {
        let server = server(Role::Host);
        has_lines(&server, 132, true, false);
        let (window, _mac) = open_call(cx, &server);
        cx.simulate_window_resize(window, size(px(width), px(height)));
        click(cx, window, "more");
        click(cx, window, "more-records");
        for whole in [true, false] {
            server.has_ordered("last", whole, WORKING);
            wait(cx, 5);
            let place = |id: &'static str| move |window: &mut Window| window.find(id).bounds();
            let list = look(cx, window, place("files"));
            let state = look(cx, window, place(STATE));
            let [open, stop, save] = [OPEN, STOP, SAVE].map(|id| look(cx, window, place(id)));
            let case = format!("{width} x {height}, whole: {whole}, {state:?}");
            assert!(state.right() <= open.left(), "{case}");
            assert!(
                open.right() < stop.left() && stop.right() < save.left(),
                "{case}"
            );
            assert!(save.right() <= list.right(), "{case}");
            // Four lines of it at most.
            assert!(state.size.height < px(4.5 * 11. * 1.6), "{case}");
        }
    }
}

/// Nobody is offered what this server does not do, and what it has done before is still there.
#[gpui_kit::test]
fn without_a_service_there_is_only_what_was_made_before(cx: &mut TestAppContext) {
    let server = super::server(Role::Host);
    let (window, _mac) = open_list(cx, &server);
    assert_eq!(all(cx, window, "texts-"), Vec::<String>::new());
    has_lines(&server, 132, false, true);
    wait(cx, 5);
    assert_eq!(all(cx, window, "texts-state-"), ["last"]);
    let written = ("要約と132件の発言".to_owned(), vec![OPEN, SAVE]);
    assert_eq!(row(cx, window), Some(written));
}

/// Pressing the button in the list sends nothing to anybody. Only the dialog says where the words go.
#[gpui_kit::test]
fn nothing_is_made_before_somebody_has_read_where_it_goes(cx: &mut TestAppContext) {
    for (place, open) in PLACES {
        let server = server(Role::Host);
        let (window, _mac) = open(cx, &server);
        click(cx, window, MAKE);
        assert!(is_shown(cx, window, "ask-dialog"), "{place}");
        wait(cx, 60);
        assert_eq!(server.ordered.borrow().len(), 0, "{place}");
        click(cx, window, "ask-cancel");
        assert!(!is_shown(cx, window, "ask-dialog"), "{place}");
        assert!(has_focus(cx, window, MAKE), "{place}");
        assert_eq!(server.ordered.borrow().len(), 0, "{place}");

        press(cx, window, "enter");
        click(cx, window, "ask-confirm");
        assert!(!is_shown(cx, window, "ask-dialog"), "{place}");
        assert_eq!(server.ordered.borrow()[0].shown, services(), "{place}");
        // Without waiting for the next look at the list. The keyboard is on what has come in its place.
        let waits = (WAITS.to_owned(), vec![STOP]);
        assert_eq!(row(cx, window), Some(waits), "{place}");
        assert!(has_focus(cx, window, STOP), "{place}");
    }
}

#[gpui_kit::test]
fn whoever_stops_it_is_asked_first_if_something_is_lost(cx: &mut TestAppContext) {
    for (has_old, confirm, left) in [
        (false, "作るのをやめる", (NOT_MADE, vec![MAKE])),
        (
            true,
            "作り直すのをやめる",
            ("132件の発言", vec![OPEN, SAVE]),
        ),
    ] {
        let server = server(Role::Host);
        if has_old {
            has_lines(&server, 132, false, false);
        }
        server.has_ordered("last", true, WORKING);
        let (window, _mac) = open_list(cx, &server);
        click(cx, window, STOP);
        assert!(is_shown(cx, window, "stop-question"));
        assert_eq!(label(cx, window, "stop-confirm").as_deref(), Some(confirm));
        assert_eq!(
            label(cx, window, "stop-cancel").as_deref(),
            Some("キャンセル")
        );
        click(cx, window, "stop-cancel");
        assert!(!is_shown(cx, window, "stop-question"));
        assert!(has_focus(cx, window, STOP));
        assert_eq!(server.times(Question::StopTranscript), 0);

        press(cx, window, "enter");
        click(cx, window, "stop-confirm");
        assert!(!is_shown(cx, window, "stop-question"));
        assert_eq!(server.times(Question::StopTranscript), 1);
        let (state, buttons) = left;
        assert_eq!(
            row(cx, window),
            Some((state.to_owned(), buttons.clone())),
            "{confirm}"
        );
        assert!(has_focus(cx, window, buttons[0]), "{confirm}");
    }
}

/// Nothing is lost with the parts that are missing.
#[gpui_kit::test]
fn missing_parts_are_stopped_at_once(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, 132, true, false);
    server.has_ordered("last", false, WORKING);
    let (window, _mac) = open_list(cx, &server);
    server.fails(Question::StopTranscript, Failure::Unreachable);
    click(cx, window, STOP);
    assert!(!is_shown(cx, window, "stop-question"));
    let problem = Failure::Unreachable.to_string();
    assert_eq!(label(cx, window, "not-stopped"), Some(problem));

    server.answers_again(Question::StopTranscript);
    click(cx, window, STOP);
    assert!(!is_shown(cx, window, "not-stopped"));
    let written = ("132件の発言".to_owned(), vec![OPEN, SAVE]);
    assert_eq!(row(cx, window), Some(written));
    assert!(has_focus(cx, window, OPEN));
}

#[gpui_kit::test]
fn a_question_about_something_that_is_over_goes_away(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.has_ordered("last", true, WORKING);
    let (window, _mac) = open_list(cx, &server);
    click(cx, window, STOP);
    server.fails(Question::StopTranscript, Failure::Unreachable);
    click(cx, window, "stop-confirm");
    let problem = Failure::Unreachable.to_string();
    assert_eq!(label(cx, window, "dialog-problem"), Some(problem));
    assert!(is_shown(cx, window, "stop-question"));

    server.has_written("last");
    wait(cx, 5);
    assert!(!is_shown(cx, window, "stop-question"));
    assert_eq!(server.times(Question::StopTranscript), 1);
    assert!(has_focus(cx, window, OPEN));
}

/// Whoever is no co-host any more cannot have anything sent to a service, and cannot stop anything.
#[gpui_kit::test]
fn the_dialogs_go_with_the_role(cx: &mut TestAppContext) {
    for (button, dialog) in [(MAKE, "ask-dialog"), (STOP, "stop-question")] {
        let server = server(Role::CoHost);
        server.set_recording_access(RecordingAccess::Everyone);
        if button == STOP {
            server.has_ordered("last", true, WORKING);
        }
        let (window, _mac) = open_panel(cx, &server);
        click(cx, window, button);
        assert!(is_shown(cx, window, dialog));
        server.set_role(Role::Invited);
        assert!(!is_shown(cx, window, dialog), "{dialog}");
        assert!(!is_shown(cx, window, button), "{button}");
        assert!(is_shown(cx, window, "files"));
        // It does not come back by itself.
        server.set_role(Role::CoHost);
        wait(cx, 5);
        assert!(!is_shown(cx, window, dialog) && is_shown(cx, window, button));
    }
}

#[gpui_kit::test]
fn a_transcript_opens_in_place_of_the_list(cx: &mut TestAppContext) {
    for (place, open) in PLACES {
        let server = server(Role::Host);
        server.has_transcript("last");
        let (window, _mac) = open(cx, &server);
        click(cx, window, OPEN);
        assert_eq!(label(cx, window, "files").as_deref(), Some("発言録"));
        assert_eq!(
            all(cx, window, "recording-"),
            Vec::<String>::new(),
            "{place}"
        );
        assert_eq!(is_shown(cx, window, "records-page"), place != "call");
        if place == "call" {
            assert!(!is_shown(cx, window, "recording-access-everyone"));
            continue;
        }
        assert_eq!(label(cx, window, "title").as_deref(), Some("発言録"));
        assert!(has_focus(cx, window, "title"), "{place}");
        for id in ["home", "back-to-end"] {
            assert!(!is_shown(cx, window, id) || id == "home" && place != "dashboard");
        }
        assert_eq!(
            label(cx, window, "back-to-list").as_deref(),
            Some("録画一覧に戻る")
        );
        click(cx, window, "back-to-list");
        assert_eq!(label(cx, window, "title").as_deref(), Some("録画一覧"));
        assert_eq!(all(cx, window, "recording-"), ["last", "first"], "{place}");
        // To the row from which they come.
        assert!(has_focus(cx, window, OPEN), "{place}");
        let back = if place == "dashboard" {
            "home"
        } else {
            "back-to-end"
        };
        assert!(is_shown(cx, window, back), "{place}");
    }
}

/// Also if the row is far below.
#[gpui_kit::test]
fn the_way_back_leads_to_the_row(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let many = (0..50).map(|day| recorded(&format!("r{day}"), UnixMillis(START.0 - day * DAY)));
    server.recordings.replace(many.collect());
    server.has_transcript("r49");
    let (window, _mac) = open_list(cx, &server);
    cx.update_window(window, |_, window, cx| {
        let far = ScrollDelta::Pixels(point(px(0.), px(-100_000.)));
        window.scroll("records-page", far, cx);
    })
    .unwrap();
    click(cx, window, "open-texts-r49");
    // The transcript begins at its beginning.
    assert!(is_visible(cx, window, "title"));
    click(cx, window, "back-to-list");
    assert!(has_focus(cx, window, "open-texts-r49"));
    assert!(is_visible(cx, window, "open-texts-r49"));
    assert!(!is_visible(cx, window, "title"));
}

/// The panel has the list again after each way that says so.
#[gpui_kit::test]
fn in_a_call_the_transcript_stays_in_the_panel(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.has_transcript("last");
    let (window, _mac) = open_panel(cx, &server);
    let is_reading = |cx: &mut TestAppContext| {
        let is_reading = label(cx, window, "files").as_deref() == Some("発言録");
        assert_eq!(is_shown(cx, window, OPEN), !is_reading);
        assert_eq!(is_shown(cx, window, "recording-access-hosts"), !is_reading);
        is_reading
    };
    click(cx, window, OPEN);
    assert!(is_reading(cx));
    // Each layout has a panel of its own, and the first one is still open.
    click(cx, window, "stage");
    click(cx, window, "grid");
    assert!(is_reading(cx));
    click(cx, window, "records-tab");
    assert!(!is_reading(cx));

    click(cx, window, OPEN);
    click(cx, window, "people-tab");
    click(cx, window, "records-tab");
    assert!(!is_reading(cx));

    click(cx, window, OPEN);
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "panel"));
    click(cx, window, "more");
    click(cx, window, "more-records");
    assert!(!is_reading(cx));
}

/// The most important rule about transcripts too: whoever loses the right does not read on.
#[gpui_kit::test]
fn nobody_reads_on_who_has_lost_the_right(cx: &mut TestAppContext) {
    for (place, open) in PLACES {
        let server = server(Role::Invited);
        server.set_recording_access(RecordingAccess::Everyone);
        server.has_transcript("last");
        let (window, _mac) = open(cx, &server);
        click(cx, window, OPEN);
        assert_eq!(label(cx, window, "files").as_deref(), Some("発言録"));
        server.set_recording_access(RecordingAccess::Hosts);
        wait(cx, 5);
        assert!(!is_shown(cx, window, "files"), "{place}");
        assert!(!is_shown(cx, window, "back-to-list"), "{place}");
        assert_ne!(label(cx, window, "title").as_deref(), Some("発言録"));

        // Given back, it is the list that is there again.
        if place == "after the call" || place == "from the page after the call" {
            continue;
        }
        server.set_recording_access(RecordingAccess::Everyone);
        if place == "call" {
            click(cx, window, "more");
            click(cx, window, "more-records");
        }
        wait(cx, 10);
        assert_eq!(label(cx, window, "files").as_deref(), Some("録画一覧"));
    }
}

#[gpui_kit::test]
fn a_recording_that_is_deleted_leads_back_to_the_list(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.has_transcript("last");
    let (window, _mac) = open_list(cx, &server);
    click(cx, window, OPEN);
    server
        .recordings
        .borrow_mut()
        .retain(|one| one.id.0 != "last");
    wait(cx, 5);
    assert_eq!(label(cx, window, "title").as_deref(), Some("録画一覧"));
    assert_eq!(all(cx, window, "recording-"), ["first"]);
}

/// It opens with the list, however long that takes.
#[gpui_kit::test]
fn a_transcript_waits_for_the_list(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.has_transcript("last");
    let (window, _mac) = open_ended(cx, &server);
    assert!(is_shown(cx, window, OPEN));
    server.fails(Question::Recordings, Failure::Unreachable);
    click(cx, window, OPEN);
    assert_eq!(label(cx, window, "title").as_deref(), Some("発言録"));
    assert_eq!(
        label(cx, window, "files-problem").as_deref(),
        Some(NOT_LISTED)
    );
    server.never_answers(Question::Recordings);
    click(cx, window, "reload");
    assert_eq!(
        label(cx, window, "transcript-loading").as_deref(),
        Some("発言録を読み込んでいます…")
    );
    click(cx, window, "back-to-list");
    assert!(is_shown(cx, window, "files-loading"));
}

#[gpui_kit::test]
fn a_text_is_saved_from_its_row(cx: &mut TestAppContext) {
    for (place, open) in PLACES {
        let folder = Folder::new(&format!("texts-{}", place.replace(' ', "-")));
        let server = server(Role::Host);
        server.has_transcript("last");
        let (window, mac) = open(cx, &server);
        let before = label(cx, window, STATE);
        mac.place.replace(Some(folder.file()));
        server.fails(Question::TranscriptFile, Failure::Unreachable);
        click(cx, window, SAVE);
        assert_eq!(
            label(cx, window, "texts-not-saved").as_deref(),
            Some(NOT_SAVED),
            "{place}"
        );
        assert_eq!(label(cx, window, STATE), before);

        server.answers_again(Question::TranscriptFile);
        click(cx, window, SAVE);
        wait_until(cx, window, "toast", "保存しました");
        assert!(!is_shown(cx, window, "texts-not-saved"), "{place}");
        assert_eq!(*mac.suggested.borrow(), ["transcript-last.txt"]);
        // 14:00 in Tokyo, as the list says it.
        assert_eq!(*server.offsets.borrow(), [540, 540], "{place}");
        let saved = std::fs::read_to_string(folder.file()).unwrap();
        assert!(saved.contains("こんばんは。よろしくお願いします。"));
        assert_eq!(label(cx, window, STATE), before, "{place}");
    }
}

/// It is too short to say how much of it is there.
#[gpui_kit::test]
fn a_row_says_that_its_text_is_on_the_way(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.has_transcript("last");
    server.never_answers(Question::TranscriptFile);
    let (window, _mac) = open_list(cx, &server);
    click(cx, window, SAVE);
    assert_eq!(label(cx, window, STATE).as_deref(), Some("保存しています…"));
    click(cx, window, SAVE);
    assert_eq!(server.times(Question::TranscriptFile), 1);
    // Whoever leaves and comes back sees the same.
    click(cx, window, "home");
    click(cx, window, "recordings-room");
    assert_eq!(label(cx, window, STATE).as_deref(), Some("保存しています…"));
}

/// What plays has its controls in the list, and nobody could stop it any more.
#[gpui_kit::test]
fn what_plays_ends_when_a_transcript_opens(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.has_transcript("last");
    let (window, mac) = open_list(cx, &server);
    click(cx, window, MIXED);
    let player = plays(&mac);
    click(cx, window, OPEN);
    assert!(!player.is_there());
}

/// The words in the dialog are those of the service that the list knows at that moment.
#[gpui_kit::test]
fn another_service_is_offered_as_soon_as_the_list_knows_it(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_list(cx, &server);
    let inside = TextServices {
        speech: TextService {
            name: "Whisper".into(),
            outside: false,
        },
        summary: None,
    };
    server.set_text_services(Some(inside.clone()));
    wait(cx, 5);
    click(cx, window, MAKE);
    click(cx, window, "ask-confirm");
    assert_eq!(server.ordered.borrow()[0].shown, inside);

    server.set_text_services(None);
    server.change_texts("last", |texts| *texts = Default::default());
    wait(cx, 5);
    assert_eq!(row(cx, window), None);
}
/// The keys of the call are letters and numbers like all others in a field.
#[gpui_kit::test]
fn the_dialogs_have_the_keys_for_themselves(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_panel(cx, &server);
    click(cx, window, MAKE);
    type_into(cx, window, "terms", "2");
    assert_eq!(value(cx, window, "terms"), "2");
    assert!(is_on(cx, window, "grid"));
    // One thing after the other.
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "ask-dialog") && is_shown(cx, window, "panel"));
    assert!(has_focus(cx, window, MAKE));
    assert_eq!(server.ordered.borrow().len(), 0);

    server.has_ordered("last", true, WORKING);
    wait(cx, 5);
    click(cx, window, STOP);
    press(cx, window, "2");
    assert!(is_on(cx, window, "grid"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "stop-question") && is_shown(cx, window, "panel"));
    assert_eq!(server.times(Question::StopTranscript), 0);
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "panel"));
}
/// Escape does one thing after the other, from the inside to the outside. A letter in a field is only a letter.
#[gpui_kit::test]
fn the_transcript_in_the_panel_has_the_keys_first(cx: &mut TestAppContext) {
    const SEARCH: &str = "search-lines";
    let server = server(Role::Host);
    server.has_transcript("last");
    let (window, _mac) = open_panel(cx, &server);
    // The lines begin below the summary.
    cx.simulate_window_resize(window, size(px(1440.), px(1600.)));
    click(cx, window, OPEN);
    type_into(cx, window, SEARCH, "2");
    assert_eq!(value(cx, window, SEARCH), "2");
    assert!(is_on(cx, window, "grid"));

    click(cx, window, "transcript-more");
    click(cx, window, "transcript-delete");
    assert!(is_shown(cx, window, "delete-question"));
    press(cx, window, "2");
    assert!(is_on(cx, window, "grid"));
    for (open, id) in [
        ("the question", "delete-question"),
        ("the word that they look for", "lines-found"),
        ("the panel", "panel"),
    ] {
        assert!(is_shown(cx, window, "panel"), "{open}");
        press(cx, window, "escape");
        match id {
            "lines-found" => assert_eq!(value(cx, window, SEARCH), "", "{open}"),
            _ => assert!(!is_shown(cx, window, id), "{open}"),
        }
    }
    assert_eq!(server.times(Question::DeleteTranscript), 0);

    // Its question goes with the role like the dialogs of the list.
    click(cx, window, "more");
    click(cx, window, "more-records");
    click(cx, window, OPEN);
    click(cx, window, "transcript-more");
    click(cx, window, "transcript-delete");
    server.set_role(Role::CoHost);
    assert!(is_shown(cx, window, "delete-question"));
    server.set_recording_access(RecordingAccess::Everyone);
    server.set_role(Role::Invited);
    assert!(!is_shown(cx, window, "delete-question"));
    assert_eq!(label(cx, window, "files").as_deref(), Some("発言録"));
}

/// Nothing is left to be read. The keyboard is where it can be made anew.
#[gpui_kit::test]
fn whoever_deletes_a_transcript_comes_back_to_the_list(cx: &mut TestAppContext) {
    for (place, open) in PLACES {
        let server = server(Role::Host);
        server.has_transcript("last");
        let (window, _mac) = open(cx, &server);
        click(cx, window, OPEN);
        click(cx, window, "transcript-more");
        click(cx, window, "transcript-delete");
        click(cx, window, "delete-confirm");
        assert_eq!(server.times(Question::DeleteTranscript), 1, "{place}");
        assert_eq!(label(cx, window, "files").as_deref(), Some("録画一覧"));
        let not_made = (NOT_MADE.to_owned(), vec![MAKE]);
        assert_eq!(row(cx, window), Some(not_made), "{place}");
        assert!(has_focus(cx, window, MAKE), "{place}");
    }
}
/// As with what plays in the list: whoever loses the right to a recording stops hearing it at once.
#[gpui_kit::test]
fn a_transcript_does_not_play_on_for_somebody_who_has_lost_the_right(cx: &mut TestAppContext) {
    let losses = [
        ErrorCode::Forbidden,
        ErrorCode::Unauthorized,
        ErrorCode::LoginRequired,
    ];
    for (place, open) in PLACES {
        for code in losses {
            let case = format!("{place}, {code:?}");
            let server = server(Role::Invited);
            server.set_recording_access(RecordingAccess::Everyone);
            server.has_transcript("last");
            let (window, mac) = open(cx, &server);
            // The lines begin below the summary.
            cx.simulate_window_resize(window, size(px(1440.), px(1600.)));
            click(cx, window, OPEN);
            click(cx, window, "play-1");
            let player = plays(&mac);
            assert!(player.is_there(), "{case}");
            server.fails(Question::Recordings, refused(code));
            wait(cx, 5);
            assert!(!player.is_there(), "{case}");
            assert!(!is_shown(cx, window, "transcript-player"), "{case}");
        }
    }
}

/// The two do not play at the same time, and nothing plays that nobody sees.
#[gpui_kit::test]
fn what_a_transcript_plays_ends_with_it(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.has_transcript("last");
    let (window, mac) = open_panel(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(1600.)));
    for leaves in [
        &["records-tab"][..],
        &["people-tab", "records-tab"],
        &["stage", "grid", "records-tab"],
        &["close-panel", "more", "more-records"],
    ] {
        click(cx, window, OPEN);
        click(cx, window, "play-1");
        let player = plays(&mac);
        for id in leaves {
            click(cx, window, id);
        }
        assert!(!player.is_there(), "{leaves:?}");
        assert!(is_shown(cx, window, OPEN), "{leaves:?}");
    }
}
