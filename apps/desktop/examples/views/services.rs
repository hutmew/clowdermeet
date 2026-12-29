//! The services for the texts of recordings: on the page of the server, and in the own settings.

use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_protocol::{KeyTestResult, SavedSpeech, SavedSummary, SummaryService};

use super::account::{scroll, settings};
use super::register::{leave, start, type_in};
use super::support::fake::PASSWORD;
use super::support::fake::services::{anthropic, azure, elevenlabs};
use super::transcript::only_speech;
use super::*;

const KEY: &str = "API キー";

pub fn part() -> Part {
    let mut views = of_server();
    views.extend(own());
    Part { start, views }
}

fn of_server() -> Vec<(&'static str, Change)> {
    vec![
        ("server", server),
        ("server-loading", |view| {
            view.server.never_answers(Question::Services);
            server(view);
        }),
        ("server-failed", |view| {
            view.server.fails(Question::Services, Failure::Unreachable);
            server(view);
        }),
        ("server-forbidden", |view| {
            let forbidden = Failure::Refused(ErrorCode::Forbidden);
            view.server.fails(Question::Services, forbidden);
            server(view);
        }),
        ("server-saved", |view| {
            both_shared(view);
            server(view);
            view.press(&["summary-try"]);
        }),
        // Speech is in `.env`, and summaries were saved here.
        ("server-env", |view| {
            view.call.text_services = Some(only_speech());
            both_shared(view);
            server(view);
        }),
        ("server-lost", |view| {
            both_shared(view);
            view.server.loses_secret();
            view.server.shared_services.borrow_mut().summary = Some(SavedSummary {
                service: SummaryService::Google,
                model: "gpt-6.2-sol".into(),
                usual_model: false,
                model_of: Some(SummaryService::OpenAi),
                tokens_per_day: Some(1_000_000),
                ..anthropic()
            });
            server(view);
        }),
        ("server-refused", |view| {
            both_shared(view);
            view.server.key_answer.set(KeyTestResult::Unanswered);
            server(view);
            view.press(&["speech-try"]);
            let backend = view.server.clone();
            view.happens(move || backend.never_answers(Question::TryKey));
            view.press(&["summary-try"]);
        }),
        ("server-speech", |view| {
            both_shared(view);
            server(view);
            view.press(&["speech-change"]);
            leave(view);
        }),
        ("server-speech-errors", |view| {
            server(view);
            view.press(&["speech-change", "azure"]);
            view.focus("service-resource");
            view.act(|window, cx| window.input("https://name.example.com", cx));
            type_key(view, |window, cx| {
                window.input("0123456789abcdef0123456789abcdef", cx)
            });
            view.focus("現在のパスワード");
            type_in(view, PASSWORD);
            view.press(&["service-save"]);
            leave(view);
        }),
        ("server-summary", |view| {
            server(view);
            view.press(&["summary-change"]);
            leave(view);
        }),
        ("server-remove", |view| {
            both_shared(view);
            server(view);
            view.press(&["summary-remove"]);
            leave(view);
        }),
        // As it is where no key can be typed.
        ("server-no-field", |view| {
            view.secrets = Secrets::InTheBrowser;
            both_shared(view);
            server(view);
        }),
    ]
}

fn own() -> Vec<(&'static str, Change)> {
    vec![
        ("settings-services", |view| {
            both_own(view);
            settings(view);
            to_the_services(view);
            view.press(&["speech-try"]);
        }),
        ("settings-services-fixed", |view| {
            view.server.own_services.borrow_mut().speech = Some(elevenlabs());
            view.server.shared_services.borrow_mut().speech = Some(azure());
            settings(view);
            to_the_services(view);
        }),
        // It goes to nobody but the service that has given it out.
        ("settings-services-key", |view| {
            both_own(view);
            settings(view);
            view.press(&["summary-change", "openai"]);
            type_key(view, |window, cx| {
                window.input("sk-ant-0123456789abcdef", cx);
                // Behind the eye and the model. On the page below there is a field for the same password.
                for _ in 0..3 {
                    window.press("tab", cx);
                }
            });
            type_in(view, PASSWORD);
            view.press(&["service-save"]);
            leave(view);
        }),
        ("settings-services-password", |view| {
            both_own(view);
            settings(view);
            view.press(&["speech-change"]);
            view.focus(KEY);
            view.act(|window, cx| {
                for _ in 0..2 {
                    window.press("tab", cx);
                }
            });
            type_in(view, "seven grey geese");
            view.press(&["service-save"]);
            leave(view);
        }),
        ("settings-services-remove", |view| {
            view.server.own_services.borrow_mut().speech = Some(elevenlabs());
            view.server.shared_services.borrow_mut().speech = Some(azure());
            settings(view);
            view.press(&["speech-remove"]);
            leave(view);
        }),
    ]
}

/// 参加者A is an administrator.
fn server(view: &mut View) {
    view.server.is_logged_in.set(true);
    view.server.account.borrow_mut().is_admin = true;
    view.press(&["account", "server"]);
}

/// With the limits of a day.
fn both_shared(view: &mut View) {
    let mut saved = view.server.shared_services.borrow_mut();
    saved.speech = Some(SavedSpeech {
        hours_per_day: Some(20),
        ..azure()
    });
    saved.summary = Some(SavedSummary {
        tokens_per_day: Some(2_500_000),
        ..anthropic()
    });
}

fn both_own(view: &mut View) {
    let mut saved = view.server.own_services.borrow_mut();
    saved.speech = Some(elevenlabs());
    saved.summary = Some(anthropic());
}

fn type_key(view: &mut View, type_it: fn(&mut Window, &mut App)) {
    view.focus(KEY);
    view.act(type_it);
}

fn to_the_services(view: &mut View) {
    view.act(|window, cx| scroll("settings-page", 560., window, cx));
}
