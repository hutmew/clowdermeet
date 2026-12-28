//! What the forms about accounts have in common: the code from a mail, and the choices for administrators.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::Backend as _;
use clowdermeet_desktop::ui::account::code::{Check, CodeEvent, CodeStep, PAUSE, Wording};
use clowdermeet_desktop::ui::accounts::{
    links::link_uses,
    registering::{WaysFocus, who_may_register},
};
use clowdermeet_desktop::ui::dialog::{LEAVE, Opened, Question as Asked, present_password};
use clowdermeet_desktop::ui::secret::{PasswordField, Secrets};
use clowdermeet_desktop::ui::words::account::own::CURRENT_PASSWORD;
use clowdermeet_desktop::ui::words::registering::code as words;
use clowdermeet_protocol::{ErrorCode, Password, ProofToken, Role, WhoMayRegister};
use futures_util::FutureExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{Context, TestAppContext, div};

use super::support::fake::{PASSWORD, Question};
use super::*;

/// What the step has said to whoever has made it.
type Heard = Rc<RefCell<Vec<&'static str>>>;

fn open_step(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    words: Wording,
    proof: ProofToken,
    check: Check,
) -> (AnyWindowHandle, Entity<CodeStep>, Heard) {
    let mac = Mac::new(cx);
    let shared = cx.update(|cx| shared(server, &mac, cx));
    let heard = Heard::default();
    let hears = heard.clone();
    let (window, step) = open(cx, move |window, cx| {
        let step = cx.new(|cx| CodeStep::new(words, proof, check, shared, window, cx));
        cx.subscribe(&step, move |_, event, _| {
            hears.borrow_mut().push(match event {
                CodeEvent::Right(None) => "right",
                CodeEvent::Right(Some(_)) => "right, with an account",
                CodeEvent::TooLate => "too late",
                CodeEvent::Back => "back",
            });
        })
        .detach();
        step
    });
    (window, step, heard)
}

/// 参加者A has forgotten the password, and a mail is on its way.
fn open_for_password(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
) -> (AnyWindowHandle, Entity<CodeStep>, Heard) {
    let started = server.start_password_reset("a@example.com".into());
    let proof = started.now_or_never().unwrap().unwrap().proof;
    let check = {
        let (server, proof) = (server.clone(), proof.clone());
        move |code| {
            let proving = server.prove(proof.clone(), code);
            async move { proving.await.map(|()| None) }.boxed_local()
        }
    };
    open_step(cx, server, Wording::ON_PAGE, proof, Rc::new(check))
}

/// They want this address for their account from now on.
fn open_for_address(
    cx: &mut TestAppContext,
    server: &Rc<FakeServer>,
    email: &str,
) -> (AnyWindowHandle, Entity<CodeStep>, Heard) {
    server.is_logged_in.set(true);
    let started = server.start_new_email(email.into(), Some(Password(PASSWORD.into())));
    let proof = started.now_or_never().unwrap().unwrap().proof;
    let check = {
        let (server, proof) = (server.clone(), proof.clone());
        move |code| {
            let finishing = server.finish_new_email(proof.clone(), Some(code));
            async move { finishing.await.map(Some) }.boxed_local()
        }
    };
    let words = Wording {
        confirm: "変更する",
        back: "やめる",
        explain: |failure| format!("使えません：{failure}"),
    };
    open_step(cx, server, words, proof, Rc::new(check))
}

fn try_code(cx: &mut TestAppContext, window: AnyWindowHandle, code: &str) -> Option<String> {
    type_into(cx, window, "code", code);
    press(cx, window, "enter");
    label(cx, window, "code-problem")
}

fn said_for(code: ErrorCode) -> Option<String> {
    Some(Failure::Refused(code).to_string())
}

#[gpui_kit::test]
fn the_code_of_the_mail_goes_on(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, step, _heard) = open_for_password(cx, &server);
    assert!(has_focus(cx, window, "code"));
    let not_whole = Some(words::NO_CODE.to_owned());
    for code in ["1234567", "番号は1234"] {
        assert_eq!(try_code(cx, window, code), not_whole, "{code}");
    }
    assert_eq!(server.times(Question::Prove), 0);

    // As the mail shows it, and as somebody types it with a Japanese keyboard.
    server.never_answers(Question::Prove);
    assert_eq!(try_code(cx, window, "００００　０００１"), None);
    assert!(step.read_with(cx, |step, _| step.is_checking()));
    assert_eq!(
        label(cx, window, "code-next").as_deref(),
        Some("確認しています…")
    );
    click(cx, window, "code-next");
    press(cx, window, "enter");
    assert_eq!(server.times(Question::Prove), 1);

    server.answers_again(Question::Prove);
    let (window, _step, heard) = open_for_password(cx, &server);
    assert_eq!(try_code(cx, window, "００００　０００２"), None);
    assert_eq!(*heard.borrow(), ["right"]);
    assert_eq!(
        label(cx, window, "code-back").as_deref(),
        Some("別のメールアドレスにする")
    );
    click(cx, window, "code-back");
    assert_eq!(*heard.borrow(), ["right", "back"]);
}

#[gpui_kit::test]
fn a_wrong_code_can_be_corrected_until_the_fifth(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _step, heard) = open_for_password(cx, &server);
    assert_eq!(server.last_code(), "00000001");
    for _ in 0..4 {
        let why = try_code(cx, window, "99999999");
        assert_eq!(why, said_for(ErrorCode::CodeWrong));
        assert!(has_focus(cx, window, "code"));
    }
    // The fifth one says so at once, and then the right one comes too late.
    for code in ["99999999", "00000001"] {
        let why = try_code(cx, window, code);
        assert_eq!(why, said_for(ErrorCode::CodeOver));
    }
    assert!(heard.borrow().is_empty());

    // Another mail helps.
    wait(cx, PAUSE.as_secs());
    click(cx, window, "code-again");
    assert_eq!(try_code(cx, window, "0000-0002"), None);
    assert_eq!(*heard.borrow(), ["right"]);
}

/// The first mail may still be on its way.
#[gpui_kit::test]
fn another_mail_comes_only_after_a_minute(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _step, heard) = open_for_password(cx, &server);
    wait(cx, PAUSE.as_secs() - 1);
    click(cx, window, "code-again");
    assert_eq!(server.times(Question::SendCodeAgain), 0);
    wait(cx, 1);
    type_into(cx, window, "code", "0000");
    let too_often = Failure::TooOften { wait_seconds: 60 };
    server.fails(Question::SendCodeAgain, too_often.clone());
    click(cx, window, "code-again");
    let why = label(cx, window, "code-problem");
    assert_eq!(why, Some(too_often.to_string()));
    server.answers_again(Question::SendCodeAgain);
    click(cx, window, "code-again");
    assert!(!is_shown(cx, window, "code-problem"));
    assert_eq!(
        label(cx, window, "code-sent-again").as_deref(),
        Some(words::SENT_AGAIN)
    );
    assert_eq!(server.mails.borrow().len(), 2);
    assert!(has_focus(cx, window, "code") && value(cx, window, "code").is_empty());
    // It counts from the last one.
    click(cx, window, "code-again");
    assert_eq!(server.times(Question::SendCodeAgain), 2);

    // The code before is a wrong one now.
    let why = try_code(cx, window, "00000001");
    assert_eq!(why, said_for(ErrorCode::CodeWrong));
    assert!(!is_shown(cx, window, "code-sent-again"));
    try_code(cx, window, "00000002");
    assert_eq!(*heard.borrow(), ["right"]);
}

#[gpui_kit::test]
fn after_half_an_hour_it_begins_again(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _step, heard) = open_for_password(cx, &server);
    server.forgets_proofs();
    assert_eq!(try_code(cx, window, "00000001"), None);
    wait(cx, PAUSE.as_secs());
    click(cx, window, "code-again");
    assert_eq!(*heard.borrow(), ["too late", "too late"]);
}

/// The answer to the right code can be lost on its way.
#[gpui_kit::test]
fn who_is_proven_already_goes_on(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Guest);
    let (window, _step, heard) = open_for_password(cx, &server);
    server.fails(Question::Prove, Failure::Unreachable);
    let why = try_code(cx, window, "00000001");
    assert_eq!(why, Some(Failure::Unreachable.to_string()));
    let conflict = Failure::Refused(ErrorCode::Conflict);
    server.fails(Question::SendCodeAgain, conflict);
    wait(cx, PAUSE.as_secs());
    click(cx, window, "code-again");
    assert_eq!(*heard.borrow(), ["right"]);
}

/// Each place has its own words for it.
#[gpui_kit::test]
fn the_code_brings_the_new_address(cx: &mut TestAppContext) {
    let server = FakeServer::new(Role::Host);
    let (window, _step, heard) = open_for_address(cx, &server, "f@example.com");
    for (id, word) in [("code-next", "変更する"), ("code-back", "やめる")] {
        assert_eq!(label(cx, window, id).as_deref(), Some(word));
    }
    type_into(cx, window, "code", &server.last_code());
    click(cx, window, "code-next");
    assert_eq!(*heard.borrow(), ["right, with an account"]);
    assert_eq!(server.account.borrow().email, "f@example.com");

    // Somebody else has it meanwhile.
    let (window, _step, heard) = open_for_address(cx, &server, "b@example.com");
    let code = server.last_code();
    let taken = Failure::Refused(ErrorCode::AddressTaken);
    let why = format!("使えません：{taken}");
    assert_eq!(try_code(cx, window, &code), Some(why));
    assert!(heard.borrow().is_empty());
    assert_eq!(server.account.borrow().email, "f@example.com");
}

/// A question for somebody who has to show who they are.
struct Asking {
    opened: Opened,
    password: Option<Entity<PasswordField>>,
}

impl Render for Asking {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let question = Asked {
            id: "asked",
            title: "管理者にする".into(),
            confirm: ("管理者にする", "asked-confirm"),
            cancel: (LEAVE, "asked-cancel"),
            busy: false,
            problem: Some("現在のパスワードが違います。".into()),
            password: self.password.clone(),
            opened: &self.opened,
        };
        question.render("参加者B", |_, _| {}, |_, _| {}, window, cx)
    }
}

#[gpui_kit::test]
fn a_question_can_ask_for_the_present_password(cx: &mut TestAppContext) {
    for secrets in [Secrets::Drawn, Secrets::InTheBrowser] {
        let (window, asking) = open(cx, move |window, cx| {
            let opened = Opened::new(window, cx);
            let password = present_password(secrets, window, cx);
            cx.new(|_| Asking { opened, password })
        });
        let password = asking.read_with(cx, |asking, _| asking.password.clone());
        let has_field = password.is_some();
        assert_eq!(has_field, secrets == Secrets::Drawn);
        assert_eq!(is_shown(cx, window, "question-password-eye"), has_field);
        assert!(is_shown(cx, window, "dialog-problem"));
        let Some(password) = password else {
            continue;
        };
        // The id of the field itself is its name.
        type_into(cx, window, CURRENT_PASSWORD, PASSWORD);
        let typed = password.read_with(cx, |password, cx| password.read(cx));
        assert_eq!(typed.0, PASSWORD);
    }
}

/// The two choices of the administration, as its page draws them.
struct Choices {
    mail: bool,
    who: WhoMayRegister,
    ways: WaysFocus,
    uses: u32,
}

impl Render for Choices {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let choose = Rc::new(move |who, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.who = who;
                cx.notify();
            });
        });
        let who = who_may_register(self.who, self.mail, &self.ways, choose, window);
        let this = cx.entity();
        let choose = Rc::new(move |uses, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.uses = uses;
                cx.notify();
            });
        });
        let uses = link_uses(self.uses, choose, window, cx);
        div().flex().flex_col().child(who).child(uses)
    }
}

/// Without a mail nobody can prove that an address is theirs.
#[gpui_kit::test]
fn without_mail_nobody_chooses_what_needs_one(cx: &mut TestAppContext) {
    let ways = [
        ("who-domains", WhoMayRegister::Domains),
        ("who-anybody", WhoMayRegister::Anybody),
        ("who-nobody", WhoMayRegister::Nobody),
        ("who-link", WhoMayRegister::Link),
    ];
    for mail in [true, false] {
        let (window, choices) = open(cx, move |_, cx| {
            cx.new(|cx| Choices {
                mail,
                who: WhoMayRegister::Link,
                ways: WaysFocus::new(cx),
                uses: 1,
            })
        });
        for (id, who) in ways {
            let needs_mail = matches!(who, WhoMayRegister::Domains | WhoMayRegister::Anybody);
            click(cx, window, id);
            let chosen = choices.read_with(cx, |choices, _| choices.who);
            assert_eq!(chosen == who, mail || !needs_mail, "{id} {mail}");
            assert_eq!(is_on(cx, window, id), chosen == who, "{id} {mail}");
        }
        // The arrows go past those that are off.
        press(cx, window, "right");
        let chosen = choices.read_with(cx, |choices, _| choices.who);
        let next = match mail {
            true => WhoMayRegister::Domains,
            false => WhoMayRegister::Nobody,
        };
        assert_eq!(chosen, next);

        for (id, uses) in [("uses-100", 100), ("uses-10", 10), ("uses-1", 1)] {
            click(cx, window, id);
            assert_eq!(choices.read_with(cx, |choices, _| choices.uses), uses);
            assert!(is_on(cx, window, id));
        }
    }
}
