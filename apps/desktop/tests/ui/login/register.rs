//! Making an account, and a new password for whoever has forgotten theirs: every step from the address to the login.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::ui::First;
use clowdermeet_desktop::ui::account::code::PAUSE;
use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_desktop::ui::words::account::own;
use clowdermeet_desktop::ui::words::registering::{
    CLOSED, code as words, finish, forgotten, start,
};
use clowdermeet_protocol::{ErrorCode, Role, WhoMayRegister};
use gpui_kit::TestAppContext;

use super::*;
use crate::support::fake::registering::{registration_link, registration_link_entry};
use crate::support::fake::{LOGIN, person};

const NEW_PASSWORD_FIELD: &str = "新しいパスワード";
const NEW: &str = "nine quiet otters";
const SHORT: &str = "nine otters";
const WEAK: &str = "xxxxxxxxxxxxxxxxxx";

/// Nobody is logged in, and everybody who can reach the server may register there.
fn open_server() -> Rc<FakeServer> {
    let server = FakeServer::new(Role::Host);
    server.is_logged_in.set(false);
    server.who_may_register.set(WhoMayRegister::Anybody);
    server
}

/// Needs a link, and has one that works for one person.
fn server_with_link() -> Rc<FakeServer> {
    let server = open_server();
    server.who_may_register.set(WhoMayRegister::Link);
    let link = registration_link_entry("one");
    server.registration_links.borrow_mut().push(link);
    server
}

/// A window that begins with one of the two pages.
fn open_page(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
    first: First,
) -> AnyWindowHandle {
    let shared = cx.update(|cx| shared(server, mac, cx));
    let (window, _app) = open(cx, |window, cx| {
        cx.new(|cx| AppView::new(shared, first, window, cx))
    });
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    window
}

fn open_register(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> AnyWindowHandle {
    let mac = Mac::new(cx);
    let window = open_page(cx, server, &mac, First::Register);
    assert!(is_shown(cx, window, "register-page"));
    window
}

fn open_forgot(cx: &mut TestAppContext, server: &Rc<FakeServer>) -> AnyWindowHandle {
    let mac = Mac::new(cx);
    let window = open_page(cx, server, &mac, First::Forgot);
    assert!(is_shown(cx, window, "forgot-page"));
    window
}

fn close(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

fn title(cx: &mut TestAppContext, window: AnyWindowHandle) -> String {
    label(cx, window, "title").unwrap()
}

/// Everything that has a name there, in its order.
fn reads(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let elements = window.elements().into_iter();
        let labels = elements.filter_map(|element| Some(element.label()?.to_string()));
        labels.collect()
    })
    .unwrap()
}

/// The first step to a new account.
fn send(cx: &mut TestAppContext, window: AnyWindowHandle, email: &str) -> Option<String> {
    type_into(cx, window, "register-email", email);
    press(cx, window, "enter");
    label(cx, window, "register-problem")
}

/// The first step to a new password.
fn send_forgotten(cx: &mut TestAppContext, window: AnyWindowHandle, email: &str) -> Option<String> {
    type_into(cx, window, "forgot-email", email);
    press(cx, window, "enter");
    label(cx, window, "forgot-problem")
}

/// The second one, with the code from the last mail.
fn prove(cx: &mut TestAppContext, window: AnyWindowHandle, server: &FakeServer) {
    type_into(cx, window, "code", &server.last_code());
    press(cx, window, "enter");
}

/// The last one of a new account.
fn finish_as(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
    password: &str,
) -> Option<String> {
    type_into(cx, window, "register-name", name);
    type_into(cx, window, PASSWORD_FIELD, password);
    press(cx, window, "enter");
    label(cx, window, "register-problem")
}

/// The last one of a new password.
fn set(cx: &mut TestAppContext, window: AnyWindowHandle, password: &str) -> Option<String> {
    type_into(cx, window, NEW_PASSWORD_FIELD, password);
    press(cx, window, "enter");
    label(cx, window, "forgot-problem")
}

/// One of the two pages: what it begins with, its first question to the server, its field for the address, and the first step on it.
type Begin = (First, Question, &'static str, Try);
type Try = fn(&mut TestAppContext, AnyWindowHandle, &str) -> Option<String>;

fn both() -> [Begin; 2] {
    let register = Question::StartRegistering;
    let forgot = Question::StartPasswordReset;
    [
        (First::Register, register, "register-email", send),
        (First::Forgot, forgot, "forgot-email", send_forgotten),
    ]
}

fn said(sentence: &str) -> Option<String> {
    Some(sentence.to_owned())
}

#[gpui_kit::test]
fn an_account_is_made_in_three_steps(cx: &mut TestAppContext) {
    let server = open_server();
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    click(cx, window, "register");
    assert_eq!(title(cx, window), "アカウントを作る");
    assert!(has_focus(cx, window, "register-email") && !is_shown(cx, window, "register-link"));
    // Everything has to be filled in.
    click(cx, window, "register-send");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "register-email"));
    assert_eq!(server.times(Question::StartRegistering), 0);

    type_text(cx, window, " e@example.com ");
    click(cx, window, "register-send");
    assert_eq!(title(cx, window), words::TITLE);
    assert!(has_focus(cx, window, "code"));
    let mails = server.mails.borrow().clone();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].to, "e@example.com");

    prove(cx, window, &server);
    assert_eq!(title(cx, window), finish::TITLE);
    assert!(has_focus(cx, window, "register-name"));
    assert!(!mac.keeps_a_login());
    click(cx, window, "register-finish");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "register-name"));
    type_text(cx, window, "参加者E");
    press(cx, window, "enter");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, PASSWORD_FIELD));
    assert_eq!(server.times(Question::Register), 0);
    type_text(cx, window, NEW);
    press(cx, window, "enter");

    assert!(is_shown(cx, window, "home-page"));
    let account = server.account.borrow().clone();
    assert_eq!(account.email, "e@example.com");
    assert_eq!(account.display_name, "参加者E");
    let kept = mac.logins.kept();
    assert_eq!(kept.login.unwrap().name, "参加者E");
    assert!(kept.mark.is_some());
    // The person was in the app all the while.
    assert_eq!(mac.times_in_front.get(), 0);
    assert!(mac.pages.borrow().is_empty());
}

#[gpui_kit::test]
fn whoever_has_a_link_registers_with_it(cx: &mut TestAppContext) {
    let server = server_with_link();
    let window = open_register(cx, &server);
    assert!(has_focus(cx, window, "register-link"));
    click(cx, window, "register-send");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "register-link"));

    // The invitation to a meeting must not get to the server as something else, and neither must half a link.
    let whole = registration_link("one");
    let (_, token) = whole.split_once('#').unwrap();
    for other in [
        &link("room"),
        token,
        &whole[..whole.len() - 1],
        "登録用リンク",
    ] {
        type_into(cx, window, "register-link", other);
        assert_eq!(send(cx, window, "e@example.com"), said(start::NO_LINK));
        assert!(has_focus(cx, window, "register-link"), "{other}");
    }
    assert_eq!(server.times(Question::StartRegistering), 0);

    type_into(cx, window, "register-link", &registration_link("other"));
    press(cx, window, "enter");
    let why = label(cx, window, "register-problem");
    assert_eq!(why, said(start::LINK_USELESS));
    assert!(has_focus(cx, window, "register-link"));

    type_into(cx, window, "register-link", &whole);
    press(cx, window, "enter");
    prove(cx, window, &server);
    assert_eq!(finish_as(cx, window, "参加者E", NEW), None);
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(server.registration_links.borrow()[0].uses, 1);
}

#[gpui_kit::test]
fn what_is_no_address_does_not_go_out(cx: &mut TestAppContext) {
    let server = open_server();
    for (first, question, field, try_it) in both() {
        let window = open_page(cx, &server, &Mac::new(cx), first);
        for (typed, why) in [
            ("e.example.com", start::NO_ADDRESS),
            ("e f@example.com", start::NO_ADDRESS),
            ("参加者@example.com", start::NOT_ASCII),
        ] {
            assert_eq!(try_it(cx, window, typed), said(why), "{typed}");
            assert!(has_focus(cx, window, field));
        }
        assert_eq!(server.times(question), 0);
        // The rest is for the server to see.
        let invalid = Failure::Refused(ErrorCode::InvalidRequest);
        server.fails(question, invalid);
        let why = try_it(cx, window, "e@example.com");
        assert_eq!(why, said(start::NO_ADDRESS));
        close(cx, window);
    }
}

#[gpui_kit::test]
fn whoever_gets_no_mail_hears_why(cx: &mut TestAppContext) {
    let server = open_server();
    for (first, question, field, try_it) in both() {
        let window = open_page(cx, &server, &Mac::new(cx), first);
        for failure in [
            Failure::TooOften { wait_seconds: 3600 },
            Failure::Refused(ErrorCode::MailUnavailable),
            Failure::Unreachable,
        ] {
            server.fails(question, failure.clone());
            let why = try_it(cx, window, "e@example.com");
            assert_eq!(why, Some(failure.to_string()));
            assert!(has_focus(cx, window, field));
        }
        // What was typed is still there.
        server.answers_again(question);
        press(cx, window, "enter");
        assert!(is_shown(cx, window, "code"));
        close(cx, window);
    }
}

/// An administrator changes who may register while somebody types their address.
#[gpui_kit::test]
fn the_first_step_follows_the_setting(cx: &mut TestAppContext) {
    let server = server_with_link();
    server.who_may_register.set(WhoMayRegister::Anybody);
    let window = open_register(cx, &server);
    assert!(!is_shown(cx, window, "register-link"));

    server.who_may_register.set(WhoMayRegister::Link);
    let needed = Failure::Refused(ErrorCode::LinkNeeded).to_string();
    assert_eq!(send(cx, window, "e@example.com"), Some(needed));
    assert!(has_focus(cx, window, "register-link"));
    // From now on it has to be filled in.
    click(cx, window, "register-send");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, "register-link"));

    server.who_may_register.set(WhoMayRegister::Anybody);
    close(cx, window);
    let window = open_register(cx, &server);
    server.who_may_register.set(WhoMayRegister::Domains);
    server.domains.replace(vec!["example.org".into()]);
    let not_allowed = Failure::Refused(ErrorCode::AddressNotAllowed).to_string();
    let why = send(cx, window, "e@example.com");
    assert_eq!(why, Some(not_allowed));
    assert!(is_shown(cx, window, "register-link") && has_focus(cx, window, "register-email"));
    // Another address goes without one.
    assert_eq!(send(cx, window, "e@example.org"), None);
    assert!(is_shown(cx, window, "code"));
    // And with one every address does.
    click(cx, window, "code-back");
    type_into(cx, window, "register-link", &registration_link("one"));
    assert_eq!(send(cx, window, "e@example.com"), None);
    assert!(is_shown(cx, window, "code"));

    click(cx, window, "code-back");
    server.who_may_register.set(WhoMayRegister::Nobody);
    click(cx, window, "register-send");
    assert_eq!(title(cx, window), start::CLOSED);
    assert!(!is_shown(cx, window, "register-email"));
}

/// The same between the first step and the last one.
#[gpui_kit::test]
fn at_the_last_step_the_setting_counts_again(cx: &mut TestAppContext) {
    for (who, code) in [
        (WhoMayRegister::Link, ErrorCode::LinkNeeded),
        (WhoMayRegister::Domains, ErrorCode::AddressNotAllowed),
        (WhoMayRegister::Nobody, ErrorCode::RegisteringClosed),
    ] {
        let server = open_server();
        let window = open_register(cx, &server);
        send(cx, window, "e@example.com");
        prove(cx, window, &server);
        server.who_may_register.set(who);
        let why = finish_as(cx, window, "参加者E", NEW);
        if who == WhoMayRegister::Nobody {
            assert_eq!(title(cx, window), start::CLOSED);
        } else {
            // Back to the first step, which has the field for a link from now on.
            assert_eq!(why, Some(Failure::Refused(code).to_string()));
            assert_eq!(value(cx, window, "register-email"), "e@example.com");
            assert!(is_shown(cx, window, "register-link"));
        }
        assert_eq!(server.account.borrow().id, person("a").id);
        close(cx, window);
    }

    // Whoever has used a link hears that it was the link.
    let server = server_with_link();
    let window = open_register(cx, &server);
    type_into(cx, window, "register-link", &registration_link("one"));
    send(cx, window, "e@example.com");
    prove(cx, window, &server);
    let links = server.registration_links.take();
    let why = finish_as(cx, window, "参加者E", NEW);
    assert_eq!(why, said(finish::LINK_OVER));
    assert_eq!(title(cx, window), finish::TITLE);
    server.registration_links.replace(links);
    click(cx, window, "register-finish");
    assert!(is_shown(cx, window, "home-page"));
}

#[gpui_kit::test]
fn a_refused_name_or_password_can_be_corrected(cx: &mut TestAppContext) {
    let server = open_server();
    let window = open_register(cx, &server);
    send(cx, window, "b@example.com");
    prove(cx, window, &server);
    let weak = Failure::Refused(ErrorCode::WeakPassword).to_string();
    for (password, why) in [(SHORT, own::TOO_SHORT), (WEAK, weak.as_str())] {
        let problem = finish_as(cx, window, "参加者E", password);
        assert_eq!(problem, said(why));
        assert!(has_focus(cx, window, PASSWORD_FIELD));
    }
    // 参加者B has got this one meanwhile.
    let taken = Failure::Refused(ErrorCode::AddressTaken).to_string();
    assert_eq!(finish_as(cx, window, "参加者E", NEW), Some(taken));
    server.others.borrow_mut().clear();

    let busy = Failure::Refused(ErrorCode::TooManyAttempts);
    for (failure, why) in [
        (busy, finish::BUSY.to_owned()),
        (Failure::Unreachable, Failure::Unreachable.to_string()),
    ] {
        server.fails(Question::Register, failure);
        click(cx, window, "register-finish");
        assert_eq!(label(cx, window, "register-problem"), Some(why));
    }
    // Somebody was faster in another window, and that is no problem of this one.
    server.fails(Question::Register, Failure::OtherLogin);
    click(cx, window, "register-finish");
    assert!(!is_shown(cx, window, "register-problem"));

    // What was typed is still there.
    server.answers_again(Question::Register);
    click(cx, window, "register-finish");
    assert!(is_shown(cx, window, "home-page"));
}

#[gpui_kit::test]
fn a_new_password_can_be_corrected_too(cx: &mut TestAppContext) {
    let server = open_server();
    let window = open_forgot(cx, &server);
    send_forgotten(cx, window, "a@example.com");
    prove(cx, window, &server);
    click(cx, window, "forgot-set");
    assert!(is_shown(cx, window, "missing") && has_focus(cx, window, NEW_PASSWORD_FIELD));
    let weak = Failure::Refused(ErrorCode::WeakPassword).to_string();
    for (password, why) in [(SHORT, own::TOO_SHORT), (WEAK, weak.as_str())] {
        assert_eq!(set(cx, window, password), said(why));
        assert!(has_focus(cx, window, NEW_PASSWORD_FIELD));
    }
    let busy = Failure::Refused(ErrorCode::TooManyAttempts);
    for (failure, why) in [
        (busy, finish::BUSY.to_owned()),
        (Failure::Unreachable, Failure::Unreachable.to_string()),
    ] {
        server.fails(Question::ResetPassword, failure);
        assert_eq!(set(cx, window, NEW), Some(why));
    }
    assert_eq!(*server.password.borrow(), PASSWORD);
    server.answers_again(Question::ResetPassword);
    click(cx, window, "forgot-set");
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(*server.password.borrow(), NEW);
}

/// Nobody can be reached there, so nobody proves anything.
#[gpui_kit::test]
fn a_server_without_mail_asks_for_no_code(cx: &mut TestAppContext) {
    let server = server_with_link();
    server.sends_mail.set(false);
    let window = open_register(cx, &server);
    assert_eq!(
        label(cx, window, "register-send").as_deref(),
        Some(start::NEXT)
    );
    type_into(cx, window, "register-link", &registration_link("one"));
    let too_often = Failure::TooOften { wait_seconds: 3600 };
    server.fails(Question::StartRegistering, too_often.clone());
    let why = send(cx, window, "参加者E@example.com").unwrap();
    assert_ne!(why, too_often.to_string());
    assert!(!why.contains("メール"), "{why}");
    server.answers_again(Question::StartRegistering);
    // Letters that no mail of ours could reach do no harm.
    click(cx, window, "register-send");
    assert_eq!(title(cx, window), finish::TITLE);
    assert_eq!(finish_as(cx, window, "参加者E", NEW), None);
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(server.times(Question::Prove), 0);
    assert!(!server.account.borrow().email_proven);
}

/// Somebody may only have mistyped theirs, and nobody reads a mail that would say so.
#[gpui_kit::test]
fn without_mail_an_address_that_is_taken_leads_back_to_its_field(cx: &mut TestAppContext) {
    let server = server_with_link();
    let taken = Failure::Refused(ErrorCode::AddressTaken).to_string();
    for mail in [false, true] {
        server.sends_mail.set(mail);
        let window = open_register(cx, &server);
        type_into(cx, window, "register-link", &registration_link("one"));
        assert_eq!(send(cx, window, "b@example.com"), None);
        if mail {
            prove(cx, window, &server);
        }
        assert_eq!(finish_as(cx, window, "参加者E", NEW).as_ref(), Some(&taken));
        assert_eq!(is_shown(cx, window, "register-email"), !mail);
        if !mail {
            assert!(has_focus(cx, window, "register-email"));
            assert_eq!(value(cx, window, "register-email"), "b@example.com");
        }
        close(cx, window);
    }
}

#[gpui_kit::test]
fn on_a_closed_server_there_is_nothing_to_fill_in(cx: &mut TestAppContext) {
    let server = open_server();
    server.who_may_register.set(WhoMayRegister::Nobody);
    let window = open_register(cx, &server);
    assert_eq!(title(cx, window), start::CLOSED);
    assert_eq!(label(cx, window, "page-text"), said(start::CLOSED_TEXT));
    assert!(!is_shown(cx, window, "register-email") && !is_shown(cx, window, "contact"));
    assert_eq!(
        walk(cx, window, &["tab"; 3]),
        ["brand", "to-login", "source"]
    );
    click(cx, window, "to-login");
    assert!(is_shown(cx, window, "login-page"));
    close(cx, window);

    // Without mail nobody can prove that a forgotten password is theirs.
    server.sends_mail.set(false);
    server.contact.replace(Some("admin@example.com".into()));
    let window = open_forgot(cx, &server);
    assert_eq!(title(cx, window), forgotten::NOT_HERE);
    assert_eq!(
        label(cx, window, "page-text"),
        said(forgotten::NOT_HERE_TEXT)
    );
    let contact = label(cx, window, "contact").unwrap();
    assert!(contact.ends_with("admin@example.com"), "{contact}");
    assert!(!is_shown(cx, window, "forgot-email"));
    close(cx, window);

    // Whoever is logged in goes home from there.
    server.is_logged_in.set(true);
    for first in [First::Register, First::Forgot] {
        let mac = Mac::with_login(cx);
        let window = open_page(cx, &server, &mac, first);
        assert!(is_shown(cx, window, "contact") && !is_shown(cx, window, "to-login"));
        click(cx, window, "home");
        assert!(is_shown(cx, window, "home-page"));
        close(cx, window);
    }
}

/// Before the server has said what it offers, nobody types anything in vain.
#[gpui_kit::test]
fn both_pages_wait_for_the_server(cx: &mut TestAppContext) {
    for (button, field) in [("register", "register-email"), ("forgot", "forgot-email")] {
        let server = open_server();
        let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
        type_into(cx, window, "email", "e@example.com");
        server.never_answers(Question::LoginOptions);
        click(cx, window, button);
        assert!(is_shown(cx, window, "page-loading") && !is_shown(cx, window, field));
        click(cx, window, "to-login");
        assert!(is_shown(cx, window, "login-page"));

        type_into(cx, window, "email", "e@example.com");
        server.fails(Question::LoginOptions, Failure::Unreachable);
        click(cx, window, button);
        assert!(is_shown(cx, window, "page-error"));
        let why = label(cx, window, "page-text");
        assert_eq!(why, Some(Failure::Unreachable.to_string()));
        server.answers_again(Question::LoginOptions);
        click(cx, window, "reload");
        assert_eq!(value(cx, window, field), "e@example.com");
        assert!(has_focus(cx, window, field));
        close(cx, window);
    }
}

#[gpui_kit::test]
fn one_press_is_enough(cx: &mut TestAppContext) {
    let server = open_server();
    server.never_answers(Question::StartRegistering);
    server.never_answers(Question::Register);
    let window = open_register(cx, &server);
    send(cx, window, "e@example.com");
    let busy = label(cx, window, "register-send");
    assert_eq!(busy.as_deref(), Some(start::SENDING));
    press(cx, window, "enter");
    click(cx, window, "register-send");
    assert_eq!(server.times(Question::StartRegistering), 1);
    close(cx, window);

    server.answers_again(Question::StartRegistering);
    let window = open_register(cx, &server);
    send(cx, window, "e@example.com");
    prove(cx, window, &server);
    finish_as(cx, window, "参加者E", NEW);
    let busy = label(cx, window, "register-finish");
    assert_eq!(busy.as_deref(), Some(finish::REGISTERING));
    press(cx, window, "enter");
    click(cx, window, "register-finish");
    assert_eq!(server.times(Question::Register), 1);
    close(cx, window);

    server.never_answers(Question::ResetPassword);
    let window = open_forgot(cx, &server);
    send_forgotten(cx, window, "a@example.com");
    prove(cx, window, &server);
    set(cx, window, NEW);
    let busy = label(cx, window, "forgot-set");
    assert_eq!(busy.as_deref(), Some(forgotten::SETTING));
    press(cx, window, "enter");
    click(cx, window, "forgot-set");
    assert_eq!(server.times(Question::ResetPassword), 1);
}

/// Every other login of the account ends with the old password, and this Mac gets a new one.
#[gpui_kit::test]
fn a_new_password_brings_a_login(cx: &mut TestAppContext) {
    let server = open_server();
    let mac = Mac::new(cx);
    let window = open_app(cx, &server, &mac, Prefill::default());
    type_into(cx, window, "email", "a@example.com");
    click(cx, window, "forgot");
    assert_eq!(title(cx, window), forgotten::TITLE);
    click(cx, window, "forgot-send");
    assert_eq!(title(cx, window), words::TITLE);
    prove(cx, window, &server);
    assert_eq!(title(cx, window), forgotten::NEW_PASSWORD);
    assert!(has_focus(cx, window, NEW_PASSWORD_FIELD) && !mac.keeps_a_login());
    assert!(reads(cx, window).iter().any(|text| text == forgotten::SET));
    assert_eq!(set(cx, window, NEW), None);
    assert!(is_shown(cx, window, "home-page") && mac.keeps_a_login());
    assert_eq!(*server.password.borrow(), NEW);
    assert!(server.logins.borrow().iter().all(|login| login.current));
}

/// A stranger may be reading. Whether somebody has an account here is only for whoever reads their mail.
#[gpui_kit::test]
fn nobody_learns_whether_there_is_an_account(cx: &mut TestAppContext) {
    let server = open_server();
    let known = "a@example.com";
    let unknown = "f@example.com";
    for is_new in [true, false] {
        let seen = [known, unknown].map(|address| {
            let (window, sent_to) = match is_new {
                true => {
                    let window = open_register(cx, &server);
                    send(cx, window, address);
                    (window, words::sent_to(address))
                }
                false => {
                    let window = open_forgot(cx, &server);
                    send_forgotten(cx, window, address);
                    (window, forgotten::sent_to(address))
                }
            };
            // So it does not claim that somebody has got a mail who may have none.
            assert_eq!(label(cx, window, "step-text"), Some(sent_to));
            let mut seen = reads(cx, window);
            type_into(cx, window, "code", "99999999");
            press(cx, window, "enter");
            seen.extend(reads(cx, window));
            wait(cx, PAUSE.as_secs());
            click(cx, window, "code-again");
            seen.extend(reads(cx, window));
            close(cx, window);
            let seen = seen.into_iter();
            let seen = seen.map(|text| text.replace(address, "ADDRESS"));
            seen.collect::<Vec<_>>()
        });
        assert!(seen[0].contains(&words::SENT_AGAIN.to_owned()));
        assert_eq!(seen[0], seen[1]);
    }
    // The mail is what differs. Only for registering does it reach somebody who has no account.
    let mails = server.mails.borrow();
    let to_unknown = mails.iter().filter(|mail| mail.to == unknown);
    assert_eq!(to_unknown.count(), 2);
}

/// Whoever goes away in the middle has neither an account nor a login.
#[gpui_kit::test]
fn closing_the_window_in_the_middle_leaves_no_login(cx: &mut TestAppContext) {
    for steps in 0..3 {
        let server = open_server();
        let mac = Mac::new(cx);
        for first in [First::Register, First::Forgot] {
            let is_new = matches!(first, First::Register);
            let window = open_page(cx, &server, &mac, first);
            if steps > 0 {
                match is_new {
                    true => send(cx, window, "e@example.com"),
                    false => send_forgotten(cx, window, "a@example.com"),
                };
            }
            if steps > 1 {
                prove(cx, window, &server);
                let field = if is_new {
                    PASSWORD_FIELD
                } else {
                    NEW_PASSWORD_FIELD
                };
                type_into(cx, window, field, NEW);
            }
            close(cx, window);
            assert!(!mac.keeps_a_login() && !server.is_logged_in.get());
        }
        assert_eq!(server.times(Question::Register), 0);
        assert_eq!(server.times(Question::ResetPassword), 0);
        assert_eq!(server.account.borrow().email, "a@example.com");
        assert_eq!(*server.password.borrow(), PASSWORD);
    }
}

/// Anybody on the way could read the code and the password.
#[gpui_kit::test]
fn without_encryption_nothing_goes_out(cx: &mut TestAppContext) {
    let server = open_server();
    server.offers_login.set(false);
    let why = Some(Failure::NotEncrypted.to_string());
    let window = open_register(cx, &server);
    assert_eq!(send(cx, window, "e@example.com"), why);
    assert!(is_shown(cx, window, "register-email") && !is_shown(cx, window, "code"));
    let window = open_forgot(cx, &server);
    assert_eq!(send_forgotten(cx, window, "a@example.com"), why);
    assert!(is_shown(cx, window, "forgot-email") && !is_shown(cx, window, "code"));
    assert!(server.mails.borrow().is_empty());
}

/// Until the last step the login that is there goes on.
#[gpui_kit::test]
fn whoever_is_logged_in_gets_another_login_at_the_end(cx: &mut TestAppContext) {
    let server = open_server();
    server.is_logged_in.set(true);
    let mac = Mac::with_login(cx);
    let window = open_page(cx, &server, &mac, First::Register);
    let token = |mac: &Mac| mac.logins.kept().login.unwrap().token.0;
    let replaced = |cx: &mut TestAppContext| {
        let line = label(cx, window, "logged-in-as").unwrap();
        assert!(line.starts_with("参加者Aさんでログイン中です。"), "{line}");
    };
    replaced(cx);
    send(cx, window, "e@example.com");
    replaced(cx);
    prove(cx, window, &server);
    replaced(cx);
    let taken = Failure::Refused(ErrorCode::AddressTaken);
    server.fails(Question::Register, taken);
    assert!(finish_as(cx, window, "参加者E", NEW).is_some());
    assert_eq!(token(&mac), LOGIN);
    assert_eq!(mac.logins.kept().login.unwrap().name, "参加者A");
    server.answers_again(Question::Register);
    click(cx, window, "register-finish");
    assert!(is_shown(cx, window, "home-page"));
    assert_eq!(mac.logins.kept().login.unwrap().name, "参加者E");
    let account = label(cx, window, "account");
    assert_eq!(account.as_deref(), Some("アカウント：参加者E"));
}

/// Afterwards it begins with the address, which is still there.
#[gpui_kit::test]
fn a_proof_is_good_for_half_an_hour(cx: &mut TestAppContext) {
    let server = open_server();
    for is_new in [true, false] {
        for is_proven in [false, true] {
            let (window, field, problem) = match is_new {
                true => {
                    let window = open_register(cx, &server);
                    send(cx, window, "e@example.com");
                    (window, "register-email", "register-problem")
                }
                false => {
                    let window = open_forgot(cx, &server);
                    send_forgotten(cx, window, "a@example.com");
                    (window, "forgot-email", "forgot-problem")
                }
            };
            if is_proven {
                prove(cx, window, &server);
            }
            server.forgets_proofs();
            match (is_proven, is_new) {
                (false, _) => {
                    prove(cx, window, &server);
                }
                (true, true) => {
                    finish_as(cx, window, "参加者E", NEW);
                }
                (true, false) => {
                    set(cx, window, NEW);
                }
            }
            assert_eq!(label(cx, window, problem), said(words::TOO_LATE));
            let address = value(cx, window, field);
            assert_eq!(
                address,
                if is_new {
                    "e@example.com"
                } else {
                    "a@example.com"
                }
            );
            assert!(has_focus(cx, window, field));
            // The next try says nothing of it any more.
            press(cx, window, "enter");
            assert!(is_shown(cx, window, "code") && !is_shown(cx, window, problem));
            close(cx, window);
        }
    }
    assert_eq!(server.account.borrow().email, "a@example.com");
    assert_eq!(*server.password.borrow(), PASSWORD);
}

/// Whoever has such a one reads all of it.
#[gpui_kit::test]
fn a_long_address_stays_on_the_page(cx: &mut TestAppContext) {
    let server = open_server();
    server.contact.replace(Some("x".repeat(200)));
    let is_within = |cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str| {
        cx.simulate_window_resize(window, size(px(640.), px(480.)));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let text = window.find(id).bounds();
            assert!(text.size.height > px(40.), "{id} has more than one line");
            text.left() >= px(0.) && text.right() <= px(640.)
        })
        .unwrap()
    };
    let window = open_register(cx, &server);
    let address = format!("{}@{}example.com", "e".repeat(64), "mail.".repeat(30));
    send(cx, window, &address);
    assert!(is_within(cx, window, "step-text"));
    prove(cx, window, &server);
    assert!(is_within(cx, window, "step-text"));
    close(cx, window);

    server.who_may_register.set(WhoMayRegister::Nobody);
    let window = open_register(cx, &server);
    assert!(is_within(cx, window, "contact"));
}

#[gpui_kit::test]
fn a_mistyped_address_can_be_corrected(cx: &mut TestAppContext) {
    let server = server_with_link();
    let window = open_register(cx, &server);
    type_into(cx, window, "register-link", &registration_link("one"));
    send(cx, window, "ee@example.com");
    click(cx, window, "code-back");
    assert_eq!(value(cx, window, "register-link"), registration_link("one"));
    assert_eq!(value(cx, window, "register-email"), "ee@example.com");
    assert!(!is_shown(cx, window, "register-problem"));
    assert_eq!(send(cx, window, "e@example.com"), None);
    prove(cx, window, &server);
    finish_as(cx, window, "参加者E", NEW);
    assert_eq!(server.account.borrow().email, "e@example.com");
    let window = open_forgot(cx, &server);
    send_forgotten(cx, window, "f@example.com");
    click(cx, window, "code-back");
    assert_eq!(value(cx, window, "forgot-email"), "f@example.com");
    assert!(has_focus(cx, window, "forgot-email"));
}

/// 参加者A has forgotten the password, and is a guest in the call until there is a new one.
#[gpui_kit::test]
fn the_call_goes_on_with_the_new_login(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let mac = Mac::new(cx);
    let call = open_as_guest(cx, &server, &mac);
    click(cx, call, "more");
    click(cx, call, "more-login");
    click(cx, call, "forgot");
    let others = cx.windows().into_iter().filter(|window| *window != call);
    let [window] = others.collect::<Vec<_>>()[..] else {
        panic!("one window beside the call");
    };
    send_forgotten(cx, window, "a@example.com");
    prove(cx, window, &server);
    assert_eq!(label(cx, call, "own-role").as_deref(), Some("ゲスト"));
    set(cx, window, NEW);
    assert!(is_shown(cx, window, "home-page"));
    assert!(is_shown(cx, call, "leave") && !is_shown(cx, call, "login-dialog"));
    assert_eq!(label(cx, call, "own-role").as_deref(), Some("共同ホスト"));
    assert_eq!(server.joined_as.borrow().len(), 1);
}

/// The way through the browser is on the form for logging in.
#[gpui_kit::test]
fn where_no_password_is_typed_nobody_gets_stuck(cx: &mut TestAppContext) {
    let server = open_server();
    for first in [First::Register, First::Forgot] {
        let is_new = matches!(first, First::Register);
        let mut mac = Mac::new(cx);
        mac.outside.secrets = Secrets::InTheBrowser;
        let window = open_page(cx, &server, &mac, first);
        match is_new {
            true => send(cx, window, "e@example.com"),
            false => send_forgotten(cx, window, "a@example.com"),
        };
        prove(cx, window, &server);
        assert!(is_shown(cx, window, "login-page") && is_shown(cx, window, "login-browser"));
        close(cx, window);
    }
}

/// The form for logging in says it in the place of the button that would lead nowhere.
#[gpui_kit::test]
fn the_form_says_that_nobody_registers(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    server.is_logged_in.set(false);
    server.who_may_register.set(WhoMayRegister::Nobody);
    for secrets in [Secrets::Drawn, Secrets::InTheBrowser] {
        let mut mac = Mac::new(cx);
        mac.outside.secrets = secrets;
        let page = open_app(cx, &server, &mac, Prefill::default());
        let call = open_as_guest(cx, &server, &mac);
        click(cx, call, "more");
        click(cx, call, "more-login");
        for window in [page, call] {
            assert!(!is_shown(cx, window, "register") && is_shown(cx, window, "forgot"));
            assert_eq!(label(cx, window, "register-closed"), said(CLOSED));
            close(cx, window);
        }
    }

    // As long as nobody knows, the page behind the button says what is the case.
    server.never_answers(Question::LoginOptions);
    let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
    assert!(is_shown(cx, window, "register") && !is_shown(cx, window, "register-closed"));
    server.fails(Question::LoginOptions, Failure::Unreachable);
    let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
    assert!(is_shown(cx, window, "register") && !is_shown(cx, window, "register-closed"));
}
