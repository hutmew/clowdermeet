//! The own settings: the name, the address, the password, and where the account is logged in.

use clowdermeet_desktop::api::Wait;
use clowdermeet_desktop::ui::words::account::own as words;
use clowdermeet_desktop::ui::words::registering::{code, start, too_often_without_mail};
use clowdermeet_protocol::{LoginEntry, LoginKind};

use super::*;
use crate::support::fake::login_entry;

const CURRENT: &str = "現在のパスワード";
const NEW: &str = "新しいパスワード";

/// 参加者A is logged in here, in a browser and on another Mac.
fn open_settings(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    let another = LoginEntry {
        label: "Safari / iPhone".into(),
        ..login_entry("phone", LoginKind::Browser)
    };
    server.logins.borrow_mut().push(another);
    let (window, mac) = open_home(cx, server);
    all_in_sight(cx, window);
    click(cx, window, "account");
    click(cx, window, "settings");
    assert_eq!(label(cx, window, "title").as_deref(), Some("設定"));
    (window, mac)
}

fn all_in_sight(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.simulate_window_resize(window, size(px(1440.), px(1600.)));
}

fn change_password(cx: &mut TestAppContext, window: AnyWindowHandle, current: &str, new: &str) {
    type_into(cx, window, CURRENT, current);
    type_into(cx, window, NEW, new);
    press(cx, window, "enter");
}

/// Opens the dialog for another address, types both, and sends them.
fn ask_for_another(cx: &mut TestAppContext, window: AnyWindowHandle, email: &str, password: &str) {
    click(cx, window, "change-email");
    assert!(is_shown(cx, window, "email-dialog"));
    type_address_and_password(cx, window, email, password);
}

fn type_address_and_password(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    email: &str,
    password: &str,
) {
    type_into(cx, window, "new-email", email);
    // The page below has a field with the same name.
    press(cx, window, "tab");
    press(cx, window, "cmd-a");
    type_text(cx, window, password);
    press(cx, window, "enter");
}

fn own_email(cx: &mut TestAppContext, window: AnyWindowHandle) -> String {
    label(cx, window, "own-email").unwrap()
}

/// Before that nobody gets a new password by mail.
#[gpui_kit::test]
fn the_own_address_is_proven_with_a_code(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().email_proven = false;
    let (window, _mac) = open_settings(cx, &server);
    assert_eq!(own_email(cx, window), "a@example.com 未確認");
    let too_often = Failure::TooOften { wait_seconds: 50 };
    server.fails(Question::StartNewEmail, too_often.clone());
    click(cx, window, "prove-email");
    assert_eq!(
        label(cx, window, "email-problem"),
        Some(too_often.to_string())
    );
    assert!(!is_shown(cx, window, "email-dialog"));

    server.answers_again(Question::StartNewEmail);
    click(cx, window, "prove-email");
    assert!(!is_shown(cx, window, "email-problem"));
    assert_eq!(
        label(cx, window, "email-sent"),
        Some(code::sent_to("a@example.com"))
    );
    assert_eq!(server.mails.borrow()[0].to, "a@example.com");
    // The one who logs in here may be somebody else than the one who reads the mails.
    assert!(!is_shown(cx, window, "new-email"));
    assert!(has_focus(cx, window, "code"));
    type_text(cx, window, "99999999");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "code-problem"),
        problem_of(ErrorCode::CodeWrong)
    );
    assert!(!server.account.borrow().email_proven);
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "email-dialog") && has_focus(cx, window, "prove-email"));
    assert_eq!(own_email(cx, window), "a@example.com 未確認");

    click(cx, window, "prove-email");
    type_text(cx, window, &server.last_code());
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "email-dialog") && !is_shown(cx, window, "prove-email"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some(words::EMAIL_PROVEN)
    );
    assert_eq!(own_email(cx, window), "a@example.com");
    assert!(server.account.borrow().email_proven);
}

/// The next mail could only be asked for a minute later.
#[gpui_kit::test]
fn a_click_beside_it_leaves_the_code_of_the_mail_where_it_is(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().email_proven = false;
    let (window, _mac) = open_settings(cx, &server);
    click(cx, window, "prove-email");
    click_beside(cx, window);
    assert!(is_shown(cx, window, "email-sent"));
    click(cx, window, "close-dialog");
    assert!(!is_shown(cx, window, "email-dialog"));

    // Before that there is nothing to lose.
    click(cx, window, "change-email");
    click_beside(cx, window);
    assert!(!is_shown(cx, window, "email-dialog"));
    ask_for_another(cx, window, "aa@example.com", PASSWORD);
    click_beside(cx, window);
    assert!(is_shown(cx, window, "email-sent"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "email-dialog"));
}

#[gpui_kit::test]
fn only_a_server_with_mail_can_prove_an_address(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().email_proven = false;
    server.sends_mail.set(false);
    let (window, _mac) = open_settings(cx, &server);
    assert_eq!(own_email(cx, window), "a@example.com 未確認");
    assert!(!is_shown(cx, window, "prove-email") && is_shown(cx, window, "change-email"));

    // Nor if nobody knows whether it has any.
    server.sends_mail.set(true);
    server.fails(Question::LoginOptions, Failure::Unreachable);
    click(cx, window, "home");
    click(cx, window, "account");
    click(cx, window, "settings");
    assert!(!is_shown(cx, window, "prove-email") && is_shown(cx, window, "change-email"));
}

/// Whoever finds this Mac open does not get the account by that, and the old address counts until the code is there.
#[gpui_kit::test]
fn another_address_needs_the_password_and_the_code(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    click(cx, window, "change-email");
    assert!(has_focus(cx, window, "new-email"));
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "new-email"));
    type_text(cx, window, "aa@example.com");
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing") && !has_focus(cx, window, "new-email"));
    assert_eq!(server.times(Question::StartNewEmail), 0);

    for (email, password, why) in [
        ("aa@", PASSWORD, start::NO_ADDRESS),
        ("参加者@example.com", PASSWORD, start::NOT_ASCII),
        ("aa@example.com", "seven grey geese", words::WRONG_CURRENT),
    ] {
        type_address_and_password(cx, window, email, password);
        assert_eq!(label(cx, window, "dialog-problem").as_deref(), Some(why));
    }
    assert!(server.mails.borrow().is_empty());

    type_address_and_password(cx, window, " aa@example.com ", PASSWORD);
    assert_eq!(
        label(cx, window, "email-sent"),
        Some(words::sent_to_new_email("aa@example.com"))
    );
    assert_eq!(server.mails.borrow()[0].to, "aa@example.com");
    assert_eq!(own_email(cx, window), "a@example.com");
    assert_eq!(server.account.borrow().email, "a@example.com");
    type_text(cx, window, "0000 0001");
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "email-dialog") && has_focus(cx, window, "change-email"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some(words::EMAIL_CHANGED)
    );
    assert_eq!(own_email(cx, window), "aa@example.com");
    assert_eq!(server.account.borrow().email, "aa@example.com");
}

#[gpui_kit::test]
fn an_address_that_came_to_nothing_can_be_typed_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    // Only whoever reads the mails there learns that somebody has it already.
    ask_for_another(cx, window, "b@example.com", PASSWORD);
    assert!(is_shown(cx, window, "email-sent"));
    type_text(cx, window, &server.last_code());
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "dialog-problem").as_deref(),
        Some(words::EMAIL_REFUSED)
    );
    assert!(has_focus(cx, window, "new-email") && !is_shown(cx, window, "email-sent"));
    assert_eq!(value(cx, window, "new-email"), "b@example.com");
    assert_eq!(own_email(cx, window), "a@example.com");

    // The password is not there any more.
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing"));
    type_address_and_password(cx, window, "aa@example.com", PASSWORD);
    server.forgets_proofs();
    type_text(cx, window, &server.last_code());
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "dialog-problem").as_deref(),
        Some(code::TOO_LATE)
    );
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "email-dialog"));
    assert_eq!(server.account.borrow().email, "a@example.com");
}

/// The dialog has no step to which it could go back.
#[gpui_kit::test]
fn the_page_says_when_the_own_address_could_not_be_proven(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().email_proven = false;
    let (window, _mac) = open_settings(cx, &server);
    click(cx, window, "prove-email");
    server.forgets_proofs();
    type_text(cx, window, &server.last_code());
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "email-dialog"));
    assert_eq!(
        label(cx, window, "email-problem").as_deref(),
        Some(code::TOO_LATE)
    );
    assert!(has_focus(cx, window, "prove-email"));
    click(cx, window, "prove-email");
    assert!(!is_shown(cx, window, "email-problem") && is_shown(cx, window, "email-sent"));
}

#[gpui_kit::test]
fn without_mail_another_address_counts_at_once(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.sends_mail.set(false);
    let (window, _mac) = open_settings(cx, &server);
    let wait_seconds = 3600;
    server.fails(Question::StartNewEmail, Failure::TooOften { wait_seconds });
    ask_for_another(cx, window, "aa@example.com", PASSWORD);
    assert_eq!(
        label(cx, window, "dialog-problem").as_deref(),
        Some(too_often_without_mail(Wait::Hour))
    );
    server.answers_again(Question::StartNewEmail);
    // Somebody has it already, which this server says at once.
    type_address_and_password(cx, window, "b@example.com", PASSWORD);
    assert_eq!(
        label(cx, window, "dialog-problem").as_deref(),
        Some(words::EMAIL_REFUSED)
    );
    type_address_and_password(cx, window, "aa@example.com", PASSWORD);
    assert!(!is_shown(cx, window, "email-dialog"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some(words::EMAIL_CHANGED)
    );
    assert_eq!(own_email(cx, window), "aa@example.com 未確認");
    assert!(server.mails.borrow().is_empty());
}

/// The server has the new address then, whoever looks at the dialog.
#[gpui_kit::test]
fn a_new_address_counts_also_when_the_dialog_is_closed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    ask_for_another(cx, window, "aa@example.com", PASSWORD);
    server.holds_back(Question::FinishNewEmail);
    type_text(cx, window, &server.last_code());
    press(cx, window, "enter");
    click(cx, window, "close-dialog");
    assert!(!is_shown(cx, window, "email-dialog"));
    assert_eq!(own_email(cx, window), "a@example.com");
    server.lets_go();
    assert_eq!(own_email(cx, window), "aa@example.com");
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some(words::EMAIL_CHANGED)
    );
}

/// The answer belongs to whoever was logged in when it was asked for.
#[gpui_kit::test]
fn a_late_answer_logs_nobody_in_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_settings(cx, &server);
    ask_for_another(cx, window, "aa@example.com", PASSWORD);
    server.holds_back(Question::FinishNewEmail);
    type_text(cx, window, &server.last_code());
    press(cx, window, "enter");
    press(cx, window, "escape");
    click(cx, window, "account");
    click(cx, window, "logout");
    assert!(is_shown(cx, window, "login-page") && !mac.keeps_a_login());
    server.lets_go();
    assert!(is_shown(cx, window, "login-page") && !is_shown(cx, window, "account"));
    assert!(!mac.keeps_a_login() && !is_shown(cx, window, "toast"));
}

#[gpui_kit::test]
fn whoever_has_forgotten_the_password_gets_a_new_one(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    click(cx, window, "forgot");
    assert_eq!(value(cx, window, "forgot-email"), "a@example.com");
    click(cx, window, "home");
    click(cx, window, "account");
    click(cx, window, "settings");
    click(cx, window, "change-email");
    click(cx, window, "email-forgot");
    assert!(!is_shown(cx, window, "email-dialog"));
    assert_eq!(value(cx, window, "forgot-email"), "a@example.com");
}

#[gpui_kit::test]
fn another_name_is_there_at_once(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_settings(cx, &server);
    assert_eq!(value(cx, window, "own-name"), "参加者A");
    assert_eq!(
        label(cx, window, "own-email").as_deref(),
        Some("a@example.com")
    );
    type_into(cx, window, "own-name", " 参加者F ");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("名前を変更しました。")
    );
    assert_eq!(value(cx, window, "own-name"), "参加者F");
    assert_eq!(
        label(cx, window, "account").as_deref(),
        Some("アカウント：参加者F")
    );
    // The next start begins with it.
    let kept = mac.logins.kept().login.unwrap();
    assert_eq!(kept.name, "参加者F");
}

#[gpui_kit::test]
fn a_name_that_is_refused_stays_in_the_field(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    type_into(cx, window, "own-name", "参加者B");
    server.fails(Question::Rename, Failure::Unreachable);
    click(cx, window, "save-name");
    assert_eq!(
        label(cx, window, "name-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert_eq!(value(cx, window, "own-name"), "参加者B");
    // Somebody else has this name, and may.
    server.answers_again(Question::Rename);
    click(cx, window, "save-name");
    assert!(!is_shown(cx, window, "name-problem"));
    assert_eq!(server.account.borrow().display_name, "参加者B");

    let asked = server.times(Question::Rename);
    type_into(cx, window, "own-name", "  ");
    click(cx, window, "save-name");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "own-name"));
    assert_eq!(server.times(Question::Rename), asked);
    // The server takes no longer ones.
    type_into(cx, window, "own-name", &"あ".repeat(70));
    click(cx, window, "save-name");
    assert_eq!(server.account.borrow().display_name, "あ".repeat(64));
    assert!(!is_shown(cx, window, "name-problem"));
}

/// While the app was open. It starts with what it knew the last time.
#[gpui_kit::test]
fn what_an_administrator_has_changed_is_there(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_home(cx, &server);
    server.account.borrow_mut().display_name = "参加者F".into();
    server.account.borrow_mut().email = "f@example.com".into();
    click(cx, window, "account");
    click(cx, window, "settings");
    assert_eq!(value(cx, window, "own-name"), "参加者F");
    assert_eq!(
        label(cx, window, "own-email").as_deref(),
        Some("f@example.com")
    );
    assert_eq!(
        label(cx, window, "account").as_deref(),
        Some("アカウント：参加者F")
    );
}

#[gpui_kit::test]
fn another_password_ends_the_other_logins(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_settings(cx, &server);
    change_password(cx, window, PASSWORD, "nine quiet otters");
    assert_eq!(
        label(cx, window, "password-changed").as_deref(),
        Some("パスワードを変更しました。ほかの端末はすべてログアウトしました。")
    );
    assert_eq!(*server.password.borrow(), "nine quiet otters");
    assert!(is_shown(cx, window, "entry-app") && !is_shown(cx, window, "entry-browser"));
    assert!(!is_shown(cx, window, "end-others"));
    // This page stays, and this Mac stays logged in.
    assert!(is_shown(cx, window, "settings-page") && mac.keeps_a_login());

    // Nothing is left in the fields.
    click(cx, window, "change-password");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, CURRENT));
    type_text(cx, window, "nine quiet otters");
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, NEW));
    assert_eq!(server.times(Question::ChangePassword), 1);
}

#[gpui_kit::test]
fn a_refused_password_says_what_is_wrong(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    let weak = problem_of(ErrorCode::WeakPassword).unwrap();
    for (current, new, why) in [
        (
            "seven grey geese",
            "nine quiet otters",
            "現在のパスワードが違います。",
        ),
        (
            PASSWORD,
            "nine otters",
            "パスワードは15文字以上にしてください。",
        ),
        (PASSWORD, "aaaaaaaaaaaaaaaaaaaa", &*weak),
    ] {
        change_password(cx, window, current, new);
        assert_eq!(label(cx, window, "password-problem").as_deref(), Some(why));
        assert!(!is_shown(cx, window, "password-changed"));
    }
    server.fails(
        Question::ChangePassword,
        Failure::Refused(ErrorCode::TooManyAttempts),
    );
    change_password(cx, window, PASSWORD, "nine quiet otters");
    assert_eq!(
        label(cx, window, "password-problem"),
        problem_of(ErrorCode::TooManyAttempts)
    );
    // Both are still there, and only one is on its way.
    server.never_answers(Question::ChangePassword);
    let asked = server.times(Question::ChangePassword);
    click(cx, window, "change-password");
    click(cx, window, "change-password");
    assert_eq!(server.times(Question::ChangePassword), asked + 1);
    assert!(!is_shown(cx, window, "password-problem"));
    assert_eq!(*server.password.borrow(), PASSWORD);
}

#[gpui_kit::test]
fn a_login_can_be_ended_from_here(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    assert!(!is_shown(cx, window, "end-app"));
    assert_eq!(
        label(cx, window, "end-browser").as_deref(),
        Some("Chrome / macOSをログアウトさせる")
    );
    let line = label(cx, window, "entry-browser").unwrap();
    assert!(line.starts_with("Chrome / macOS 最終利用 "), "{line}");

    server.fails(Question::EndLogin, Failure::Unreachable);
    click(cx, window, "end-browser");
    assert_eq!(
        label(cx, window, "list-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::EndLogin);
    click(cx, window, "end-browser");
    assert!(!is_shown(cx, window, "list-problem") && !is_shown(cx, window, "entry-browser"));
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("ログアウトさせました。")
    );
    // The keyboard goes on from the line that is gone.
    assert!(has_focus(cx, window, "end-phone"));

    // This one has ended by itself meanwhile.
    server.logins.borrow_mut().retain(|login| login.current);
    click(cx, window, "end-phone");
    assert!(!is_shown(cx, window, "entry-phone") && !is_shown(cx, window, "list-problem"));
    assert!(has_focus(cx, window, "list-title") && !is_shown(cx, window, "end-others"));
}

#[gpui_kit::test]
fn all_other_logins_end_only_after_a_question(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_settings(cx, &server);
    click(cx, window, "end-others");
    assert!(is_shown(cx, window, "end-others-question"));
    assert_eq!(
        label(cx, window, "question-text").as_deref(),
        Some(words::END_OTHERS_TEXT)
    );
    click(cx, window, "end-others-cancel");
    assert!(!is_shown(cx, window, "end-others-question") && has_focus(cx, window, "end-others"));
    assert_eq!(server.times(Question::EndOtherLogins), 0);

    server.fails(Question::EndOtherLogins, Failure::Unreachable);
    click(cx, window, "end-others");
    click(cx, window, "end-others-confirm");
    assert_eq!(
        label(cx, window, "dialog-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::EndOtherLogins);
    click(cx, window, "end-others-confirm");
    assert!(!is_shown(cx, window, "end-others-question") && !is_shown(cx, window, "entry-browser"));
    assert!(is_shown(cx, window, "entry-app") && is_shown(cx, window, "toast"));
    // The button is gone with them.
    assert!(!is_shown(cx, window, "end-others") && has_focus(cx, window, "list-title"));
}

#[gpui_kit::test]
fn the_settings_wait_for_the_server(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.fails(Question::Logins, Failure::Unreachable);
    let (window, _mac) = open_home(cx, &server);
    all_in_sight(cx, window);
    click(cx, window, "account");
    click(cx, window, "settings");
    assert!(is_shown(cx, window, "page-error") && !is_shown(cx, window, "own-name"));
    server.never_answers(Question::Logins);
    click(cx, window, "reload");
    assert!(is_shown(cx, window, "page-loading"));
    server.answers_again(Question::Logins);
    click(cx, window, "account");
    click(cx, window, "settings");
    assert!(is_shown(cx, window, "own-name"));

    // What is there stays when only the new list does not come.
    server.fails(Question::Logins, Failure::Unreachable);
    click(cx, window, "end-browser");
    assert!(is_shown(cx, window, "own-name") && is_shown(cx, window, "toast"));
}

#[gpui_kit::test]
fn whoever_was_logged_out_elsewhere_logs_in_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_settings(cx, &server);
    server.is_logged_in.set(false);
    click(cx, window, "save-name");
    assert_eq!(
        label(cx, window, "login-ended"),
        problem_of(ErrorCode::LoginRequired)
    );
    assert!(!mac.keeps_a_login());
    type_into(cx, window, "email", "a@example.com");
    type_into(cx, window, PASSWORD_FIELD, PASSWORD);
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "settings-page"));
}

#[gpui_kit::test]
fn where_no_password_is_typed_it_is_changed_in_the_browser(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let mut mac = Mac::with_login(cx);
    mac.outside.secrets = Secrets::InTheBrowser;
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "account");
    click(cx, window, "settings");
    assert!(!is_shown(cx, window, CURRENT) && !is_shown(cx, window, "change-password"));
    server.fails(Question::WebAddress, Failure::Unreachable);
    click(cx, window, "password-on-the-web");
    assert_eq!(
        label(cx, window, "password-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::WebAddress);
    click(cx, window, "password-on-the-web");
    assert!(!is_shown(cx, window, "password-problem"));
    assert_eq!(*mac.pages.borrow(), ["https://meet.example.com/settings"]);
    // Another address needs it too.
    server.fails(Question::WebAddress, Failure::Unreachable);
    click(cx, window, "change-email");
    assert_eq!(
        label(cx, window, "email-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::WebAddress);
    click(cx, window, "change-email");
    assert!(!is_shown(cx, window, "email-problem") && !is_shown(cx, window, "email-dialog"));
    assert_eq!(mac.pages.borrow().len(), 2);
    assert!(mac.pages.borrow()[1] == mac.pages.borrow()[0]);
}

/// The code alone is enough for the own address.
#[gpui_kit::test]
fn the_own_address_is_proven_here_also_where_no_password_is_typed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().email_proven = false;
    let mut mac = Mac::with_login(cx);
    mac.outside.secrets = Secrets::InTheBrowser;
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "account");
    click(cx, window, "settings");
    click(cx, window, "prove-email");
    type_text(cx, window, &server.last_code());
    press(cx, window, "enter");
    assert_eq!(own_email(cx, window), "a@example.com");
    assert!(mac.pages.borrow().is_empty());
}
