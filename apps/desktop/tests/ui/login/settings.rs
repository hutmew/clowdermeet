//! The own settings: the name, the password, and where the account is logged in.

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
    click(cx, window, "save-name");
    assert_eq!(
        label(cx, window, "name-problem").as_deref(),
        Some("この名前はほかの人が使っています。別の名前にしてください。")
    );
    assert_eq!(value(cx, window, "own-name"), "参加者B");
    server.fails(Question::Rename, Failure::Unreachable);
    click(cx, window, "save-name");
    assert_eq!(
        label(cx, window, "name-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::Rename);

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
}
