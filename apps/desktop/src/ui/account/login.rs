use std::rc::Rc;

use clowdermeet_protocol::{Account, ErrorCode};
use gpui_kit::{Context, Entity, EventEmitter, Task};
use reqwest::Url;

use super::{Page, Resumed, go_on, keep, log_out, of_the_last_time};
use crate::api::Failure;
use crate::backend::{Backend, LoginAttempt};
use crate::ui::outside::{LOGIN_PAGE, Outside};
use crate::ui::toast::Toast;

/// Who is logged in. All screens share the one, and hear from it when that changes.
pub struct Login {
    backend: Rc<dyn Backend>,
    outside: Outside,
    who: Who,
    attempt: Attempt,
    asking: Task<()>,
    trying: Task<()>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// The login of the last time is still being read.
    Unread,
    Nobody,
    /// There is a login of this name, and requests carry it. The server has not said yet whose it is.
    Named(String),
    Known(Account),
}

/// How far logging in is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attempt {
    None,
    /// The browser opens in a moment.
    Opening,
    /// This page is open in the browser.
    Waiting(Url),
    Failed(Failure),
}

pub enum LoginEvent {
    LoggedIn,
    LoggedOut {
        /// The person has not done it here: the login has ended somewhere else.
        by_server: bool,
    },
}

impl EventEmitter<LoginEvent> for Login {}

impl Login {
    /// Goes on with the login of the last time, if there is one.
    pub fn new(backend: Rc<dyn Backend>, outside: Outside, cx: &mut Context<Self>) -> Self {
        let reading = of_the_last_time(&backend, &outside, cx);
        let asking = cx.spawn(async move |this, cx| {
            let kept = reading.await;
            let going_on = this.update(cx, |this, cx| {
                let going_on = kept.map(|kept| {
                    this.who = Who::Named(kept.name.clone());
                    go_on(kept, &this.backend, &this.outside, cx)
                });
                if going_on.is_none() {
                    this.who = Who::Nobody;
                }
                cx.notify();
                going_on
            });
            let Ok(Some(going_on)) = going_on else {
                return;
            };
            let resumed = going_on.await;
            let _ = this.update(cx, |this, cx| match resumed {
                Resumed::LoggedIn(account) => {
                    this.who = Who::Known(account);
                    cx.notify();
                }
                Resumed::LoggedOut => this.is_over(true, cx),
                Resumed::Unknown { failure, .. } => {
                    tracing::warn!(%failure, "the server did not say whose login this is");
                }
            });
        });
        Self {
            backend,
            outside,
            who: Who::Unread,
            attempt: Attempt::None,
            asking,
            trying: Task::ready(()),
        }
    }

    pub fn who(&self) -> &Who {
        &self.who
    }

    pub fn is_logged_in(&self) -> bool {
        matches!(self.who, Who::Named(_) | Who::Known(_))
    }

    pub fn name(&self) -> Option<&str> {
        match &self.who {
            Who::Named(name) => Some(name),
            Who::Known(account) => Some(&account.display_name),
            Who::Unread | Who::Nobody => None,
        }
    }

    pub fn account(&self) -> Option<&Account> {
        match &self.who {
            Who::Known(account) => Some(account),
            _ => None,
        }
    }

    pub fn attempt(&self) -> &Attempt {
        &self.attempt
    }

    /// False if anybody on the way to the server could read a login.
    pub fn is_offered(&self) -> bool {
        self.backend.offers_login()
    }

    pub fn outside(&self) -> &Outside {
        &self.outside
    }

    /// Opens the browser and waits for it to come back.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.attempt = Attempt::Opening;
        let starting = self.backend.start_login();
        self.trying = cx.spawn(async move |this, cx| {
            let attempt = starting.await;
            let waiting = this.update(cx, |this, cx| match attempt {
                Ok(LoginAttempt { page, login }) => {
                    let browse = this.outside.browse.clone();
                    browse(LOGIN_PAGE, &page, cx);
                    this.attempt = Attempt::Waiting(page);
                    cx.notify();
                    Some(login)
                }
                Err(failure) => {
                    this.fail(failure, cx);
                    None
                }
            });
            let Ok(Some(login)) = waiting else {
                return;
            };
            let login = login.await;
            let _ = this.update(cx, |this, cx| match login {
                Ok(login) => {
                    keep(&login, &this.outside, cx);
                    // Whatever was asked about the login before is about another one.
                    this.asking = Task::ready(());
                    this.who = Who::Known(login.account);
                    this.attempt = Attempt::None;
                    let come_to_front = this.outside.come_to_front.clone();
                    come_to_front(cx);
                    cx.emit(LoginEvent::LoggedIn);
                    cx.notify();
                }
                Err(failure) => this.fail(failure, cx),
            });
        });
        cx.notify();
    }

    fn fail(&mut self, failure: Failure, cx: &mut Context<Self>) {
        self.attempt = Attempt::Failed(failure);
        cx.notify();
    }

    /// Gives up, or forgets that the last try did not work.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.trying = Task::ready(());
        if self.attempt != Attempt::None {
            self.attempt = Attempt::None;
            cx.notify();
        }
    }

    /// For somebody whose browser did not open, or who wants to use another one.
    pub fn copy_address(&self, cx: &mut Context<Self>) {
        if let Attempt::Waiting(page) = &self.attempt {
            let (copy, page) = (self.outside.copy.clone(), page.to_string());
            copy(page, cx);
        }
    }

    pub fn log_out(&mut self, cx: &mut Context<Self>) {
        log_out(&self.backend, &self.outside, cx);
        self.is_over(false, cx);
    }

    fn is_over(&mut self, by_server: bool, cx: &mut Context<Self>) {
        self.asking = Task::ready(());
        self.who = Who::Nobody;
        self.cancel(cx);
        cx.emit(LoginEvent::LoggedOut { by_server });
        cx.notify();
    }

    /// Asks the server again who is logged in. Meanwhile the login may have ended, or got another name in the browser.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        if !self.is_logged_in() {
            return;
        }
        let answer = self.backend.account();
        self.asking = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(account) => {
                    let known = Who::Known(account);
                    if this.who != known {
                        this.who = known;
                        cx.notify();
                    }
                }
                Err(failure) => this.heard(&failure, cx),
            });
        });
    }

    /// Whoever asks the server for something that needs a login passes on why it failed.
    pub fn heard(&mut self, failure: &Failure, cx: &mut Context<Self>) {
        let is_over = *failure == Failure::Refused(ErrorCode::LoginRequired);
        if is_over && self.is_logged_in() {
            log_out(&self.backend, &self.outside, cx);
            self.is_over(true, cx);
        }
    }

    /// Opens a page in the browser. If that fails, the toast says why.
    pub fn open(&self, page: Page, toast: &Entity<Toast>, cx: &mut Context<Self>) {
        let Some(account) = self.account() else {
            return;
        };
        let opening = page.open(account.id.clone(), &self.backend, &self.outside, cx);
        let toast = toast.clone();
        cx.spawn(async move |_, cx| {
            if let Err(failure) = opening.await {
                toast.update(cx, |toast, cx| toast.say(failure.to_string(), cx));
            }
        })
        .detach();
    }
}
