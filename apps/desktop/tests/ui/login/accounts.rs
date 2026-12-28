//! The administration: who may register, the links for it, and the accounts.

use clowdermeet_desktop::backend::AccountChange;
use clowdermeet_desktop::ui::words::LINK_COPIED;
use clowdermeet_desktop::ui::words::account::{managed as words, own};
use clowdermeet_desktop::ui::words::registering::{links, who};
use clowdermeet_protocol::{
    MAX_DOMAINS, MAX_REGISTRATION_LINKS, RegistrationLinkEntry, WhoMayRegister,
};
use gpui_kit::{ScrollDelta, point};

use super::*;
use crate::support::fake::registering::{registration_link, registration_link_entry};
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
    cx.simulate_window_resize(window, size(px(1440.), px(2400.)));
    click(cx, window, "account");
    click(cx, window, "accounts");
    (window, mac)
}

/// Opens the menu of an account and says what is in it.
fn open_menu(cx: &mut TestAppContext, window: AnyWindowHandle, button: &'static str) -> String {
    click(cx, window, button);
    let choices = ["make-administrator", "take-role-away", "resume", "stop"];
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
fn nobody_can_lock_themselves_out(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    assert_eq!(
        label(cx, window, "title").as_deref(),
        Some("アカウント管理")
    );
    assert_eq!(
        label(cx, window, "account-account-a").as_deref(),
        Some("参加者A 管理者 a@example.com")
    );
    assert!(!is_shown(cx, window, "more-account-a"));
    // A name does not tell two accounts apart.
    assert_eq!(
        label(cx, window, "more-account-b").as_deref(),
        Some("参加者Bさん（b@example.com）の操作")
    );
    for (button, choices) in [
        ("more-account-b", "make-administrator stop"),
        ("more-account-d", "make-administrator resume"),
    ] {
        assert_eq!(open_menu(cx, window, button), choices);
        press(cx, window, "escape");
    }
}

#[gpui_kit::test]
fn another_administrator_can_lose_the_role(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.others.borrow_mut()[0].is_admin = true;
    let by = |letter, id| RegistrationLinkEntry {
        made_by: person(letter),
        ..registration_link_entry(id)
    };
    server
        .registration_links
        .replace(vec![by("b", "two"), by("a", "one")]);
    let (window, _mac) = open_accounts(cx, &server);
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B 管理者 b@example.com")
    );
    assert!(is_shown(cx, window, "link-two") && is_shown(cx, window, "link-one"));
    assert_eq!(
        open_menu(cx, window, "more-account-b"),
        "take-role-away stop"
    );
    click(cx, window, "take-role-away");
    assert!(is_shown(cx, window, "take-role-away-question"));
    assert!(!is_shown(cx, window, own::CURRENT_PASSWORD));
    click(cx, window, "account-cancel");
    assert!(server.changed_accounts.borrow().is_empty());

    choose(cx, window, "more-account-b", "take-role-away");
    click(cx, window, "account-confirm");
    assert!(!is_shown(cx, window, "take-role-away-question"));
    assert!(has_focus(cx, window, "more-account-b"));
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B b@example.com")
    );
    // What they have made for others ends with it.
    assert!(!is_shown(cx, window, "link-two") && is_shown(cx, window, "link-one"));
}

#[gpui_kit::test]
fn the_links_of_a_stopped_administrator_are_gone(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.others.borrow_mut()[0].is_admin = true;
    server
        .registration_links
        .replace(vec![RegistrationLinkEntry {
            made_by: person("b"),
            ..registration_link_entry("two")
        }]);
    let (window, _mac) = open_accounts(cx, &server);
    choose(cx, window, "more-account-b", "stop");
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B 管理者 b@example.com")
    );
    click(cx, window, "account-confirm");
    assert!(!is_shown(cx, window, "link-two") && is_shown(cx, window, "no-links"));
    // They are no administrator any more, and it stays so when the account goes on.
    choose(cx, window, "more-account-b", "resume");
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B パスワード未設定 b@example.com")
    );
}

/// Whoever finds this Mac open makes nobody an administrator.
#[gpui_kit::test]
fn an_administrator_is_made_with_the_own_password(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    choose(cx, window, "more-account-b", "make-administrator");
    assert!(is_shown(cx, window, "make-administrator-question"));
    assert!(has_focus(cx, window, own::CURRENT_PASSWORD));
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing"));
    click(cx, window, "account-confirm");
    assert_eq!(server.times(Question::ChangeAccount), 0);

    type_text(cx, window, "seven grey geese");
    press(cx, window, "enter");
    assert_eq!(
        label(cx, window, "dialog-problem").as_deref(),
        Some(own::WRONG_CURRENT)
    );
    assert!(has_focus(cx, window, own::CURRENT_PASSWORD));
    assert!(!server.others.borrow()[0].is_admin);
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "make-administrator-question"));

    // Nothing of what was typed is still there.
    choose(cx, window, "more-account-b", "make-administrator");
    click(cx, window, "account-confirm");
    assert!(is_shown(cx, window, "missing"));
    type_text(cx, window, PASSWORD);
    click(cx, window, "account-confirm");
    assert!(!is_shown(cx, window, "make-administrator-question"));
    assert!(has_focus(cx, window, "more-account-b"));
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B 管理者 b@example.com")
    );
}

#[gpui_kit::test]
fn where_no_password_is_typed_an_administrator_is_made_in_the_browser(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().is_admin = true;
    let mut mac = Mac::with_login(cx);
    mac.outside.secrets = Secrets::InTheBrowser;
    let window = open_app(cx, &server, &mac, Prefill::default());
    cx.simulate_window_resize(window, size(px(1440.), px(2400.)));
    click(cx, window, "account");
    click(cx, window, "accounts");
    server.fails(Question::WebAddress, Failure::Unreachable);
    choose(cx, window, "more-account-b", "make-administrator");
    assert_eq!(
        label(cx, window, "list-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::WebAddress);
    choose(cx, window, "more-account-b", "make-administrator");
    assert!(!is_shown(cx, window, "list-problem"));
    assert!(!is_shown(cx, window, "make-administrator-question"));
    assert_eq!(*mac.pages.borrow(), ["https://meet.example.com/accounts"]);
    // Nothing else needs one.
    choose(cx, window, "more-account-b", "stop");
    click(cx, window, "account-confirm");
    assert!(server.others.borrow()[0].disabled);
}

#[gpui_kit::test]
fn whoever_goes_on_learns_how_to_get_a_password(cx: &mut TestAppContext) {
    for (mail, is_proven, said) in [
        (true, true, words::RESUMED),
        (true, false, words::RESUMED_WITHOUT_MAIL),
        (false, false, words::RESUMED_WITHOUT_MAIL),
        (false, true, words::RESUMED_WITHOUT_MAIL),
    ] {
        let server = FakeServer::new(Role::Host);
        server.sends_mail.set(mail);
        server.others.borrow_mut()[2].email_proven = is_proven;
        let (window, _mac) = open_accounts(cx, &server);
        choose(cx, window, "more-account-d", "resume");
        assert_eq!(label(cx, window, "toast").as_deref(), Some(said));
    }
}

/// An administrator sees whose address nobody has looked at.
#[gpui_kit::test]
fn an_address_that_is_not_proven_is_marked(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    assert_eq!(
        label(cx, window, "own-elsewhere").as_deref(),
        Some(words::OWN_ELSEWHERE)
    );
    assert!(!is_shown(cx, window, "about-passwords"));
    server.others.borrow_mut()[2].email_proven = false;
    click(cx, window, "home");
    open_page(cx, window);
    assert_eq!(
        label(cx, window, "account-account-d").as_deref(),
        Some("参加者D パスワード未設定 メール未確認 停止中 d@example.com")
    );
    assert_eq!(
        label(cx, window, "about-passwords").as_deref(),
        Some(words::ABOUT_UNPROVEN)
    );
    server.sends_mail.set(false);
    click(cx, window, "home");
    open_page(cx, window);
    assert_eq!(
        label(cx, window, "about-passwords").as_deref(),
        Some(words::ABOUT_NO_MAIL)
    );
}

fn open_page(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "account");
    click(cx, window, "accounts");
}

#[gpui_kit::test]
fn a_choice_of_who_may_register_counts_at_once(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    assert!(is_on(cx, window, "who-link") && is_shown(cx, window, "make-link"));
    click(cx, window, "who-nobody");
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Nobody);
    assert_eq!(label(cx, window, "toast").as_deref(), Some(who::CHANGED));
    assert!(is_on(cx, window, "who-nobody"));
    // No link works then.
    assert!(is_shown(cx, window, "links-closed") && !is_shown(cx, window, "make-link"));

    server.fails(Question::SetRegistering, Failure::Unreachable);
    click(cx, window, "who-link");
    assert_eq!(
        label(cx, window, "registering-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert!(is_on(cx, window, "who-nobody") && !is_shown(cx, window, "make-link"));
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Nobody);
    server.answers_again(Question::SetRegistering);
    click(cx, window, "who-link");
    assert!(!is_shown(cx, window, "registering-problem") && is_on(cx, window, "who-link"));
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Link);
}

/// Everybody who reaches the server could have an account then.
#[gpui_kit::test]
fn anybody_may_register_only_after_a_question(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    click(cx, window, "who-anybody");
    assert!(is_shown(cx, window, "anybody-question") && is_on(cx, window, "who-link"));
    assert_eq!(server.times(Question::SetRegistering), 0);
    press(cx, window, "escape");
    assert!(!is_shown(cx, window, "anybody-question") && is_on(cx, window, "who-link"));
    assert!(has_focus(cx, window, "who-link"));
    assert_eq!(server.times(Question::SetRegistering), 0);
    // With the arrow keys somebody comes by the domains, of which there is none yet.
    press(cx, window, "right");
    assert!(is_on(cx, window, "who-domains") && is_shown(cx, window, "domains"));
    press(cx, window, "right");
    click(cx, window, "account-cancel");
    assert!(is_on(cx, window, "who-link") && !is_shown(cx, window, "domains"));
    assert!(has_focus(cx, window, "who-link"));
    assert_eq!(server.times(Question::SetRegistering), 0);

    click(cx, window, "who-anybody");
    server.fails(Question::SetRegistering, Failure::Unreachable);
    click(cx, window, "account-confirm");
    assert_eq!(
        label(cx, window, "dialog-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert!(is_on(cx, window, "who-link"));
    server.answers_again(Question::SetRegistering);
    click(cx, window, "account-confirm");
    assert!(!is_shown(cx, window, "anybody-question") && is_on(cx, window, "who-anybody"));
    assert!(has_focus(cx, window, "who-anybody"));
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Anybody);
}

#[gpui_kit::test]
fn domains_count_once_they_are_typed(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    assert!(!is_shown(cx, window, "domains"));
    click(cx, window, "who-domains");
    assert!(is_shown(cx, window, "domains") && is_on(cx, window, "who-domains"));
    let many: Vec<_> = (0..=MAX_DOMAINS).map(|at| format!("d{at}.test")).collect();
    let many = many.join(" ");
    for (typed, why) in [
        ("", who::NO_DOMAIN.to_owned()),
        ("  ", who::NO_DOMAIN.to_owned()),
        ("example", who::NOT_A_DOMAIN.to_owned()),
        (&many, who::too_many_domains()),
    ] {
        type_into(cx, window, "domains", typed);
        press(cx, window, "enter");
        assert_eq!(label(cx, window, "registering-problem"), Some(why));
        assert!(has_focus(cx, window, "domains"));
    }
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Link);

    // People write commas too.
    for (typed, expected) in [
        (
            "example.com,a.example.com",
            ["example.com", "a.example.com"],
        ),
        (
            "example.com、b.example.com，",
            ["example.com", "b.example.com"],
        ),
        (
            " Example.COM　sales.example.com example.com, ",
            ["example.com", "sales.example.com"],
        ),
    ] {
        type_into(cx, window, "domains", typed);
        click(cx, window, "save-domains");
        assert!(!is_shown(cx, window, "registering-problem"));
        assert_eq!(server.who_may_register.get(), WhoMayRegister::Domains);
        assert_eq!(*server.domains.borrow(), expected);
        assert_eq!(value(cx, window, "domains"), expected.join(" "));
    }

    // The server keeps them, so the next time a press is enough.
    click(cx, window, "who-link");
    assert!(!is_shown(cx, window, "domains"));
    assert_eq!(server.domains.borrow().len(), 2);
    click(cx, window, "who-domains");
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Domains);
    assert_eq!(server.domains.borrow().len(), 2);
}

/// An early answer that came last would bring back what has been changed since.
#[gpui_kit::test]
fn one_choice_waits_for_the_other(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _mac) = open_accounts(cx, &server);
    server.holds_back(Question::SetRegistering);
    click(cx, window, "who-nobody");
    click(cx, window, "who-link");
    assert!(is_on(cx, window, "who-link"));
    assert_eq!(server.times(Question::SetRegistering), 1);
    server.lets_go();
    assert!(is_on(cx, window, "who-link"));
    assert_eq!(server.times(Question::SetRegistering), 2);
    server.lets_go();
    assert!(is_on(cx, window, "who-link"));
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Link);
}

#[gpui_kit::test]
fn without_mail_only_links_let_anybody_register(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    // It still sent some when that was chosen.
    server.who_may_register.set(WhoMayRegister::Domains);
    server.domains.replace(vec!["example.com".into()]);
    server.sends_mail.set(false);
    let (window, _mac) = open_accounts(cx, &server);
    assert_eq!(
        label(cx, window, "who-meaning"),
        Some(who::without_effect(WhoMayRegister::Domains))
    );
    assert_eq!(
        label(cx, window, "who-without-mail").as_deref(),
        Some(who::WITHOUT_MAIL)
    );
    assert!(!is_shown(cx, window, "domains"));
    click(cx, window, "who-anybody");
    assert!(!is_shown(cx, window, "anybody-question"));
    assert_eq!(server.times(Question::SetRegistering), 0);
    click(cx, window, "who-link");
    assert_eq!(server.who_may_register.get(), WhoMayRegister::Link);
}

#[gpui_kit::test]
fn a_link_for_registering_is_shown_only_once(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, mac) = open_accounts(cx, &server);
    assert_eq!(label(cx, window, "no-links").as_deref(), Some(links::NONE));
    assert!(is_on(cx, window, "uses-1"));
    click(cx, window, "uses-10");
    server.fails(Question::MakeRegistrationLink, Failure::Unreachable);
    click(cx, window, "make-link");
    assert_eq!(
        label(cx, window, "link-problem"),
        Some(Failure::Unreachable.to_string())
    );
    server.answers_again(Question::MakeRegistrationLink);
    click(cx, window, "make-link");
    assert!(!is_shown(cx, window, "link-problem") && !is_shown(cx, window, "no-links"));
    let whole = registration_link("link-1");
    assert_eq!(value(cx, window, "register-link"), whole);
    assert!(has_focus(cx, window, "register-link"));
    assert_eq!(label(cx, window, "send-link"), Some(links::send_it(10)));
    click(cx, window, "copy-link");
    assert_eq!(*mac.copied.borrow(), std::slice::from_ref(&whole));
    assert_eq!(label(cx, window, "toast").as_deref(), Some(LINK_COPIED));
    let line = label(cx, window, "link-link-1").unwrap();
    let ending = &whole[whole.len() - 4..];
    assert!(
        line.starts_with(&format!("末尾が {ending} のリンク 0 / 10人が登録・期限 "))
            && line.ends_with("・参加者A"),
        "{line}"
    );

    // Afterwards nobody can read it here, only that it is there.
    click(cx, window, "home");
    open_page(cx, window);
    assert!(is_shown(cx, window, "link-link-1") && !is_shown(cx, window, "register-link"));
}

#[gpui_kit::test]
fn a_link_that_was_ended_is_gone(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let some = ["three", "two", "one"].map(registration_link_entry);
    server.registration_links.replace(some.into());
    let (window, _mac) = open_accounts(cx, &server);
    click(cx, window, "make-link");
    assert!(is_shown(cx, window, "register-link"));
    server.fails(Question::EndRegistrationLink, Failure::Unreachable);
    click(cx, window, "end-link-two");
    assert_eq!(
        label(cx, window, "link-problem"),
        Some(Failure::Unreachable.to_string())
    );
    assert!(is_shown(cx, window, "link-two"));
    server.answers_again(Question::EndRegistrationLink);
    click(cx, window, "end-link-two");
    assert!(!is_shown(cx, window, "link-problem") && !is_shown(cx, window, "link-two"));
    assert_eq!(label(cx, window, "toast").as_deref(), Some(links::ENDED));
    // The keyboard goes on from the line that is gone, and the new link is still there.
    assert!(has_focus(cx, window, "end-link-one") && is_shown(cx, window, "register-link"));
    click(cx, window, "end-link-one");
    assert!(has_focus(cx, window, "end-link-three"));
    let ids: Vec<_> = {
        let links = server.registration_links.borrow();
        links.iter().map(|link| link.id.0.clone()).collect()
    };
    assert_eq!(ids, ["link-4", "three"]);
    // Nobody shall send this one any more.
    click(cx, window, "end-link-link-4");
    assert!(!is_shown(cx, window, "register-link") && is_shown(cx, window, "link-three"));
}

#[gpui_kit::test]
fn there_are_only_so_many_links(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let some = (1..MAX_REGISTRATION_LINKS).map(|at| registration_link_entry(&format!("l-{at}")));
    server.registration_links.replace(some.collect());
    let (window, _mac) = open_accounts(cx, &server);
    assert!(is_shown(cx, window, "make-link") && !is_shown(cx, window, "links-full"));
    // Another administrator has made one since.
    let another = registration_link_entry("two");
    server.registration_links.borrow_mut().insert(0, another);
    cx.simulate_window_resize(window, size(px(1440.), px(6000.)));
    click(cx, window, "make-link");
    assert_eq!(label(cx, window, "links-full"), Some(links::too_many()));
    assert!(!is_shown(cx, window, "make-link") && is_shown(cx, window, "link-two"));
    click(cx, window, "end-link-two");
    assert!(is_shown(cx, window, "make-link") && !is_shown(cx, window, "links-full"));
    click(cx, window, "make-link");
    assert!(is_shown(cx, window, "register-link") && is_shown(cx, window, "links-full"));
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
    // Whoever stops an account can see that.
    assert!(!is_shown(cx, window, "toast"));
    assert_eq!(
        label(cx, window, "account-account-b").as_deref(),
        Some("参加者B パスワード未設定 停止中 b@example.com")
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
        Some("参加者B パスワード未設定 b@example.com")
    );
    let changed = server.changed_accounts.borrow();
    assert!(changed.iter().all(|(id, _)| id.0 == "account-b"));
    let changes: Vec<_> = changed.iter().map(|(_, change)| *change).collect();
    assert_eq!(
        changes,
        [
            AccountChange::Stop,
            AccountChange::Stop,
            AccountChange::Resume,
            AccountChange::Resume
        ]
    );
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

/// Whatever they do next.
#[gpui_kit::test]
fn whoever_loses_the_right_sees_no_accounts(cx: &mut TestAppContext) {
    let ways: [&[&'static str]; 6] = [
        &["more-account-b", "stop", "account-confirm"],
        &["more-account-d", "resume"],
        &["who-nobody"],
        &["who-anybody", "account-confirm"],
        &["make-link"],
        &["end-link-one"],
    ];
    for way in ways {
        let server = FakeServer::new(Role::Host);
        let link = registration_link_entry("one");
        server.registration_links.replace(vec![link]);
        let (window, _mac) = open_accounts(cx, &server);
        let (last, before) = way.split_last().unwrap();
        for id in before {
            click(cx, window, id);
        }
        server.account.borrow_mut().is_admin = false;
        click(cx, window, last);
        assert!(is_shown(cx, window, "page-forbidden"), "{last}");
        for id in [
            "account-list",
            "link-list",
            "who-may-register",
            "stop-question",
            "anybody-question",
        ] {
            assert!(!is_shown(cx, window, id), "{last}: {id}");
        }
        click(cx, window, "account");
        assert!(is_shown(cx, window, "settings") && !is_shown(cx, window, "accounts"));
    }
}

/// Another screen may be the one that hears of it.
#[gpui_kit::test]
fn a_role_that_is_gone_closes_the_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    server.account.borrow_mut().is_admin = true;
    let mac = Mac::with_login(cx);
    let shared = cx.update(|cx| shared(&server, &mac, cx));
    let login = shared.login.clone();
    let (window, _app) = open(cx, |window, cx| {
        cx.new(|cx| AppView::new(shared, Prefill::default(), window, cx))
    });
    cx.simulate_window_resize(window, size(px(1440.), px(2400.)));
    open_page(cx, window);
    assert!(is_shown(cx, window, "account-list"));
    server.account.borrow_mut().is_admin = false;
    login.update(cx, |login, cx| login.look_again(cx));
    cx.run_until_parked();
    assert!(is_shown(cx, window, "page-forbidden"));
    assert!(!is_shown(cx, window, "account-list") && !is_shown(cx, window, "link-list"));
}

#[gpui_kit::test]
fn the_accounts_wait_for_the_server(cx: &mut TestAppContext) {
    for question in [
        Question::Accounts,
        Question::Registering,
        Question::RegistrationLinks,
    ] {
        let server = FakeServer::new(Role::Host);
        server.fails(question, Failure::Unreachable);
        let (window, _mac) = open_accounts(cx, &server);
        assert!(is_shown(cx, window, "page-error"));
        server.never_answers(question);
        click(cx, window, "reload");
        assert!(is_shown(cx, window, "page-loading"));
        server.answers_again(question);
        open_page(cx, window);
        assert!(is_shown(cx, window, "account-list") && is_shown(cx, window, "link-list"));

        server.is_logged_in.set(false);
        choose(cx, window, "more-account-d", "resume");
        assert!(is_shown(cx, window, "login-ended"));
    }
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
    choose(cx, window, "more-account-f-296", "stop");
    click(cx, window, "account-confirm");
    let changed = server.changed_accounts.borrow();
    assert_eq!(changed[0].0.0, "account-f-296");
}
