//! What was said in a recording, open on its page or in the panel of a call: every state of it, what the host and the
//! co-hosts can do about it, and who gets to see what. The list and the ways there and back are in `records/texts.rs`.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::playback::PlayState;
use clowdermeet_desktop::ui::words::transcript as words;
use clowdermeet_protocol::{
    Decision, ErrorCode, LineId, MakingState, RecordingAccess, RecordingFileKind, Role,
    SummaryState, TextFailure, TextService, TextServices, Topic, TranscriptLine, TranscriptState,
};
use gpui_kit::component::input::{InputMode, TextareaMode};
use gpui_kit::{ClipboardItem, ScrollDelta, SharedString, TestAppContext};

use super::support::fake::transcripts::{
    Texts, Written, hole, line, lines as talk, service, services, summary,
};
use super::support::fake::{FakeServer, Question, recorded};
use super::support::player::FakePlayer;
use super::*;

/// 2026-12-22 at 14:00 in Tokyo.
const START: UnixMillis = UnixMillis(1_797_915_600_000);

const OPEN: &str = "open-texts-last";

const WORKING: MakingState = MakingState::Working { percent: 40 };

const UNREACHABLE: Failure = Failure::Unreachable;

/// None that a test has told anybody of.
fn others() -> TextServices {
    TextServices {
        speech: service("Microsoft Azure"),
        summary: Some(service("Google")),
    }
}

/// A server that can make texts, with one recording that has one and a summary of it.
fn server(role: Role) -> Rc<FakeServer> {
    let server = FakeServer::new(role);
    server.recordings.replace(vec![recorded("last", START)]);
    server.set_text_services(Some(services()));
    server.has_transcript("last");
    server
}

fn change<T>(server: &FakeServer, change: impl FnOnce(&mut Texts) -> T) -> T {
    server.change_texts("last", change)
}

/// These lines and nothing else.
fn has_lines(server: &FakeServer, lines: Vec<TranscriptLine>) {
    change(server, |texts| {
        texts.written = Some(Written {
            by: services().speech.name,
            lines,
            holes: Vec::new(),
        });
        (texts.summary, texts.order, texts.summary_order) = (None, None, None);
    });
}

fn correct(server: &FakeServer, id: u32, text: &str) {
    change(server, |texts| {
        let lines = &mut texts.written.as_mut().expect("there is one").lines;
        let line = lines.iter_mut().find(|line| line.id == LineId(id));
        line.expect("the line is there").text = text.into();
    });
}

/// On its page, in a window that is high enough for all of it.
fn open(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let (window, mac) = open_home(cx, server);
    click(cx, window, "recordings-room");
    cx.simulate_window_resize(window, size(px(1440.), px(3000.)));
    click(cx, window, OPEN);
    assert_eq!(label(cx, window, "title").as_deref(), Some("発言録"));
    (window, mac)
}

/// Somebody has deleted it since. From the list no way leads to one that was not made yet.
fn open_without(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let opened = open(cx, server);
    change(server, |texts| *texts = Texts::default());
    look(cx);
    opened
}

/// During a call.
fn open_panel(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> AnyWindowHandle {
    let (window, _mac) = open_call(cx, server);
    cx.simulate_window_resize(window, size(px(1440.), px(3000.)));
    click(cx, window, "more");
    click(cx, window, "more-records");
    click(cx, window, OPEN);
    assert!(is_shown(cx, window, "transcript"));
    window
}

/// What the app does every few seconds, now: it asks how everything stands.
fn look(cx: &mut TestAppContext) {
    wait(cx, 5);
}

fn empty(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    click(cx, window, id);
    press(cx, window, "cmd-a");
    press(cx, window, "backspace");
}

fn has(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str, text: &str) {
    assert_eq!(label(cx, window, id).as_deref(), Some(text), "{id}");
}

fn has_none(cx: &mut TestAppContext, window: AnyWindowHandle, ids: &[&'static str]) {
    for id in ids {
        assert!(!is_shown(cx, window, id), "{id}");
    }
}

/// All whose ids begin like this, from top to bottom, with their names.
fn all(cx: &mut TestAppContext, window: AnyWindowHandle, beginning: &str) -> Vec<(String, String)> {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let found = window.elements().into_iter().filter_map(|one| {
            let id = one.path().last()?.to_string();
            let name = one.label().unwrap_or_default().to_owned();
            Some((
                one.bounds().top(),
                id.strip_prefix(beginning)?.to_owned(),
                name,
            ))
        });
        let mut found: Vec<_> = found.collect();
        found.sort_by_key(|(top, ..)| (top.as_f32() * 100.) as i64);
        found.into_iter().map(|(_, id, name)| (id, name)).collect()
    })
    .unwrap()
}

/// The numbers of the lines that are there.
fn lines(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<u32> {
    let lines = all(cx, window, "line-").into_iter();
    lines.map(|(id, _)| id.parse().unwrap()).collect()
}

fn menu(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<&'static str> {
    click(cx, window, "transcript-more");
    let choices = ["transcript-make-again", "transcript-delete"].into_iter();
    choices.filter(|id| is_shown(cx, window, id)).collect()
}

fn choose(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    click(cx, window, "transcript-more");
    click(cx, window, id);
}

/// With whatever the dialog begins with.
fn make(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "transcript-make");
    click(cx, window, "ask-confirm");
    assert!(!is_shown(cx, window, "ask-dialog"));
}

fn make_again(cx: &mut TestAppContext, window: AnyWindowHandle) {
    choose(cx, window, "transcript-make-again");
    click(cx, window, "ask-confirm");
    assert!(!is_shown(cx, window, "ask-dialog"));
}

fn ordered(server: &FakeServer) -> usize {
    server.ordered.borrow().len()
}

// How far it is

#[gpui_kit::test]
fn each_state_says_so_until_the_text_is_there(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_without(cx, &server);
    has(cx, window, "transcript-state", words::NONE);
    has(cx, window, "transcript-when", "12月22日　14:00 ・ 18分0秒");
    // There is nothing to save, to delete or to correct.
    let of_a_text = [
        "save-transcript",
        "transcript-more",
        "about-ai",
        "search-lines",
    ];
    has_none(cx, window, &of_a_text);

    make(cx, window);
    has(cx, window, "transcript-state", words::WAITING);
    has(cx, window, "transcript-goes-on", words::GOES_ON);
    server.is_writing("last", 40);
    look(cx);
    has(cx, window, "transcript-state", "発言録を作っています… 40%");
    has(cx, window, "transcript-goes-on", words::GOES_ON);

    click(cx, window, "transcript-stop");
    has(
        cx,
        window,
        "question-text",
        "ここまでに作った分は消えます。",
    );
    click(cx, window, "stop-cancel");
    assert!(has_focus(cx, window, "transcript-stop"));
    look(cx);
    has(cx, window, "transcript-state", "発言録を作っています… 40%");
    assert_eq!(server.times(Question::StopTranscript), 0);
    press(cx, window, "enter");
    click(cx, window, "stop-confirm");
    has(cx, window, "transcript-state", words::NONE);
    // The button that had the keyboard is gone, and this one is in its place.
    assert!(has_focus(cx, window, "transcript-make"));

    make(cx, window);
    server.has_written("last");
    look(cx);
    assert_eq!(lines(cx, window), (1..=12).collect::<Vec<_>>());
    for id in of_a_text {
        assert!(is_shown(cx, window, id), "{id}");
    }
    has_none(cx, window, &["transcript-state", "summary-text"]);
    has(cx, window, "summary-state", "要約を作っています…");
    server.has_summed_up("last");
    look(cx);
    has(cx, window, "summary-text", &summary().overview);
    has_none(cx, window, &["summary-state"]);
}

#[gpui_kit::test]
fn where_nobody_has_spoken_there_is_nothing_to_read(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, Vec::new());
    let (window, _mac) = open(cx, &server);
    has(cx, window, "transcript-state", words::NOBODY_SPOKE);
    let of_lines = ["about-ai", "search-lines", "lines-title", "save-transcript"];
    has_none(cx, window, &of_lines);
    // A summary of nothing could not be ordered either.
    has_none(cx, window, &["summary-make"]);
    assert_eq!(
        menu(cx, window),
        ["transcript-make-again", "transcript-delete"]
    );
}

#[gpui_kit::test]
fn one_that_failed_says_why_and_offers_what_leads_on(cx: &mut TestAppContext) {
    use TextFailure::*;

    let server = server(Role::Host);
    let (window, _mac) = open_without(cx, &server);
    let reason = |reason, services: Option<&TextServices>, again: Option<&str>| {
        let by_host = server.services_by_host.get();
        words::reason_text(words::Kind::Transcript, reason, services, by_host, again)
    };
    // An hour from now, as the server sees it.
    let again_at = UnixMillis(server.clock.now().0 + 3_600_000);
    let hour = clowdermeet_desktop::ui::dates::date_and_time(again_at);
    make(cx, window);
    for failure in [
        ServiceRefused,
        ServiceLimit,
        ServiceUnavailable,
        Internal,
        DailyLimit,
    ] {
        server.cannot_write("last", failure, Some(again_at));
        look(cx);
        let why = reason(failure, Some(&services()), Some(&hour));
        has(cx, window, "transcript-state", &why);
        assert!(is_shown(cx, window, "transcript-delete"), "{failure:?}");
        click(cx, window, "transcript-retry");
        has(cx, window, "transcript-state", words::WAITING);
        assert!(has_focus(cx, window, "transcript-stop"), "{failure:?}");
    }
    assert_eq!(server.times(Question::RetryTranscript), 5);
    // With a key of the host it is the host who has to look at it.
    server.services_by_host.set(true);
    server.cannot_write("last", ServiceRefused, None);
    look(cx);
    let why = reason(ServiceRefused, Some(&services()), None);
    assert!(why.contains("ホストが「設定」で確認してください。"));
    has(cx, window, "transcript-state", &why);
    server.services_by_host.set(false);
    server.cannot_write("last", FilesMissing, None);
    look(cx);
    let why = reason(FilesMissing, Some(&services()), None);
    has(cx, window, "transcript-state", &why);
    has_none(cx, window, &["transcript-retry", "transcript-make"]);

    // Another service begins anew, after the dialog has named it. Nothing that anybody could read is lost by that.
    server.set_text_services(Some(others()));
    look(cx);
    let why = reason(ServiceChanged, Some(&others()), None);
    has(cx, window, "transcript-state", &why);
    has_none(cx, window, &["transcript-retry"]);
    click(cx, window, "transcript-make");
    let about = label(cx, window, "ask-about").unwrap();
    assert!(about.ends_with("Microsoft Azureへ送ります。"), "{about}");
    has_none(cx, window, &["ask-replaces"]);
    click(cx, window, "ask-confirm");
    has(cx, window, "transcript-state", words::WAITING);
    let last = server.ordered.borrow().last().cloned().unwrap();
    assert!(last.replace);
    assert_eq!(last.shown, others());

    // A server without one can only take away what is there.
    server.cannot_write("last", ServiceLimit, None);
    server.set_text_services(None);
    look(cx);
    has(
        cx,
        window,
        "transcript-state",
        "このミーティングでは、今は発言録を作れません。",
    );
    has_none(cx, window, &["transcript-retry", "transcript-make"]);
    click(cx, window, "transcript-delete");
    let gone = "直した内容も消え、元に戻せません。録画は残ります。";
    has(cx, window, "question-text", gone);
    click(cx, window, "delete-confirm");
    has(cx, window, "title", "録画一覧");
}

#[gpui_kit::test]
fn a_text_that_cannot_be_loaded_comes_by_itself_later_or_at_once(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.fails(Question::Transcript, UNREACHABLE);
    let (window, _mac) = open(cx, &server);
    has(cx, window, "transcript-state", words::FAILED);
    // The list has told how many lines there are.
    assert!(is_shown(cx, window, "save-transcript"));
    click(cx, window, "transcript-reload");
    has(cx, window, "transcript-state", words::FAILED);
    server.answers_again(Question::Transcript);
    click(cx, window, "transcript-reload");
    assert_eq!(lines(cx, window).len(), 12);

    click(cx, window, "back-to-list");
    server.never_answers(Question::Transcript);
    click(cx, window, OPEN);
    has(cx, window, "transcript-state", words::LOADING);
    click(cx, window, "back-to-list");
    server.fails(Question::Transcript, UNREACHABLE);
    click(cx, window, OPEN);
    has(cx, window, "transcript-state", words::FAILED);
    server.answers_again(Question::Transcript);
    look(cx);
    assert_eq!(lines(cx, window).len(), 12);

    // What is there stays there if the next one does not come.
    server.fails(Question::Transcript, UNREACHABLE);
    correct(&server, 1, "別の始まりです。");
    look(cx);
    has(
        cx,
        window,
        "line-1",
        "参加者A　0:03　こんばんは。今日は田んぼのカエルの声について話します。",
    );
    server.answers_again(Question::Transcript);
    look(cx);
    has(cx, window, "line-1", "参加者A　0:03　別の始まりです。");

    // It is loaded only when there is something new.
    let times = server.times(Question::Transcript);
    wait(cx, 60);
    assert_eq!(server.times(Question::Transcript), times);
}

// The dialog

#[gpui_kit::test]
fn the_dialog_refuses_wrong_terms_and_sends_what_it_shows(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_without(cx, &server);
    click(cx, window, "transcript-make");
    has(
        cx,
        window,
        "ask-about",
        "それぞれの参加者の音声から、話した内容を文章にします。話している部分の音声と、参加者の名前、ミーティングの名前、下の欄に書いた名前や用語を、ElevenLabsへ送ります。",
    );
    let sends =
        "発言の文章と、参加者の名前、ミーティングの名前、名前や用語を、Anthropicへ送ります。";
    has(cx, window, "ask-lines", sends);
    has(cx, window, "ask-goes-on", words::GOES_ON);
    // Everybody was told of both, and nothing is lost.
    has_none(
        cx,
        window,
        &["ask-untold", "ask-lines-untold", "ask-replaces"],
    );

    let many: Vec<_> = (0..81).map(|n| format!("用語{n}")).collect();
    for (typed, problem) in [
        (many.join("\n").as_str(), "名前や用語は80個までです。"),
        (&"あ".repeat(51), "1つの言葉は50文字までです。"),
        (
            "one two three four five six",
            "1つの行に書ける単語は5つまでです。長いものは、行を分けてください。",
        ),
        ("<b>", "名前や用語には < > { } [ ] \\ を使えません。"),
    ] {
        type_into(cx, window, "terms", typed);
        click(cx, window, "ask-confirm");
        has(cx, window, "terms-problem", problem);
        assert!(has_focus(cx, window, "terms"), "{problem}");
    }
    // A whole book has no room there.
    let book: Vec<_> = (0..20_000).map(|n| format!("用語{n}")).collect();
    cx.write_to_clipboard(ClipboardItem::new_string(book.join("\n")));
    click(cx, window, "terms");
    press(cx, window, "cmd-a");
    press(cx, window, "cmd-v");
    assert_eq!(value(cx, window, "terms").chars().count(), 8_160);
    has(cx, window, "terms-problem", "名前や用語は80個までです。");
    // It is taken back as soon as it is right.
    type_into(cx, window, "terms", "  カエル \n\n図鑑");
    has_none(cx, window, &["terms-problem"]);
    assert_eq!(ordered(&server), 0);

    assert!(is_on(cx, window, "also-summary"));
    click(cx, window, "also-summary");
    click(cx, window, "ask-confirm");
    has_none(cx, window, &["ask-dialog"]);
    let first = server.ordered.take().pop().expect("one was ordered");
    assert_eq!(first.terms, ["カエル", "図鑑"]);
    assert_eq!((first.summary, first.replace), (false, false));
    assert_eq!(first.shown, services());

    // The next one of this meeting begins with them, and with the tick again.
    server.has_written("last");
    look(cx);
    choose(cx, window, "transcript-make-again");
    assert_eq!(value(cx, window, "terms"), "カエル\n図鑑");
    assert!(is_on(cx, window, "also-summary"));
    has(cx, window, "ask-replaces", words::ask::REPLACES);
    has(cx, window, "ask-confirm", "作り直す");
    // A press beside it loses nothing.
    click_beside(cx, window);
    assert!(is_shown(cx, window, "ask-dialog"));
    click(cx, window, "ask-confirm");
    has(
        cx,
        window,
        "transcript-beside",
        "発言録を作り直す順番を待っています。できるまでは今のものが残ります。",
    );
    let again = server.ordered.take().pop().expect("one was ordered");
    assert_eq!((again.summary, again.replace), (true, true));
}

/// Escape only gives up a word that is not finished, and what somebody has typed before is still there.
#[gpui_kit::test]
fn giving_a_word_up_closes_no_field_and_no_dialog(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let fields = Fields::<TextareaMode>::watch(cx);
    let (window, _mac) = open(cx, &server);
    click(cx, window, "pen-6");
    let before = value(cx, window, "correction");
    let correction = fields.in_use(cx, window);
    compose(cx, window, &correction, "かえる");
    press(cx, window, "escape");
    assert_eq!(value(cx, window, "correction"), before);
    press(cx, window, "escape");
    has_none(cx, window, &["correction"]);

    choose(cx, window, "transcript-make-again");
    type_into(cx, window, "terms", "図鑑\n");
    let terms = fields.in_use(cx, window);
    compose(cx, window, &terms, "かえる");
    press(cx, window, "escape");
    assert_eq!(value(cx, window, "terms"), "図鑑\n");
    assert!(has_focus(cx, window, "terms"));
    press(cx, window, "escape");
    has_none(cx, window, &["ask-dialog"]);
    assert_eq!(ordered(&server), 0);
}

/// Whoever is recorded has to know before where their voice and their words go.
#[gpui_kit::test]
fn whoever_was_not_told_is_asked_for_first(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_without(cx, &server);
    let reopen = |cx: &mut TestAppContext| {
        look(cx);
        click(cx, window, "transcript-make");
    };
    change(&server, |texts| {
        (texts.told_speech, texts.told_summary) = (false, false)
    });
    reopen(cx);
    has(cx, window, "ask-untold", words::ask::NOT_TOLD);
    // It says as much already.
    has_none(cx, window, &["ask-lines-untold"]);
    click(cx, window, "ask-cancel");

    // They knew where the audio goes, but not where the lines go.
    change(&server, |texts| texts.told_speech = true);
    reopen(cx);
    has_none(cx, window, &["ask-untold"]);
    has(cx, window, "ask-lines-untold", words::summary::NOT_TOLD);
    click(cx, window, "also-summary");
    has_none(cx, window, &["ask-lines-untold"]);
    click(cx, window, "ask-cancel");

    // What stays on this server needs no word, and no name either.
    let inside = TextServices {
        speech: TextService {
            name: "whisper".into(),
            outside: false,
        },
        summary: None,
    };
    change(&server, |texts| texts.told_speech = false);
    server.set_text_services(Some(inside));
    reopen(cx);
    has(
        cx,
        window,
        "ask-about",
        "それぞれの参加者の音声から、話した内容を文章にします。このサーバーの中で文章にします。",
    );
    has_none(cx, window, &["ask-untold", "ask-lines", "also-summary"]);
    click(cx, window, "ask-confirm");
    assert!(!server.ordered.borrow().last().unwrap().summary);
}

/// Its buttons are below everything that it says, also where that takes more than the window has.
#[gpui_kit::test]
fn in_a_low_window_nobody_comes_to_the_button_before_what_is_sent(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_without(cx, &server);
    cx.simulate_window_resize(window, size(px(640.), px(480.)));
    click(cx, window, "transcript-make");
    assert!(is_visible(cx, window, "ask-about") && !is_visible(cx, window, "ask-confirm"));
    cx.update_window(window, |_, window, cx| {
        let down = ScrollDelta::Pixels(point(px(0.), px(-2_000.)));
        window.scroll("ask-about", down, cx);
    })
    .unwrap();
    assert!(is_visible(cx, window, "ask-confirm") && is_visible(cx, window, "ask-lines"));
}

/// The most important rule of the dialog. The server holds on to it too, and says only that something is different.
#[gpui_kit::test]
fn nothing_goes_to_a_service_that_nobody_has_read_of(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open_without(cx, &server);
    click(cx, window, "transcript-make");
    type_into(cx, window, "terms", "カエル");
    server.set_text_services(Some(others()));
    // The page knows of it by now. The dialog does not change below the hand of whoever reads it.
    look(cx);
    let sends = |to: &str| format!("{}{}", words::ask::ABOUT, words::ask::sends(to));
    has(cx, window, "ask-about", &sends("ElevenLabs"));
    click(cx, window, "ask-confirm");
    has(cx, window, "dialog-problem", words::ask::OTHER_SERVICES);
    // It was asked with the ones that were read, so the server could refuse it.
    assert_eq!(server.ordered.take().pop().unwrap().shown, services());
    assert_eq!(server.texts_of("last").transcript, TranscriptState::None);
    has(cx, window, "ask-about", &sends("Microsoft Azure"));
    has(cx, window, "ask-lines", &words::summary::sends("Google"));
    assert_eq!(value(cx, window, "terms"), "カエル");
    click(cx, window, "ask-confirm");
    has_none(cx, window, &["ask-dialog"]);
    let sent = server.ordered.take().pop().unwrap();
    assert_eq!(sent.shown, others());
    assert_eq!(sent.terms, ["カエル"]);

    // The same where no dialog stands before it.
    server.has_ordered("last", true, WORKING);
    server.set_text_services(Some(services()));
    server.cannot_write("last", TextFailure::ServiceUnavailable, None);
    look(cx);
    let changed = TextServices {
        summary: others().summary,
        ..services()
    };
    server.set_text_services(Some(changed));
    click(cx, window, "transcript-retry");
    has(cx, window, "transcript-problem", words::ask::OTHER_SERVICES);
    assert_eq!(server.shown.take(), [services()]);
    let state = server.texts_of("last").transcript;
    assert!(matches!(state, TranscriptState::Failed { .. }), "{state:?}");
}

#[gpui_kit::test]
fn the_dialog_says_why_nothing_was_begun(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    server.terms.replace(vec!["カエル".into()]);
    let (window, _mac) = open_without(cx, &server);
    server.fails(Question::Transcript, UNREACHABLE);
    click(cx, window, "transcript-make");
    has(cx, window, "dialog-problem", &UNREACHABLE.to_string());
    // An empty field would take from the meeting what it has kept.
    click(cx, window, "terms");
    type_text(cx, window, "図鑑");
    assert_eq!(value(cx, window, "terms"), "");
    click(cx, window, "ask-confirm");
    assert_eq!(ordered(&server), 0);
    server.answers_again(Question::Transcript);
    click(cx, window, "ask-confirm");
    assert_eq!(value(cx, window, "terms"), "カエル");
    has_none(cx, window, &["dialog-problem"]);
    assert_eq!(ordered(&server), 0);

    server.fails(
        Question::MakeTranscript,
        Failure::TooOften { wait_seconds: 1800 },
    );
    click(cx, window, "ask-confirm");
    let too_often = words::refused(&Failure::TooOften { wait_seconds: 1800 });
    has(cx, window, "dialog-problem", &too_often);
    server.answers_again(Question::MakeTranscript);

    // Somebody else was quicker.
    server.has_ordered("last", true, MakingState::Waiting);
    server.ordered.take();
    click(cx, window, "ask-confirm");
    has(cx, window, "dialog-problem", words::ask::TOO_LATE);
    assert_eq!(ordered(&server), 1);
    click(cx, window, "ask-confirm");
    assert_eq!(ordered(&server), 1);
    click(cx, window, "ask-cancel");
    has(cx, window, "transcript-state", words::WAITING);
}

// The lines

#[gpui_kit::test]
fn a_line_is_corrected_given_up_and_emptied(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, talk());
    let (window, _mac) = open(cx, &server);
    let second = "初めて出演するので、少し緊張しています。";
    click(cx, window, "pen-3");
    assert!(has_focus(cx, window, "correction"));
    assert_eq!(value(cx, window, "correction"), second);
    has(cx, window, "correction-hint", words::lines::EMPTY_HINT);
    has_none(cx, window, &["pen-3"]);
    // Nothing was changed, so there is nothing to save.
    press(cx, window, "enter");
    has_none(cx, window, &["correction"]);
    assert!(has_focus(cx, window, "pen-3"));

    press(cx, window, "enter");
    type_into(cx, window, "correction", "別の話です。");
    // Another pen does not take away what somebody has typed.
    click(cx, window, "pen-2");
    assert_eq!(value(cx, window, "correction"), "別の話です。");
    assert!(has_focus(cx, window, "correction"));
    click(cx, window, "correction-cancel");
    assert!(has_focus(cx, window, "pen-3"));
    press(cx, window, "enter");
    type_into(cx, window, "correction", "別の話です。");
    press(cx, window, "escape");
    has(cx, window, "line-3", &format!("0:09　{second}"));
    assert_eq!(server.times(Question::CorrectLines), 0);

    // While nothing is typed another pen opens its own.
    click(cx, window, "pen-3");
    click(cx, window, "pen-4");
    assert!(is_shown(cx, window, "pen-3") && !is_shown(cx, window, "pen-4"));
    press(cx, window, "escape");

    click(cx, window, "pen-3");
    type_into(cx, window, "correction", "  カエルの話をします。 ");
    click(cx, window, "correction-save");
    has(cx, window, "line-3", "0:09　カエルの話をします。　修正済み");
    assert!(has_focus(cx, window, "pen-3"));
    let corrected = |cx: &mut TestAppContext| {
        let lines = all(cx, window, "line-").into_iter();
        lines.filter(|(_, line)| line.ends_with("修正済み")).count()
    };
    assert_eq!(corrected(cx), 1);
    let sent = server.corrected.take().pop().unwrap().lines;
    assert_eq!((sent.len(), sent[0].was.as_str()), (1, second));

    // Without a text it goes, and the keyboard to the next one.
    click(cx, window, "pen-2");
    empty(cx, window, "correction");
    press(cx, window, "enter");
    assert_eq!(lines(cx, window), [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert!(has_focus(cx, window, "pen-3"));
    look(cx);
    assert_eq!(lines(cx, window).len(), 11);

    // It may not work. Then nothing of it is lost.
    server.fails(Question::CorrectLines, UNREACHABLE);
    click(cx, window, "pen-3");
    type_into(cx, window, "correction", "もう一度直します。");
    press(cx, window, "enter");
    has(cx, window, "correction-problem", &UNREACHABLE.to_string());
    assert_eq!(value(cx, window, "correction"), "もう一度直します。");
    assert!(has_focus(cx, window, "correction"));
    server.answers_again(Question::CorrectLines);
    press(cx, window, "enter");
    has_none(cx, window, &["correction"]);
    // The name stands there now that the line before it is gone.
    has(
        cx,
        window,
        "line-3",
        "参加者B　0:09　もう一度直します。　修正済み",
    );
}

#[gpui_kit::test]
fn whoever_is_late_with_a_line_reads_what_stands_there_now(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, talk());
    let (window, _mac) = open(cx, &server);
    let late = |cx: &mut TestAppContext, text: &str| {
        let text = format!("ほかの人が先にこの発言を直しました。今の内容：「{text}」");
        has(cx, window, "correction-problem", &text);
    };
    click(cx, window, "pen-3");
    type_into(cx, window, "correction", "わたしの文です。");
    correct(&server, 3, "ほかの人の文です。");
    click(cx, window, "correction-save");
    late(cx, "ほかの人の文です。");
    assert_eq!(value(cx, window, "correction"), "わたしの文です。");
    has_none(cx, window, &["toast"]);

    // Once more, and this time the list is the first to know. Nothing moves below the hand of whoever types.
    click(cx, window, "correction");
    press(cx, window, "home");
    correct(&server, 3, "三つ目の文です。");
    look(cx);
    late(cx, "三つ目の文です。");
    type_text(cx, window, "やはり");
    assert_eq!(value(cx, window, "correction"), "やはりわたしの文です。");
    press(cx, window, "enter");
    has_none(cx, window, &["correction"]);
    has(
        cx,
        window,
        "line-3",
        "0:09　やはりわたしの文です。　修正済み",
    );

    // One that somebody has emptied takes the field with it. The keyboard is still in the text.
    click(cx, window, "pen-3");
    change(&server, |texts| {
        let written = texts.written.as_mut().unwrap();
        written.lines.retain(|line| line.id != LineId(3));
    });
    look(cx);
    has_none(cx, window, &["correction"]);
    assert_eq!(lines(cx, window).len(), 11);
    press(cx, window, "tab");
    assert!(!walk(cx, window, &["tab"])[0].is_empty());
}

/// What was on its way before a line was saved has the old one in it.
#[gpui_kit::test]
fn an_older_answer_does_not_bring_back_what_was_corrected(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, talk());
    let (window, _mac) = open(cx, &server);
    server.holds_back(Question::Transcript);
    correct(&server, 1, "別の始まりです。");
    look(cx);
    // No list comes that would have the text loaded once more.
    server.fails(Question::Recordings, UNREACHABLE);
    click(cx, window, "pen-3");
    type_into(cx, window, "correction", "直しました。");
    press(cx, window, "enter");
    has(cx, window, "line-3", "0:09　直しました。　修正済み");
    server.lets_go();
    has(cx, window, "line-3", "0:09　直しました。　修正済み");
    server.answers_again(Question::Recordings);
    look(cx);
    has(cx, window, "line-1", "参加者A　0:03　別の始まりです。");
    has(cx, window, "line-3", "0:09　直しました。　修正済み");
}

/// Of six, four have ノート in them, one of them in letters of half the width. The fifth is as long as one may be.
fn about_notes() -> Vec<TranscriptLine> {
    vec![
        line(1, "a", 1_000, "配色ノートを持ってきました。"),
        line(2, "b", 5_000, "ﾉｰﾄは、ここにあります。"),
        line(3, "b", 8_000, "色は三つです。"),
        line(4, "a", 12_000, "では、ノートの最初から見ましょう。"),
        line(5, "b", 20_000, &format!("ノート{}", "あ".repeat(497))),
        line(6, "a", 25_000, "ここまでにします。"),
    ]
}

#[gpui_kit::test]
fn a_word_is_looked_for_and_seen_among_the_other_lines(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, about_notes());
    let (window, _mac) = open(cx, &server);
    type_into(cx, window, "search-lines", "色 は");
    has(cx, window, "lines-found", "1件");
    assert_eq!(lines(cx, window), [3]);
    type_into(cx, window, "search-lines", "そら");
    has(cx, window, "lines-found", words::lines::NOTHING_FOUND);
    assert_eq!(lines(cx, window), [0; 0]);
    has_none(cx, window, &["replace-open"]);

    type_into(cx, window, "search-lines", "ノート");
    has(cx, window, "lines-found", "4件");
    assert_eq!(lines(cx, window), [1, 2, 4, 5]);
    // Each of them has its name, whoever has spoken before.
    for (_, line) in all(cx, window, "line-") {
        assert!(line.starts_with("参加者"), "{line}");
    }
    // A line that is open stays there, whatever is looked for.
    click(cx, window, "pen-4");
    type_into(cx, window, "search-lines", "ここまで");
    assert_eq!(lines(cx, window), [4, 6]);
    has(cx, window, "lines-found", "1件");
    press(cx, window, "escape");
    has_none(cx, window, &["correction"]);
    assert_eq!(lines(cx, window), [6]);
    assert!(has_focus(cx, window, "search-lines"));

    type_into(cx, window, "search-lines", "ノート");
    click(cx, window, "around-4");
    assert_eq!(value(cx, window, "search-lines"), "");
    assert_eq!(lines(cx, window), [1, 2, 3, 4, 5, 6]);
    assert!(has_focus(cx, window, "line-4"));
    has_none(cx, window, &["around-4"]);
}

/// As in the browser, where each kana is a letter that was typed.
#[gpui_kit::test]
fn a_word_is_found_before_it_is_finished(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, about_notes());
    let fields = Fields::<InputMode>::watch(cx);
    let (window, _mac) = open(cx, &server);
    click(cx, window, "search-lines");
    let search = fields.in_use(cx, window);
    compose(cx, window, &search, "ここ");
    has(cx, window, "lines-found", "2件");
    assert_eq!(lines(cx, window), [2, 6]);
    compose(cx, window, &search, "ここま");
    has(cx, window, "lines-found", "1件");
    // Escape gives the word up, and nothing of it is left to be looked for.
    press(cx, window, "escape");
    assert_eq!(value(cx, window, "search-lines"), "");
    assert_eq!(lines(cx, window), [1, 2, 3, 4, 5, 6]);
    has(cx, window, "lines-found", "");

    type_text(cx, window, "ノート");
    compose(cx, window, &search, "は");
    has(cx, window, "lines-found", "1件");
    with_ime(cx, window, &search, |ime, cx| ime.commit_text("は", cx));
    has(cx, window, "lines-found", "1件");
    click(cx, window, "replace-open");
    click(cx, window, "search-lines");
    press(cx, window, "end");
    compose(cx, window, &search, "も");
    has(cx, window, "lines-found", words::lines::NOTHING_FOUND);
    press(cx, window, "escape");
    has(cx, window, "lines-found", "1件");
    // Only now it is what closes something here.
    assert!(is_shown(cx, window, "replace"));
    press(cx, window, "escape");
    has_none(cx, window, &["replace"]);
    assert_eq!(value(cx, window, "search-lines"), "ノートは");
}

#[gpui_kit::test]
fn a_word_is_replaced_wherever_it_was_found(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, about_notes());
    let (window, _mac) = open(cx, &server);
    type_into(cx, window, "search-lines", "ノート");
    click(cx, window, "replace-open");
    assert!(has_focus(cx, window, "replace-word"));
    has(cx, window, "replace-confirm", "4件を直す");
    // There is no word yet.
    click(cx, window, "replace-confirm");
    press(cx, window, "enter");
    assert_eq!(server.times(Question::CorrectLines), 0);
    click(cx, window, "replace-cancel");
    has_none(cx, window, &["replace"]);
    assert!(has_focus(cx, window, "search-lines"));

    // It may not work.
    click(cx, window, "replace-open");
    type_text(cx, window, "スケッチブック");
    server.fails(Question::CorrectLines, UNREACHABLE);
    press(cx, window, "enter");
    has(cx, window, "replace-problem", &UNREACHABLE.to_string());
    assert_eq!(value(cx, window, "replace-word"), "スケッチブック");
    server.answers_again(Question::CorrectLines);
    server.corrected.take();

    // Somebody else is quicker with one of them, and another one would get too long.
    correct(&server, 4, "ノートを見ましょう。");
    click(cx, window, "replace-confirm");
    has(
        cx,
        window,
        "toast",
        "2件の発言を直しました。2件は直せませんでした。",
    );
    has_none(cx, window, &["replace"]);
    assert!(has_focus(cx, window, "search-lines"));
    let sent = server.corrected.take().pop().unwrap().lines;
    let sent: Vec<_> = sent.iter().map(|line| line.id.0).collect();
    assert_eq!(sent, [1, 2, 4]);
    // What is left is still found.
    has(cx, window, "lines-found", "2件");
    assert_eq!(lines(cx, window), [4, 5]);
    has(cx, window, "line-4", "参加者A　0:12　ノートを見ましょう。");
    empty(cx, window, "search-lines");
    has(
        cx,
        window,
        "line-1",
        "参加者A　0:01　配色スケッチブックを持ってきました。　修正済み",
    );
    has(
        cx,
        window,
        "line-2",
        "参加者B　0:05　スケッチブックは、ここにあります。　修正済み",
    );
}

/// Return only ends such a word, and Escape only gives it up.
#[gpui_kit::test]
fn a_word_that_is_not_finished_replaces_nothing(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, about_notes());
    let fields = Fields::<InputMode>::watch(cx);
    let (window, _mac) = open(cx, &server);
    type_into(cx, window, "search-lines", "ノート");
    click(cx, window, "replace-open");
    let word = fields.in_use(cx, window);
    compose(cx, window, &word, "ずかん");
    // Normally the input method keeps these keys to itself. These are ones that it hands back.
    press(cx, window, "enter");
    assert_eq!(server.times(Question::CorrectLines), 0);
    assert_eq!(value(cx, window, "replace-word"), "ずかん");
    press(cx, window, "escape");
    assert_eq!(value(cx, window, "replace-word"), "");
    assert!(has_focus(cx, window, "replace-word"));

    compose(cx, window, &word, "ずかん");
    with_ime(cx, window, &word, |ime, cx| ime.commit_text("図鑑", cx));
    press(cx, window, "enter");
    assert_eq!(server.times(Question::CorrectLines), 1);
    empty(cx, window, "search-lines");
    has(
        cx,
        window,
        "line-2",
        "参加者B　0:05　図鑑は、ここにあります。　修正済み",
    );
}

/// The server takes 200 at a time. Whoever leaves meanwhile has replaced all of them.
#[gpui_kit::test]
fn a_word_is_replaced_in_more_lines_than_go_at_once(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let many = (1..=450).map(|id| line(id, "a", u64::from(id) * 1000, "ノートです。"));
    has_lines(&server, many.collect());
    let (window, _mac) = open(cx, &server);
    type_into(cx, window, "search-lines", "ノート");
    click(cx, window, "replace-open");
    type_text(cx, window, "図鑑");
    server.holds_back(Question::CorrectLines);
    click(cx, window, "replace-confirm");
    // It is on its way.
    click(cx, window, "replace-confirm");
    assert_eq!(server.times(Question::CorrectLines), 1);
    click(cx, window, "back-to-list");
    server.lets_go();
    has(cx, window, "toast", "450件の発言を直しました。");
    let parts = server.corrected.take();
    let parts: Vec<_> = parts.iter().map(|part| part.lines.len()).collect();
    assert_eq!(parts, [200, 200, 50]);
}

/// From the inside to the outside, and the panel of the call goes last.
#[gpui_kit::test]
fn escape_does_one_thing_after_the_other(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let window = open_panel(cx, &server);
    let search = "search-lines";
    // 2 is a layout of the call outside a field.
    type_into(cx, window, search, "2");
    assert_eq!(value(cx, window, search), "2");
    assert!(is_on(cx, window, "grid"));

    type_into(cx, window, search, "カエル");
    click(cx, window, "replace-open");
    click(cx, window, "transcript-more");
    press(cx, window, "escape");
    has_none(cx, window, &["transcript-delete"]);
    assert!(is_shown(cx, window, "replace"));
    click(cx, window, "summary-delete");
    press(cx, window, "escape");
    has_none(cx, window, &["delete-question"]);
    assert!(is_shown(cx, window, "replace"));
    click(cx, window, "replace-word");
    press(cx, window, "escape");
    has_none(cx, window, &["replace"]);
    assert_eq!(value(cx, window, search), "カエル");
    assert!(has_focus(cx, window, search));

    click(cx, window, "pen-6");
    // Also when the keyboard is on something else.
    press(cx, window, "tab");
    assert!(has_focus(cx, window, "correction-save"));
    press(cx, window, "escape");
    has_none(cx, window, &["correction"]);
    assert_eq!(value(cx, window, search), "カエル");
    assert!(has_focus(cx, window, "pen-6"));
    press(cx, window, "escape");
    assert_eq!(value(cx, window, search), "");
    assert!(is_shown(cx, window, "panel"));
    press(cx, window, "escape");
    has_none(cx, window, &["panel"]);
}

/// Whatever somebody else does above it, and also if a notice comes there.
#[gpui_kit::test]
fn what_somebody_reads_stays_where_it_is(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let text = "長い話もあります。".repeat(20);
    change(&server, |texts| {
        let many = (1..=100).map(|id| line(id, "a", u64::from(id) * 5000, &text));
        texts.written.as_mut().unwrap().lines = many.collect();
    });
    let (window, _mac) = open(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    cx.update_window(window, |_, window, cx| {
        let far = ScrollDelta::Pixels(point(px(0.), px(-2_500.)));
        window.scroll("records-page", far, cx);
    })
    .unwrap();
    let shown = lines(cx, window);
    let read: &'static str = format!("line-{}", shown[shown.len() / 2]).leak();
    let place = |cx: &mut TestAppContext| {
        assert!(is_visible(cx, window, read));
        cx.update_window(window, |_, window, _| {
            f32::from(window.find(read).bounds().top())
        })
        .unwrap()
    };
    let before = place(cx);
    has_none(cx, window, &["summary-old"]);
    let stays = |cx: &mut TestAppContext, what: &str| {
        look(cx);
        let now = place(cx);
        assert!((now - before).abs() < 1., "{what}: {before} {now}");
    };
    // The summary is older than the lines now, which it says above them.
    correct(&server, 1, "はい。");
    change(&server, |texts| {
        texts.summary.as_mut().unwrap().outdated = true
    });
    stays(cx, "a line is shorter");
    change(&server, |texts| {
        texts.written.as_mut().unwrap().lines.remove(1);
    });
    stays(cx, "a line is gone");
    change(&server, |texts| texts.summary = None);
    stays(cx, "the summary is gone");
}

/// Only those that are in sight are there, and a few beside them.
#[gpui_kit::test]
fn one_of_thousands_of_lines_is_brought_into_view(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let long = "長い話もあります。";
    let many = (1..=3000_u32).map(|id| {
        let letter = if id % 5 < 3 { "a" } else { "b" };
        let text = format!("{id}番目の発言です。{}", long.repeat(id as usize % 14));
        line(id, letter, u64::from(id) * 200, &text)
    });
    has_lines(&server, many.collect());
    let (window, _mac) = open(cx, &server);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    assert!(lines(cx, window).len() < 60);
    type_into(cx, window, "search-lines", "1712番目");
    assert_eq!(lines(cx, window), [1712]);
    click(cx, window, "around-1712");
    let middle = |cx: &mut TestAppContext| {
        assert!(is_visible(cx, window, "line-1712"));
        cx.update_window(window, |_, window, _| {
            f32::from(window.find("line-1712").bounds().center().y)
        })
        .unwrap()
    };
    assert!((225. ..675.).contains(&middle(cx)), "{}", middle(cx));
    assert!(has_focus(cx, window, "line-1712"));
    let shown = lines(cx, window);
    assert!(shown.len() < 60 && shown.contains(&1711) && shown.contains(&1713));
    // It stays there, also when something new comes.
    let before = middle(cx);
    correct(&server, 3, "短くなりました。");
    look(cx);
    assert!((middle(cx) - before).abs() < 2., "{before} {}", middle(cx));

    // Tab leads through the lines, and each comes into view.
    for _ in 0..40 {
        press(cx, window, "tab");
    }
    let focused = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let elements = window.elements().into_iter();
        let mut focused = elements.filter(|one| one.focused() == Some(true));
        focused.any(|one| one.visible())
    });
    assert!(focused.unwrap());
}

// Playing

fn plays(mac: &Mac) -> Rc<FakePlayer> {
    mac.players.present().expect("something plays")
}

/// Which line is marked as the one that is heard, while it runs.
fn heard(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
    let heard = all(cx, window, "heard-").into_iter();
    heard.map(|(line, _)| line).collect()
}

#[gpui_kit::test]
fn a_press_on_a_time_plays_the_mix_from_there(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open(cx, &server);
    has_none(cx, window, &["transcript-player"]);
    has(cx, window, "play-10", "12分40秒から再生");
    click(cx, window, "play-10");
    let player = plays(&mac);
    assert_eq!(player.of.name, "last-mixed.wav");
    // A little earlier, or the first word would be cut.
    assert_eq!(player.playback.borrow().at, 759.5);
    has(cx, window, "transcript-player", "全員の音声（ミックス）");
    assert_eq!(heard(cx, window), ["10"]);
    // It goes on with what is heard, and stays there in the silence after it.
    player.play_until(767.);
    assert_eq!(heard(cx, window), ["10"]);
    player.play_until(768.);
    assert_eq!(heard(cx, window), ["11"]);
    player.play_until(900.);
    assert_eq!(heard(cx, window), ["11"]);
    click(cx, window, "player-toggle");
    assert_eq!(player.playback.borrow().state, PlayState::Paused);
    assert_eq!(heard(cx, window), [""; 0]);

    // From the summary too, and with the same player. One that stands still goes on.
    has(cx, window, "play-topic-1", "1分35秒から再生");
    click(cx, window, "play-topic-1");
    assert_eq!(player.playback.borrow().at, 94.5);
    assert_eq!(player.playback.borrow().state, PlayState::Playing);
    assert_eq!(heard(cx, window), ["6"]);
    assert_eq!(mac.players.opened.borrow().len(), 1);
    // The first line begins after three seconds.
    player.play_until(1.);
    assert_eq!(heard(cx, window), [""; 0]);

    // It breaks off, and can be begun anew.
    player.set_state(PlayState::Failed);
    has_none(cx, window, &["transcript-player"]);
    let not_played = "ファイルを開けませんでした。もう一度再生してください。";
    has(cx, window, "not-played", not_played);
    click(cx, window, "play-1");
    has_none(cx, window, &["not-played"]);
    assert_eq!(plays(&mac).playback.borrow().at, 2.5);

    // Nothing plays on for whoever has left.
    let player = plays(&mac);
    click(cx, window, "back-to-list");
    assert!(!player.is_there());
}

/// It is above the lines, however far down somebody reads, and covers nothing that has the keyboard.
#[gpui_kit::test]
fn the_player_stays_in_sight(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let many = (1..=200).map(|id| line(id, "a", u64::from(id) * 5000, "はい、そうですね。"));
    has_lines(&server, many.collect());
    let (window, mac) = open(cx, &server);
    cx.simulate_window_resize(window, size(px(800.), px(600.)));
    click(cx, window, "play-1");
    let player = plays(&mac);
    // With the pointer over it, where the wheel moves the lines all the same.
    let scroll = |cx: &mut TestAppContext, by: f32| {
        cx.update_window(window, |_, window, cx| {
            let by = ScrollDelta::Pixels(point(px(0.), px(by)));
            window.scroll("transcript-player", by, cx);
        })
        .unwrap();
    };
    let bounds = |cx: &mut TestAppContext, id: &'static str| {
        assert!(is_visible(cx, window, id), "{id}");
        cx.update_window(window, |_, window, _| window.find(id).bounds())
            .unwrap()
    };
    // The line did not go out of sight because the player has come.
    assert!(is_visible(cx, window, "line-1"));
    scroll(cx, -3_000.);
    let at_top = bounds(cx, "transcript-player");
    assert!(at_top.top() < px(4.), "{at_top:?}");
    assert!(!is_visible(cx, window, "title"));
    // Back over the lines, each of them comes out from below it.
    let line = lines(cx, window);
    let far = line[line.len() / 2];
    let id = |line: u32| -> &'static str { format!("pen-{line}").leak() };
    click(cx, window, id(far));
    press(cx, window, "escape");
    for line in (far - 12..far).rev() {
        press(cx, window, "shift-tab");
        press(cx, window, "shift-tab");
        let bounds = bounds(cx, id(line));
        assert!(
            bounds.top() >= at_top.bottom(),
            "{line}: {bounds:?} {at_top:?}"
        );
    }
    // A press on what is covered does not go through.
    let covered = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find("player-toggle").visible()
    });
    assert!(covered.unwrap());
    click(cx, window, "player-toggle");
    assert_eq!(player.playback.borrow().state, PlayState::Paused);
    scroll(cx, 10_000.);
    assert!(is_visible(cx, window, "title"));
    assert!(bounds(cx, "transcript-player").top() > bounds(cx, "title").bottom());
}

#[gpui_kit::test]
fn without_the_mix_the_times_are_plain_text(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let without = |server: &FakeServer| {
        let mut recordings = server.recordings.borrow_mut();
        let files = &mut recordings[0].files;
        files.retain(|file| file.kind != RecordingFileKind::MixedAudio);
    };
    let (window, mac) = open(cx, &server);
    click(cx, window, "play-1");
    let player = plays(&mac);
    // It was lost while it played.
    without(&server);
    look(cx);
    assert!(!player.is_there());
    has_none(cx, window, &["transcript-player", "not-played"]);
    assert_eq!(all(cx, window, "play-"), []);
    assert_eq!(lines(cx, window).len(), 12);
    has(
        cx,
        window,
        "line-4",
        "参加者A　0:14　普段はどんな仕事をしていますか？",
    );
}

// Another one beside it

#[gpui_kit::test]
fn a_new_one_is_made_beside_the_old_one(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open(cx, &server);
    click(cx, window, "pen-3");
    type_into(cx, window, "correction", "直しかけの文です。");
    make_again(cx, window);
    let keeps = "できるまでは今のものが残ります。";
    let waiting = format!("発言録を作り直す順番を待っています。{keeps}");
    has(cx, window, "transcript-beside", &waiting);
    // All of this would be gone a minute later. What somebody has typed stays as long as its line does.
    assert_eq!(all(cx, window, "pen-"), []);
    has_none(cx, window, &["summary-again"]);
    assert_eq!(value(cx, window, "correction"), "直しかけの文です。");
    click(cx, window, "correction-save");
    let conflict = Failure::Refused(ErrorCode::Conflict).to_string();
    has(cx, window, "correction-problem", &conflict);
    type_into(cx, window, "search-lines", "カエル");
    has(cx, window, "lines-found", "2件");
    has_none(cx, window, &["replace-open"]);
    empty(cx, window, "search-lines");
    assert_eq!(menu(cx, window), ["transcript-delete"]);
    press(cx, window, "escape");

    server.is_writing("last", 40);
    look(cx);
    let working = format!("発言録を作り直しています… 40%{keeps}");
    has(cx, window, "transcript-beside", &working);
    server.cannot_write("last", TextFailure::ServiceLimit, None);
    look(cx);
    has(
        cx,
        window,
        "transcript-beside",
        "発言録を作り直せませんでした。ElevenLabsの残高か利用枠が足りません。サーバーの管理者に連絡してください。",
    );
    assert_eq!(all(cx, window, "pen-").len(), 11);
    click(cx, window, "transcript-retry");
    has(cx, window, "transcript-beside", &waiting);
    click(cx, window, "transcript-stop");
    has(
        cx,
        window,
        "question-text",
        "ここまでに作った分は消えます。今の発言録はそのまま残ります。",
    );
    click(cx, window, "stop-confirm");
    has_none(cx, window, &["transcript-beside", "stop-question"]);
    assert_eq!(lines(cx, window).len(), 12);

    make_again(cx, window);
    server.cannot_write("last", TextFailure::Internal, None);
    look(cx);
    has(cx, window, "transcript-keep", "今のものを残す");
    click(cx, window, "transcript-keep");
    has_none(cx, window, &["transcript-beside", "stop-question"]);

    // The new one takes its place while somebody reads. A line of the same number is another one there.
    make_again(cx, window);
    server.has_written("last");
    change(&server, |texts| {
        texts.written.as_mut().unwrap().lines = vec![
            line(1, "b", 3_000, "新しいカエルの話です。"),
            line(2, "a", 9_000, "そうですね。"),
            line(3, "a", 15_000, "では、始めます。"),
        ];
    });
    type_into(cx, window, "search-lines", "カエル");
    assert!(is_shown(cx, window, "correction"));
    look(cx);
    assert_eq!(lines(cx, window), [1]);
    assert!(has_focus(cx, window, "search-lines"));
    has_none(cx, window, &["correction"]);
    // The summary was of the old one, and the next is on its way.
    has(cx, window, "summary-state", words::summary::WORKING);
    has_none(cx, window, &["summary-text"]);
}

#[gpui_kit::test]
fn what_is_missing_is_said_tried_again_and_stopped_at_once(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, talk());
    change(&server, |texts| {
        texts.written.as_mut().unwrap().holes = vec![hole("a", 30, 41), hole("b", 50, 58)];
    });
    let (window, _mac) = open(cx, &server);
    let holes = "次の部分は文章にできませんでした：参加者A 0:30〜0:41、参加者B 0:50〜0:58";
    has(cx, window, "transcript-holes", holes);
    click(cx, window, "transcript-retry");
    has(cx, window, "transcript-beside", words::parts::WAITING);
    // Everything that is there stays, so correcting goes on.
    assert_eq!(all(cx, window, "pen-").len(), 12);
    has_none(cx, window, &["transcript-retry"]);
    has(cx, window, "transcript-holes", holes);
    server.is_writing("last", 70);
    look(cx);
    has(
        cx,
        window,
        "transcript-beside",
        "抜けている部分を作っています… 70%",
    );
    click(cx, window, "transcript-stop");
    has_none(cx, window, &["transcript-beside", "stop-question"]);

    click(cx, window, "transcript-retry");
    server.cannot_write("last", TextFailure::ServiceUnavailable, None);
    look(cx);
    has(
        cx,
        window,
        "transcript-beside",
        "抜けている部分を作れませんでした。ElevenLabsを利用できませんでした。しばらく待ってから、もう一度お試しください。",
    );
    // Only the one that is about it.
    assert_eq!(all(cx, window, "transcript-retry").len(), 1);
    has(cx, window, "transcript-keep", "閉じる");
    click(cx, window, "transcript-keep");
    has_none(cx, window, &["transcript-beside"]);
    click(cx, window, "transcript-retry");
    server.has_written("last");
    look(cx);
    has_none(cx, window, &["transcript-holes", "transcript-beside"]);

    // Another service cannot go on with it. A whole new one is the way then.
    has_lines(&server, Vec::new());
    change(&server, |texts| {
        texts.written.as_mut().unwrap().holes = vec![hole("a", 30, 41)];
    });
    server.set_text_services(Some(others()));
    look(cx);
    let hole = "次の部分は文章にできませんでした：参加者A 0:30〜0:41";
    has(cx, window, "transcript-holes", hole);
    has_none(cx, window, &["transcript-state", "transcript-retry"]);
    assert_eq!(server.times(Question::RetryTranscript), 3);
}

/// A button does its thing once, until the list knows what came of it.
#[gpui_kit::test]
fn nothing_is_ordered_twice(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    change(&server, |texts| texts.summary = None);
    let (window, _mac) = open(cx, &server);
    server.holds_back(Question::MakeSummary);
    click(cx, window, "summary-make");
    click(cx, window, "summary-make");
    assert_eq!(server.times(Question::MakeSummary), 1);
    // It has begun, and the list has not said so yet.
    server.lets_go();
    server.holds_back(Question::Recordings);
    has(cx, window, "summary-state", words::summary::NONE);
    click(cx, window, "summary-make");
    assert_eq!(server.times(Question::MakeSummary), 1);
    server.lets_go();
    has(cx, window, "summary-state", words::summary::WORKING);

    let server = self::server(Role::Host);
    let (window, _mac) = open_without(cx, &server);
    click(cx, window, "transcript-make");
    server.holds_back(Question::MakeTranscript);
    click(cx, window, "ask-confirm");
    click(cx, window, "ask-confirm");
    press(cx, window, "escape");
    server.lets_go();
    assert_eq!(ordered(&server), 1);
    // Whoever closes the dialog meanwhile has ordered it all the same.
    look(cx);
    has(cx, window, "transcript-state", words::WAITING);
}

// The summary

#[gpui_kit::test]
fn a_summary_says_where_the_lines_go_before_it_is_made(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    has_lines(&server, talk());
    let (window, _mac) = open(cx, &server);
    has(cx, window, "summary-state", words::summary::NONE);
    has(
        cx,
        window,
        "summary-use",
        &words::summary::sends("Anthropic"),
    );
    has_none(cx, window, &["summary-untold"]);
    change(&server, |texts| texts.told_summary = false);
    look(cx);
    has(cx, window, "summary-untold", words::summary::NOT_TOLD);

    // Nothing goes to a service that the sentence does not name.
    let changed = TextServices {
        summary: others().summary,
        ..services()
    };
    server.set_text_services(Some(changed));
    click(cx, window, "summary-make");
    has(cx, window, "summary-problem", words::ask::OTHER_SERVICES);
    assert_eq!(server.shown.take(), [services()]);
    assert_eq!(server.texts_of("last").summary, SummaryState::None);
    has(cx, window, "summary-use", &words::summary::sends("Google"));
    server.set_text_services(Some(services()));
    look(cx);
    click(cx, window, "summary-make");
    has(cx, window, "summary-state", words::summary::WORKING);
    assert_eq!(server.shown.take(), [services()]);
    has_none(
        cx,
        window,
        &["summary-use", "summary-make", "summary-problem"],
    );
    click(cx, window, "summary-stop");
    has(cx, window, "summary-state", words::summary::NONE);

    click(cx, window, "summary-make");
    server.cannot_sum_up("last", TextFailure::Declined, None);
    look(cx);
    let declined = "要約を作れませんでした。Anthropicが、この内容の要約を断りました。";
    has(cx, window, "summary-failed", declined);
    has(
        cx,
        window,
        "summary-use",
        &words::summary::sends("Anthropic"),
    );
    has(cx, window, "summary-make", "もう一度試す");
    click(cx, window, "summary-make");
    server.cannot_sum_up("last", TextFailure::TooLong, None);
    look(cx);
    let too_long = "要約を作れませんでした。発言録が長すぎるため、要約を作れません。";
    has(cx, window, "summary-failed", too_long);
    has_none(cx, window, &["summary-make", "summary-use"]);
    click(cx, window, "summary-close");
    has(cx, window, "summary-state", words::summary::NONE);

    // One that stays on this server says so, and nobody had to be told.
    server.set_text_services(Some(TextServices {
        summary: Some(TextService {
            name: "ollama".into(),
            outside: false,
        }),
        ..services()
    }));
    look(cx);
    has(cx, window, "summary-use", words::summary::STAYS_HERE);
    has_none(cx, window, &["summary-untold"]);
}

#[gpui_kit::test]
fn a_summary_is_read_made_anew_and_deleted(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    change(&server, |texts| texts.told_summary = false);
    let (window, _mac) = open(cx, &server);
    let made = summary().made_at;
    let made = clowdermeet_desktop::ui::dates::date_and_time(made);
    has(cx, window, "summary-made", &format!("{made}に作成"));
    let headings = |cx: &mut TestAppContext| {
        let headings = all(cx, window, "heading-").into_iter();
        headings.map(|(_, name)| name).collect::<Vec<_>>()
    };
    assert_eq!(
        headings(cx),
        [
            "要約",
            "話したこと",
            "話に出てきたもの",
            "決定事項",
            "次のアクション"
        ]
    );
    has(cx, window, "summary-text", &summary().overview);
    has(
        cx,
        window,
        "topic-1",
        "カエルの声　夜になると窓を閉めても聞こえるほど大きいという話。",
    );
    has(
        cx,
        window,
        "mention-0",
        "田んぼの生き物図鑑 参加者Bが子どものころに読んだ本",
    );
    has(cx, window, "decision-0", "次回は1月8日に集まる");
    has(cx, window, "action-0", "本の表紙の写真を送る　参加者B");

    // The lines are others now. The question names the service once more.
    click(cx, window, "pen-1");
    type_into(cx, window, "correction", "始めます。");
    press(cx, window, "enter");
    has(cx, window, "summary-old", words::summary::OLD);
    assert_eq!(all(cx, window, "summary-again").len(), 1);
    click(cx, window, "summary-again");
    let sends = words::summary::sends("Anthropic");
    let replaces = "今の要約は、新しいものができると消えます。";
    has(cx, window, "question-text", &format!("{sends}{replaces}"));
    has(cx, window, "again-untold", words::summary::NOT_TOLD);
    click(cx, window, "again-confirm");
    has(cx, window, "summary-state", words::summary::WORKING);
    // The older one stays below, and nobody can delete it meanwhile.
    has(cx, window, "summary-text", &summary().overview);
    has_none(
        cx,
        window,
        &["summary-delete", "summary-again", "again-question"],
    );
    click(cx, window, "summary-stop");
    has(cx, window, "summary-old", words::summary::OLD);
    click(cx, window, "summary-again");
    click(cx, window, "again-confirm");
    server.has_summed_up("last");
    change(&server, |texts| {
        let summary = texts.summary.as_mut().unwrap();
        summary.overview = "別のまとめです。".into();
        (summary.mentions, summary.decisions, summary.actions) = Default::default();
        // Not each has a time or a text.
        summary.topics = vec![Topic {
            title: "色".into(),
            text: String::new(),
            start_ms: None,
        }];
    });
    look(cx);
    has(cx, window, "summary-text", "別のまとめです。");
    has_none(cx, window, &["summary-old", "play-topic-0"]);
    // Only what has something in it.
    assert_eq!(headings(cx), ["要約", "話したこと"]);

    click(cx, window, "summary-delete");
    has(
        cx,
        window,
        "question-text",
        "元に戻せません。発言録は残ります。",
    );
    click(cx, window, "delete-cancel");
    assert!(has_focus(cx, window, "summary-delete"));
    assert_eq!(server.times(Question::DeleteSummary), 0);
    press(cx, window, "enter");
    click(cx, window, "delete-confirm");
    has(cx, window, "summary-state", words::summary::NONE);
    assert_eq!(lines(cx, window).len(), 12);
}

/// Where the line breaks just before it, it stands at the beginning of the next one.
#[gpui_kit::test]
fn when_a_point_was_made_stands_within_the_page(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    change(&server, |texts| {
        let points = (1..150).map(|letters| Decision {
            text: "あ".repeat(letters),
            start_ms: Some(9000),
        });
        texts.summary.as_mut().unwrap().decisions = points.collect();
    });
    let (window, _mac) = open(cx, &server);
    let points = all(cx, window, "play-decision-");
    assert_eq!(points.len(), 149);
    for (point, _) in points {
        let [time, words] = cx
            .update_window(window, |_, window, _| {
                [
                    format!("play-decision-{point}"),
                    format!("decision-{point}"),
                ]
                .map(|id| window.find(SharedString::from(id)).bounds())
            })
            .unwrap();
        // As a button it goes a little further than its words.
        let end = time.right() - px(6.);
        assert!(end <= words.right(), "{point}: {time:?} {words:?}");
    }
}

#[gpui_kit::test]
fn the_question_names_the_service_that_gets_the_lines(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open(cx, &server);
    click(cx, window, "summary-again");
    let changed = TextServices {
        summary: others().summary,
        ..services()
    };
    server.set_text_services(Some(changed.clone()));
    look(cx);
    let about = |cx: &mut TestAppContext| label(cx, window, "question-text").unwrap();
    assert!(about(cx).starts_with(&words::summary::sends("Anthropic")));
    click(cx, window, "again-confirm");
    has(cx, window, "dialog-problem", words::ask::OTHER_SERVICES);
    assert_eq!(server.shown.take(), [services()]);
    assert_eq!(server.texts_of("last").summary, SummaryState::Complete);
    assert!(about(cx).starts_with(&words::summary::sends("Google")));
    click(cx, window, "again-confirm");
    has(cx, window, "summary-state", words::summary::WORKING);
    assert_eq!(server.shown.take(), [changed]);
}

// Who sees what

/// Everything that only the host and the co-hosts may do.
const FOR_HOSTS: [&str; 14] = [
    "transcript-more",
    "transcript-make",
    "transcript-retry",
    "transcript-stop",
    "transcript-keep",
    "transcript-delete",
    "transcript-beside",
    "summary-make",
    "summary-stop",
    "summary-close",
    "summary-again",
    "summary-delete",
    "summary-failed",
    "replace-open",
];

/// Whoever may see the recordings reads it, and hears nothing of what the host does about it.
#[gpui_kit::test]
fn the_others_read_it_and_can_change_nothing(cx: &mut TestAppContext) {
    let server = server(Role::Invited);
    server.set_recording_access(RecordingAccess::Everyone);
    change(&server, |texts| {
        texts.written.as_mut().unwrap().holes = vec![hole("a", 30, 41)];
    });
    let (window, _mac) = open(cx, &server);
    let only_reads = |cx: &mut TestAppContext| {
        assert_eq!(lines(cx, window).len(), 12);
        has(cx, window, "summary-text", &summary().overview);
        assert!(is_shown(cx, window, "transcript-holes"));
        assert!(is_shown(cx, window, "save-transcript"));
        has_none(cx, window, &FOR_HOSTS);
        has_none(cx, window, &["summary-state", "transcript-problem"]);
        assert_eq!(all(cx, window, "pen-"), []);
    };
    only_reads(cx);
    type_into(cx, window, "search-lines", "カエル");
    assert_eq!(lines(cx, window), [1, 6]);
    has_none(cx, window, &FOR_HOSTS);
    empty(cx, window, "search-lines");

    for whole in [true, false] {
        for state in [MakingState::Waiting, WORKING] {
            server.has_ordered("last", whole, state);
            look(cx);
            only_reads(cx);
        }
        server.cannot_write("last", TextFailure::ServiceLimit, None);
        look(cx);
        only_reads(cx);
    }

    // It is deleted while they read. Their page stays, and says so.
    change(&server, |texts| *texts = Texts::default());
    look(cx);
    has(cx, window, "transcript-state", words::NONE);
    has_none(cx, window, &FOR_HOSTS);
    server.has_ordered("last", true, WORKING);
    look(cx);
    has(cx, window, "transcript-state", "発言録を作っています… 40%");
    has_none(cx, window, &FOR_HOSTS);
    server.cannot_write("last", TextFailure::ServiceLimit, None);
    look(cx);
    has(cx, window, "transcript-state", words::NONE);
    has_none(cx, window, &FOR_HOSTS);
}

/// During a call a role can go, and everything that belongs to it goes at once.
#[gpui_kit::test]
fn what_a_co_host_may_do_goes_with_the_role(cx: &mut TestAppContext) {
    for (opens, over) in [
        (
            &["transcript-more", "transcript-make-again"][..],
            "ask-dialog",
        ),
        (&["transcript-more", "transcript-delete"], "delete-question"),
        (&["summary-again"], "again-question"),
        (&["summary-delete"], "delete-question"),
    ] {
        let server = server(Role::CoHost);
        server.set_recording_access(RecordingAccess::Everyone);
        let window = open_panel(cx, &server);
        for id in opens {
            click(cx, window, id);
        }
        assert!(is_shown(cx, window, over), "{over}");
        // The call says so before any list.
        server.holds_back(Question::Recordings);
        server.set_role(Role::Invited);
        has_none(cx, window, &[over]);
        has_none(cx, window, &FOR_HOSTS);
        assert_eq!(all(cx, window, "pen-"), []);
        assert_eq!(lines(cx, window).len(), 12);
        server.lets_go();
        // The keyboard is not lost with it, and nothing comes back by itself.
        assert!(!walk(cx, window, &["tab"])[0].is_empty(), "{over}");
        server.set_role(Role::CoHost);
        look(cx);
        has_none(cx, window, &[over]);
        assert!(is_shown(cx, window, "pen-1"));
    }
}

/// A question goes with what it is about.
#[gpui_kit::test]
fn a_question_that_is_over_goes_away(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, _mac) = open(cx, &server);
    // Somebody else has deleted the summary, or has another transcript made.
    click(cx, window, "summary-delete");
    change(&server, |texts| texts.summary = None);
    look(cx);
    has_none(cx, window, &["delete-question"]);
    server.has_transcript("last");
    look(cx);
    click(cx, window, "summary-again");
    server.has_ordered("last", true, MakingState::Waiting);
    look(cx);
    has_none(cx, window, &["again-question"]);

    click(cx, window, "transcript-stop");
    server.has_written("last");
    look(cx);
    has_none(cx, window, &["stop-question"]);
    choose(cx, window, "transcript-delete");
    change(&server, |texts| *texts = Texts::default());
    look(cx);
    has_none(cx, window, &["delete-question"]);
    has(cx, window, "transcript-state", words::NONE);
    assert!(!walk(cx, window, &["tab"])[0].is_empty());
    for question in [
        Question::StopTranscript,
        Question::DeleteTranscript,
        Question::DeleteSummary,
        Question::MakeSummary,
    ] {
        assert_eq!(server.times(question), 0);
    }
}

#[gpui_kit::test]
fn a_server_without_services_offers_nothing_that_it_cannot_do(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    change(&server, |texts| {
        texts.written.as_mut().unwrap().holes = vec![hole("a", 30, 41)];
    });
    server.set_text_services(None);
    let (window, _mac) = open(cx, &server);
    assert_eq!(lines(cx, window).len(), 12);
    has(cx, window, "summary-text", &summary().overview);
    has_none(cx, window, &["summary-again", "transcript-retry"]);
    // Correcting needs none.
    click(cx, window, "pen-1");
    type_into(cx, window, "correction", "始めます。");
    press(cx, window, "enter");
    has(cx, window, "summary-old", words::summary::OLD);
    has_none(cx, window, &["summary-again"]);
    click(cx, window, "summary-delete");
    click(cx, window, "delete-confirm");
    has_none(
        cx,
        window,
        &["summary-text", "summary-state", "summary-make"],
    );
    assert_eq!(menu(cx, window), ["transcript-delete"]);
    click(cx, window, "transcript-delete");
    let gone = "直した内容も消え、元に戻せません。録画は残ります。";
    has(cx, window, "question-text", gone);
}

// Deleting and saving

#[gpui_kit::test]
fn deleting_asks_first_and_then_the_list_says_that_it_is_gone(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let window = open_panel(cx, &server);
    choose(cx, window, "transcript-delete");
    has(
        cx,
        window,
        "question-text",
        "直した内容も消え、元に戻せません。録画は残ります。発言録は、あとからもう一度作れます。",
    );
    press(cx, window, "escape");
    assert_eq!(lines(cx, window).len(), 12);
    assert!(has_focus(cx, window, "transcript-more"));

    server.fails(Question::DeleteTranscript, UNREACHABLE);
    choose(cx, window, "transcript-delete");
    click(cx, window, "delete-confirm");
    has(cx, window, "dialog-problem", &UNREACHABLE.to_string());
    assert!(is_shown(cx, window, "transcript"));
    server.answers_again(Question::DeleteTranscript);
    click(cx, window, "delete-confirm");
    has(cx, window, "toast", words::DELETED);
    has_none(cx, window, &["transcript"]);
    assert!(is_shown(cx, window, "files"));
}

#[gpui_kit::test]
fn a_text_is_saved_from_its_page(cx: &mut TestAppContext) {
    let server = server(Role::Host);
    let (window, mac) = open(cx, &server);
    has(cx, window, "save-transcript", "発言録を保存");
    // Nobody has chosen a place.
    click(cx, window, "save-transcript");
    has_none(cx, window, &["transcript-not-saved", "toast"]);

    let folder =
        std::env::temp_dir().join(format!("clowdermeet-transcript-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let place = folder.join("saved.txt");
    mac.place.replace(Some(place.clone()));
    server.fails(Question::TranscriptFile, UNREACHABLE);
    click(cx, window, "save-transcript");
    let not_saved = "ファイルを保存できませんでした。もう一度お試しください。";
    has(cx, window, "transcript-not-saved", not_saved);
    server.answers_again(Question::TranscriptFile);
    click(cx, window, "save-transcript");
    // It is written on another thread, whose end no clock of a test knows.
    cx.executor().allow_parking();
    let is_saved = (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        label(cx, window, "toast").as_deref() == Some("保存しました")
    });
    let saved = std::fs::read_to_string(&place).unwrap_or_default();
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(is_saved);
    assert!(
        saved.contains("こんばんは。よろしくお願いします。"),
        "{saved}"
    );
    has_none(cx, window, &["transcript-not-saved"]);
}
