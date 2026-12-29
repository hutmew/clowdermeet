//! Which services make the texts of recordings: a card with the two of them, in the own settings and on the page of the
//! server, and what there is to do about each.

mod form;
mod shown;

use clowdermeet_protocol::{ErrorCode, KeyTestResult, Password, ServiceSettings};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Role, SharedString, Subscription,
    Task, TestSupportExt as _, Window, div, px,
};

use super::account::parts::card_heading;
use super::accounts::note;
use super::button::{Button, Skin};
use super::choice::{helper, part};
use super::dialog::present_password;
use super::icon::{self, Icon};
use super::page::{form_gap, hint, problem};
use super::secret::{PasswordField, Secrets};
use super::shared::Shared;
use super::theme;
use super::words::account::own::WRONG_CURRENT;
use super::words::registering::too_often_without_mail;
use super::words::services as words;
use crate::api::{Failure, Wait};
use crate::backend::{ServiceChange, ServiceKind, ServicesOf};
use form::{At, DialogEvent, ServiceDialog};
use shown::{KindSetting, Shown, setting_of};

pub struct Services {
    shared: Shared,
    of: ServicesOf,
    /// As the server had them last.
    settings: ServiceSettings,
    speech: Part,
    summary: Part,
    /// The place for the keyboard when the button that had it is gone.
    heading: FocusHandle,
    dialog: Option<Open>,
}

/// What the card keeps about one of the two.
struct Part {
    /// These two buttons open the dialog, and get the keyboard back from it.
    change: FocusHandle,
    remove: FocusHandle,
    try_it: FocusHandle,
    /// The key is being tried.
    trying: Option<Task<()>>,
    /// What came of that, or why something did not work.
    said: Option<Said>,
}

struct Said {
    text: SharedString,
    is_problem: bool,
}

struct Open {
    dialog: Entity<ServiceDialog>,
    _events: Subscription,
}

/// Whoever asks is no administrator any more.
pub struct Forbidden;

impl EventEmitter<Forbidden> for Services {}

const KINDS: [ServiceKind; 2] = [ServiceKind::Speech, ServiceKind::Summary];

impl Part {
    fn new(cx: &App) -> Self {
        Self {
            change: cx.focus_handle(),
            remove: cx.focus_handle(),
            try_it: cx.focus_handle(),
            trying: None,
            said: None,
        }
    }

    fn fail(&mut self, why: impl Into<SharedString>) {
        self.said = Some(Said {
            text: why.into(),
            is_problem: true,
        });
    }
}

impl Services {
    pub fn new(
        of: ServicesOf,
        settings: ServiceSettings,
        shared: Shared,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            shared,
            of,
            settings,
            speech: Part::new(cx),
            summary: Part::new(cx),
            heading: cx.focus_handle(),
            dialog: None,
        }
    }

    /// To draw over the page.
    pub fn dialog(&self) -> Option<Entity<ServiceDialog>> {
        self.dialog.as_ref().map(|open| open.dialog.clone())
    }

    /// The server has told what counts now.
    pub fn show(&mut self, settings: ServiceSettings, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Open { dialog, .. }) = &self.dialog {
            dialog.update(cx, |dialog, cx| dialog.show(settings.clone(), cx));
        }
        self.settings = settings;
        self.keep_keyboard(window, cx);
        cx.notify();
    }

    fn part(&mut self, kind: ServiceKind) -> &mut Part {
        match kind {
            ServiceKind::Speech => &mut self.speech,
            ServiceKind::Summary => &mut self.summary,
        }
    }

    /// The keyboard does not stay on a button that is gone.
    fn keep_keyboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (kind, part) in KINDS.into_iter().zip([&self.speech, &self.summary]) {
            let KindSetting { fixed, saved } = setting_of(&self.settings, kind);
            let may_change = fixed.is_none();
            let may_try = may_change && saved.as_ref().is_some_and(|saved| !saved.is_lost);
            let is_lost = part.change.is_focused(window) && !may_change
                || part.try_it.is_focused(window) && !may_try
                || part.remove.is_focused(window) && saved.is_none();
            if is_lost {
                let next = if may_change {
                    &part.change
                } else {
                    &self.heading
                };
                next.focus(window, cx);
            }
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = self.shared.backend.services(self.of);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(settings) => this.show(settings, window, cx),
                Err(failure) => this.hear(&failure, cx),
            });
        })
        .detach();
    }

    fn hear(&mut self, failure: &Failure, cx: &mut Context<Self>) {
        self.shared
            .login
            .update(cx, |login, cx| login.heard(failure, cx));
        if *failure == Failure::Refused(ErrorCode::Forbidden) {
            self.dialog = None;
            cx.emit(Forbidden);
        }
    }

    /// Opens the dialog for another setting, or for the question whether there is to be none. Without a field for the
    /// password it goes on in the browser.
    fn begin(
        &mut self,
        kind: ServiceKind,
        removes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.part(kind).said = None;
        cx.notify();
        let secrets = self.shared.outside.secrets;
        let key = (words::KEY, theme::PAPER);
        let key = PasswordField::new("service-key", key.0, secrets, key.1, window, cx);
        let password = present_password(secrets, window, cx);
        let (Some(key), Some(password)) = (key, password) else {
            return self.show_on_the_web(kind, cx);
        };
        let (of, settings) = (self.of, self.settings.clone());
        let back_to = match (self.part(kind), removes) {
            (part, true) => part.remove.clone(),
            (part, false) => part.change.clone(),
        };
        let dialog = cx.new(|cx| {
            let key = (!removes).then_some(key);
            ServiceDialog::new(kind, of, settings, key, password, &back_to, window, cx)
        });
        let events = cx.subscribe_in(
            &dialog,
            window,
            |this, dialog, event, window, cx| match event {
                DialogEvent::Send { change, by } => {
                    this.send(dialog.clone(), change.clone(), by.clone(), window, cx);
                }
                DialogEvent::Closed => {
                    this.dialog = None;
                    this.keep_keyboard(window, cx);
                    cx.notify();
                }
            },
        );
        self.dialog = Some(Open {
            dialog,
            _events: events,
        });
    }

    /// The same page on the web, where the password and the key are typed if they are not typed here.
    fn show_on_the_web(&mut self, kind: ServiceKind, cx: &mut Context<Self>) {
        let page = match self.of {
            ServicesOf::Own => "settings",
            ServicesOf::Everybody => "server",
        };
        let opening = self.shared.open_on_the_web(page, cx);
        cx.spawn(async move |this, cx| {
            let Err(failure) = opening.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.part(kind).fail(failure.to_string());
                cx.notify();
            });
        })
        .detach();
    }

    /// The answer counts also if somebody has closed the dialog before it comes. Another one that is open by then stays.
    fn send(
        &mut self,
        dialog: Entity<ServiceDialog>,
        change: ServiceChange,
        by: Password,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (kind, removes) = (change.kind(), change.removes());
        let answer = self.shared.backend.set_service(self.of, change, by);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(settings) => {
                    let part = this.part(kind);
                    part.said = None;
                    // An answer that is still to come is about the key from before.
                    part.trying = None;
                    this.show(settings, window, cx);
                    dialog.update(cx, |dialog, cx| dialog.close(window, cx));
                    let said = match removes {
                        true => words::REMOVED,
                        false => words::SAVED,
                    };
                    this.shared
                        .toast
                        .update(cx, |toast, cx| toast.say(said, cx));
                }
                Err(failure) => {
                    let (at, why) = this.explain(&failure, window, cx);
                    dialog.update(cx, |dialog, cx| dialog.refuse(at, why, window, cx));
                }
            });
        })
        .detach();
    }

    /// Why it was not saved, and at which field.
    fn explain(
        &mut self,
        failure: &Failure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<At>, SharedString) {
        self.hear(failure, cx);
        let why = failure.to_string().into();
        match failure {
            Failure::Refused(ErrorCode::LoginFailed) => (Some(At::Password), WRONG_CURRENT.into()),
            Failure::Refused(ErrorCode::KeyOfAnother) => (Some(At::Key), why),
            Failure::Refused(ErrorCode::Conflict) => {
                self.refresh(window, cx);
                (None, words::TOO_LATE.into())
            }
            Failure::Refused(ErrorCode::InvalidRequest) => {
                // The rest was looked at here. So the key that was to stay does not open, or is not there any more.
                self.refresh(window, cx);
                (Some(At::Key), why)
            }
            _ => (None, why),
        }
    }

    fn try_key(&mut self, kind: ServiceKind, window: &mut Window, cx: &mut Context<Self>) {
        let saved = setting_of(&self.settings, kind).saved;
        let Some(saved) = saved.filter(|_| self.part(kind).trying.is_none()) else {
            return;
        };
        let service = saved.shown.service;
        let answer = self.shared.backend.try_key(self.of, kind);
        let trying = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let part = this.part(kind);
                part.trying = None;
                match answer {
                    Ok(result) => {
                        part.said = Some(Said {
                            text: words::tried(result, kind, service).into(),
                            is_problem: result != KeyTestResult::Works,
                        });
                    }
                    // Somebody has removed it meanwhile.
                    Err(Failure::Refused(ErrorCode::NotFound)) => this.refresh(window, cx),
                    Err(Failure::TooOften { wait_seconds }) => {
                        part.fail(too_often_without_mail(Wait::of(wait_seconds)));
                    }
                    Err(failure) => {
                        part.fail(failure.to_string());
                        this.hear(&failure, cx);
                    }
                }
                cx.notify();
            });
        });
        let part = self.part(kind);
        part.said = None;
        part.trying = Some(trying);
        cx.notify();
    }

    fn render_part(&self, kind: ServiceKind, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let KindSetting { fixed, saved } = setting_of(&self.settings, kind);
        let (place, name) = match kind {
            ServiceKind::Speech => (&self.speech, "speech"),
            ServiceKind::Summary => (&self.summary, "summary"),
        };
        let id = |what: &str| SharedString::from(format!("{name}-{what}"));
        let mut lines: Vec<AnyElement> = Vec::new();
        match (&fixed, &saved) {
            (Some(fixed), saved) => {
                let why = match self.of {
                    ServicesOf::Own => words::FIXED,
                    ServicesOf::Everybody => words::FIXED_IN_ENV,
                };
                lines.push(service(id("service"), fixed));
                lines.push(note(id("fixed"), why));
                if let Some(saved) = saved {
                    lines.push(note(id("unused"), words::unused(saved.shown.service)));
                }
            }
            (None, Some(saved)) => {
                lines.push(service(id("service"), &saved.shown));
                if saved.is_lost {
                    lines.push(problem(id("lost"), words::LOST).into_any_element());
                }
                if let Some(other) = saved.model_of {
                    lines.push(
                        hint(id("other-model"), words::other_model(other)).into_any_element(),
                    );
                }
            }
            (None, None) => lines.push(note(id("service"), words::NONE)),
        }
        let button = |what: &str, word: &'static str| {
            Button::new(
                id(what),
                words::button_of(words::name(kind), word),
                Skin::NORMAL,
            )
            .min_h(px(38.))
            .px(px(15.))
            .child(word)
        };
        // The sign for what opens in the browser.
        let opens_browser = self.shared.outside.secrets == Secrets::InTheBrowser;
        let button_with_password = |what, word| {
            button(what, word).when(opens_browser, |button| button.icon(Icon::Link, icon::SMALL))
        };
        let change = fixed.is_none().then(|| {
            let word = match saved {
                Some(_) => words::CHANGE,
                None => words::SET,
            };
            button_with_password("change", word)
                .track_focus(&place.change)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin(kind, false, window, cx);
                }))
        });
        let may_try = fixed.is_none() && saved.as_ref().is_some_and(|saved| !saved.is_lost);
        let try_it = may_try.then(|| {
            let is_trying = place.trying.is_some();
            button("try", if is_trying { words::TRYING } else { words::TRY })
                .busy(is_trying)
                .track_focus(&place.try_it)
                .on_click(cx.listener(move |this, _, window, cx| this.try_key(kind, window, cx)))
        });
        let remove = saved.is_some().then(|| {
            button_with_password("remove", words::REMOVE)
                .track_focus(&place.remove)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin(kind, true, window, cx);
                }))
        });
        let buttons: Vec<_> = [change, try_it, remove].into_iter().flatten().collect();
        let buttons =
            (!buttons.is_empty()).then(|| div().flex().flex_wrap().gap(px(10.)).children(buttons));
        let said = place.said.as_ref().map(|Said { text, is_problem }| {
            let text = text.clone();
            match is_problem {
                true => problem(id("problem"), text).into_any_element(),
                false => hint(id("said"), text).into_any_element(),
            }
        });
        part(words::name(kind))
            // Otherwise "not set" says nothing to those who do not see what it stands below.
            .id(id("part"))
            .role(Role::Group)
            .aria_label(words::name(kind))
            .test_support()
            .children(lines)
            .children(buttons)
            .children(said)
    }
}

/// The name of a service, and below it what else is known of the setting.
fn service(id: SharedString, Shown { service, details }: &Shown) -> AnyElement {
    let details = details.join("・");
    let said = [*service, &details].join(" ");
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(said.trim().to_owned())
        .test_support()
        .flex()
        .flex_col()
        .child(*service)
        .when(!details.is_empty(), |lines| lines.child(helper(details)))
        .into_any_element()
}

impl Render for Services {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ServiceSettings {
            speech,
            summary,
            ready,
        } = &self.settings;
        let is_all_fixed = speech.fixed.is_some() && summary.fixed.is_some();
        let what_for = match self.of {
            ServicesOf::Own => words::FOR_OWN,
            ServicesOf::Everybody => words::FOR_EVERYBODY,
        };
        // What there is to know before something is set.
        let about = (!is_all_fixed).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(note("services-about", what_for))
                .child(note("services-keys", words::ABOUT_KEYS))
        });
        let is_set = [
            speech.fixed.is_some() || speech.saved.is_some(),
            summary.fixed.is_some() || summary.saved.is_some(),
        ];
        // On the page of the server everybody can set the other one for themselves, and it says so.
        let is_half = self.of == ServicesOf::Own && !ready && is_set[0] != is_set[1];
        div()
            .flex()
            .flex_col()
            .gap(form_gap(window))
            .child(card_heading("services-title", words::TITLE).track_focus(&self.heading))
            .children(about)
            .children(KINDS.map(|kind| self.render_part(kind, cx)))
            .children(is_half.then(|| note("services-half", words::NEEDS_BOTH)))
    }
}
