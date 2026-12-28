//! The card about who may register. A choice is saved when it is pressed, and the domains with a button.

use std::collections::VecDeque;
use std::rc::Rc;

use clowdermeet_protocol::{
    ErrorCode, MAX_DOMAINS, RegisteringChange, RegisteringSettings, WhoMayRegister,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, SharedString, Subscription, Window, div, px,
};

use super::{About, Accounts, Everything, note};
use crate::api::Failure;
use crate::ui::account::parts::{Send, TextField, card_heading};
use crate::ui::button::{Button, Skin};
use crate::ui::choice::{OnChoice, Segment, switch_with};
use crate::ui::page::problem;
use crate::ui::words::registering::who as words;

/// What there is to choose from.
const WAYS: [(&str, WhoMayRegister); 4] = [
    ("who-link", WhoMayRegister::Link),
    ("who-domains", WhoMayRegister::Domains),
    ("who-anybody", WhoMayRegister::Anybody),
    ("who-nobody", WhoMayRegister::Nobody),
];

/// The keyboard on each of them.
pub struct WaysFocus([FocusHandle; WAYS.len()]);

impl WaysFocus {
    pub fn new(cx: &App) -> Self {
        Self(WAYS.map(|_| cx.focus_handle()))
    }

    fn give_to(&self, who: WhoMayRegister, window: &mut Window, cx: &mut App) {
        if let Some(at) = WAYS.iter().position(|(_, one)| *one == who) {
            self.0[at].focus(window, cx);
        }
    }
}

/// Who may register. Only a server with `mail` can look at addresses, so without it two of the four are off. What the
/// chosen one means stands below it, unless it has no effect now.
pub fn who_may_register(
    chosen: WhoMayRegister,
    mail: bool,
    focus: &WaysFocus,
    choose: OnChoice<WhoMayRegister>,
    window: &Window,
) -> Div {
    let has_effect =
        |who| mail || !matches!(who, WhoMayRegister::Domains | WhoMayRegister::Anybody);
    let options = WAYS.map(|(id, value)| Segment {
        id,
        name: words::name(value).into(),
        value,
        // The one from before looks as always.
        enabled: has_effect(value) || value == chosen,
    });
    let meaning = match has_effect(chosen) {
        true => words::hint(chosen).to_owned(),
        false => words::without_effect(chosen),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(switch_with(
            focus.0.clone(),
            "who-may-register",
            words::TITLE,
            options,
            chosen,
            choose,
            window,
        ))
        .child(note("who-meaning", meaning))
}

/// What the card keeps between two pictures of it.
pub(super) struct Registering {
    /// The changes that the server does not have yet. The first one is on its way, and the others wait for it: an early
    /// answer that came last would bring back what has been changed since.
    saves: VecDeque<Save>,
    /// The choice that was pressed and is not saved yet.
    pressed: Option<WhoMayRegister>,
    ways: WaysFocus,
    /// What stands in the field, which is there for `Domains` only.
    domains: Entity<TextField>,
    problem: Option<SharedString>,
    _send: Subscription,
}

/// One change of the setting. What it does not name stays as the change before has left it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Save {
    Choice(WhoMayRegister),
    /// After the question whether that is meant.
    Anybody,
    Domains(Vec<String>),
}

impl Save {
    fn change(&self, now: &RegisteringSettings) -> RegisteringChange {
        let domains = || now.domains.clone();
        let (who, domains) = match self {
            Self::Choice(who) => (*who, domains()),
            Self::Anybody => (WhoMayRegister::Anybody, domains()),
            Self::Domains(domains) => (WhoMayRegister::Domains, domains.clone()),
        };
        RegisteringChange { who, domains }
    }
}

impl Registering {
    pub fn new(window: &mut Window, cx: &mut Context<Accounts>) -> Self {
        // How many there can be is a matter of domains and not of letters.
        let domains = TextField::new("domains", words::DOMAINS, usize::MAX, "", window, cx);
        domains.update(cx, |domains, _| domains.hint(words::DOMAINS_HINT));
        let send = cx.subscribe_in(&domains, window, |this, _, Send, window, cx| {
            this.save_domains(window, cx);
        });
        Self {
            saves: VecDeque::new(),
            pressed: None,
            ways: WaysFocus::new(cx),
            domains,
            problem: None,
            _send: send,
        }
    }

    /// The page shows it for the first time.
    pub fn begin(
        &mut self,
        settings: &RegisteringSettings,
        window: &mut Window,
        cx: &mut Context<Accounts>,
    ) {
        self.saves.clear();
        self.pressed = None;
        self.problem = None;
        self.fill_in(&settings.domains, window, cx);
    }

    fn fill_in(&self, domains: &[String], window: &mut Window, cx: &mut Context<Accounts>) {
        let text = domains.join(" ");
        self.domains
            .update(cx, |field, cx| field.set(&text, window, cx));
    }

    fn is_saving_domains(&self) -> bool {
        let mut saves = self.saves.iter();
        saves.any(|save| matches!(save, Save::Domains(_)))
    }
}

impl Accounts {
    fn press(&mut self, who: WhoMayRegister, window: &mut Window, cx: &mut Context<Self>) {
        self.registering.problem = None;
        cx.notify();
        if who == WhoMayRegister::Anybody {
            return self.ask_first(About::Anybody, None, None, window, cx);
        }
        self.registering.pressed = Some(who);
        let has_domains = self
            .everything()
            .is_some_and(|all| !all.registering.domains.is_empty());
        // The first ones are typed before it is saved.
        if who != WhoMayRegister::Domains || has_domains {
            self.save(Save::Choice(who), window, cx);
        }
    }

    /// Somebody has said yes to that.
    pub(super) fn let_anybody(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(Save::Anybody, window, cx);
    }

    /// The question about that is over, whatever the answer was. What counts now is chosen then and has the keyboard, also
    /// if they have come by the domains, of which there is none yet.
    pub(super) fn show_what_counts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.registering.pressed = None;
        if let Some(Everything { registering, .. }) = self.everything() {
            self.registering.ways.give_to(registering.who, window, cx);
        }
    }

    fn save_domains(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.registering.is_saving_domains() {
            return;
        }
        let typed = self.registering.domains.read(cx).text(cx).to_lowercase();
        let mut domains: Vec<String> = Vec::new();
        // People write commas too.
        let parts = typed.split(|c: char| c.is_whitespace() || [',', '、', '，'].contains(&c));
        for domain in parts.filter(|part| !part.is_empty()) {
            if !domains.iter().any(|one| one == domain) {
                domains.push(domain.to_owned());
            }
        }
        match domains.len() {
            0 => self.refuse_domains(words::NO_DOMAIN, window, cx),
            1..=MAX_DOMAINS => {
                self.registering.problem = None;
                self.save(Save::Domains(domains), window, cx);
            }
            _ => self.refuse_domains(words::too_many_domains(), window, cx),
        }
    }

    /// The keyboard goes back to the field.
    fn refuse_domains(
        &mut self,
        why: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.registering.problem = Some(why.into());
        self.registering
            .domains
            .update(cx, |domains, cx| domains.focus(window, cx));
        cx.notify();
    }

    fn save(&mut self, save: Save, window: &mut Window, cx: &mut Context<Self>) {
        self.registering.saves.push_back(save);
        if self.registering.saves.len() == 1 {
            self.save_next(window, cx);
        }
        cx.notify();
    }

    fn save_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(save), Some(Everything { registering, .. })) =
            (self.registering.saves.front(), self.everything())
        else {
            return;
        };
        let change = save.change(registering);
        // Whoever has only looked at the field for the domains goes back to what counts all the time.
        if change.who == registering.who && change.domains == registering.domains {
            return self.saved(Ok(None), window, cx);
        }
        let answer = self.shared.backend.set_registering(change);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saved(answer.map(Some), window, cx);
            });
        })
        .detach();
    }

    /// What has become of the first of the changes. None if there was nothing to change.
    fn saved(
        &mut self,
        answer: Result<Option<RegisteringSettings>, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(save) = self.registering.saves.pop_front() else {
            return;
        };
        match answer {
            Ok(changed) => {
                if let Some(settings) = changed {
                    self.change(|all| all.registering = settings);
                    self.page.say(words::CHANGED, cx);
                }
                self.took(&save, window, cx);
            }
            Err(failure) => {
                if !self.may_go_on(&failure, window, cx) {
                    return cx.notify();
                }
                match &save {
                    Save::Anybody => self.fail_question(&About::Anybody, &failure, window, cx),
                    Save::Domains(_) if failure == Failure::Refused(ErrorCode::InvalidRequest) => {
                        self.refuse_domains(words::NOT_A_DOMAIN, window, cx);
                    }
                    Save::Domains(_) | Save::Choice(_) => {
                        self.registering.problem = Some(failure.to_string().into());
                    }
                }
            }
        }
        // It counts, or the one from before does again. Whoever has pressed another one meanwhile waits for that.
        if let Save::Choice(who) = save
            && self.registering.pressed == Some(who)
        {
            self.registering.pressed = None;
        }
        self.save_next(window, cx);
        cx.notify();
    }

    fn took(&mut self, save: &Save, window: &mut Window, cx: &mut Context<Self>) {
        match save {
            Save::Choice(_) => {}
            Save::Anybody => {
                self.registering.pressed = None;
                self.close_question(&About::Anybody, window, cx);
            }
            Save::Domains(_) => {
                self.registering.pressed = None;
                if let Some(Everything { registering, .. }) = self.everything() {
                    let domains = registering.domains.clone();
                    self.registering.fill_in(&domains, window, cx);
                }
            }
        }
    }

    pub(super) fn render_registering(
        &self,
        settings: &RegisteringSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let RegisteringSettings { who, mail, .. } = *settings;
        let who = self.registering.pressed.unwrap_or(who);
        let this = cx.entity();
        let choose = Rc::new(move |who, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.press(who, window, cx));
        });
        let choice = who_may_register(who, mail, &self.registering.ways, choose, window);
        let without_mail = (!mail).then(|| note("who-without-mail", words::WITHOUT_MAIL));
        // Without mail the server does not take any.
        let domains = (mail && who == WhoMayRegister::Domains).then(|| {
            let save = Button::new("save-domains", words::SAVE, Skin::NORMAL)
                .self_start()
                .min_h(px(38.))
                .px(px(15.))
                .busy(self.registering.is_saving_domains())
                .child(words::SAVE)
                .on_click(cx.listener(|this, _, window, cx| this.save_domains(window, cx)));
            let form = div().flex().flex_col().gap(px(9.));
            form.child(self.registering.domains.clone())
                .child(save)
                .into_any_element()
        });
        let failed = self.registering.problem.clone();
        let failed = failed.map(|why| problem("registering-problem", why).into_any_element());
        let parts: Vec<AnyElement> = [
            card_heading("registering-title", words::TITLE).into_any_element(),
            choice.into_any_element(),
        ]
        .into_iter()
        .chain(without_mail)
        .chain(domains)
        .chain(failed)
        .collect();
        self.page.form(window, parts)
    }
}
