//! The own settings, and the administration of the accounts.

use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_protocol::{
    LoginEntry, LoginId, LoginKind, ManagedAccount, RegistrationLinkEntry, WhoMayRegister,
};
use gpui_kit::ScrollDelta;

use super::register::{leave, start, type_in};
use super::support::fake::{
    PASSWORD, SERVER_CLOCK, login_entry, managed, person, registering::registration_link_entry,
};
use super::*;

pub fn part() -> Part {
    let mut views = own();
    views.extend(own_email());
    views.extend(administration());
    views.extend(who_may_register());
    Part { start, views }
}

fn own() -> Vec<(&'static str, Change)> {
    vec![
        ("settings", settings),
        ("settings-loading", |view| {
            view.server.never_answers(Question::Logins);
            settings(view);
        }),
        ("settings-error", |view| {
            view.server.fails(Question::Logins, Failure::Unreachable);
            settings(view);
        }),
        ("settings-errors", |view| {
            settings(view);
            let invalid = Failure::Refused(ErrorCode::InvalidRequest);
            view.server.fails(Question::Rename, invalid);
            view.focus("own-name");
            view.act(|window, cx| {
                window.press("cmd-a", cx);
                window.input("参加者B", cx);
            });
            view.press(&["save-name"]);
            type_passwords(view, "seven grey geese");
            view.press(&["change-password"]);
        }),
        ("settings-changed", |view| {
            settings(view);
            type_passwords(view, PASSWORD);
            view.press(&["change-password"]);
        }),
        ("settings-many", |view| {
            settings(view);
            let labels = [
                "Edge / Windows",
                "Firefox / Linux",
                "Safari / iPad",
                "ブラウザ",
            ];
            let more = (0..12).map(|at| used(&format!("more-{at}"), labels[at % 4], at * 2 + 4));
            view.server.logins.borrow_mut().extend(more);
            view.act(|window, cx| scroll("settings-page", TO_THE_END, window, cx));
        }),
        ("settings-logins-error", |view| {
            settings(view);
            view.server.fails(Question::EndLogin, Failure::Unreachable);
            view.act(|window, cx| scroll("settings-page", TO_THE_END, window, cx));
            view.press(&["end-browser"]);
        }),
        ("settings-end-others", |view| {
            settings(view);
            view.act(|window, cx| scroll("settings-page", TO_THE_END, window, cx));
            view.press(&["end-others"]);
        }),
        ("settings-no-field", |view| {
            view.secrets = Secrets::InTheBrowser;
            settings(view);
        }),
    ]
}

/// The address of the account, and another one in its place.
fn own_email() -> Vec<(&'static str, Change)> {
    vec![
        ("settings-unproven", |view| {
            view.server.account.borrow_mut().email_proven = false;
            settings(view);
        }),
        ("settings-unproven-refused", |view| {
            let too_often = Failure::TooOften { wait_seconds: 50 };
            view.server.fails(Question::StartNewEmail, too_often);
            view.server.account.borrow_mut().email_proven = false;
            settings(view);
            view.press(&["prove-email"]);
        }),
        ("settings-email", |view| {
            settings(view);
            view.press(&["change-email"]);
            leave(view);
        }),
        ("settings-email-errors", |view| {
            settings(view);
            send_new_email(view, "seven grey geese");
        }),
        ("settings-email-code", |view| {
            settings(view);
            send_new_email(view, PASSWORD);
        }),
        ("settings-email-no-mail", |view| {
            view.server.sends_mail.set(false);
            view.server.account.borrow_mut().email_proven = false;
            settings(view);
            view.press(&["change-email"]);
            leave(view);
        }),
    ]
}

/// The list of the accounts.
fn administration() -> Vec<(&'static str, Change)> {
    vec![
        ("accounts", accounts),
        ("accounts-loading", |view| {
            view.server.never_answers(Question::Accounts);
            accounts(view);
        }),
        ("accounts-failed", |view| {
            view.server.fails(Question::Accounts, Failure::Unreachable);
            accounts(view);
        }),
        // They are not an administrator any more.
        ("accounts-forbidden", |view| {
            let forbidden = Failure::Refused(ErrorCode::Forbidden);
            view.server.fails(Question::Accounts, forbidden);
            accounts(view);
        }),
        ("accounts-menu", |view| {
            accounts(view);
            view.act(|window, cx| scroll("accounts-page", TO_THE_END, window, cx));
            view.press(&["more-account-b"]);
        }),
        // As it is where no password can be typed.
        ("accounts-menu-no-field", |view| {
            view.secrets = Secrets::InTheBrowser;
            accounts(view);
            view.act(|window, cx| scroll("accounts-page", TO_THE_END, window, cx));
            view.press(&["more-account-b"]);
        }),
        ("accounts-make-admin", |view| {
            accounts(view);
            view.press(&["more-account-b", "make-administrator"]);
            leave(view);
        }),
        ("accounts-make-admin-wrong", |view| {
            accounts(view);
            view.press(&["more-account-b", "make-administrator"]);
            view.focus("現在のパスワード");
            type_in(view, "seven grey geese");
            view.press(&["account-confirm"]);
            leave(view);
        }),
        ("accounts-remove-admin", |view| {
            many_accounts(view);
            view.press(&["more-account-b", "take-role-away"]);
        }),
        ("accounts-stop", |view| {
            accounts(view);
            view.press(&["more-account-b", "stop"]);
        }),
        ("accounts-stop-admin", |view| {
            many_accounts(view);
            view.press(&["more-account-b", "stop"]);
        }),
        ("accounts-resumed", |view| {
            accounts(view);
            view.press(&["more-account-d", "resume"]);
        }),
        ("accounts-error", |view| {
            accounts(view);
            view.server
                .fails(Question::ChangeAccount, Failure::Unreachable);
            view.act(|window, cx| scroll("accounts-page", TO_THE_END, window, cx));
            view.press(&["more-account-d", "resume"]);
        }),
        ("accounts-many", |view| {
            many_accounts(view);
            view.act(|window, cx| scroll("accounts-page", 600., window, cx));
        }),
        // Its last menu has room above it only.
        ("accounts-hundreds", |view| {
            accounts(view);
            let more = (1..=295).map(|number| managed(person(&format!("f-{number}"))));
            view.server.others.borrow_mut().extend(more);
            view.act(|window, cx| scroll("accounts-page", TO_THE_END, window, cx));
            view.press(&["more-account-f-295"]);
        }),
    ]
}

/// The settings for it, and the links.
fn who_may_register() -> Vec<(&'static str, Change)> {
    vec![
        ("accounts-domains", |view| {
            let domains = ["example.com", "sales.example.com"].map(String::from);
            view.server.domains.replace(domains.into());
            view.server.who_may_register.set(WhoMayRegister::Domains);
            accounts(view);
        }),
        ("accounts-domains-empty", |view| {
            accounts(view);
            view.press(&["who-domains", "save-domains"]);
            leave(view);
        }),
        ("accounts-nobody", |view| {
            view.server.who_may_register.set(WhoMayRegister::Nobody);
            some_links(view);
            view.server.registration_links.borrow_mut().truncate(1);
            accounts(view);
        }),
        ("accounts-anybody-question", |view| {
            accounts(view);
            view.press(&["who-anybody"]);
        }),
        ("accounts-no-mail", |view| {
            accounts(view);
            without_mail(view);
        }),
        // That was chosen while it still sent some.
        ("accounts-no-mail-domains", |view| {
            view.server.domains.replace(vec!["example.com".into()]);
            view.server.who_may_register.set(WhoMayRegister::Domains);
            accounts(view);
            without_mail(view);
        }),
        ("accounts-links", |view| {
            some_links(view);
            accounts(view);
            view.press(&["uses-10"]);
            view.act(|window, cx| scroll("accounts-page", 360., window, cx));
        }),
        ("accounts-new-link", |view| {
            some_links(view);
            accounts(view);
            view.press(&["uses-10", "make-link"]);
            view.act(|window, cx| scroll("accounts-page", 360., window, cx));
        }),
    ]
}

/// Asks for another address with this password.
fn send_new_email(view: &mut View, password: &'static str) {
    view.press(&["change-email"]);
    view.focus("new-email");
    view.act(|window, cx| {
        window.input("aa@example.com", cx);
        // On the page below there is a field for the same password.
        window.press("tab", cx);
    });
    type_in(view, password);
    view.press(&["email-send"]);
    leave(view);
}

/// Nobody's address is proven on a server that has never sent a mail.
fn without_mail(view: &mut View) {
    view.server.sends_mail.set(false);
    view.server.account.borrow_mut().email_proven = false;
    for account in view.server.others.borrow_mut().iter_mut() {
        account.email_proven = false;
    }
}

/// Of two administrators.
fn some_links(view: &mut View) {
    let link = |ending: &str, letter, uses, max_uses, days: u64| {
        let ago = |time: UnixMillis| UnixMillis(time.0 - days * 86_400_000);
        let new = registration_link_entry(ending);
        RegistrationLinkEntry {
            ending: ending.into(),
            made_by: person(letter),
            created_at: ago(new.created_at),
            expires_at: ago(new.expires_at),
            max_uses,
            uses,
            ..new
        }
    };
    view.server.registration_links.replace(vec![
        link("3f9a", "a", 3, 10, 1),
        link("08c2", "a", 0, 1, 2),
        link("b71e", "b", 42, 100, 5),
    ]);
}

fn type_passwords(view: &mut View, current: &'static str) {
    view.focus("現在のパスワード");
    type_in(view, current);
    view.focus("新しいパスワード");
    view.act(|window, cx| window.input("nine quiet otters", cx));
}

/// Of 参加者A, who is logged in at three places.
pub fn settings(view: &mut View) {
    view.server.is_logged_in.set(true);
    view.server.logins.replace(vec![
        LoginEntry {
            current: true,
            ..used("app", "clowdermeet アプリ", 0)
        },
        used("browser", "Chrome / macOS", 0),
        used("phone", "Safari / iPhone", 3),
    ]);
    view.press(&["account", "settings"]);
}

/// So many days ago the last time.
fn used(id: &str, label: &str, days: usize) -> LoginEntry {
    let ago = |days: usize| UnixMillis(SERVER_CLOCK.now().0 - days as u64 * 86_400_000);
    let kind = match id {
        "app" => LoginKind::App,
        _ => LoginKind::Browser,
    };
    LoginEntry {
        id: LoginId(id.into()),
        label: label.into(),
        created_at: ago(days + 2),
        last_used_at: ago(days),
        ..login_entry(id, kind)
    }
}

/// 参加者A is an administrator, and the others are in every state that an account can have.
fn accounts(view: &mut View) {
    view.server.is_logged_in.set(true);
    view.server.account.borrow_mut().is_admin = true;
    let one = |letter| managed(person(letter));
    view.server.others.replace(vec![
        one("b"),
        ManagedAccount {
            has_password: false,
            ..one("c")
        },
        ManagedAccount {
            has_password: false,
            disabled: true,
            ..one("d")
        },
        ManagedAccount {
            display_name: "とても長い名前の参加者（東京オフィス）".into(),
            email: "very.long.address.of.somebody@department.example.com".into(),
            ..one("e")
        },
    ]);
    view.press(&["account", "accounts"]);
}

/// With another administrator, and every mark that there is.
fn many_accounts(view: &mut View) {
    accounts(view);
    let mut others = view.server.others.borrow_mut();
    others[0].is_admin = true;
    others[1] = ManagedAccount {
        email_proven: false,
        ..managed(person("c"))
    };
    others[2].is_admin = true;
    others[2].email_proven = false;
    let more = ["f", "g"].into_iter().map(String::from);
    let more = more.chain((1..=8).map(|number| format!("f-{number}")));
    others.extend(more.map(|letter| managed(person(&letter))));
}

/// To what the view is about, if the window is too small for all of the page.
pub fn scroll(page: &'static str, down: f32, window: &mut Window, cx: &mut App) {
    let down = ScrollDelta::Pixels(point(px(0.), px(-down)));
    window.scroll(page, down, cx);
}

const TO_THE_END: f32 = 100_000.;
