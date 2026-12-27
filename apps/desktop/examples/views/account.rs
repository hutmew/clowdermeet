//! Logging in, the own settings, and the administration of the accounts. Whoever is new to the app comes from here to the
//! page for a link.

use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_protocol::{LoginEntry, LoginId, LoginKind, ManagedAccount};
use gpui_kit::ScrollDelta;

use super::support::fake::{PASSWORD, SERVER_CLOCK, login_entry, managed, person};
use super::*;

pub fn part() -> Part {
    let views: Vec<(&str, Change)> = vec![
        ("login", |_| {}),
        ("login-error", |view| {
            fill_in(view, "seven grey geese");
            view.press(&["log-in"]);
        }),
        ("login-wait", |view| {
            let too_many = Failure::Refused(ErrorCode::TooManyAttempts);
            view.server.fails(Question::LogIn, too_many);
            fill_in(view, PASSWORD);
            view.press(&["log-in"]);
        }),
        ("login-busy", |view| {
            view.server.never_answers(Question::LogIn);
            fill_in(view, PASSWORD);
            view.press(&["log-in"]);
        }),
        ("login-shown", |view| {
            fill_in(view, PASSWORD);
            view.press(&["password-eye"]);
        }),
        ("login-missing", |view| {
            view.press(&["log-in"]);
        }),
        ("login-typing", |view| {
            fill_in(view, PASSWORD);
            view.focus("パスワード");
        }),
        ("login-no-field", |view| {
            view.secrets = Secrets::InTheBrowser
        }),
        ("login-browser", |view| view.press(&["login-browser"])),
        ("login-browser-late", |view| {
            view.server
                .fails(Question::StartLogin, Failure::LoginTooLate);
            view.press(&["login-browser"]);
        }),
        // The login ends while they are on a page that needs one.
        ("login-ended", |view| {
            view.server.is_logged_in.set(true);
            let server = view.server.clone();
            view.happens(move || server.is_logged_in.set(false));
            view.press(&["new-meeting"]);
        }),
        ("login-dialog", |view| {
            in_call(view);
            view.press(&["more", "more-login"]);
        }),
        ("login-dialog-before", |view| {
            view.prefill = with_link();
            view.press(&["login"]);
        }),
        ("login-dialog-error", |view| {
            in_call(view);
            view.press(&["more", "more-login"]);
            fill_in(view, "seven grey geese");
            view.press(&["log-in"]);
        }),
        ("login-dialog-no-field", |view| {
            in_call(view);
            view.secrets = Secrets::InTheBrowser;
            view.press(&["more", "more-login"]);
        }),
        ("login-dialog-browser", |view| {
            in_call(view);
            view.press(&["more", "more-login", "login-browser"]);
        }),
        ("login-dialog-checking", |view| {
            in_call(view);
            view.server.never_answers(Question::Identify);
            view.press(&["more", "more-login"]);
            fill_in(view, PASSWORD);
            view.press(&["log-in"]);
        }),
        ("login-dialog-failed", |view| {
            in_call(view);
            view.server.fails(Question::Identify, Failure::Unreachable);
            view.press(&["more", "more-login"]);
            fill_in(view, PASSWORD);
            view.press(&["log-in"]);
        }),
        ("login-dialog-stranger", |view| {
            in_call(view);
            view.server.set_role(Role::Guest);
            view.server.is_logged_in.set(true);
            view.press(&["more", "more-login"]);
        }),
        ("link-no-login", |view| {
            view.server.offers_login.set(false);
        }),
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
            view.act(|window, cx| to_the_end("settings-page", window, cx));
        }),
        ("settings-logins-error", |view| {
            settings(view);
            view.server.fails(Question::EndLogin, Failure::Unreachable);
            view.act(|window, cx| to_the_end("settings-page", window, cx));
            view.press(&["end-browser"]);
        }),
        ("settings-end-others", |view| {
            settings(view);
            view.act(|window, cx| to_the_end("settings-page", window, cx));
            view.press(&["end-others"]);
        }),
        ("settings-no-field", |view| {
            view.secrets = Secrets::InTheBrowser;
            settings(view);
        }),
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
            view.press(&["more-account-b"]);
        }),
        ("accounts-menu-own", |view| {
            accounts(view);
            view.press(&["more-account-a"]);
        }),
        ("accounts-link", |view| {
            accounts(view);
            view.press(&["more-account-c", "password-link"]);
        }),
        ("accounts-new-link", |view| {
            accounts(view);
            view.press(&["more-account-b", "password-link"]);
        }),
        ("accounts-edit", |view| {
            accounts(view);
            view.press(&["more-account-b", "edit"]);
        }),
        ("accounts-stop", |view| {
            accounts(view);
            view.press(&["more-account-b", "stop"]);
        }),
        ("accounts-error", |view| {
            accounts(view);
            view.focus("new-email");
            view.act(|window, cx| window.input("b@example.com", cx));
            view.focus("new-name");
            view.act(|window, cx| window.input("参加者F", cx));
            view.press(&["create-account"]);
        }),
        ("accounts-list-error", |view| {
            accounts(view);
            view.server
                .fails(Question::ChangeAccount, Failure::Unreachable);
            view.press(&["more-account-d", "resume"]);
        }),
        ("accounts-many", |view| {
            accounts(view);
            let more = (1..=295).map(|number| managed(person(&format!("f-{number}"))));
            view.server.others.borrow_mut().extend(more);
            view.act(|window, cx| to_the_end("accounts-page", window, cx));
            view.press(&["more-account-f-295"]);
        }),
    ];
    Part { start, views }
}

/// Nobody is logged in.
fn start() -> View {
    let view = View::new(Prefill::default());
    view.server.is_logged_in.set(false);
    view
}

/// A guest, who comes in at once.
fn in_call(view: &mut View) {
    view.prefill = Prefill {
        join_when_ready: true,
        ..with_link()
    };
    as_guest(view);
}

/// On the page or in the dialog.
fn fill_in(view: &mut View, password: &'static str) {
    view.focus("email");
    view.act(|window, cx| window.input("a@example.com", cx));
    view.focus("パスワード");
    type_in(view, password);
}

fn type_passwords(view: &mut View, current: &'static str) {
    view.focus("現在のパスワード");
    type_in(view, current);
    view.focus("新しいパスワード");
    view.act(|window, cx| window.input("nine quiet otters", cx));
}

fn type_in(view: &mut View, password: &'static str) {
    let type_it: fn(&mut Window, &mut App) = match password {
        PASSWORD => |window, cx| window.input(PASSWORD, cx),
        _ => |window, cx| window.input("seven grey geese", cx),
    };
    view.act(type_it);
}

/// Of 参加者A, who is logged in at three places.
fn settings(view: &mut View) {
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
            display_name: "参加者E（プロダクトデザイン部 ホーム画面リニューアル担当）".into(),
            email: "very.long.address.of.somebody@department.example.com".into(),
            ..one("e")
        },
    ]);
    view.press(&["account", "accounts"]);
}

fn to_the_end(page: &'static str, window: &mut Window, cx: &mut App) {
    let far = ScrollDelta::Pixels(point(px(0.), px(-100_000.)));
    window.scroll(page, far, cx);
}
