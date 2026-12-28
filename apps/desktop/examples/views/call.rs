//! The call. The views whose names begin with `desktop` are those of the design, with the AI participant that the product
//! does not have yet.

use clowdermeet_desktop::call::{DeviceKind, MediaFailure, Refusal};
use clowdermeet_desktop::ui::assistant::{self, Assistant};
use clowdermeet_desktop::ui::captions::Words;
use clowdermeet_desktop::ui::notes::{Notes, Todo, Turn};
use clowdermeet_protocol::FailureReason;

use super::pages::{as_co_host, fill_settings};
use super::records::{SAMPLE, VIDEO, before, shows_a_picture};
use super::support::fake::transcripts::services;
use super::*;

pub fn part() -> Part {
    let views: Vec<(&str, Change)> = vec![
        ("room", own_camera),
        ("room-people", |view| {
            view.press(&["people"]);
        }),
        ("room-people-cameras", |view| {
            own_camera(view);
            // The first letter stands for somebody who shows nothing.
            view.call.members[2].camera = None;
            view.press(&["people"]);
        }),
        ("room-off", |view| {
            for member in &mut view.call.members {
                member.camera = None;
            }
        }),
        ("room-camera-off", |_| {}),
        ("room-mic-menu", |view| {
            own_camera(view);
            view.press(&["choose-microphone"]);
        }),
        ("room-camera-menu", |view| {
            own_camera(view);
            view.press(&["choose-camera"]);
        }),
        ("room-more-menu", |view| {
            view.press(&["more"]);
        }),
        ("room-weak", |view| view.call.signal = 2),
        ("room-cut-off", |view| view.call.signal = 0),
        ("room-stage", |view| {
            view.press(&["stage"]);
        }),
        ("real-stage-people", |view| {
            view.press(&["stage", "people"]);
        }),
        ("room-wait", |view| {
            view.call.members.truncate(1);
            view.call.recording = Some(RecordingState::Idle);
        }),
        ("room-alone-camera", |view| {
            own_camera(view);
            view.call.members.truncate(1);
            view.call.recording = Some(RecordingState::Idle);
        }),
        ("room-alone-screen", |view| {
            own_camera(view);
            own_screen(view);
            view.call.members.truncate(1);
            view.call.recording = Some(RecordingState::Idle);
        }),
        ("room-guest", |view| {
            as_guest(view);
        }),
        ("room-reconnect", |view| {
            view.call.connection = Connection::Reconnecting;
        }),
        ("room-two", |view| view.call.members.truncate(2)),
        ("room-three", |view| view.call.members.truncate(3)),
        ("room-five", |view| {
            many(view);
            view.call.members.truncate(5);
        }),
        ("real-many", many),
        ("real-many-stage", |view| {
            many(view);
            view.press(&["stage", "people"]);
        }),
        ("room-stage-share", |view| {
            shares_screen(view);
            view.press(&["stage"]);
        }),
        ("room-share", shares_screen),
        ("room-two-screens", |view| {
            own_camera(view);
            own_screen(view);
            shares_screen(view);
        }),
        ("real-two-screens-stage", |view| {
            own_camera(view);
            own_screen(view);
            shares_screen(view);
            view.press(&["stage"]);
        }),
        ("room-share-two", |view| {
            shares_screen(view);
            view.call.members.remove(3);
            view.call.members.remove(1);
        }),
        ("room-share-ten", |view| {
            many(view);
            view.call.members.truncate(10);
            shares_screen(view);
        }),
        ("room-denied", |view| {
            view.call.microphone = Microphone::Refused;
            view.call.members[0].voice = Voice::Absent;
            view.call.camera = Camera::Refused;
        }),
        ("room-no-microphone", |view| {
            view.call.microphone_failure = Some(MediaFailure::NotFound);
            view.call.members[0].voice = Voice::Absent;
        }),
        ("room-no-camera", |view| {
            view.call.camera = Camera::Failed(MediaFailure::InUse);
        }),
        ("room-failed", |view| {
            let reason = FailureReason::Interrupted;
            view.call.recording = Some(RecordingState::Failed { reason });
        }),
        ("room-unknown", |view| view.call.recording = None),
        ("room-devices", |view| {
            view.press(&["open-devices"]);
            let server = view.server.clone();
            view.happens(move || server.set_level(19. / 32.));
        }),
        ("room-devices-problem", |view| {
            view.press(&["open-devices"]);
            let server = view.server.clone();
            view.happens(move || {
                let failure = MediaFailure::InUse;
                server.refuses(Refusal::Device(DeviceKind::Microphone, failure));
                server.set_level(19. / 32.);
            });
        }),
        ("room-records", |view| {
            view.press(&["more", "more-records"]);
        }),
        ("room-records-player", |view| {
            view.press(&["more", "more-records", VIDEO]);
            let players = view.players.clone();
            view.happens(move || shows_a_picture(&players));
        }),
        // Somebody waits and the connection is bad while a recording fills the window.
        ("real-player-notices", |view| {
            view.call.guest_entry = GuestEntry::Ask;
            view.call.connection = Connection::Reconnecting;
            view.server.asks_to_come_in("参加者E", None);
            view.press(&["more", "more-records", VIDEO, "player-full"]);
            let players = view.players.clone();
            view.happens(move || shows_a_picture(&players));
        }),
        ("room-records-co", |view| {
            as_co_host(&view.server);
            view.call.members[0].role = Role::CoHost;
            view.call.members[2].role = Role::Host;
            view.press(&["more", "more-records"]);
        }),
        ("room-records-guest", |view| {
            as_guest(view);
            view.call.recording_access = RecordingAccess::Everyone;
            view.press(&["more", "more-records"]);
        }),
        ("real-long", |view| {
            let title = "来年度のホーム画面リニューアルに向けた先行公開の対象と日程を決める臨時の打ち合わせ";
            view.server.set_title(title);
            for member in &mut view.call.members {
                member.name = format!(
                    "{}（プロダクトデザイン部 第一グループ 東京オフィス）",
                    member.name
                );
            }
            view.press(&["people"]);
        }),
        ("real-long-stage", |view| {
            for member in &mut view.call.members {
                member.name = format!(
                    "{}（プロダクトデザイン部 第一グループ 東京オフィス）",
                    member.name
                );
            }
            view.press(&["stage"]);
        }),
        ("real-problems", |view| {
            view.call.microphone = Microphone::Unsent { muted: false };
            let mut lost = recording(RecordingMode::Video, true);
            if let RecordingState::Recording { video_lost, .. } = &mut lost {
                *video_lost = true;
            }
            view.call.recording = Some(lost);
        }),
        ("room-request", |view| {
            view.call.guest_entry = GuestEntry::Ask;
            view.server.asks_to_come_in("参加者E", None);
        }),
        ("room-requests", |view| {
            view.call.guest_entry = GuestEntry::Ask;
            view.server.asks_to_come_in("参加者E", None);
            view.server.asks_to_come_in("参加者F", Some("参加者F"));
            view.press(&["show-requests"]);
        }),
        ("real-requests-failed", |view| {
            view.call.guest_entry = GuestEntry::Ask;
            let name =
                "とても長い名前の参加者Eがプロダクトデザイン部の第一グループから参加したいそうです";
            view.server.asks_to_come_in(name, None);
            view.server.fails(Question::Answer, Failure::Unreachable);
            view.press(&[
                "people",
                "refuse-とても長い名前の参加者Eがプロダクトデザイン部の第一グループから参加したいそうです",
            ]);
        }),
        ("room-settings", |view| {
            view.call.guest_entry = GuestEntry::Ask;
            fill_settings(&view.server);
            view.press(&["people", "meeting-settings"]);
        }),
        ("room-settings-co", |view| {
            view.call.guest_entry = GuestEntry::Ask;
            as_co_host(&view.server);
            view.call.members[0].role = Role::CoHost;
            view.call.members[2].role = Role::Host;
            view.press(&["people", "meeting-settings"]);
        }),
        ("real-settings-new-link", |view| {
            view.press(&["people", "meeting-settings", "new-link"]);
        }),
        ("room-remove-open", |view| {
            view.press(&["people", "remove-参加者D"]);
        }),
        ("room-remove-invited", |view| {
            view.call.guest_entry = GuestEntry::Ask;
            view.call.members[3].role = Role::Invited;
            view.press(&["people", "remove-参加者D"]);
        }),
        ("room-told", |view| {
            own_camera(view);
            begins_to_record(view);
        }),
        ("room-told-three", |view| {
            begins_to_record(view);
            view.call.camera = Camera::Refused;
            view.call.guest_entry = GuestEntry::Ask;
            let long = "とても長い名前の参加者（東京オフィス）";
            for (name, account) in [
                ("参加者E", None),
                ("企画の者です", Some("参加者F")),
                (&format!("{long}と、その同僚の{long}"), None),
            ] {
                view.server.asks_to_come_in(name, account);
            }
        }),
        ("room-reading", |view| {
            own_camera(view);
            view.call.text_services = Some(services());
            view.server.set_text_services(Some(services()));
            view.server.has_transcript(SAMPLE);
            view.press(&["close-told", "more", "more-records", "open-texts-sample"]);
        }),
    ];
    Part { start, views }
}

/// What is said may go to both services from now on.
fn begins_to_record(view: &mut View) {
    view.call.recording = Some(RecordingState::Starting);
    view.call.text_services = Some(services());
}

/// The host joins at once, and there is one recording.
fn start() -> View {
    let view = View::new(Prefill {
        join_when_ready: true,
        ..with_link()
    });
    view.server.recordings.replace(vec![before(0, |_| {})]);
    view
}

pub fn designed() -> Part {
    let start = || {
        let mut view = start();
        view.prefill.assistant = Some(nagi());
        view
    };
    let views: Vec<(&str, Change)> = vec![
        ("desktop", |_| {}),
        ("desktop-guest", as_guest),
        ("desktop-people", |view| {
            view.press(&["people"]);
        }),
        ("desktop-stage", |view| view.press(&["stage"])),
        ("desktop-wait", |view| {
            view.call.members.truncate(1);
            view.call.recording = Some(RecordingState::Idle);
            view.nagi().voice = assistant::Voice::Listening;
        }),
        ("desktop-off", |view| {
            for member in &mut view.call.members {
                member.camera = None;
            }
            view.nagi().voice = assistant::Voice::Listening;
        }),
        ("desktop-idle", |view| {
            view.call.recording = Some(RecordingState::Idle);
        }),
        ("desktop-audio", |view| {
            view.call.recording = Some(recording(RecordingMode::Audio, false));
        }),
        ("desktop-reconnect", |view| {
            view.call.connection = Connection::Reconnecting;
        }),
        ("desktop-denied", |view| {
            view.call.microphone = Microphone::Refused;
            view.call.members[0].voice = Voice::Muted;
        }),
        ("desktop-record-menu", |view| {
            view.press(&["recording"]);
        }),
        ("desktop-more-menu", |view| {
            view.press(&["more"]);
        }),
        ("desktop-talk", speaking),
        ("desktop-stopped", |view| {
            view.nagi().voice = assistant::Voice::Stopped;
        }),
        ("desktop-stage-talk", |view| {
            speaking(view);
            view.press(&["stage"]);
        }),
        ("desktop-stage-notes", |view| {
            view.press(&["stage", "notes"]);
        }),
        ("desktop-stage-pinned", |view| {
            view.press(&["pin-参加者B"]);
        }),
        ("desktop-transcript", |view| {
            view.press(&["transcript-tab"]);
        }),
        ("desktop-question", |view| {
            view.nagi().notes.answer = Some((
                "今の決定事項は？".into(),
                "今の決定事項は、検索バーを上部に固定し、最近使った項目を3件に絞ることです。先行公開の範囲はまだ決まっていません。".into(),
            ));
        }),
        ("desktop-closed", |view| {
            view.press(&["close-panel"]);
        }),
        ("desktop-tile-hover", |view| {
            view.hover("name-参加者B");
        }),
        ("desktop-muted", |view| {
            view.call.microphone = Microphone::Muted;
            view.call.members[0].voice = Voice::Muted;
        }),
        ("desktop-layout-menu", |view| {
            view.press(&["more", "more-layout"]);
        }),
        ("desktop-audio-menu", |view| {
            view.call.recording = Some(recording(RecordingMode::Audio, false));
            view.press(&["recording"]);
        }),
        ("desktop-idle-menu", |view| {
            view.call.recording = Some(RecordingState::Idle);
            view.press(&["record"]);
        }),
        ("desktop-failed", |view| {
            let reason = FailureReason::Interrupted;
            view.call.recording = Some(RecordingState::Failed { reason });
        }),
        ("desktop-unknown", |view| view.call.recording = None),
        ("desktop-preparing", |view| {
            view.call.recording = Some(recording(RecordingMode::Video, false));
        }),
        ("desktop-starting", |view| {
            view.call.recording = Some(RecordingState::Starting);
        }),
        ("desktop-stopping", |view| {
            view.call.recording = Some(RecordingState::Stopping);
        }),
    ];
    Part { start, views }
}

impl View {
    fn nagi(&mut self) -> &mut Assistant {
        self.prefill.assistant.as_mut().expect("it is in the room")
    }
}

fn many(view: &mut View) {
    let members = &mut view.call.members;
    let more = (1..=8).map(|number| format!("参加者F-{number}"));
    let names = ["参加者E", "参加者F"].map(str::to_owned);
    for (at, name) in names.into_iter().chain(more).enumerate() {
        members.push(Member {
            id: ParticipantId(name.clone()),
            camera: (at < 5).then(|| camera(&name)),
            screen: None,
            name,
            role: Role::Guest,
            is_self: false,
            voice: Voice::Quiet,
        });
    }
}

fn shares_screen(view: &mut View) {
    view.call.members[2].screen = Some(screen("the screen of 参加者B"));
}

fn own_camera(view: &mut View) {
    view.call.members[0].camera = Some(camera("our camera"));
    view.call.camera = Camera::On;
}

fn own_screen(view: &mut View) {
    view.call.members[0].screen = Some(screen("our screen"));
    view.call.sharing = true;
}

fn screen(track: &str) -> VideoFeed {
    VideoFeed {
        is_screen: true,
        ..camera(track)
    }
}

/// The AI participant has the floor, so nobody else is speaking.
fn speaking(view: &mut View) {
    view.call.members[1].voice = Voice::Quiet;
    view.nagi().voice = assistant::Voice::Speaking {
        text: "反応を見て、翌週に対象を広げましょう。".into(),
    };
    view.nagi().transcript.push(turn(
        "ナギ",
        "14:23",
        "まずは、既存ユーザーの10%に公開しませんか。反応を見て、翌週に対象を広げましょう。",
        "",
    ));
}

/// The AI participant of the design, as if it had listened for a while.
fn nagi() -> Assistant {
    let task = |text: &'static str, who: &'static str| Todo {
        text: text.into(),
        who: who.into(),
        is_done: false,
    };
    Assistant {
        name: "ナギ".into(),
        plan: "音声で参加します。挙手したら、発言を許可できます。".into(),
        voice: assistant::Voice::Hand {
            about: "先行公開の対象について提案があります。".into(),
        },
        notes: Notes {
            summary: "ホーム画面の新しいデザインが決まりました。今は、先行公開の対象とスケジュールを話し合っています。".into(),
            written: "たった今".into(),
            decisions: vec![
                "検索バーをホーム画面の上部に固定する".into(),
                "最近使った項目を3件まで表示する".into(),
            ],
            tasks: vec![
                task("最終デザインを金曜までに共有", "参加者C"),
                task("先行公開の手順をまとめる", "参加者B"),
            ],
            answer: None,
        },
        transcript: vec![
            turn("参加者B", "14:18", "検索は毎日使うので、スクロールしても見える場所がいいですね。", ""),
            turn("参加者C", "14:19", "では、検索バーは画面上部に固定しましょう。", "検索バーは画面上部に固定"),
            turn("参加者D", "14:20", "最近使った項目は、3件あれば十分だと思います。", ""),
            turn("参加者A", "14:21", "それで進めましょう。最終デザインはいつ頃共有できそうですか？", ""),
            turn("参加者C", "14:22", "金曜までに共有します。先行公開はどのくらいの人数で始めますか？", ""),
        ],
        words: Some(Words {
            name: "参加者C".into(),
            text: "先行公開はどのくらいの人数で始めますか？".into(),
            is_assistant: false,
        }),
        on_ask: Rc::new(|_, _, _| {}),
    }
}

fn turn(who: &'static str, time: &'static str, text: &'static str, marked: &str) -> Turn {
    let marked = text
        .find(marked)
        .filter(|_| !marked.is_empty())
        .map(|start| start..start + marked.len());
    Turn {
        who: who.into(),
        is_assistant: who == "ナギ",
        time: time.into(),
        text: text.into(),
        marked,
        is_cut_off: false,
    }
}
