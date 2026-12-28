//! The ways to the pages for making an account and for a forgotten password, and back from there.

use clowdermeet_desktop::ui::First;
use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_protocol::WhoMayRegister;

use super::*;

const ASIDES: [(&str, &str, &str); 2] = [
    ("register", "register-page", "register-email"),
    ("forgot", "forgot-page", "forgot-email"),
];

/// What is filled in on each of them, step by step.
type Steps = [&'static [&'static str]; 3];
const REGISTERING: Steps = [
    &["register-email"],
    &["code"],
    &["register-name", "パスワード"],
];
const FORGOTTEN: Steps = [&["forgot-email"], &["code"], &["新しいパスワード"]];
const NEW: &str = "nine quiet otters";

/// Whoever can reach it may register there, so both pages begin with the address and not with a link.
fn open_server(role: Role) -> Rc<FakeServer> {
    let server = FakeServer::new(role);
    server.who_may_register.set(WhoMayRegister::Anybody);
    server
}

/// Everything of one step but its button.
fn fill_in(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    server: &FakeServer,
    step: &[&'static str],
) {
    for field in step {
        let text = match *field {
            "register-email" => "e@example.com".to_owned(),
            "forgot-email" => "a@example.com".to_owned(),
            "code" => server.last_code(),
            "register-name" => "参加者E".to_owned(),
            _ => NEW.to_owned(),
        };
        type_into(cx, window, field, &text);
    }
}

/// With all steps 参加者E has an account in the end, or 参加者A a new password.
fn go_through(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    server: &FakeServer,
    steps: &[&[&'static str]],
) {
    for step in steps {
        fill_in(cx, window, server, step);
        press(cx, window, "enter");
    }
}

/// Opens the dialog for logging in, over the page before joining or over the call.
fn open_dialog(cx: &mut TestAppContext, window: AnyWindowHandle) {
    if is_shown(cx, window, "leave") {
        click(cx, window, "more");
        click(cx, window, "more-login");
    } else {
        click(cx, window, "login");
    }
    assert!(is_shown(cx, window, "login-dialog"));
}

/// Without a login, before joining or in the call.
fn open_as_guest(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    mac: &Mac,
    is_in_call: bool,
) -> AnyWindowHandle {
    server.is_logged_in.set(false);
    let prefill = Prefill {
        name: Some("参加者E".into()),
        join_when_ready: is_in_call,
        ..with_link()
    };
    let window = open_app(cx, server, mac, prefill);
    assert_eq!(is_shown(cx, window, "leave"), is_in_call);
    window
}

fn the_other_window(cx: &mut TestAppContext, window: AnyWindowHandle) -> AnyWindowHandle {
    let others = other_windows(cx, window);
    let [other] = others[..] else {
        panic!("{} other windows", others.len());
    };
    other
}

fn close(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

/// What they wanted before is still there, whichever way they take.
#[gpui_kit::test]
fn every_way_to_a_login_leads_back_to_what_was_wanted(cx: &mut TestAppContext) {
    let pages: [(&str, &[&str]); 6] = [
        ("home-page", &[]),
        ("create-page", &["new-meeting"]),
        ("meeting-page", &["settings-room"]),
        ("records-page", &["recordings-room"]),
        ("settings-page", &["account", "settings"]),
        ("accounts-page", &["account", "accounts"]),
    ];
    for (page, way) in pages {
        let server = open_server(Role::Host);
        server.account.borrow_mut().is_admin = true;
        let mac = Mac::with_login(cx);
        let shared = cx.update(|cx| shared(&server, &mac, cx));
        let login = shared.login.clone();
        let (window, _app) = open(cx, |window, cx| {
            cx.new(|cx| AppView::new(shared, Prefill::default(), window, cx))
        });
        cx.simulate_window_resize(window, first_size());
        for id in way {
            click(cx, window, id);
        }
        assert!(is_shown(cx, window, page), "{page}");
        let end_login = |cx: &mut TestAppContext| {
            server.is_logged_in.set(false);
            login.update(cx, |login, cx| login.look_again(cx));
            assert!(is_shown(cx, window, "login-page"), "{page}");
        };

        // To each of the two pages, back to the form, and in with another way.
        end_login(cx);
        for (button, aside, _) in ASIDES {
            click(cx, window, button);
            assert!(is_shown(cx, window, aside), "{page} {aside}");
            click(cx, window, "to-login");
            assert!(is_shown(cx, window, "login-page"), "{page} {aside}");
        }
        log_in_by_browser(cx, window, &server);
        assert!(is_shown(cx, window, page), "{page}");

        // To the end of each of them.
        end_login(cx);
        click(cx, window, "forgot");
        go_through(cx, window, &server, &FORGOTTEN);
        assert!(is_shown(cx, window, page), "{page}");
        assert!(mac.keeps_a_login());
        end_login(cx);
        click(cx, window, "register");
        go_through(cx, window, &server, &REGISTERING);
        // Whoever is new is no administrator.
        let shown = match page {
            "accounts-page" => "page-forbidden",
            page => page,
        };
        assert!(is_shown(cx, window, shown), "{page}");
        assert_eq!(
            label(cx, window, "account").as_deref(),
            Some("アカウント：参加者E")
        );
        assert_eq!(other_windows(cx, window), []);
        close(cx, window);
    }
}

#[gpui_kit::test]
fn the_address_goes_along_from_the_page(cx: &mut TestAppContext) {
    for (button, page, field) in ASIDES {
        let server = open_server(Role::Host);
        server.is_logged_in.set(false);
        let window = open_app(cx, &server, &Mac::new(cx), Prefill::default());
        type_into(cx, window, "email", "b@example.com");
        click(cx, window, button);
        assert!(is_shown(cx, window, page) && has_focus(cx, window, field));
        assert_eq!(value(cx, window, field), "b@example.com", "{page}");
        close(cx, window);
    }
}

/// The page before joining and the call stay as they are, and hear of the login when it is there.
#[gpui_kit::test]
fn from_a_dialog_a_window_of_its_own_opens(cx: &mut TestAppContext) {
    let ways = [(REGISTERING, "参加者E"), (FORGOTTEN, "参加者A")];
    for ((button, page, field), (steps, name)) in ASIDES.into_iter().zip(ways) {
        for is_in_call in [false, true] {
            let server = open_server(Role::CoHost);
            let mac = Mac::new(cx);
            let window = open_as_guest(cx, &server, &mac, is_in_call);
            open_dialog(cx, window);
            type_into(cx, window, "email", "b@example.com");
            click(cx, window, button);
            let aside = the_other_window(cx, window);
            assert!(is_shown(cx, aside, page) && has_focus(cx, aside, field));
            // As a new tab of a browser, it begins with nothing.
            assert_eq!(value(cx, aside, field), "", "{page}");
            assert!(is_shown(cx, window, "login-dialog"));
            assert_eq!(value(cx, window, "email"), "b@example.com");
            assert_eq!(is_shown(cx, window, "leave"), is_in_call);
            assert!(mac.pages.borrow().is_empty());

            go_through(cx, aside, &server, &steps);
            assert_eq!(mac.times_in_front.get(), 0);
            assert!(!is_shown(cx, window, "login-dialog"));
            assert_eq!(is_shown(cx, window, "leave"), is_in_call);
            assert!(is_shown(cx, aside, "home-page"));
            if is_in_call {
                let role = label(cx, window, "own-role");
                assert_eq!(role.as_deref(), Some("共同ホスト"));
            } else {
                let line = label(cx, window, "logged-in-as");
                assert_eq!(line, Some(format!("{name}さんでログイン中")));
            }
            close(cx, aside);
            close(cx, window);
        }
    }
}

/// Something may be half typed in it.
#[gpui_kit::test]
fn a_second_press_brings_that_window_to_the_front(cx: &mut TestAppContext) {
    let server = open_server(Role::CoHost);
    let mut mac = Mac::new(cx);
    // There is no real window in a test, so nothing comes to anybody's front.
    mac.outside.in_sight = true;
    let window = open_as_guest(cx, &server, &mac, true);
    open_dialog(cx, window);
    click(cx, window, "register");
    let aside = the_other_window(cx, window);
    type_text(cx, aside, "e@example");
    // The other page is not a second one: whoever has one of them gets on from there.
    for button in ["register", "forgot"] {
        cx.update_window(window, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.active_window()), Some(window));
        click(cx, window, button);
        assert_eq!(the_other_window(cx, window), aside, "{button}");
        assert_eq!(cx.update(|cx| cx.active_window()), Some(aside), "{button}");
        assert!(is_shown(cx, aside, "register-page"), "{button}");
        assert_eq!(value(cx, aside, "register-email"), "e@example");
    }

    // Once it is closed the next press opens another one. Nobody has logged in by any of that.
    close(cx, aside);
    assert!(!mac.keeps_a_login() && is_shown(cx, window, "login-dialog"));
    click(cx, window, "forgot");
    let aside = the_other_window(cx, window);
    assert!(is_shown(cx, aside, "forgot-page"));
}

#[gpui_kit::test]
fn two_quick_presses_open_one_window(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let window = open_as_guest(cx, &server, &Mac::new(cx), true);
    open_dialog(cx, window);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("register", cx);
        window.click("register", cx);
    })
    .unwrap();
    let aside = the_other_window(cx, window);
    assert!(is_shown(cx, aside, "register-page"));
}

/// 参加者A is a stranger in this meeting, and makes a new one beside it.
#[gpui_kit::test]
fn no_other_window_changes_its_page(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    server.is_logged_in.set(true);
    let (window, _mac) = open_call(cx, &server);
    click(cx, window, "brand");
    let second = the_other_window(cx, window);
    click(cx, second, "new-meeting");
    type_text(cx, second, "企画会議");

    click(cx, window, "more");
    click(cx, window, "more-login");
    assert!(is_shown(cx, window, "not-invited"));
    click(cx, window, "login");
    click(cx, window, "register");
    let others = other_windows(cx, window);
    assert_eq!(others.len(), 2);
    let aside = *others.iter().find(|other| **other != second).unwrap();
    assert!(is_shown(cx, aside, "register-page"));
    assert!(is_shown(cx, second, "create-page") && is_shown(cx, window, "leave"));
    press(cx, second, "enter");
    assert_eq!(server.created.borrow()[0].title, "企画会議");
}

/// As in another tab of a browser: the page says who is logged in now, and nothing else on it changes.
#[gpui_kit::test]
fn a_login_in_another_window_leaves_what_is_half_typed(cx: &mut TestAppContext) {
    let ways = [(REGISTERING, "参加者E"), (FORGOTTEN, "参加者A")];
    for ((button, page, _), (steps, name)) in ASIDES.into_iter().zip(ways) {
        for (count, step) in steps.into_iter().enumerate() {
            let server = open_server(Role::CoHost);
            let mac = Mac::new(cx);
            let window = open_as_guest(cx, &server, &mac, true);
            open_dialog(cx, window);
            click(cx, window, button);
            let aside = the_other_window(cx, window);
            go_through(cx, aside, &server, &steps[..count]);
            fill_in(cx, aside, &server, step);
            let typed = |cx: &mut TestAppContext| -> Vec<String> {
                step.iter().map(|field| value(cx, aside, field)).collect()
            };
            let before = typed(cx);
            assert!(!is_shown(cx, aside, "logged-in-as"));

            log_in_by_browser(cx, window, &server);
            assert!(!is_shown(cx, window, "login-dialog") && is_shown(cx, window, "leave"));
            assert!(is_shown(cx, aside, page), "{page} {step:?}");
            let line = label(cx, aside, "logged-in-as").unwrap();
            assert!(line.starts_with("参加者Aさんでログイン中です。"), "{line}");
            assert_eq!(typed(cx), before);
            assert!(has_focus(cx, aside, step[step.len() - 1]), "{step:?}");

            // It goes on from there, and only its own end leads away from it.
            press(cx, aside, "enter");
            go_through(cx, aside, &server, &steps[count + 1..]);
            assert!(is_shown(cx, aside, "home-page"), "{page} {step:?}");
            assert_eq!(mac.logins.kept().login.unwrap().name, name);
            assert_eq!(*server.password.borrow(), NEW);
            assert!(is_shown(cx, window, "leave"));
            close(cx, aside);
            close(cx, window);
        }
    }
}

/// A page for registering in the window beside the call is one of them too.
#[gpui_kit::test]
fn the_first_page_does_not_take_its_place(cx: &mut TestAppContext) {
    let server = open_server(Role::Guest);
    let window = open_as_guest(cx, &server, &Mac::new(cx), true);
    click(cx, window, "brand");
    let beside = the_other_window(cx, window);
    assert!(is_shown(cx, beside, "login-page"));
    click(cx, beside, "register");
    type_text(cx, beside, "e@example");

    open_dialog(cx, window);
    click(cx, window, "register");
    assert_eq!(the_other_window(cx, window), beside);
    assert_eq!(value(cx, beside, "register-email"), "e@example");
    press(cx, window, "escape");

    click(cx, window, "brand");
    let others = other_windows(cx, window);
    assert_eq!(others.len(), 2);
    assert!(is_shown(cx, beside, "register-page"));
    let third = *others.iter().find(|other| **other != beside).unwrap();
    assert!(is_shown(cx, third, "login-page"));

    // As soon as they have left it, it is a window like the others.
    close(cx, third);
    click(cx, beside, "to-login");
    click(cx, window, "brand");
    assert_eq!(the_other_window(cx, window), beside);
}

/// In 設定 whoever has forgotten the present password is logged in all the while.
#[gpui_kit::test]
fn with_a_login_these_pages_say_so(cx: &mut TestAppContext) {
    for (start, (_, page, field)) in [First::Register, First::Forgot].into_iter().zip(ASIDES) {
        let server = open_server(Role::Host);
        let mac = Mac::with_login(cx);
        let shared = cx.update(|cx| shared(&server, &mac, cx));
        let login = shared.login.clone();
        let (window, _app) = open(cx, |window, cx| {
            cx.new(|cx| AppView::new(shared, start, window, cx))
        });
        cx.simulate_window_resize(window, first_size());
        assert!(is_shown(cx, window, page) && is_shown(cx, window, "logged-in-as"));
        type_text(cx, window, "e@example.com");
        assert!(!is_shown(cx, window, "to-login"));

        // Without a login they get on all the same.
        login.update(cx, |login, cx| login.log_out(cx));
        assert!(is_shown(cx, window, page) && !is_shown(cx, window, "logged-in-as"));
        assert_eq!(value(cx, window, field), "e@example.com");
        click(cx, window, "to-login");
        assert!(is_shown(cx, window, "login-page") && !is_shown(cx, window, "login-ended"));
        log_in_by_browser(cx, window, &server);
        assert!(is_shown(cx, window, "home-page"));
        close(cx, window);
    }

    let server = FakeServer::new(Role::Host);
    let mac = Mac::with_login(cx);
    let shared = cx.update(|cx| shared(&server, &mac, cx));
    let (window, _app) = open(cx, |window, cx| {
        cx.new(|cx| AppView::new(shared, First::Forgot, window, cx))
    });
    cx.simulate_window_resize(window, first_size());
    click(cx, window, "home");
    assert!(is_shown(cx, window, "home-page"));
}

/// Both pages end with a password.
#[gpui_kit::test]
fn without_a_field_for_passwords_the_browser_has_these_pages(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::CoHost);
    let mut mac = Mac::new(cx);
    mac.outside.secrets = Secrets::InTheBrowser;
    let page = open_app(cx, &server, &mac, Prefill::default());
    let dialog = open_as_guest(cx, &server, &mac, true);
    open_dialog(cx, dialog);
    for window in [page, dialog] {
        for (button, _, _) in ASIDES {
            let failing = [Some(Failure::Unreachable), None];
            for failure in failing {
                match &failure {
                    Some(failure) => server.fails(Question::WebAddress, failure.clone()),
                    None => server.answers_again(Question::WebAddress),
                }
                click(cx, window, button);
                let why = failure.as_ref().map(Failure::to_string);
                let opened = mac.pages.take();
                match failure {
                    Some(_) => {
                        assert_eq!(label(cx, window, "browser-problem"), why, "{button}");
                        assert!(opened.is_empty(), "{button}");
                    }
                    None => assert_eq!(opened, [format!("https://meet.example.com/{button}")]),
                }
            }
        }
    }
    assert!(is_shown(cx, page, "login-page") && is_shown(cx, dialog, "login-dialog"));
    assert_eq!(cx.windows().len(), 2);
}
