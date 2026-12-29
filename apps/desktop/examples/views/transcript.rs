//! The transcript of a recording and its summary, and the questions about them.

use clowdermeet_desktop::playback::PlayState;
use clowdermeet_protocol::{
    Decision, Hole, MakingState, Mention, NextAction, Summary, TextFailure, TextServices, Topic,
    TranscriptLine,
};

use super::account::scroll;
use super::records::SAMPLE;
use super::support::fake::transcripts::{Texts, hole, line, service, services};
use super::*;

pub fn part() -> Part {
    let views: Vec<(&str, Change)> = vec![
        ("transcript", |_| {}),
        ("transcript-guest", |view| {
            as_guest(view);
            view.call.recording_access = RecordingAccess::Everyone;
        }),
        ("transcript-none", |view| later(view, |_| {})),
        ("transcript-waiting", |view| {
            later(view, |server| first(server, MakingState::Waiting));
        }),
        ("transcript-working", |view| {
            later(view, |server| first(server, WORKING));
        }),
        ("transcript-silent", |view| {
            view.server.change_texts(SAMPLE, |texts| {
                texts.written.as_mut().expect("it is written").lines.clear();
                texts.summary = None;
            });
        }),
        ("transcript-failed", |view| {
            nothing(&view.server);
            first(&view.server, failed(TextFailure::ServiceUnavailable));
        }),
        ("transcript-failed-limit", |view| {
            nothing(&view.server);
            let again_at = Some(UnixMillis(SERVER_CLOCK.now().0 + 66_933_000));
            let reason = TextFailure::DailyLimit;
            first(&view.server, MakingState::Failed { reason, again_at });
        }),
        ("transcript-failed-changed", |view| {
            nothing(&view.server);
            first(&view.server, failed(TextFailure::ServiceUnavailable));
            view.server.change_texts(SAMPLE, |texts| {
                texts.order.as_mut().expect("it was ordered").by = "Microsoft Azure".into();
            });
        }),
        ("transcript-holes", |view| {
            has_holes(&view.server);
            view.act(|window, cx| show("transcript-holes", window, cx));
        }),
        ("transcript-loading", |view| {
            view.server.never_answers(Question::Transcript);
        }),
        ("transcript-load-failed", |view| {
            view.server
                .fails(Question::Transcript, Failure::Unreachable);
        }),
        ("transcript-playing", |view| plays(view, PlayState::Playing)),
        ("transcript-long", |view| {
            view.server.recordings.borrow_mut()[0].ended_at.0 += 8_158_000;
            view.server.change_texts(SAMPLE, |texts| {
                texts.written.as_mut().expect("it is written").lines = many_lines();
            });
            view.act(|window, cx| go_to("play-1241", window, cx));
            view.press(&["play-1241"]);
            is_at(view, 3725., PlayState::Paused);
        }),
        ("transcript-again-waiting", |view| {
            again(&view.server, true, MakingState::Waiting);
        }),
        ("transcript-again-working", |view| {
            again(&view.server, true, WORKING);
        }),
        ("transcript-again-failed", |view| {
            again(&view.server, true, failed(TextFailure::ServiceLimit));
        }),
        ("transcript-parts-working", |view| {
            has_holes(&view.server);
            again(&view.server, false, WORKING);
        }),
        ("transcript-parts-failed", |view| {
            has_holes(&view.server);
            again(&view.server, false, failed(TextFailure::ServiceUnavailable));
        }),
        ("transcript-lines", |view| {
            without_summary(view);
            view.call.text_services = Some(only_speech());
            plays(view, PlayState::Playing);
            view.press(&["pen-6"]);
            view.focus("correction");
            types(view, |window, cx| {
                window.input("今の案だと、下にスクロールすると消えてしまいます。", cx)
            });
        }),
        ("transcript-search", |view| {
            searches(view, |window, cx| window.input("検索バー", cx));
            view.act(|window, cx| show("search-lines", window, cx));
        }),
        ("transcript-search-none", |view| {
            searches(view, |window, cx| window.input("配色", cx));
            view.act(|window, cx| show("search-lines", window, cx));
        }),
        ("transcript-replace", |view| {
            searches(view, |window, cx| window.input("検索バー", cx));
            view.press(&["replace-open"]);
            view.focus("replace-word");
            view.act(|window, cx| window.input("検索欄", cx));
            view.act(Window::blur);
            view.act(|window, cx| show("search-lines", window, cx));
        }),
        ("transcript-correcting", |view| {
            view.press(&["pen-7"]);
            view.act(|window, cx| show("line-7", window, cx));
        }),
        ("transcript-correcting-late", |view| {
            view.press(&["pen-7"]);
            view.focus("correction");
            types(view, |window, cx| {
                window.input("では、検索バーは画面のいちばん上に固定しましょう。", cx)
            });
            let server = view.server.clone();
            view.happens(move || {
                server.change_texts(SAMPLE, |texts| {
                    let lines = &mut texts.written.as_mut().expect("it is written").lines;
                    lines[6].text = "では、検索バーは画面の上に固定しましょう。".into();
                });
            });
            view.wait(LIST);
            view.act(|window, cx| show("line-7", window, cx));
        }),
        ("transcript-summary-none", without_summary),
        ("transcript-summary-none-untold", |view| {
            without_summary(view);
            view.server
                .change_texts(SAMPLE, |texts| texts.told_summary = false);
        }),
        ("transcript-summary-working", |view| {
            without_summary(view);
            view.press(&["summary-make"]);
        }),
        ("transcript-summary-working-old", |view| {
            view.press(&["summary-again", "again-confirm"]);
        }),
        ("transcript-summary-old", |view| {
            change_summary(view, |summary| summary.outdated = true);
        }),
        ("transcript-summary-failed", |view| {
            view.press(&["summary-again", "again-confirm"]);
            let server = view.server.clone();
            view.happens(move || {
                server.cannot_sum_up(SAMPLE, TextFailure::ServiceUnavailable, None);
            });
            view.wait(LIST);
        }),
        ("transcript-summary-short", |view| {
            change_summary(view, |summary| {
                summary.mentions.clear();
                summary.decisions.clear();
                summary.actions.clear();
            });
            view.act(|window, cx| show("summary-again", window, cx));
        }),
        ("transcript-ask", |view| asks(view, |_| {})),
        ("transcript-ask-untold", |view| {
            asks(view, |texts| {
                (texts.told_speech, texts.told_summary) = (false, false)
            });
        }),
        ("transcript-ask-summary-untold", |view| {
            asks(view, |texts| texts.told_summary = false);
        }),
        ("transcript-ask-no-summary", |view| {
            view.call.text_services = Some(only_speech());
            asks(view, |_| {});
        }),
        // Nobody is told that something is wrong with the words before the first try.
        ("transcript-ask-errors", |view| {
            view.server
                .fails(Question::MakeTranscript, Failure::Unreachable);
            asks(view, |_| {});
            view.press(&["ask-confirm"]);
            view.focus("terms");
            view.act(|window, cx| window.press("cmd-a", cx));
            types(view, |window, cx| {
                window.input("ホーム画面\n検索バー\n先行公開\n<参加者A>", cx)
            });
        }),
        ("transcript-ask-changed", |view| {
            asks(view, |_| {});
            let server = view.server.clone();
            view.happens(move || {
                server.set_text_services(Some(TextServices {
                    speech: service("Microsoft Azure"),
                    summary: Some(service("Google")),
                }));
            });
            view.press(&["ask-confirm"]);
        }),
        ("transcript-ask-again", |view| {
            view.server.terms.replace(terms());
            view.press(&["transcript-more", "transcript-make-again"]);
        }),
        ("transcript-delete", |view| {
            view.press(&["transcript-more", "transcript-delete"]);
        }),
        ("transcript-summary-again", |view| {
            view.press(&["summary-again"]);
        }),
        ("transcript-summary-delete", |view| {
            view.press(&["summary-delete"]);
        }),
    ];
    Part { start, views }
}

/// The host has opened the transcript of the one recording that is there. It has a summary too, and the server has a
/// service for each of the two.
fn start() -> View {
    let mut view = records::start();
    view.call.text_services = Some(services());
    // It is by the service of today, so that parts of it can be made with the same one.
    view.server.set_text_services(Some(services()));
    view.server.has_transcript(SAMPLE);
    view.server.change_texts(SAMPLE, |texts| {
        texts.written.as_mut().expect("it is written").lines = lines();
        texts.summary = Some(summary());
    });
    view.press(&["open-texts-sample"]);
    view
}

/// By then the list was asked for again.
const LIST: Duration = Duration::from_secs(5);

const WORKING: MakingState = MakingState::Working { percent: 40 };

fn failed(reason: TextFailure) -> MakingState {
    MakingState::Failed {
        reason,
        again_at: None,
    }
}

fn nothing(server: &FakeServer) {
    server.change_texts(SAMPLE, |texts| *texts = Texts::default());
}

/// The first one, in this state.
fn first(server: &FakeServer, state: MakingState) {
    server.has_ordered(SAMPLE, true, state);
}

/// Another one, or what is missing in the one that is there.
fn again(server: &FakeServer, whole: bool, state: MakingState) {
    server.has_ordered(SAMPLE, whole, state);
}

/// Somebody else deletes the transcript while it is open. From the list nobody opens one that is not there.
fn later(view: &mut View, then: impl FnOnce(&FakeServer) + 'static) {
    let server = view.server.clone();
    view.happens(move || {
        nothing(&server);
        then(&server);
    });
    view.wait(LIST);
}

fn has_holes(server: &FakeServer) {
    server.change_texts(SAMPLE, |texts| {
        texts.written.as_mut().expect("it is written").holes = holes();
    });
}

fn change_summary(view: &mut View, change: fn(&mut Summary)) {
    view.server.change_texts(SAMPLE, |texts| {
        change(texts.summary.as_mut().expect("it has a summary"));
    });
}

fn without_summary(view: &mut View) {
    view.server
        .change_texts(SAMPLE, |texts| texts.summary = None);
}

pub fn only_speech() -> TextServices {
    TextServices {
        summary: None,
        ..services()
    }
}

/// From the ninth line on, by now after 213 seconds.
fn plays(view: &mut View, state: PlayState) {
    view.press(&["play-9"]);
    is_at(view, 213., state);
}

fn is_at(view: &mut View, second: f64, state: PlayState) {
    let players = view.players.clone();
    view.happens(move || {
        let player = players.present().expect("something plays");
        player.play_until(second);
        player.set_state(state);
    });
}

/// Down the page until this can be seen.
fn go_to(id: &'static str, window: &mut Window, cx: &mut App) {
    for _ in 0..2000 {
        let far = window.viewport_size().height;
        let is_there = window.try_find(id);
        if is_there.is_some_and(|one| one.visible() && one.bounds().bottom() < far * 0.7) {
            return;
        }
        scroll("records-page", 240., window, cx);
        window.render_frame(cx);
    }
    panic!("nobody can find {id}");
}

/// What the picture is about stands below the summary, and a window ends before that. The last step of such a view.
fn show(id: &'static str, window: &mut Window, cx: &mut App) {
    let height = window.viewport_size().height;
    let one = window.find(id).bounds();
    if one.top() < px(0.) || one.bottom() > height / 2. {
        let down = one.top() - height / 4.;
        scroll("records-page", down.as_f32(), window, cx);
    }
}

fn searches(view: &mut View, typed: fn(&mut Window, &mut App)) {
    view.focus("search-lines");
    view.act(typed);
    view.act(Window::blur);
}

/// In place of all that is in the field that has the keyboard.
fn types(view: &mut View, typed: fn(&mut Window, &mut App)) {
    view.act(|window, cx| window.press("cmd-a", cx));
    view.act(typed);
    view.act(Window::blur);
}

/// The dialog, over a recording that nobody has made anything of.
fn asks(view: &mut View, change: fn(&mut Texts)) {
    view.server.terms.replace(terms());
    later(view, move |server| server.change_texts(SAMPLE, change));
    view.press(&["transcript-make"]);
}

/// What the meeting has kept.
fn terms() -> Vec<String> {
    ["ホーム画面", "検索バー", "先行公開"]
        .map(String::from)
        .into()
}

const SAID: [(&str, u64, &str); 13] = [
    (
        "a",
        3_000,
        "それでは始めます。今日は、ホーム画面の新しいデザインを決めたいと思います。",
    ),
    ("c", 9_000, "よろしくお願いします。"),
    ("b", 9_400, "お願いします。"),
    ("a", 14_000, "まず、検索バーの位置からお願いします。"),
    (
        "b",
        21_000,
        "検索は毎日使うので、スクロールしても見える場所がいいですね。",
    ),
    ("b", 29_000, "今の案だと、下に進むと消えてしまいます。"),
    ("c", 36_000, "では、検索バーは画面上部に固定しましょう。"),
    (
        "d",
        203_000,
        "最近使った項目は、3件あれば十分だと思います。",
    ),
    ("d", 211_000, "それより多いと、かえって探しにくくなります。"),
    (
        "a",
        219_000,
        "それで進めましょう。最終デザインはいつ頃共有できそうですか？",
    ),
    (
        "c",
        226_000,
        "金曜までに共有します。先行公開はどのくらいの人数で始めますか？",
    ),
    (
        "b",
        512_000,
        "先行公開は、社内の20人ほどで始めるのがよさそうです。検索バーの使われ方も、そこで見られます。",
    ),
    (
        "a",
        634_000,
        "分かりました。手順は参加者Bさんにまとめてもらって、来週もう一度話しましょう。",
    ),
];

fn lines() -> Vec<TranscriptLine> {
    let mut lines: Vec<_> = (1..)
        .zip(SAID)
        .map(|(id, (letter, start_ms, text))| line(id, letter, start_ms, text))
        .collect();
    lines[6].corrected = true;
    lines
}

/// As much as is said in two and a half hours.
fn many_lines() -> Vec<TranscriptLine> {
    let said = (0..3000).zip(SAID.iter().cycle());
    said.map(|(at, (letter, _, text))| line(at + 1, letter, (3 + u64::from(at) * 3) * 1000, text))
        .collect()
}

fn holes() -> Vec<Hole> {
    vec![hole("a", 270, 425), hole("b", 700, 758)]
}

fn summary() -> Summary {
    let at = |second: u64| Some(second * 1000);
    let topic = |second, title: &str, text: &str| Topic {
        title: title.into(),
        text: text.into(),
        start_ms: at(second),
    };
    let decision = |second, text: &str| Decision {
        text: text.into(),
        start_ms: at(second),
    };
    let action = |second, text: &str, who: &str| NextAction {
        text: text.into(),
        who: Some(who.into()),
        start_ms: at(second),
    };
    Summary {
        // The recording was over five minutes before.
        made_at: UnixMillis(1_797_916_752_000),
        outdated: false,
        overview: "ホーム画面の新しいデザインを決めた。検索バーは画面の上部に固定し、最近使った項目は3件まで表示する。先行公開は社内の20人ほどで始める。".into(),
        topics: vec![
            topic(
                14,
                "検索バーの位置",
                "毎日使うものなので、スクロールしても見える場所に置くことにした。",
            ),
            topic(
                203,
                "最近使った項目",
                "多いと探しにくいという意見があり、3件に絞った。",
            ),
            topic(
                512,
                "先行公開",
                "人数と手順について話した。詳しくは来週決める。",
            ),
        ],
        mentions: vec![Mention {
            name: "今の案".into(),
            note: "下に進むと検索バーが消える、最初のデザイン".into(),
            start_ms: at(29),
        }],
        decisions: vec![
            decision(36, "検索バーをホーム画面の上部に固定する"),
            decision(203, "最近使った項目を3件まで表示する"),
        ],
        actions: vec![
            action(226, "最終デザインを金曜までに共有", "参加者C"),
            action(634, "先行公開の手順をまとめる", "参加者B"),
        ],
    }
}
