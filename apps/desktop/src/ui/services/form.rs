//! The dialog in which somebody sets one of the two services, or removes what is set.

use std::rc::Rc;

use clowdermeet_protocol::{
    MAX_HOURS_PER_DAY, MAX_MODEL_LENGTH, MAX_TOKENS_PER_DAY, MIN_TOKENS_PER_DAY, NewSpeech,
    NewSummary, Password, ServiceKey, ServiceSettings, SpeechService, SummaryService, is_key,
    is_model, is_resource,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, SharedString, Subscription,
    Window, div, px,
};

use super::shown::setting_of;
use crate::backend::{ServiceChange, ServiceKind, ServicesOf};
use crate::ui::account::parts::{Send, TextField};
use crate::ui::choice::{Segment, helper, part, switch_with};
use crate::ui::dialog::{BETWEEN, LEAVE, Opened, Question, Sheet, asks, paragraph, problem_in};
use crate::ui::register::proof::submit;
use crate::ui::secret::{PasswordEvent, PasswordField};
use crate::ui::words::services as words;

/// It takes the keyboard when it is made.
pub struct ServiceDialog {
    kind: ServiceKind,
    of: ServicesOf,
    /// As the server had them last.
    settings: ServiceSettings,
    /// None once it is closed.
    opened: Option<Opened>,
    /// None for the question whether the setting is removed.
    form: Option<Form>,
    /// Of whoever is here.
    password: Entity<PasswordField>,
    /// The server has it.
    busy: bool,
    problem: Option<SharedString>,
    _password: Subscription,
}

struct Form {
    chosen: Chosen,
    /// For Azure only.
    resource: Entity<TextField>,
    key: Entity<PasswordField>,
    /// For a summary only.
    model: Entity<TextField>,
    /// Hours or tokens. For the whole server only.
    per_day: Entity<TextField>,
    _subscriptions: Vec<Subscription>,
}

/// With the keyboard on each that there is to choose from.
#[derive(Clone)]
enum Chosen {
    Speech(SpeechService, [FocusHandle; 2]),
    Summary(SummaryService, [FocusHandle; 3]),
}

/// A field with something wrong in it. The keyboard goes back there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum At {
    Resource,
    Key,
    Model,
    PerDay,
    Password,
}

pub(super) enum DialogEvent {
    Send { change: ServiceChange, by: Password },
    Closed,
}

impl EventEmitter<DialogEvent> for ServiceDialog {}

impl Chosen {
    /// What is saved, or the first one.
    fn of(settings: &ServiceSettings, kind: ServiceKind, cx: &App) -> Self {
        match kind {
            ServiceKind::Speech => {
                let saved = settings.speech.saved.as_ref();
                let service = saved.map_or(SpeechService::ElevenLabs, |saved| saved.service);
                Self::Speech(service, SpeechService::ALL.map(|_| cx.focus_handle()))
            }
            ServiceKind::Summary => {
                let saved = settings.summary.saved.as_ref();
                let service = saved.map_or(SummaryService::Anthropic, |saved| saved.service);
                Self::Summary(service, SummaryService::ALL.map(|_| cx.focus_handle()))
            }
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        let chosen = match self {
            Self::Speech(service, focus) => {
                let at = SpeechService::ALL.iter().position(|one| one == service);
                at.map(|at| &focus[at])
            }
            Self::Summary(service, focus) => {
                let at = SummaryService::ALL.iter().position(|one| one == service);
                at.map(|at| &focus[at])
            }
        };
        if let Some(chosen) = chosen {
            chosen.focus(window, cx);
        }
    }

    fn is_azure(&self) -> bool {
        matches!(self, Self::Speech(SpeechService::Azure, _))
    }
}

impl Form {
    fn new(
        kind: ServiceKind,
        settings: &ServiceSettings,
        key: Entity<PasswordField>,
        window: &mut Window,
        cx: &mut Context<ServiceDialog>,
    ) -> Self {
        let (speech, summary) = (&settings.speech.saved, &settings.summary.saved);
        let resource = speech.as_ref().and_then(|saved| saved.resource.clone());
        // Without a choice of their own the field is empty, whatever that means today.
        let model = summary.as_ref().filter(|saved| !saved.usual_model);
        let model = model.map(|saved| saved.model.clone());
        let (limit_label, limit_hint, per_day) = match kind {
            ServiceKind::Speech => {
                let saved = speech.as_ref().and_then(|saved| saved.hours_per_day);
                (words::HOURS, words::HOURS_HINT, saved.map(u64::from))
            }
            ServiceKind::Summary => {
                let saved = summary.as_ref().and_then(|saved| saved.tokens_per_day);
                (words::TOKENS, words::TOKENS_HINT, saved)
            }
        };
        let per_day = per_day.map(|count| count.to_string());
        let mut field = |id, label, most, text: Option<String>, hint: &'static str| {
            let text = text.unwrap_or_default();
            let field = TextField::new(id, label, most, &text, window, cx);
            field.update(cx, |field, _| field.hint(hint));
            field
        };
        let resource = field(
            "service-resource",
            words::RESOURCE,
            usize::MAX,
            resource,
            words::RESOURCE_HINT,
        );
        let model = field(
            "service-model",
            words::MODEL,
            MAX_MODEL_LENGTH,
            model,
            words::MODEL_HINT,
        );
        let per_day = field(
            "service-per-day",
            limit_label,
            usize::MAX,
            per_day,
            limit_hint,
        );
        key.update(cx, |key, _| {
            key.call_eye([words::SHOW_KEY, words::HIDE_KEY])
        });
        let mut subscriptions: Vec<_> = [&resource, &model, &per_day]
            .map(|field| {
                cx.subscribe_in(field, window, |this, _, Send, window, cx| {
                    this.confirm(window, cx);
                })
            })
            .into();
        subscriptions.push(hear(&key, window, cx));
        // Whether the key stays depends on it.
        subscriptions.push(cx.observe(&resource, |_, _, cx| cx.notify()));
        Self {
            chosen: Chosen::of(settings, kind, cx),
            resource,
            key,
            model,
            per_day,
            _subscriptions: subscriptions,
        }
    }

    /// The end of the key that stays if none is typed. None if there is none that could: a key goes with one service, and
    /// with one resource of Azure.
    fn kept_key(&self, settings: &ServiceSettings, cx: &App) -> Option<String> {
        let ending = match &self.chosen {
            Chosen::Speech(service, _) => {
                let saved = settings.speech.saved.as_ref()?;
                let typed = self.resource.read(cx).text(cx).to_lowercase();
                let typed = self.chosen.is_azure().then_some(typed);
                let is_same = saved.service == *service && saved.resource == typed;
                saved.ending.as_ref().filter(|_| is_same)?
            }
            Chosen::Summary(service, _) => {
                let saved = settings.summary.saved.as_ref()?;
                let is_same = saved.service == *service;
                saved.ending.as_ref().filter(|_| is_same)?
            }
        };
        Some(ending.0.clone())
    }

    /// Whether everything is there that has to be. Otherwise the first field without it says so, and has the keyboard.
    fn is_filled_in(
        &self,
        settings: &ServiceSettings,
        window: &mut Window,
        cx: &mut Context<ServiceDialog>,
    ) -> bool {
        if self.chosen.is_azure() {
            let resource = self
                .resource
                .update(cx, |field, cx| field.filled_in(window, cx));
            if resource.is_none() {
                return false;
            }
        }
        let is_missing = self.key.read(cx).is_empty(cx) && self.kept_key(settings, cx).is_none();
        if is_missing {
            self.key.update(cx, |key, cx| key.refuse_empty(window, cx));
        }
        !is_missing
    }

    /// What goes to the server. Nothing typed means the usual one.
    fn read(&self, of: ServicesOf, cx: &App) -> Result<ServiceChange, (At, &'static str)> {
        let text = |field: &Entity<TextField>| field.read(cx).text(cx);
        let there = |text: String| Some(text).filter(|text| !text.is_empty());
        let key = there(self.key.read(cx).read(cx).0.trim().to_owned());
        let check_key = || match key.as_deref().is_none_or(is_key) {
            true => Ok(key.clone().map(ServiceKey)),
            false => Err((At::Key, words::WRONG_KEY)),
        };
        let per_day = there(text(&self.per_day)).filter(|_| of == ServicesOf::Everybody);
        match &self.chosen {
            Chosen::Speech(service, _) => {
                let resource = self.chosen.is_azure().then(|| text(&self.resource));
                if !resource.as_deref().is_none_or(is_resource) {
                    return Err((At::Resource, words::WRONG_RESOURCE));
                }
                let key = check_key()?;
                let hours = per_day.map(|typed| {
                    let hours = count_of(&typed).and_then(|hours| u32::try_from(hours).ok());
                    let hours = hours.filter(|hours| (1..=MAX_HOURS_PER_DAY).contains(hours));
                    hours.ok_or((At::PerDay, words::WRONG_HOURS))
                });
                Ok(ServiceChange::Speech(Some(NewSpeech {
                    service: *service,
                    resource,
                    key,
                    hours_per_day: hours.transpose()?,
                })))
            }
            Chosen::Summary(service, _) => {
                let model = there(text(&self.model));
                if !model.as_deref().is_none_or(is_model) {
                    return Err((At::Model, words::WRONG_MODEL));
                }
                let key = check_key()?;
                let tokens = per_day.map(|typed| {
                    let fits = MIN_TOKENS_PER_DAY..=MAX_TOKENS_PER_DAY;
                    let tokens = count_of(&typed).filter(|tokens| fits.contains(tokens));
                    tokens.ok_or((At::PerDay, words::WRONG_TOKENS))
                });
                Ok(ServiceChange::Summary(Some(NewSummary {
                    service: *service,
                    model,
                    key,
                    tokens_per_day: tokens.transpose()?,
                })))
            }
        }
    }

    fn render_choice(&self, window: &Window, cx: &mut Context<ServiceDialog>) -> AnyElement {
        let dialog = cx.entity();
        let choose = move |chosen: Chosen, cx: &mut App| {
            dialog.update(cx, |dialog, cx| {
                if let Some(form) = &mut dialog.form {
                    form.chosen = chosen;
                }
                cx.notify();
            });
        };
        match &self.chosen {
            Chosen::Speech(chosen, focus) => {
                let options = SpeechService::ALL.map(|service| Segment {
                    id: service.id(),
                    name: service.name().into(),
                    value: service,
                    enabled: true,
                });
                let (chosen, places) = (*chosen, focus.clone());
                switch_with(
                    focus.clone(),
                    "service",
                    words::SERVICE,
                    options,
                    chosen,
                    Rc::new(move |service, _, cx| {
                        choose(Chosen::Speech(service, places.clone()), cx);
                    }),
                    window,
                )
                .into_any_element()
            }
            Chosen::Summary(chosen, focus) => {
                let options = SummaryService::ALL.map(|service| Segment {
                    id: service.id(),
                    name: service.name().into(),
                    value: service,
                    enabled: true,
                });
                let (chosen, places) = (*chosen, focus.clone());
                switch_with(
                    focus.clone(),
                    "service",
                    words::SERVICE,
                    options,
                    chosen,
                    Rc::new(move |service, _, cx| {
                        choose(Chosen::Summary(service, places.clone()), cx);
                    }),
                    window,
                )
                .into_any_element()
            }
        }
    }
}

/// People write commas in long numbers, before every three digits.
fn count_of(typed: &str) -> Option<u64> {
    let mut groups = typed.split(',');
    let has_digits = |group: &str| group.bytes().all(|byte| byte.is_ascii_digit());
    let is_first = |group: &str| !group.is_empty() && has_digits(group);
    let is_next = |group: &str| is_first(group) && group.len().is_multiple_of(3);
    let is_number = groups.next().is_some_and(is_first) && groups.all(is_next);
    is_number.then(|| typed.replace(',', "").parse().ok())?
}

/// Return and Escape in a field for something secret.
fn hear(
    field: &Entity<PasswordField>,
    window: &mut Window,
    cx: &mut Context<ServiceDialog>,
) -> Subscription {
    cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
        PasswordEvent::Send => this.confirm(window, cx),
        PasswordEvent::Leave => this.close(window, cx),
        PasswordEvent::Changed => {}
    })
}

impl ServiceDialog {
    /// `key` is the field for another key. Without one this asks whether the setting is removed. `back_to` gets the
    /// keyboard afterwards.
    #[expect(clippy::too_many_arguments, reason = "it is made at one place")]
    pub(super) fn new(
        kind: ServiceKind,
        of: ServicesOf,
        settings: ServiceSettings,
        key: Option<Entity<PasswordField>>,
        password: Entity<PasswordField>,
        back_to: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let opened = Opened::new(window, cx).back_to(back_to);
        let form = key.map(|key| Form::new(kind, &settings, key, window, cx));
        match &form {
            Some(form) => form.chosen.focus(window, cx),
            None => password.update(cx, |password, cx| password.focus(window, cx)),
        }
        Self {
            kind,
            of,
            settings,
            opened: Some(opened),
            form,
            _password: hear(&password, window, cx),
            password,
            busy: false,
            problem: None,
        }
    }

    pub(super) fn show(&mut self, settings: ServiceSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    /// Gives the keyboard back.
    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opened) = self.opened.take() {
            opened.close(window, cx);
            cx.emit(DialogEvent::Closed);
        }
    }

    /// Says why nothing was saved. The keyboard goes to the field that it is about.
    pub(super) fn refuse(
        &mut self,
        at: Option<At>,
        why: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.problem = Some(why);
        cx.notify();
        if self.opened.is_none() {
            return;
        }
        let text = |field: &Entity<TextField>, window: &mut Window, cx: &mut Context<Self>| {
            field.update(cx, |field, cx| field.focus(window, cx));
        };
        let secret =
            |field: &Entity<PasswordField>, window: &mut Window, cx: &mut Context<Self>| {
                field.update(cx, |field, cx| field.focus(window, cx));
            };
        match (at, &self.form) {
            (Some(At::Resource), Some(form)) => text(&form.resource, window, cx),
            (Some(At::Model), Some(form)) => text(&form.model, window, cx),
            (Some(At::PerDay), Some(form)) => text(&form.per_day, window, cx),
            (Some(At::Key), Some(form)) => secret(&form.key, window, cx),
            (Some(At::Password), _) | (_, None) => secret(&self.password, window, cx),
            (None, Some(_)) => {}
        }
    }

    /// By the button and by Return.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(form) = &self.form
            && !form.is_filled_in(&self.settings, window, cx)
        {
            return;
        }
        if self.password.read(cx).is_empty(cx) {
            let password = self.password.clone();
            return password.update(cx, |password, cx| password.refuse_empty(window, cx));
        }
        let change = match (&self.form, self.kind) {
            (Some(form), _) => match form.read(self.of, cx) {
                Ok(change) => change,
                Err((at, why)) => return self.refuse(Some(at), why.into(), window, cx),
            },
            (None, ServiceKind::Speech) => ServiceChange::Speech(None),
            (None, ServiceKind::Summary) => ServiceChange::Summary(None),
        };
        let by = self.password.read(cx).read(cx);
        self.busy = true;
        self.problem = None;
        cx.emit(DialogEvent::Send { change, by });
        cx.notify();
    }

    fn render_form(&self, form: &Form, window: &Window, cx: &mut Context<Self>) -> Div {
        let kept = form.kept_key(&self.settings, cx);
        let kept = kept.map(|ending| helper(words::keep(&ending)));
        let key = div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(form.key.clone())
            .children(kept);
        let is_azure = form.chosen.is_azure();
        div()
            .flex()
            .flex_col()
            .gap(BETWEEN)
            .child(part(words::SERVICE).child(form.render_choice(window, cx)))
            .children(is_azure.then(|| form.resource.clone()))
            .child(key)
            .children((self.kind == ServiceKind::Summary).then(|| form.model.clone()))
            .children((self.of == ServicesOf::Everybody).then(|| form.per_day.clone()))
            .child(self.password.clone())
            .children(self.problem.clone().map(problem_in))
            .child(
                submit("service-save", [words::SAVE; 2], self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
            )
    }

    /// What it means that there is none any more.
    fn render_loss(&self) -> Div {
        let setting = setting_of(&self.settings, self.kind);
        // Another one may be faster with removing it.
        let service = setting.saved.map(|saved| saved.shown.service);
        let service = service.unwrap_or(words::name(self.kind));
        let then = match self.of {
            ServicesOf::Own => words::THEN_NONE,
            ServicesOf::Everybody => words::THEN_OWN,
        };
        let then = setting
            .fixed
            .is_none()
            .then(|| paragraph("question-then", then));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(asks(words::remove_text(service)))
            .children(then)
    }
}

impl Render for ServiceDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(opened) = &self.opened else {
            return div().into_any_element();
        };
        let dialog = cx.entity();
        let close = move |window: &mut Window, cx: &mut App| {
            dialog.update(cx, |dialog, cx| dialog.close(window, cx));
        };
        if let Some(form) = &self.form {
            let content = self.render_form(form, window, cx);
            let sheet = Sheet {
                id: "service-dialog",
                title: words::name(self.kind).into(),
                content: content.into_any_element(),
                foot: None,
                stays_open: false,
            };
            return sheet.render(opened, close, window, cx).into_any_element();
        }
        let question = Question {
            id: "service-question",
            title: words::REMOVE_TITLE.into(),
            confirm: (words::REMOVE_IT, "service-confirm"),
            cancel: (LEAVE, "service-cancel"),
            busy: self.busy,
            problem: self.problem.clone(),
            password: Some(self.password.clone()),
            opened,
        };
        let dialog = cx.entity();
        let confirm = move |window: &mut Window, cx: &mut App| {
            dialog.update(cx, |dialog, cx| dialog.confirm(window, cx));
        };
        question
            .render(self.render_loss(), confirm, close, window, cx)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_can_have_commas_before_every_three_digits() {
        for (typed, count) in [
            ("20", 20),
            ("1,000", 1_000),
            ("2,500,000", 2_500_000),
            ("2500000", 2_500_000),
        ] {
            assert_eq!(count_of(typed), Some(count), "{typed}");
        }
        for typed in [
            "", ",", "1,2", "1,,000", ",000", "+5", "-5", "1.5", "2 000", "２０", "all",
        ] {
            assert_eq!(count_of(typed), None, "{typed}");
        }
        assert_eq!(count_of(&"9".repeat(30)), None);
    }
}
