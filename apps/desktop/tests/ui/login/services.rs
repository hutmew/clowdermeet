//! The services that make the texts of recordings: in the own settings, and on the page of the server for administrators.

use clowdermeet_desktop::api::Wait;
use clowdermeet_desktop::backend::{ServiceChange, ServiceKind, ServicesOf};
use clowdermeet_desktop::ui::words::account::own;
use clowdermeet_desktop::ui::words::registering::too_often_without_mail;
use clowdermeet_desktop::ui::words::services as words;
use clowdermeet_protocol::{
    KeyTestResult, NewSpeech, NewSummary, SavedSpeech, SavedSummary, ServiceKey, SpeechService,
    SummaryService,
};

use super::*;
use crate::support::fake::services::{anthropic, azure, elevenlabs};
use crate::support::fake::transcripts::services;

/// Their ids are their names.
const KEY: &str = words::KEY;
const CURRENT: &str = own::CURRENT_PASSWORD;

const SPEECH_KEY: &str = "0123456789abcdef0123456789abWXYZ";
const SUMMARY_KEY: &str = "sk-ant-0123456789abcdef4321";

fn open_page(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    item: &'static str,
) -> (AnyWindowHandle, Mac) {
    let (window, mac) = open_home(cx, server);
    // All of the page is in sight.
    cx.simulate_window_resize(window, size(px(1440.), px(2000.)));
    click(cx, window, "account");
    click(cx, window, item);
    (window, mac)
}

/// The own ones of 参加者A.
fn open_own(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    open_page(cx, server, "settings")
}

/// Those of the whole server. 参加者A is an administrator.
fn open_server(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    server.account.borrow_mut().is_admin = true;
    let opened = open_page(cx, server, "server");
    assert!(is_shown(cx, opened.0, "server-page"));
    opened
}

fn has_own(server: &FakeServer) {
    let mut saved = server.own_services.borrow_mut();
    saved.speech = Some(elevenlabs());
    saved.summary = Some(anthropic());
}

/// In the dialog on the page of the server, where no other field for a password is below it.
fn type_key(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    type_into(cx, window, KEY, key);
}

fn save_with(cx: &mut TestAppContext, window: AnyWindowHandle, password: &str) {
    type_into(cx, window, CURRENT, password);
    press(cx, window, "enter");
}

fn problem_in_dialog(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<String> {
    label(cx, window, "dialog-problem")
}

/// What was sent last.
fn last_change(server: &FakeServer) -> (ServicesOf, ServiceChange) {
    let changes = server.changed_services.borrow();
    changes.last().expect("something was sent").clone()
}

#[gpui_kit::test]
fn somebody_sets_both_services_for_their_own_meetings(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_own(cx, &server);
    for id in ["speech-service", "summary-service"] {
        assert_eq!(label(cx, window, id).as_deref(), Some(words::NONE));
    }
    // Neither says so by itself.
    for (id, kind) in [
        ("speech-part", ServiceKind::Speech),
        ("summary-part", ServiceKind::Summary),
    ] {
        assert_eq!(label(cx, window, id).as_deref(), Some(words::name(kind)));
    }
    assert!(!is_shown(cx, window, "services-half"));
    assert_eq!(
        label(cx, window, "services-about").as_deref(),
        Some(words::FOR_OWN)
    );
    assert_eq!(
        label(cx, window, "services-keys").as_deref(),
        Some(words::ABOUT_KEYS)
    );
    assert_eq!(
        label(cx, window, "speech-change").as_deref(),
        Some("音声を文章にするサービス：設定する")
    );
    assert!(!is_shown(cx, window, "speech-try") && !is_shown(cx, window, "speech-remove"));

    click(cx, window, "speech-change");
    assert!(is_shown(cx, window, "service-dialog"));
    assert!(is_on(cx, window, "elevenlabs") && has_focus(cx, window, "elevenlabs"));
    // Only the whole server has a limit, and only Azure a resource.
    assert!(!is_shown(cx, window, "service-per-day") && !is_shown(cx, window, "service-resource"));
    assert!(!is_shown(cx, window, "service-model"));
    type_key(cx, window, &format!("  {SPEECH_KEY} "));
    // Behind the eye. The page below has a field with the same name.
    press(cx, window, "tab");
    press(cx, window, "tab");
    type_text(cx, window, PASSWORD);
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "service-dialog") && has_focus(cx, window, "speech-change"));
    assert_eq!(label(cx, window, "toast").as_deref(), Some(words::SAVED));
    let sent = ServiceChange::Speech(Some(NewSpeech {
        service: SpeechService::ElevenLabs,
        resource: None,
        key: Some(ServiceKey(SPEECH_KEY.into())),
        hours_per_day: None,
    }));
    assert_eq!(last_change(&server), (ServicesOf::Own, sent));
    // Of the key there is only the end.
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some("ElevenLabs API キーの末尾 WXYZ")
    );
    assert_eq!(
        label(cx, window, "speech-change").as_deref(),
        Some("音声を文章にするサービス：変更")
    );

    // With one of them there are no texts yet, and the page says so.
    assert!(server.own_services.borrow().summary.is_none());
    assert_eq!(
        label(cx, window, "services-half").as_deref(),
        Some(words::NEEDS_BOTH)
    );
    click(cx, window, "summary-change");
    assert!(is_on(cx, window, "anthropic") && is_shown(cx, window, "service-model"));
    type_key(cx, window, SUMMARY_KEY);
    for _ in ["the eye", "the model", "the password"] {
        press(cx, window, "tab");
    }
    type_text(cx, window, PASSWORD);
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "summary-service").as_deref(),
        Some("Anthropic API キーの末尾 4321・モデル claude-opus-5-6")
    );
    assert!(!is_shown(cx, window, "services-half"));
    let sent = ServiceChange::Summary(Some(NewSummary {
        service: SummaryService::Anthropic,
        model: None,
        key: Some(ServiceKey(SUMMARY_KEY.into())),
        tokens_per_day: None,
    }));
    assert_eq!(last_change(&server), (ServicesOf::Own, sent));

    // Whoever creates a meeting now reads that the texts go with the recordings.
    click(cx, window, "home");
    click(cx, window, "new-meeting");
    click(cx, window, "recording-access-everyone");
    let hint = label(cx, window, "recording-access-hint").unwrap();
    assert!(
        hint.ends_with("発言録と要約があれば、それも読めます。"),
        "{hint}"
    );
}

#[gpui_kit::test]
fn an_administrator_sets_them_for_everybody(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_server(cx, &server);
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some("サーバーの設定")
    );
    assert_eq!(
        label(cx, window, "services-about").as_deref(),
        Some(words::FOR_EVERYBODY)
    );
    click(cx, window, "speech-change");
    type_key(cx, window, SPEECH_KEY);
    type_into(cx, window, "service-per-day", "1,000");
    save_with(cx, window, PASSWORD);
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some("ElevenLabs API キーの末尾 WXYZ・1日1,000時間まで")
    );
    click(cx, window, "summary-change");
    type_key(cx, window, SUMMARY_KEY);
    save_with(cx, window, PASSWORD);
    // Nothing typed is the usual limit.
    assert_eq!(
        label(cx, window, "summary-service").as_deref(),
        Some("Anthropic API キーの末尾 4321・モデル claude-opus-5-6・1日2,500,000トークンまで")
    );
    let changes = server.changed_services.borrow();
    assert!(changes.iter().all(|(of, _)| *of == ServicesOf::Everybody));
    drop(changes);

    // Nobody changes it in their own settings, and nothing is set there.
    click(cx, window, "account");
    click(cx, window, "settings");
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some("ElevenLabs")
    );
    for (fixed, buttons) in [
        (
            "speech-fixed",
            ["speech-change", "speech-try", "speech-remove"],
        ),
        (
            "summary-fixed",
            ["summary-change", "summary-try", "summary-remove"],
        ),
    ] {
        assert_eq!(label(cx, window, fixed).as_deref(), Some(words::FIXED));
        for button in buttons {
            assert!(!is_shown(cx, window, button), "{button}");
        }
    }
    assert!(!is_shown(cx, window, "services-about"));
}

/// The server looks at all of it too, but says less about it.
#[gpui_kit::test]
fn the_dialog_says_what_is_wrong_and_where(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_server(cx, &server);
    click(cx, window, "speech-change");
    click(cx, window, "service-save");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, KEY));
    type_key(cx, window, "short");
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, CURRENT));

    save_with(cx, window, PASSWORD);
    assert_eq!(
        problem_in_dialog(cx, window).as_deref(),
        Some(words::WRONG_KEY)
    );
    assert!(has_focus(cx, window, KEY));
    type_key(cx, window, SPEECH_KEY);
    for typed in ["0", "1001", "many", "1.5"] {
        type_into(cx, window, "service-per-day", typed);
        press(cx, window, "enter");
        assert_eq!(
            problem_in_dialog(cx, window).as_deref(),
            Some(words::WRONG_HOURS),
            "{typed}"
        );
        assert!(has_focus(cx, window, "service-per-day"));
    }
    type_into(cx, window, "service-per-day", "20");
    click(cx, window, "azure");
    click(cx, window, "service-save");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "service-resource"));
    type_into(
        cx,
        window,
        "service-resource",
        "https://name.cognitiveservices.azure.com",
    );
    press(cx, window, "enter");
    assert_eq!(
        problem_in_dialog(cx, window).as_deref(),
        Some(words::WRONG_RESOURCE)
    );
    assert!(has_focus(cx, window, "service-resource"));
    assert_eq!(server.times(Question::SetService), 0);

    type_into(cx, window, "service-resource", "Meetings-Speech");
    save_with(cx, window, "seven grey geese");
    assert_eq!(
        problem_in_dialog(cx, window).as_deref(),
        Some(own::WRONG_CURRENT)
    );
    assert!(has_focus(cx, window, CURRENT));
    save_with(cx, window, PASSWORD);
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some("Microsoft Azure API キーの末尾 WXYZ・リソース meetings-speech・1日20時間まで")
    );

    click(cx, window, "summary-change");
    type_key(cx, window, SUMMARY_KEY);
    type_into(cx, window, "service-model", "claude opus");
    save_with(cx, window, PASSWORD);
    assert_eq!(
        problem_in_dialog(cx, window).as_deref(),
        Some(words::WRONG_MODEL)
    );
    press(cx, window, "cmd-a");
    press(cx, window, "backspace");
    type_into(cx, window, "service-per-day", "999,999");
    press(cx, window, "enter");
    assert_eq!(
        problem_in_dialog(cx, window).as_deref(),
        Some(words::WRONG_TOKENS)
    );
    type_into(cx, window, "service-per-day", "1,000,000");
    // The key goes to nobody but its own service.
    click(cx, window, "openai");
    save_with(cx, window, PASSWORD);
    assert_eq!(
        problem_in_dialog(cx, window),
        problem_of(ErrorCode::KeyOfAnother)
    );
    assert!(has_focus(cx, window, KEY));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "service-dialog") && has_focus(cx, window, "summary-change"));
    assert!(server.shared_services.borrow().summary.is_none());
}

/// It goes with one service, and with one resource of Azure.
#[gpui_kit::test]
fn the_key_stays_if_none_is_typed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.shared_services.borrow_mut().speech = Some(SavedSpeech {
        hours_per_day: Some(20),
        ..azure()
    });
    let (window, _mac) = open_server(cx, &server);
    click(cx, window, "speech-change");
    assert!(is_on(cx, window, "azure"));
    assert_eq!(value(cx, window, "service-resource"), "meetings-speech");
    assert_eq!(value(cx, window, "service-per-day"), "20");
    type_into(cx, window, "service-per-day", "5");
    save_with(cx, window, PASSWORD);
    let sent = ServiceChange::Speech(Some(NewSpeech {
        service: SpeechService::Azure,
        resource: Some("meetings-speech".into()),
        key: None,
        hours_per_day: Some(5),
    }));
    assert_eq!(last_change(&server), (ServicesOf::Everybody, sent));

    for other in ["service-resource", "elevenlabs"] {
        click(cx, window, "speech-change");
        match other {
            "service-resource" => type_into(cx, window, other, "another"),
            _ => click(cx, window, other),
        }
        click(cx, window, "service-save");
        assert!(
            is_shown(cx, window, "missing") && has_focus(cx, window, KEY),
            "{other}"
        );
        press(cx, window, "escape");
    }
    assert_eq!(server.times(Question::SetService), 1);
}

#[gpui_kit::test]
fn a_model_of_another_service_is_only_a_hint(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.own_services.borrow_mut().summary = Some(SavedSummary {
        model: "gpt-6.2-sol".into(),
        usual_model: false,
        model_of: Some(SummaryService::OpenAi),
        ..anthropic()
    });
    let (window, _mac) = open_own(cx, &server);
    assert_eq!(
        label(cx, window, "summary-other-model"),
        Some(words::other_model("OpenAI"))
    );
    click(cx, window, "summary-change");
    assert_eq!(value(cx, window, "service-model"), "gpt-6.2-sol");
}

#[gpui_kit::test]
fn a_saved_key_can_be_tried(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    has_own(&server);
    let (window, _mac) = open_own(cx, &server);
    click(cx, window, "speech-try");
    assert_eq!(
        label(cx, window, "speech-said").as_deref(),
        Some("ElevenLabs でこの API キーを使えます。")
    );
    for result in [
        KeyTestResult::Refused,
        KeyTestResult::UsedUp,
        KeyTestResult::Unanswered,
    ] {
        server.key_answer.set(result);
        click(cx, window, "summary-try");
        assert_eq!(
            label(cx, window, "summary-problem"),
            Some(words::tried(result, ServiceKind::Summary, "Anthropic"))
        );
    }
    let wait_seconds = 50;
    server.fails(Question::TryKey, Failure::TooOften { wait_seconds });
    click(cx, window, "summary-try");
    assert_eq!(
        label(cx, window, "summary-problem").as_deref(),
        Some(too_often_without_mail(Wait::Minute))
    );

    // One try at a time, while the other service can be tried too.
    server.answers_again(Question::TryKey);
    server.holds_back(Question::TryKey);
    server.key_answer.set(KeyTestResult::Works);
    click(cx, window, "speech-try");
    assert_eq!(
        label(cx, window, "speech-try").as_deref(),
        Some("音声を文章にするサービス：試しています…")
    );
    assert!(!is_shown(cx, window, "speech-said"));
    let asked = server.times(Question::TryKey);
    click(cx, window, "speech-try");
    assert_eq!(server.times(Question::TryKey), asked);
    server.lets_go();
    assert!(is_shown(cx, window, "speech-said"));

    // An answer about the key from before says nothing about the one that is there by then.
    server.holds_back(Question::TryKey);
    server.key_answer.set(KeyTestResult::Refused);
    click(cx, window, "speech-try");
    click(cx, window, "speech-change");
    type_key(cx, window, SPEECH_KEY);
    // Behind the eye.
    press(cx, window, "tab");
    press(cx, window, "tab");
    type_text(cx, window, PASSWORD);
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "service-dialog"));
    let again = words::button_of(words::name(ServiceKind::Speech), words::TRY);
    assert_eq!(label(cx, window, "speech-try"), Some(again));
    server.lets_go();
    cx.run_until_parked();
    assert!(!is_shown(cx, window, "speech-problem") && !is_shown(cx, window, "speech-said"));

    // Somebody has removed it in a browser.
    server.own_services.take();
    click(cx, window, "speech-try");
    assert!(!is_shown(cx, window, "speech-try") && !is_shown(cx, window, "speech-problem"));
    assert!(has_focus(cx, window, "speech-change"));
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some(words::NONE)
    );
}

#[gpui_kit::test]
fn a_setting_is_removed_after_a_question(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.shared_services.borrow_mut().speech = Some(SavedSpeech {
        hours_per_day: Some(20),
        ..elevenlabs()
    });
    let (window, _mac) = open_server(cx, &server);
    click(cx, window, "speech-remove");
    assert_eq!(
        label(cx, window, "question-text"),
        Some(words::remove_text("ElevenLabs"))
    );
    assert_eq!(
        label(cx, window, "question-then").as_deref(),
        Some(words::THEN_OWN)
    );
    assert!(has_focus(cx, window, CURRENT));
    click(cx, window, "service-confirm");
    assert!(is_shown(cx, window, "missing"));
    click(cx, window, "service-cancel");
    assert!(!is_shown(cx, window, "service-question") && has_focus(cx, window, "speech-remove"));
    assert_eq!(server.times(Question::SetService), 0);

    click(cx, window, "speech-remove");
    save_with(cx, window, "seven grey geese");
    assert_eq!(
        problem_in_dialog(cx, window).as_deref(),
        Some(own::WRONG_CURRENT)
    );
    save_with(cx, window, PASSWORD);
    assert!(!is_shown(cx, window, "service-question"));
    assert_eq!(label(cx, window, "toast").as_deref(), Some(words::REMOVED));
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some(words::NONE)
    );
    // The button is gone with it.
    assert!(!is_shown(cx, window, "speech-remove") && has_focus(cx, window, "speech-change"));
    assert_eq!(
        last_change(&server),
        (ServicesOf::Everybody, ServiceChange::Speech(None))
    );
}

/// It is not used, and whoever has saved it can still take it away from here.
#[gpui_kit::test]
fn an_own_setting_stays_while_the_whole_server_has_one(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    has_own(&server);
    let (window, _mac) = open_own(cx, &server);
    click(cx, window, "speech-change");
    // Meanwhile an administrator sets it for everybody.
    server.shared_services.borrow_mut().speech = Some(SavedSpeech {
        hours_per_day: Some(20),
        ..azure()
    });
    press(cx, window, "tab");
    press(cx, window, "tab");
    press(cx, window, "tab");
    type_text(cx, window, PASSWORD);
    press(cx, window, "enter");
    assert_eq!(
        problem_in_dialog(cx, window).as_deref(),
        Some(words::TOO_LATE)
    );
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "speech-change") && !is_shown(cx, window, "speech-try"));
    assert!(has_focus(cx, window, "services-title"));
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some("Microsoft Azure")
    );
    assert_eq!(
        label(cx, window, "speech-unused"),
        Some(words::unused("ElevenLabs"))
    );
    // The other one is still their own.
    assert!(is_shown(cx, window, "summary-change") && is_shown(cx, window, "services-about"));

    click(cx, window, "speech-remove");
    // Nothing stops with it.
    assert!(!is_shown(cx, window, "question-then"));
    type_text(cx, window, PASSWORD);
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "speech-unused") && !is_shown(cx, window, "speech-remove"));
    assert!(has_focus(cx, window, "services-title"));
    assert!(server.own_services.borrow().speech.is_none());
}

#[gpui_kit::test]
fn what_stands_in_the_env_file_is_only_shown(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.set_text_services(Some(services()));
    let (window, _mac) = open_server(cx, &server);
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some("ElevenLabs 1日20時間まで")
    );
    assert_eq!(
        label(cx, window, "summary-service").as_deref(),
        Some("Anthropic モデル claude-opus-5-6・1日2,500,000トークンまで")
    );
    for fixed in ["speech-fixed", "summary-fixed"] {
        assert_eq!(
            label(cx, window, fixed).as_deref(),
            Some(words::FIXED_IN_ENV)
        );
    }
    for button in ["speech-change", "speech-try", "speech-remove"] {
        assert!(!is_shown(cx, window, button), "{button}");
    }
}

#[gpui_kit::test]
fn a_key_that_does_not_open_any_more_is_typed_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    has_own(&server);
    server.loses_secret();
    let (window, _mac) = open_own(cx, &server);
    assert_eq!(
        label(cx, window, "speech-lost").as_deref(),
        Some(words::LOST)
    );
    assert_eq!(
        label(cx, window, "speech-service").as_deref(),
        Some("ElevenLabs")
    );
    assert!(!is_shown(cx, window, "speech-try") && is_shown(cx, window, "speech-remove"));
    click(cx, window, "speech-change");
    click(cx, window, "service-save");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, KEY));
}

#[gpui_kit::test]
fn the_page_of_the_server_is_for_administrators(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    click(cx, window, "account");
    assert!(is_shown(cx, window, "settings") && !is_shown(cx, window, "server"));
    press(cx, window, "escape");

    let (window, _mac) = open_server(cx, &server);
    click(cx, window, "speech-change");
    // Somebody takes the role away meanwhile.
    server.account.borrow_mut().is_admin = false;
    type_key(cx, window, SPEECH_KEY);
    save_with(cx, window, PASSWORD);
    assert!(is_shown(cx, window, "page-forbidden") && !is_shown(cx, window, "service-dialog"));
    assert!(server.shared_services.borrow().speech.is_none());
}

#[gpui_kit::test]
fn the_page_of_the_server_waits_for_it(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.fails(Question::Services, Failure::Unreachable);
    let (window, _mac) = open_server(cx, &server);
    assert!(is_shown(cx, window, "page-error") && !is_shown(cx, window, "speech-change"));
    server.never_answers(Question::Services);
    click(cx, window, "reload");
    assert!(is_shown(cx, window, "page-loading"));
}

/// The server has the setting then, whoever looks at the dialog.
#[gpui_kit::test]
fn a_setting_counts_also_when_the_dialog_is_closed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_server(cx, &server);
    click(cx, window, "speech-change");
    type_key(cx, window, SPEECH_KEY);
    server.holds_back(Question::SetService);
    save_with(cx, window, PASSWORD);
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "service-dialog"));
    // Another dialog that is open by then stays.
    click(cx, window, "summary-change");
    server.lets_go();
    assert!(is_shown(cx, window, "service-dialog") && is_shown(cx, window, "service-model"));
    let shown = label(cx, window, "speech-service").unwrap();
    assert!(
        shown.starts_with("ElevenLabs API キーの末尾 WXYZ"),
        "{shown}"
    );
}

#[gpui_kit::test]
fn where_no_key_is_typed_it_goes_on_in_the_browser(cx: &mut TestAppContext) {
    for (item, page) in [
        ("settings", "https://meet.example.com/settings"),
        ("server", "https://meet.example.com/server"),
    ] {
        let server = FakeServer::new(Role::Host);
        server.account.borrow_mut().is_admin = true;
        let mut mac = Mac::with_login(cx);
        mac.outside.secrets = Secrets::InTheBrowser;
        let window = open_app(cx, &server, &mac, Prefill::default());
        cx.simulate_window_resize(window, size(px(1440.), px(2000.)));
        click(cx, window, "account");
        click(cx, window, item);
        server.fails(Question::WebAddress, Failure::Unreachable);
        click(cx, window, "speech-change");
        assert_eq!(
            label(cx, window, "speech-problem"),
            Some(Failure::Unreachable.to_string())
        );
        server.answers_again(Question::WebAddress);
        click(cx, window, "speech-change");
        assert!(!is_shown(cx, window, "service-dialog"));
        assert!(!is_shown(cx, window, "speech-problem"));
        assert_eq!(*mac.pages.borrow(), [page]);
    }
}
