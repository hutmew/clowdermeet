use std::rc::Rc;

use clowdermeet_protocol::{Account, DeviceMark, ErrorCode};
use gpui_kit::{AsyncApp, Context, EventEmitter, Task, WeakEntity};

use super::{Kept, KeptLogin, LoginStore};
use crate::api::Failure;
use crate::backend::{Backend, By, NewLogin};
use crate::ui::outside::Outside;

/// Who is logged in. All screens in all windows share the one, and hear from it when that changes.
pub struct Login {
    backend: Rc<dyn Backend>,
    outside: Outside,
    who: Who,
    kept: Kept,
    /// Asks the server whose login it is.
    asking: Task<()>,
    /// The last change of what is kept for the next start. The next one waits for it.
    keeping: Task<()>,
    _news: Task<()>,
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

pub enum LoginEvent {
    /// Whatever stands on the screen may be of somebody else.
    LoggedIn,
    LoggedOut,
}

impl EventEmitter<LoginEvent> for Login {}

impl Login {
    /// Goes on with the login of the last time, if there is one.
    pub fn new(backend: Rc<dyn Backend>, outside: Outside, cx: &mut Context<Self>) -> Self {
        let mut news = backend.new_logins();
        let news = cx.spawn(async move |this, cx| {
            while let Some(login) = news.recv().await {
                let Ok(()) = this.update(cx, |this, cx| this.take(login, cx)) else {
                    return;
                };
            }
        });
        // Over an open line none is ever sent, so nobody has to look for one.
        let reading = match backend.offers_login() {
            true => outside.logins.read(cx),
            false => Task::ready(Ok(Kept::default())),
        };
        let asking = cx.spawn(async move |this, cx| {
            let kept = reading.await.unwrap_or_else(|error| {
                tracing::warn!(%error, "could not read the login of the last time");
                Kept::default()
            });
            Self::go_on(&this, kept, cx).await;
        });
        Self {
            backend,
            outside,
            who: Who::Unread,
            kept: Kept::default(),
            asking,
            keeping: Task::ready(()),
            _news: news,
        }
    }

    /// Requests carry the login from here on. The server has not been asked by then, but there is a name to show.
    async fn go_on(this: &WeakEntity<Self>, kept: Kept, cx: &mut AsyncApp) {
        let answer = this.update(cx, |this, cx| {
            this.kept = kept;
            if let Some(mark) = &this.kept.mark {
                this.backend.resume_mark(mark.clone());
            }
            let login = this.kept.login.clone();
            this.who = match &login {
                Some(login) => Who::Named(login.name.clone()),
                None => Who::Nobody,
            };
            cx.notify();
            login.map(|login| this.backend.resume_login(login.token))
        });
        let Ok(Some(answer)) = answer else {
            return;
        };
        let answer = answer.await;
        let _ = this.update(cx, |this, cx| this.answered(answer, cx));
    }

    fn answered(&mut self, answer: Result<Account, Failure>, cx: &mut Context<Self>) {
        match answer {
            Ok(account) => self.changed(account, cx),
            Err(failure) => {
                tracing::warn!(%failure, "the server did not say whose login this is");
                self.heard(&failure, cx);
            }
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

    /// False if anybody on the way to the server could read a login.
    pub fn is_offered(&self) -> bool {
        self.backend.offers_login()
    }

    /// Somebody has logged in, or has another password. This is the only place that hears of it.
    fn take(&mut self, NewLogin { answer, by }: NewLogin, cx: &mut Context<Self>) {
        self.kept = Kept {
            login: Some(KeptLogin {
                token: answer.login_token,
                name: answer.account.display_name.clone(),
            }),
            mark: Some(answer.mark),
        };
        self.keep(cx);
        // Whatever was asked about the login before is about another one.
        self.asking = Task::ready(());
        self.who = Who::Known(answer.account);
        if by == By::Browser {
            let come_to_front = self.outside.come_to_front.clone();
            come_to_front(cx);
        }
        if by != By::NewPassword {
            cx.emit(LoginEvent::LoggedIn);
        }
        cx.notify();
    }

    /// The account that is logged in has these values now, for instance another name.
    pub fn changed(&mut self, account: Account, cx: &mut Context<Self>) {
        if let Some(kept) = &mut self.kept.login
            && kept.name != account.display_name
        {
            kept.name = account.display_name.clone();
            self.keep(cx);
        }
        let known = Who::Known(account);
        if self.who != known {
            self.who = known;
            cx.notify();
        }
    }

    pub fn log_out(&mut self, cx: &mut Context<Self>) {
        let ending = self.backend.log_out();
        cx.spawn(async move |_, _| {
            // Whoever wants to can also end it from another device.
            if let Err(error) = ending.await {
                tracing::warn!(%error, "the server still knows the login that was ended here");
            }
        })
        .detach();
        self.is_over(cx);
    }

    fn is_over(&mut self, cx: &mut Context<Self>) {
        self.asking = Task::ready(());
        self.kept.login = None;
        self.keep(cx);
        self.who = Who::Nobody;
        cx.emit(LoginEvent::LoggedOut);
        cx.notify();
    }

    /// Asks the server again who is logged in. Meanwhile the login may have ended, or got another name elsewhere.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        if !self.is_logged_in() {
            return;
        }
        let answer = self.backend.account();
        self.asking = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| this.answered(answer, cx));
        });
    }

    /// Whoever asks the server for something that needs a login passes on why it failed.
    pub fn heard(&mut self, failure: &Failure, cx: &mut Context<Self>) {
        let is_over = *failure == Failure::Refused(ErrorCode::LoginRequired);
        // The refusal may be older than a login that somebody has got since.
        if is_over && self.is_logged_in() && !self.backend.has_login() {
            self.is_over(cx);
        }
    }

    /// So that it is there at the next start. If it cannot be kept, it works until the app quits.
    fn keep(&mut self, cx: &mut Context<Self>) {
        let (store, kept): (Rc<dyn LoginStore>, _) =
            (self.outside.logins.clone(), self.kept.clone());
        let before = std::mem::replace(&mut self.keeping, Task::ready(()));
        self.keeping = cx.spawn(async move |_, cx| {
            before.await;
            let writing = cx.update(|cx| store.write(&kept, cx));
            if let Err(error) = writing.await {
                tracing::warn!(%error, "could not change what is kept for the next start");
            }
        });
    }

    /// By this the server knows that the account has logged in on this computer.
    pub fn mark(&self) -> Option<&DeviceMark> {
        self.kept.mark.as_ref()
    }
}
