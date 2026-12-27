//! Logging in and out, also over the page before joining and during a call. The own settings and the administration of the
//! accounts have files of their own.

mod accounts;
mod settings;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::ui::Prefill;
use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_protocol::{ErrorCode, Role};
use gpui_kit::TestAppContext;

use super::support::fake::{FakeServer, PASSWORD, Question};
use super::support::mac::Mac;
use super::*;

/// Its id is its name.
const PASSWORD_FIELD: &str = "パスワード";

#[gpui_kit::test]
fn logging_in_leads_to_the_dashboard_and_logging_out_back(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "login-browser");
    assert_eq!(
        *mac.pages.borrow(),
        ["https://meet.example.com/app-login#port=50000&challenge=c4a11e"]
    );
    assert_eq!(
        label(cx, window, "login-state").as_deref(),
        Some("ブラウザでログインを続けてください。")
    );
    click(cx, window, "login-address");
    assert_eq!(*mac.copied.borrow(), *mac.pages.borrow());
    assert_eq!(mac.times_in_front.get(), 0);

    server.browser_logs_in();
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(mac.times_in_front.get(), 1);
    assert!(mac.keeps_a_login());

    click(cx, window, "account");
    click(cx, window, "logout");
    assert!(is_shown(cx, window, "login-page"));
    assert!(!is_shown(cx, window, "toast"));
    assert_eq!(server.times(Question::LogOut), 1);
    // By the mark the server knows this Mac again the next time.
    assert!(!mac.keeps_a_login() && mac.logins.kept().mark.is_some());
}

#[gpui_kit::test]
fn a_login_can_be_given_up_and_can_fail(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "login-browser");
    assert!(server.waits_for_browser());
    click(cx, window, "login-cancel");
    assert!(!server.waits_for_browser());
    assert!(!is_shown(cx, window, "login-state"));

    click(cx, window, "login-browser");
    server.browser_fails(Failure::LoginTooLate);
    assert_eq!(
        label(cx, window, "browser-problem"),
        Some(Failure::LoginTooLate.to_string())
    );
    server.fails(Question::StartLogin, Failure::Unreachable);
    click(cx, window, "login-browser");
    assert_eq!(
        label(cx, window, "browser-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert!(!mac.keeps_a_login());
    assert_eq!(mac.times_in_front.get(), 0);
}

/// Anybody on the way could read it.
#[gpui_kit::test]
fn without_encryption_there_is_no_login(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.offers_login.set(false);
    // Not even one from before is used.
    let mac = Mac::with_login(cx);
    let window = open_app(cx, &server, &mac, with_link());
    assert_eq!(
        label(cx, window, "login-state"),
        Some(Failure::NotEncrypted.to_string())
    );
    assert!(!is_shown(cx, window, "login"));
    type_text(cx, window, "参加者E");
    press(cx, window, "enter");
    assert_eq!(*server.joined_as.borrow(), ["参加者E"]);
    // Nor during the call.
    click(cx, window, "more");
    assert!(is_shown(cx, window, "more-layout") && !is_shown(cx, window, "more-login"));
}

#[gpui_kit::test]
fn an_invited_person_logs_in_during_the_call(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.is_logged_in.set(false);
    let mac = Mac::new(cx);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, &server, &mac, prefill);
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("ゲスト"));
    click(cx, window, "more");
    click(cx, window, "more-login");
    assert!(is_shown(cx, window, "login-dialog") && mac.pages.borrow().is_empty());
    click(cx, window, "login-browser");
    assert_eq!(mac.pages.borrow().len(), 1);
    assert!(is_shown(cx, window, "login-state"));
    // Whoever closes the dialog does not want it any more.
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "login-dialog") && !server.waits_for_browser());

    click(cx, window, "more");
    click(cx, window, "more-login");
    server.fails(Question::Identify, Failure::Unreachable);
    log_in_by_browser(cx, window, &server);
    assert!(is_shown(cx, window, "dialog-problem"));
    server.answers_again(Question::Identify);
    click(cx, window, "identify-again");
    assert!(!is_shown(cx, window, "login-dialog"));
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("共同ホスト"));
    assert!(is_shown(cx, window, "record") && is_shown(cx, window, "leave"));
    assert_eq!(server.joined_as.borrow().len(), 1);
    click(cx, window, "more");
    assert!(!is_shown(cx, window, "more-login"));
}

#[gpui_kit::test]
fn an_account_without_a_place_stays_a_guest(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, &server, &mac, prefill);
    click(cx, window, "more");
    click(cx, window, "more-login");
    log_in_by_browser(cx, window, &server);
    let why = label(cx, window, "not-invited").unwrap();
    assert!(
        why.starts_with("参加者Aさんは、このミーティングに招待されていません。"),
        "{why}"
    );
    assert_eq!(
        label(cx, window, "login").as_deref(),
        Some("別のアカウントでログイン")
    );
    click(cx, window, "login-close");
    assert!(!is_shown(cx, window, "login-dialog") && is_shown(cx, window, "leave"));
}

/// 参加者E in the call, with a link and without a login. The account of this Mac is 参加者A.
fn open_as_guest(cx: &mut TestAppContext, server: &Rc<FakeServer>, mac: &Mac) -> AnyWindowHandle {
    server.is_logged_in.set(false);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: true,
        ..with_link()
    };
    let window = open_app(cx, server, mac, prefill);
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("ゲスト"));
    window
}

/// Replaces what is in the field.
fn type_into(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str, text: &str) {
    click(cx, window, id);
    press(cx, window, "cmd-a");
    type_text(cx, window, text);
}

/// What is in it, as a screen reader hears it.
fn value(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> String {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).value().unwrap_or_default().to_owned()
    })
    .unwrap()
}

fn problem_of(code: ErrorCode) -> Option<String> {
    Some(Failure::Refused(code).to_string())
}

#[gpui_kit::test]
fn an_address_and_a_password_are_enough(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    assert!(is_shown(cx, window, "email") && is_shown(cx, window, PASSWORD_FIELD));
    click(cx, window, "email");
    type_text(cx, window, " a@example.com ");
    // Return goes on to what is still empty.
    press(cx, window, "enter");
    assert!(has_focus(cx, window, PASSWORD_FIELD));
    assert_eq!(server.times(Question::LogIn), 0);
    type_text(cx, window, PASSWORD);
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(server.times(Question::LogIn), 1);
    // The person is already in the app.
    assert_eq!(mac.times_in_front.get(), 0);
    assert!(mac.pages.borrow().is_empty());
    let kept = mac.logins.kept();
    assert!(kept.login.is_some() && kept.mark.is_some());

    click(cx, window, "account");
    click(cx, window, "logout");
    let kept = mac.logins.kept();
    assert!(kept.login.is_none() && kept.mark.is_some());
    // The form is a new one.
    assert_eq!(value(cx, window, "email"), "");
    click(cx, window, "email");
    type_text(cx, window, "a@example.com");
    click(cx, window, "log-in");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, PASSWORD_FIELD));
    assert_eq!(server.times(Question::LogIn), 1);
}

#[gpui_kit::test]
fn both_fields_have_to_be_filled_in(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "log-in");
    assert_eq!(
        label(cx, window, "missing").as_deref(),
        Some("入力してください。")
    );
    assert!(has_focus(cx, window, "email"));
    // As soon as somebody types it is no longer true.
    type_text(cx, window, "  ");
    assert!(!is_shown(cx, window, "missing"));
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "email"));
    // The server takes no longer ones.
    type_into(cx, window, "email", &"a".repeat(300));
    assert_eq!(value(cx, window, "email").len(), 254);
    click(cx, window, "log-in");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, PASSWORD_FIELD));
    type_text(cx, window, "x");
    assert!(!is_shown(cx, window, "missing"));
    assert_eq!(server.times(Question::LogIn), 0);
}

#[gpui_kit::test]
fn the_keyboard_reaches_everything_on_the_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
    let order = [
        "brand",
        "by-link",
        // The two fields.
        "",
        "",
        "password-eye",
        "log-in",
        "login-browser",
        "source",
    ];
    assert_eq!(walk(cx, window, &["tab"; 8]), order);
}

#[gpui_kit::test]
fn whoever_mistypes_can_correct_it(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, "seven grey geese");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "login-problem").as_deref(),
        Some("メールアドレスかパスワードが違います。")
    );
    assert!(!is_shown(cx, window, "browser-problem") && !mac.keeps_a_login());

    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    let too_many = Failure::Refused(ErrorCode::TooManyAttempts);
    for failure in [too_many, Failure::Unreachable] {
        server.fails(Question::LogIn, failure.clone());
        click(cx, window, "log-in");
        assert_eq!(
            label(cx, window, "login-problem"),
            Some(failure.to_string())
        );
    }
    // What was typed is still there.
    server.answers_again(Question::LogIn);
    click(cx, window, "log-in");
    assert!(is_shown(cx, window, "home-page"));
}

#[gpui_kit::test]
fn whichever_way_is_done_first_counts(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    for is_browser_first in [true, false] {
        server.is_logged_in.set(false);
        let mac = Mac::new(cx);
        let window = open_app(cx, &server, &mac, Prefill::default());
        type_into(cx, window, "email", "a@example.com");
        type_into(cx, window, PASSWORD_FIELD, PASSWORD);
        click(cx, window, "login-browser");
        assert!(is_shown(cx, window, "login-state") && is_shown(cx, window, "log-in"));
        if is_browser_first {
            server.never_answers(Question::LogIn);
            click(cx, window, "log-in");
            assert_eq!(
                label(cx, window, "log-in").as_deref(),
                Some("確認しています…")
            );
            // It waits for the answer to the first one.
            let asked = server.times(Question::LogIn);
            press(cx, window, "enter");
            click(cx, window, "log-in");
            assert_eq!(server.times(Question::LogIn), asked);
            server.browser_logs_in();
            server.answers_again(Question::LogIn);
        } else {
            click(cx, window, "log-in");
        }
        assert!(is_shown(cx, window, "home-page"));
        assert!(!server.waits_for_browser());
        assert_eq!(mac.times_in_front.get(), usize::from(is_browser_first));
    }
}

#[gpui_kit::test]
fn whoever_was_slower_hears_nothing_of_it(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    server.fails(Question::LogIn, Failure::OtherLogin);
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    click(cx, window, "log-in");
    assert!(!is_shown(cx, window, "login-problem"));
    click(cx, window, "login-browser");
    server.browser_fails(Failure::OtherLogin);
    assert!(is_shown(cx, window, "login-browser") && !is_shown(cx, window, "browser-problem"));
}

#[gpui_kit::test]
fn where_no_password_is_typed_there_is_the_browser(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    let mut mac = Mac::new(cx);
    mac.outside.secrets = Secrets::InTheBrowser;
    let window = open_app(cx, &server, &mac, Prefill::default());
    assert!(!is_shown(cx, window, "email") && !is_shown(cx, window, "log-in"));
    server.fails(Question::StartLogin, Failure::Unreachable);
    click(cx, window, "login-browser");
    assert_eq!(
        label(cx, window, "browser-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::StartLogin);
    log_in_by_browser(cx, window, &server);
    assert!(is_shown(cx, window, "home-page"));
}

#[gpui_kit::test]
fn whoever_was_invited_becomes_that_with_a_password(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let mac = Mac::new(cx);
    let window = open_as_guest(cx, &server, &mac);
    click(cx, window, "more");
    click(cx, window, "more-login");
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, "seven grey geese");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "login-problem"),
        problem_of(ErrorCode::LoginFailed)
    );
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    server.never_answers(Question::Identify);
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "identifying").as_deref(),
        Some("確認しています…")
    );
    // The keyboard does not fall out of the dialog.
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "login-dialog"));
    assert!(mac.keeps_a_login());
}

#[gpui_kit::test]
fn escape_closes_the_dialog_from_every_field(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let mac = Mac::new(cx);
    let window = open_as_guest(cx, &server, &mac);
    for field in ["email", PASSWORD_FIELD] {
        click(cx, window, "more");
        click(cx, window, "more-login");
        assert_eq!(value(cx, window, "email"), "");
        click(cx, window, field);
        type_text(cx, window, "a");
        press(cx, window, "escape");
        assert!(!is_shown(cx, window, "login-dialog") && is_shown(cx, window, "leave"));
    }
    assert_eq!(server.times(Question::LogIn), 0);
}

#[gpui_kit::test]
fn a_password_that_is_on_its_way_still_counts(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let mac = Mac::new(cx);
    let window = open_as_guest(cx, &server, &mac);
    click(cx, window, "more");
    click(cx, window, "more-login");
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    server.never_answers(Question::LogIn);
    press(cx, window, "enter");
    click(cx, window, "close-dialog");
    assert!(!is_shown(cx, window, "login-dialog"));
    server.password_was_right();
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("共同ホスト"));
    assert!(mac.keeps_a_login());
}

#[gpui_kit::test]
fn a_stranger_can_take_another_account(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let mac = Mac::new(cx);
    let window = open_as_guest(cx, &server, &mac);
    click(cx, window, "more");
    click(cx, window, "more-login");
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "not-invited"));
    click(cx, window, "login");
    assert!(!is_shown(cx, window, "not-invited"));
    // It is another form.
    assert_eq!(value(cx, window, "email"), "");
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    server.never_answers(Question::Identify);
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "identifying"));
    // The host puts the account on the list meanwhile.
    server.set_role(Role::Invited);
    assert_eq!(
        label(cx, window, "own-role").as_deref(),
        Some("招待メンバー")
    );
}

/// Another device has ended it. The account still has its place in the meeting.
#[gpui_kit::test]
fn whoever_lost_their_login_during_the_call_is_no_stranger(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_call(cx, &server);
    server.is_logged_in.set(false);
    // The call hears of it at once, and the app does not.
    server.set_role(Role::Host);
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("ゲスト"));
    assert!(mac.keeps_a_login());
    click(cx, window, "more");
    click(cx, window, "more-login");
    assert!(!is_shown(cx, window, "not-invited") && is_shown(cx, window, "email"));
    assert!(!mac.keeps_a_login());
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "login-dialog"));
    assert_eq!(label(cx, window, "own-role").as_deref(), Some("ホスト"));
}

#[gpui_kit::test]
fn only_the_server_knows_who_is_a_stranger(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_call(cx, &server);
    for question in [Question::Identify, Question::Account] {
        server.fails(question, Failure::Unreachable);
        click(cx, window, "more");
        click(cx, window, "more-login");
        assert_eq!(
            label(cx, window, "dialog-problem"),
            Some(Failure::Unreachable.to_string())
        );
        server.answers_again(question);
        click(cx, window, "identify-again");
        assert!(is_shown(cx, window, "not-invited"));
        click(cx, window, "login-close");
        assert!(!is_shown(cx, window, "login-dialog"));
    }
}

#[gpui_kit::test]
fn logging_out_in_another_window_leads_to_the_form(cx: &mut TestAppContext) {
    for step in ["not-invited", "identifying", "dialog-problem"] {
        let server = FakeServer::new(Role::Guest);
        server.is_logged_in.set(true);
        let mac = Mac::with_login(cx);
        let shared = cx.update(|cx| shared(&server, &mac, cx));
        let login = shared.login.clone();
        let start = Prefill {
            join_when_ready: true,
            ..with_link()
        };
        let (window, _app) = open(cx, |window, cx| {
            cx.new(|cx| AppView::new(shared, start, window, cx))
        });
        cx.simulate_window_resize(window, size(px(1440.), px(900.)));
        match step {
            "identifying" => server.never_answers(Question::Identify),
            "dialog-problem" => server.fails(Question::Identify, Failure::Unreachable),
            _ => {}
        }
        click(cx, window, "more");
        click(cx, window, "more-login");
        assert!(is_shown(cx, window, step), "{step}");
        login.update(cx, |login, cx| login.log_out(cx));
        assert!(!is_shown(cx, window, step), "{step}");
        assert!(is_shown(cx, window, "email"), "{step}");
    }
}

#[gpui_kit::test]
fn logging_in_before_joining_brings_the_name_and_the_role(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.is_logged_in.set(false);
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, with_link());
    click(cx, window, "login");
    assert!(is_shown(cx, window, "login-dialog"));
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    server.fails(Question::Invite, Failure::Unreachable);
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "dialog-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::Invite);
    click(cx, window, "identify-again");
    assert!(!is_shown(cx, window, "login-dialog"));
    // The page itself has not got an answer either, and asks again by itself.
    wait(cx, 10);
    assert_eq!(
        label(cx, window, "logged-in-as").as_deref(),
        Some("参加者Aさんでログイン中")
    );
}
