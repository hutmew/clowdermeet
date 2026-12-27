//! The administration of the accounts.

use gpui_kit::{ScrollDelta, point};

use super::*;
use crate::support::fake::{managed, person};

/// 参加者A is an administrator. Of the others, 参加者C has no password and 参加者D is stopped.
fn open_accounts(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> (AnyWindowHandle, Mac) {
    server.account.borrow_mut().is_admin = true;
    for account in &mut *server.others.borrow_mut() {
        account.has_password = account.display_name == "参加者B";
        account.disabled = account.display_name == "参加者D";
    }
    let (window, mac) = open_home(cx, server);
    // All of the page is in sight.
    cx.simulate_window_resize(window, size(px(1440.), px(1600.)));
    click(cx, window, "account");
    click(cx, window, "accounts");
    (window, mac)
}

/// Opens the menu of an account and says what is in it.
fn open_menu(cx: &mut TestAppContext, window: AnyWindowHandle, button: &'static str) -> String {
    click(cx, window, button);
    let choices = ["password-link", "edit", "resume", "stop"];
    let shown = choices.into_iter().filter(|id| is_shown(cx, window, id));
    shown.collect::<Vec<_>>().join(" ")
}

fn choose(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    button: &'static str,
    choice: &'static str,
) {
    click(cx, window, button);
    click(cx, window, choice);
}

#[gpui_kit::test]
fn a_new_account_comes_with_its_link(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_accounts(cx, &server);
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some("アカウント管理")
    );
    click(cx, window, "create-account");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "new-email"));
    type_text(cx, window, "e@example.com");
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "new-name"));
    assert_eq!(server.times(Question::CreateAccount), 0);
    type_text(cx, window, "参加者B");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "create-problem").as_deref(),
        Some("同じメールアドレスか名前のアカウントがあります。")
    );
    assert_eq!(value(cx, window, "new-email"), "e@example.com");

    type_into(cx, window, "new-name", " 参加者E ");
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "create-problem"));
    assert_eq!(
        value(cx, window, "new-email") + &value(cx, window, "new-name"),
        ""
    );
    assert_eq!(
        label(cx, window, "account-new-account-3").as_deref(),
        Some("参加者E パスワード未設定 e@example.com")
    );
    // The link is ready to be copied, by the keyboard too.
    let link = "https://meet.example.com/password#new-account-3";
    assert_eq!(value(cx, window, "account-link"), link);
    assert_eq!(
        label(cx, window, "account-link").as_deref(),
        Some("参加者Eさんのパスワード設定用リンク")
    );
    assert!(has_focus(cx, window, "account-link"));
    click(cx, window, "copy-link");
    assert_eq!(*mac.copied.borrow(), [link]);
    assert_eq!(
        label(cx, window, "toast").as_deref(),
        Some("リンクをコピーしました")
    );
    // The next link takes its place.
    choose(cx, window, "more-account-c", "password-link");
    assert_eq!(
        value(cx, window, "account-link"),
        "https://meet.example.com/password#account-c"
    );
}

#[gpui_kit::test]
fn one_account_is_made_at_a_time(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    type_into(cx, window, "new-email", "e@example.com");
    type_into(cx, window, "new-name", "参加者E");
    server.never_answers(Question::CreateAccount);
    click(cx, window, "create-account");
    assert_eq!(
        label(cx, window, "create-account").as_deref(),
        Some("作成しています…")
    );
    click(cx, window, "create-account");
    assert_eq!(server.times(Question::CreateAccount), 1);
}

/// Because that ends the password and the logins which are there.
#[gpui_kit::test]
fn a_link_for_somebody_with_a_password_needs_an_answer(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    choose(cx, window, "more-account-b", "password-link");
    assert!(is_shown(cx, window, "link-question"));
    click(cx, window, "account-cancel");
    assert!(!is_shown(cx, window, "link-question") && has_focus(cx, window, "more-account-b"));
    assert_eq!(server.times(Question::PasswordLink), 0);

    choose(cx, window, "more-account-b", "password-link");
    // As the server answers for an account that somebody has stopped meanwhile.
    let conflict = Failure::Refused(ErrorCode::Conflict);
    server.fails(Question::PasswordLink, conflict.clone());
    click(cx, window, "account-confirm");
    assert_eq!(
        label(cx, window, "dialog-problem"),
        Some(conflict.to_string())
    );
    server.answers_again(Question::PasswordLink);
    click(cx, window, "account-confirm");
    assert!(!is_shown(cx, window, "link-question"));
    assert_eq!(
        value(cx, window, "account-link"),
        "https://meet.example.com/password#account-b"
    );
    assert!(has_focus(cx, window, "account-link"));
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B パスワード未設定 b@example.com")
    );
}

#[gpui_kit::test]
fn a_link_for_somebody_without_a_password_comes_at_once(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    server.fails(Question::PasswordLink, Failure::Unreachable);
    choose(cx, window, "more-account-c", "password-link");
    assert!(!is_shown(cx, window, "link-question"));
    assert_eq!(
        label(cx, window, "list-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::PasswordLink);
    choose(cx, window, "more-account-c", "password-link");
    assert!(!is_shown(cx, window, "list-problem") && !is_shown(cx, window, "link-question"));
    assert!(is_shown(cx, window, "account-link"));

    // They have used it since the list was loaded, so there is a password to lose now.
    server.others.borrow_mut()[1].has_password = true;
    let made = server.times(Question::PasswordLink);
    choose(cx, window, "more-account-c", "password-link");
    assert!(is_shown(cx, window, "link-question"));
    assert_eq!(server.times(Question::PasswordLink), made);
}

#[gpui_kit::test]
fn nobody_can_lock_themselves_out(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    assert_eq!(
        label(cx, window, "account-account-a").as_deref(),
        Some("参加者A 管理者 a@example.com")
    );
    assert_eq!(open_menu(cx, window, "more-account-a"), "edit");
    press(cx, window, "escape");
    assert_eq!(
        open_menu(cx, window, "more-account-b"),
        "password-link edit stop"
    );
    press(cx, window, "escape");
    // Nobody could use a link to it.
    assert_eq!(open_menu(cx, window, "more-account-d"), "edit resume");
}

#[gpui_kit::test]
fn an_account_is_stopped_and_goes_on(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    choose(cx, window, "more-account-b", "stop");
    assert!(is_shown(cx, window, "stop-question"));
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "stop-question"));
    assert!(server.changed_accounts.borrow().is_empty());
    choose(cx, window, "more-account-b", "stop");
    server.fails(Question::ChangeAccount, Failure::Unreachable);
    click(cx, window, "account-confirm");
    assert!(is_shown(cx, window, "dialog-problem"));
    server.answers_again(Question::ChangeAccount);
    click(cx, window, "account-confirm");
    assert!(!is_shown(cx, window, "stop-question") && has_focus(cx, window, "more-account-b"));
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B 停止中 b@example.com")
    );

    server.fails(Question::ChangeAccount, Failure::Unreachable);
    choose(cx, window, "more-account-b", "resume");
    assert_eq!(
        label(cx, window, "list-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::ChangeAccount);
    choose(cx, window, "more-account-b", "resume");
    assert!(!is_shown(cx, window, "list-problem"));
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B b@example.com")
    );
    // Neither has changed the address or the name.
    for (_, change) in &*server.changed_accounts.borrow() {
        assert_eq!(
            (&*change.email, &*change.display_name),
            ("b@example.com", "参加者B")
        );
    }
}

#[gpui_kit::test]
fn an_account_gets_another_address_and_name(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_accounts(cx, &server);
    // It stays stopped.
    choose(cx, window, "more-account-d", "edit");
    assert_eq!(value(cx, window, "edit-email"), "d@example.com");
    assert_eq!(value(cx, window, "edit-name"), "参加者D");
    type_into(cx, window, "edit-name", "参加者B");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "dialog-problem").as_deref(),
        Some("同じメールアドレスか名前のアカウントがあります。")
    );
    type_into(cx, window, "edit-name", "参加者F");
    type_into(cx, window, "edit-email", "f@example.com");
    press(cx, window, "enter");
    assert!(!is_shown(cx, window, "edit-dialog") && has_focus(cx, window, "more-account-d"));
    assert_eq!(
        label(cx, window, "account-account-d").as_deref(),
        Some("参加者F パスワード未設定 停止中 f@example.com")
    );

    choose(cx, window, "more-account-a", "edit");
    type_into(cx, window, "edit-name", "  ");
    click(cx, window, "edit-save");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "edit-name"));
    type_into(cx, window, "edit-name", "参加者E");
    click(cx, window, "edit-save");
    // The own one stands in the bar too.
    assert_eq!(
        label(cx, window, "account").as_deref(),
        Some("アカウント：参加者E")
    );
    assert_eq!(mac.logins.kept().login.unwrap().name, "参加者E");
    choose(cx, window, "more-account-a", "edit");
    click(cx, window, "edit-cancel");
    assert!(!is_shown(cx, window, "edit-dialog"));
}

#[gpui_kit::test]
fn what_is_on_its_way_does_not_hold_up_the_next_question(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    server.never_answers(Question::ChangeAccount);
    choose(cx, window, "more-account-b", "stop");
    click(cx, window, "account-confirm");
    click(cx, window, "account-confirm");
    assert_eq!(server.times(Question::ChangeAccount), 1);
    press(cx, window, "escape");
    choose(cx, window, "more-account-c", "stop");
    assert!(is_shown(cx, window, "stop-question"));
    server.answers_again(Question::ChangeAccount);
    click(cx, window, "account-confirm");
    assert!(!is_shown(cx, window, "stop-question"));
}

#[gpui_kit::test]
fn whoever_loses_the_right_sees_no_accounts(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    choose(cx, window, "more-account-b", "stop");
    server.account.borrow_mut().is_admin = false;
    click(cx, window, "account-confirm");
    assert!(is_shown(cx, window, "page-forbidden") && !is_shown(cx, window, "stop-question"));
    assert!(!is_shown(cx, window, "account-list"));
    click(cx, window, "account");
    assert!(is_shown(cx, window, "settings") && !is_shown(cx, window, "accounts"));
}

#[gpui_kit::test]
fn the_accounts_wait_for_the_server(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.fails(Question::Accounts, Failure::Unreachable);
    let (window, _mac) = open_accounts(cx, &server);
    assert!(is_shown(cx, window, "page-error"));
    server.never_answers(Question::Accounts);
    click(cx, window, "reload");
    assert!(is_shown(cx, window, "page-loading"));
    server.answers_again(Question::Accounts);
    click(cx, window, "account");
    click(cx, window, "accounts");
    assert!(is_shown(cx, window, "account-list"));

    server.is_logged_in.set(false);
    choose(cx, window, "more-account-d", "resume");
    assert!(is_shown(cx, window, "login-ended"));
}

#[gpui_kit::test]
fn the_last_of_many_accounts_can_be_reached(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let more = (1..=296).map(|number| managed(person(&format!("f-{number}"))));
    server.others.borrow_mut().extend(more);
    let (window, _mac) = open_accounts(cx, &server);
    cx.simulate_window_resize(window, size(px(640.), px(480.)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let far = ScrollDelta::Pixels(point(px(0.), px(-100_000.)));
        window.scroll("accounts-page", far, cx);
    })
    .unwrap();
    assert!(is_visible(cx, window, "more-account-f-296"));
    choose(cx, window, "more-account-f-296", "password-link");
    // The link stands far above it.
    assert!(is_visible(cx, window, "account-link"));
    assert_eq!(
        value(cx, window, "account-link"),
        "https://meet.example.com/password#account-f-296"
    );
}
