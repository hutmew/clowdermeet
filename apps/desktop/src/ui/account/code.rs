//! The code from a mail, by which somebody proves an address. It is a step of its own on the pages for a new account and
//! for a forgotten password, and in the dialogs about the own address.

use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{Account, ErrorCode, MailCode, ProofToken};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, EventEmitter, SharedString, Subscription, Task, Window, div, px};

use super::parts::{Send, TextField};
use crate::api::Failure;
use crate::backend::Reply;
use crate::ui::button::{Button, Skin};
use crate::ui::choice::helper;
use crate::ui::icon::{self, Icon};
use crate::ui::page::{form_gap, hint, problem};
use crate::ui::shared::Shared;
use crate::ui::words::account::CHECKING;
use crate::ui::words::registering::{code as words, start};

/// So long after a mail nobody can ask for the next one: the first may still be on its way.
pub const PAUSE: Duration = Duration::from_secs(60);

/// Takes the code to the server. For another address of the account that finishes it, and the answer is the account.
pub type Check = Rc<dyn Fn(MailCode) -> Reply<Option<Account>>>;

/// Make it when a mail is on its way. Whoever has made it goes on after its event.
pub struct CodeStep {
    shared: Shared,
    words: Wording,
    proof: ProofToken,
    check: Check,
    code: Entity<TextField>,
    checking: Option<Task<()>>,
    sending: Option<Task<()>>,
    /// The last mail is too short a while ago for another one.
    pause: Option<Task<()>>,
    said: Option<Said>,
    /// Between its parts it has the same distance as a form on a page.
    is_on_page: bool,
    _send: Subscription,
}

/// What the step says of its own at each place where it stands.
#[derive(Clone, Copy)]
pub struct Wording {
    /// On the button that sends the code.
    pub confirm: &'static str,
    /// On the one for `CodeEvent::Back`.
    pub back: &'static str,
    /// Why the server has refused something.
    pub explain: fn(&Failure) -> String,
}

impl Wording {
    /// On the pages for a new account and for a forgotten password.
    pub const ON_PAGE: Self = Self {
        confirm: start::NEXT,
        back: words::OTHER_ADDRESS,
        explain: |failure| failure.to_string(),
    };
}

pub enum CodeEvent {
    /// It was the right one. What `Check` has answered.
    Right(Option<Account>),
    /// The proof is over. It begins again with the address, and `words::TOO_LATE` stands there.
    TooLate,
    /// They want to go back to the address, or out of the dialog.
    Back,
}

impl EventEmitter<CodeEvent> for CodeStep {}

/// What has come of the last thing that somebody did here.
enum Said {
    SentAgain,
    Problem(SharedString),
}

impl CodeStep {
    pub fn new(
        words: Wording,
        proof: ProofToken,
        check: Check,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // With room for the spaces and hyphens that people type between the digits.
        let code = TextField::new("code", words::CODE, 40, "", window, cx);
        code.update(cx, |code, cx| code.focus(window, cx));
        let send = cx.subscribe_in(&code, window, |this, _, Send, window, cx| {
            this.go_on(window, cx);
        });
        let mut step = Self {
            shared,
            words,
            proof,
            check,
            code,
            checking: None,
            sending: None,
            pause: None,
            said: None,
            is_on_page: false,
            _send: send,
        };
        step.begin_pause(cx);
        step
    }

    /// It stands on a page of its own, and not in a dialog.
    pub fn on_page(mut self) -> Self {
        self.is_on_page = true;
        self
    }

    pub fn is_checking(&self) -> bool {
        self.checking.is_some()
    }

    fn begin_pause(&mut self, cx: &mut Context<Self>) {
        self.pause = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| {
                this.pause = None;
                cx.notify();
            });
        }));
    }

    /// By the button, and by Return.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking.is_some() {
            return;
        }
        let code = self.code.update(cx, |code, cx| code.filled_in(window, cx));
        let Some(code) = code.map(MailCode) else {
            return;
        };
        if !is_whole(&code) {
            return self.refuse(words::NO_CODE, window, cx);
        }
        self.said = None;
        let answer = (self.check)(code);
        self.checking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking = None;
                match answer {
                    Ok(account) => cx.emit(CodeEvent::Right(account)),
                    Err(failure) => this.failed(&failure, window, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn send_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending.is_some() || !self.may_send_again() {
            return;
        }
        self.said = None;
        let answer = self.shared.backend.send_code_again(self.proof.clone());
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                match answer {
                    Ok(()) => {
                        this.said = Some(Said::SentAgain);
                        this.begin_pause(cx);
                        // What stands there is a code that no longer works, or a part of one.
                        this.code.update(cx, |code, cx| {
                            code.set("", window, cx);
                            code.focus(window, cx);
                        });
                    }
                    // The right code has arrived already, and the answer to it was lost on its way.
                    Err(Failure::Refused(ErrorCode::Conflict)) => cx.emit(CodeEvent::Right(None)),
                    Err(failure) => this.failed(&failure, window, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn may_send_again(&self) -> bool {
        self.pause.is_none() && !self.is_checking()
    }

    fn failed(&mut self, failure: &Failure, window: &mut Window, cx: &mut Context<Self>) {
        let login = &self.shared.login;
        login.update(cx, |login, cx| login.heard(failure, cx));
        match failure {
            // Too old, or finished in another window.
            Failure::Refused(ErrorCode::NotFound) => cx.emit(CodeEvent::TooLate),
            failure => self.refuse((self.words.explain)(failure), window, cx),
        }
    }

    /// The keyboard goes to the field, because that is what somebody has to look at next.
    fn refuse(
        &mut self,
        why: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.said = Some(Said::Problem(why.into()));
        self.code.update(cx, |code, cx| code.focus(window, cx));
        cx.notify();
    }
}

impl Render for CodeStep {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gap = match self.is_on_page {
            true => form_gap(window),
            false => px(20.),
        };
        let said = self.said.as_ref().map(|said| match said {
            Said::SentAgain => hint("code-sent-again", words::SENT_AGAIN).into_any_element(),
            Said::Problem(why) => problem("code-problem", why.clone()).into_any_element(),
        });
        let checking = self.is_checking();
        let word = match checking {
            true => CHECKING,
            false => self.words.confirm,
        };
        let confirm = Button::new("code-next", word, Skin::PRIMARY)
            .w_full()
            .h(px(46.))
            .busy(checking)
            .child(word)
            .when(!checking, |button| button.icon(Icon::Right, icon::SMALL))
            .on_click(cx.listener(|this, _, window, cx| this.go_on(window, cx)));
        let quiet = |id, word: &'static str| {
            Button::new(id, word, Skin::QUIET)
                .min_h(px(38.))
                .px(px(15.))
                .child(word)
        };
        let again = quiet("code-again", words::AGAIN)
            .enabled(self.may_send_again())
            .busy(self.sending.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.send_again(window, cx)));
        let back = quiet("code-back", self.words.back)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(CodeEvent::Back)));
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(self.code.clone())
            .children(said)
            .child(confirm)
            .child(helper(words::LATE))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(8.))
                    .child(again)
                    .child(back),
            )
    }
}

fn is_whole(code: &MailCode) -> bool {
    let digits = code.digits();
    digits.len() == 8 && digits.bytes().all(|digit| digit.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_eight_digits_however_they_are_typed() {
        let is_whole = |code: &str| is_whole(&MailCode(code.into()));
        assert!(is_whole("12345678"));
        assert!(is_whole("1234 5678"));
        assert!(is_whole("1234-5678"));
        assert!(is_whole("１２３４ー５６７８"));
        for not in ["1234567", "123456789", "1234567a", "番号は12345678"] {
            assert!(!is_whole(not), "{not}");
        }
    }
}
