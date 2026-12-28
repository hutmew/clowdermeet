//! Logging in, making an account and choosing a new password. Whoever is new to the app comes from here to the page for a
//! link.

use clowdermeet_desktop::ui::account::code::PAUSE;
use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_protocol::WhoMayRegister;

use super::support::fake::PASSWORD;
use super::*;

const CONTACT: &str = "admin@example.com";
/// Not one that anybody was given.
const PASTED: &str = concat!(
    "https://meet.example/register#",
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
);

pub fn part() -> Part {
    let mut views: Vec<(&str, Change)> = vec![
        ("login", |_| {}),
        ("login-closed", |view| {
            view.server.who_may_register.set(WhoMayRegister::Nobody);
        }),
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
    ];
    views.extend(registering());
    views.extend(forgotten());
    Part { start, views }
}

/// The address, the code and the name, each with whatever can be wrong there.
fn registering() -> Vec<(&'static str, Change)> {
    vec![
        ("register", |view| open(view, WhoMayRegister::Anybody)),
        ("register-link", |view| open(view, WhoMayRegister::Link)),
        ("register-link-bad", |view| {
            open(view, WhoMayRegister::Link);
            view.focus("register-link");
            view.act(|window, cx| window.input(PASTED, cx));
            send_address(view);
        }),
        // The setting is another one since the page was opened.
        ("register-link-needed", |view| {
            open(view, WhoMayRegister::Anybody);
            let server = view.server.clone();
            view.happens(move || server.who_may_register.set(WhoMayRegister::Link));
            send_address(view);
        }),
        ("register-closed", |view| open(view, WhoMayRegister::Nobody)),
        ("register-closed-contact", |view| {
            view.server.contact.replace(Some(CONTACT.into()));
            open(view, WhoMayRegister::Nobody);
        }),
        ("register-domain", |view| {
            view.server.domains.replace(vec!["example.org".into()]);
            open(view, WhoMayRegister::Domains);
            send_address(view);
        }),
        ("register-no-mail", |view| {
            view.server.sends_mail.set(false);
            open(view, WhoMayRegister::Link);
        }),
        ("register-no-address", |view| {
            open(view, WhoMayRegister::Anybody);
            view.focus("register-email");
            view.act(|window, cx| window.input("b.example.com", cx));
            view.press(&["register-send"]);
            leave(view);
        }),
        ("register-limit", |view| {
            view.server.fails(Question::StartRegistering, limit());
            open(view, WhoMayRegister::Anybody);
            send_address(view);
        }),
        ("register-no-mail-limit", |view| {
            view.server.sends_mail.set(false);
            view.server.fails(Question::StartRegistering, limit());
            open(view, WhoMayRegister::Link);
            view.focus("register-link");
            view.act(|window, cx| window.input(PASTED, cx));
            send_address(view);
        }),
        ("register-mail-away", |view| {
            let away = Failure::Refused(ErrorCode::MailUnavailable);
            view.server.fails(Question::StartRegistering, away);
            open(view, WhoMayRegister::Anybody);
            send_address(view);
        }),
        ("register-logged-in", |view| {
            view.server.who_may_register.set(WhoMayRegister::Anybody);
            view.server.is_logged_in.set(true);
            view.first = Some(First::Register);
        }),
        ("register-code", |view| {
            open(view, WhoMayRegister::Anybody);
            send_address(view);
        }),
        // Takes the minute for which nobody can ask for another one.
        ("register-code-again", |view| {
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            view.wait(PAUSE);
            view.press(&["code-again"]);
            leave(view);
        }),
        ("register-code-wrong", |view| {
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            send_code(view, |window, cx| window.input("1234 5678", cx));
        }),
        ("register-code-over", |view| {
            let over = Failure::Refused(ErrorCode::CodeOver);
            view.server.fails(Question::Prove, over);
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            send_code(view, |window, cx| window.input("1234 5678", cx));
        }),
        ("register-late", |view| {
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            let server = view.server.clone();
            view.happens(move || server.forgets_proofs());
            send_right_code(view);
        }),
        ("register-name", |view| {
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            send_right_code(view);
        }),
        ("register-name-errors", |view| {
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            send_right_code(view);
            finish(view, |window, cx| window.input("xxxxxx", cx));
        }),
        ("register-taken", |view| {
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            send_right_code(view);
            finish(view, |window, cx| window.input("eighteen red lamps", cx));
        }),
        ("register-busy", |view| {
            let too_many = Failure::Refused(ErrorCode::TooManyAttempts);
            view.server.fails(Question::Register, too_many);
            open(view, WhoMayRegister::Anybody);
            send_address(view);
            send_right_code(view);
            finish(view, |window, cx| window.input("eighteen red lamps", cx));
        }),
    ]
}

/// The same for a new password.
fn forgotten() -> Vec<(&'static str, Change)> {
    vec![
        ("forgot", |view| {
            view.press(&["forgot"]);
            leave(view);
        }),
        // With the own address, as from the settings.
        ("forgot-logged-in", |view| {
            view.server.is_logged_in.set(true);
            view.first = Some(First::Forgot);
            view.focus("forgot-email");
            view.act(|window, cx| window.input("a@example.com", cx));
            leave(view);
        }),
        ("forgot-no-mail", |view| {
            view.server.sends_mail.set(false);
            view.press(&["forgot"]);
        }),
        ("forgot-no-mail-contact", |view| {
            view.server.sends_mail.set(false);
            view.server.contact.replace(Some(CONTACT.into()));
            view.press(&["forgot"]);
        }),
        ("forgot-code", forget),
        ("forgot-password", |view| {
            forget(view);
            send_right_code(view);
        }),
        ("forgot-password-errors", |view| {
            forget(view);
            send_right_code(view);
            view.focus("新しいパスワード");
            view.act(|window, cx| window.input("xxxxxxxxxxxxxxx", cx));
            view.press(&["forgot-set"]);
            leave(view);
        }),
    ]
}

/// The page for a new account, on a server with this setting.
fn open(view: &mut View, who: WhoMayRegister) {
    view.server.who_may_register.set(who);
    // Without anybody there is no button that leads to it.
    view.first = Some(First::Register);
}

/// The first step to a new password, with the address of 参加者B.
fn forget(view: &mut View) {
    view.press(&["forgot"]);
    view.focus("forgot-email");
    view.act(|window, cx| window.input("b@example.com", cx));
    view.press(&["forgot-send"]);
    leave(view);
}

fn send_address(view: &mut View) {
    view.focus("register-email");
    view.act(|window, cx| window.input("b@example.com", cx));
    view.press(&["register-send"]);
    leave(view);
}

/// The first code that the server sends.
fn send_right_code(view: &mut View) {
    send_code(view, |window, cx| window.input("00000001", cx));
}

fn send_code(view: &mut View, type_it: fn(&mut Window, &mut App)) {
    view.focus("code");
    view.act(type_it);
    view.press(&["code-next"]);
    leave(view);
}

fn finish(view: &mut View, type_it: fn(&mut Window, &mut App)) {
    view.focus("register-name");
    view.act(|window, cx| window.input("参加者B", cx));
    view.focus("パスワード");
    view.act(type_it);
    view.press(&["register-finish"]);
    leave(view);
}

/// The next step, or a problem, puts the keyboard into a field, and the views show it nowhere.
pub fn leave(view: &mut View) {
    view.act(|window, cx| window.blur(cx));
}

/// The longest wait of which the server speaks here.
fn limit() -> Failure {
    Failure::TooOften {
        wait_seconds: 40 * 60,
    }
}

/// Nobody is logged in.
pub fn start() -> View {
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

pub fn type_in(view: &mut View, password: &'static str) {
    let type_it: fn(&mut Window, &mut App) = match password {
        PASSWORD => |window, cx| window.input(PASSWORD, cx),
        _ => |window, cx| window.input("seven grey geese", cx),
    };
    view.act(type_it);
}
