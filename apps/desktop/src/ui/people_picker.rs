//! The people of a meeting: who comes in without asking, and which of them are co-hosts.

use std::rc::Rc;

use clowdermeet_protocol::{
    ErrorCode, InvitedId, InvitedPerson, KnownPerson, LoginOptions, MAX_CO_HOSTS, MAX_INVITED,
};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Pixels, Role, ScrollHandle,
    SharedString, Subscription, Task, TestSupportExt as _, Window, canvas, div, px,
};

use super::account::parts::{MOST_EMAIL, Send, TextField};
use super::button::{Button, Skin};
use super::choice::{Tick, helper};
use super::icon::{self, Icon};
use super::page::problem;
use super::parts::{avatar, tag};
use super::popup::{Choice, list};
use super::shared::Shared;
use super::space::Space;
use super::theme::{self, Type, Typed as _};
use super::words::meeting as words;
use super::words::registering::{address_refused, wrong_address};
use crate::api::Failure;

/// Whom the account has invited before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum People {
    Loading,
    Here(Vec<KnownPerson>),
    Failed,
}

/// What somebody does with the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Add(KnownPerson),
    CoHost(InvitedId, bool),
    Remove(InvitedId),
    /// Asks for the people again.
    Retry,
}

pub type OnStep = Rc<dyn Fn(Step, &mut Window, &mut App)>;

/// Where somebody types the address of whoever they invite. It stands above the list.
pub struct AddressField {
    shared: Shared,
    field: Entity<TextField>,
    /// What stood in it at the last look.
    typed: String,
    /// Why the last address was not taken.
    problem: Option<SharedString>,
    /// Whether this server sends mail, among others. None until it has said so.
    offered: Option<LoginOptions>,
    _asking: Task<()>,
    _subscriptions: [Subscription; 2],
}

/// Somebody wants to invite whoever has the address in the field: by its button, or by Return. The screen that has the
/// list calls `take` then.
pub struct Invite;

impl EventEmitter<Invite> for AddressField {}

impl AddressField {
    fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let label = words::INVITED_EMAIL;
        let field = TextField::new("invite-email", label, MOST_EMAIL, "", window, cx);
        field.update(cx, |field, cx| field.hide_label(window, cx));
        let subscriptions = [
            cx.subscribe_in(&field, window, |this, _, Send, window, cx| {
                this.invite(window, cx);
            }),
            cx.observe(&field, |this, field, cx| {
                let typed = field.read(cx).text(cx);
                if typed != this.typed {
                    this.typed = typed;
                    // It was about another one.
                    this.problem = None;
                }
                cx.notify();
            }),
        ];
        let answer = shared.backend.login_options();
        let asking = cx.spawn(async move |this, cx| {
            let Ok(offered) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.offered = Some(offered);
                cx.notify();
            });
        });
        Self {
            shared,
            field,
            typed: String::new(),
            problem: None,
            offered: None,
            _asking: asking,
            _subscriptions: subscriptions,
        }
    }

    /// What stands in it.
    pub fn typed(&self, cx: &App) -> String {
        self.field.read(cx).text(cx)
    }

    pub fn is_blank(&self, cx: &App) -> bool {
        self.field.read(cx).is_blank(cx)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    fn invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_blank(cx) {
            cx.emit(Invite);
        }
        // For the next one, or to look at this one again.
        self.focus(window, cx);
    }

    /// Empties the field and says whom to invite. None if that does not work: then the field stays as it is, and says
    /// why.
    pub fn take(
        &mut self,
        invited: &[InvitedPerson],
        people: &People,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<KnownPerson> {
        let typed = self
            .field
            .update(cx, |field, cx| field.filled_in(window, cx))?;
        let why = self.why_not(&typed, invited, cx);
        let is_taken = why.is_none();
        self.refuse(why, cx);
        if !is_taken {
            return None;
        }
        self.fill_in("", window, cx);
        let email = plain(&typed);
        let known = match people {
            People::Here(people) => people.iter().find(|person| person.email == email),
            People::Loading | People::Failed => None,
        };
        // The host may have met them already.
        Some(known.cloned().unwrap_or(KnownPerson {
            email,
            display_name: None,
        }))
    }

    /// Why nobody can be invited by this, if that can be seen without the server.
    fn why_not(&self, typed: &str, invited: &[InvitedPerson], cx: &App) -> Option<SharedString> {
        // Somebody from before can have an address that no mail reaches.
        if let Some(wrong) = wrong_address(typed, false) {
            return Some(wrong.into());
        }
        let email = plain(typed);
        let own = self.shared.login.read(cx).account();
        if own.is_some_and(|own| own.email == email) {
            return Some(words::OWN_ADDRESS.into());
        }
        if invited.iter().any(|one| one.email.as_ref() == Some(&email)) {
            return Some(words::INVITED_ALREADY.into());
        }
        (invited.len() >= MAX_INVITED).then(|| words::invited_full().into())
    }

    /// Says why somebody was not invited, or takes that away again.
    pub fn refuse(&mut self, why: Option<SharedString>, cx: &mut Context<Self>) {
        self.problem = why;
        cx.notify();
    }

    /// For an address that the server has not taken, unless the next one stands there by now.
    pub fn put_back(&mut self, email: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_blank(cx) {
            self.fill_in(email, window, cx);
        }
    }

    fn fill_in(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.typed = text.to_owned();
        self.field
            .update(cx, |field, cx| field.set(text, window, cx));
    }
}

/// The form in which the server keeps an address, as far as that can be seen without it.
fn plain(typed: &str) -> String {
    typed.trim().to_lowercase()
}

/// Why the server has not taken an address. None if it is not about that.
pub fn refused_address(failure: &Failure) -> Option<SharedString> {
    let is_about = matches!(
        failure,
        Failure::Refused(ErrorCode::InvalidRequest)
            | Failure::AddressUnknown(_)
            | Failure::TooOften { .. }
    );
    // Only without mail the server says that nobody has an address, and counts how often.
    is_about.then(|| address_refused(failure, false).into())
}

impl Render for AddressField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let add = Button::new("invite-add", words::ADD, Skin::NORMAL)
            .px(px(15.))
            .child(words::ADD)
            .on_click(cx.listener(|this, _, window, cx| this.invite(window, cx)));
        let line = div()
            .flex()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().child(self.field.clone()))
            .child(add);
        let about = self.offered.as_ref().map(|offered| match offered.mail {
            true => words::NO_ACCOUNT_NEEDED,
            false => words::ONLY_ACCOUNTS,
        });
        let failed = self.problem.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(line)
            .children(failed.map(|why| problem("invite-problem", why)))
            .children(about.map(|text| {
                helper(text)
                    .id("invite-about")
                    .role(Role::Label)
                    .aria_label(text)
                    .test_support()
            }))
    }
}

/// What the list keeps between two pictures of it.
#[derive(Clone)]
pub struct Keep {
    pub address: Entity<AddressField>,
    scroll: ScrollHandle,
    /// Of the button that opens the list of people.
    picker: FocusHandle,
    /// The place for the keyboard when nobody can be added any more.
    heading: FocusHandle,
}

impl Keep {
    pub fn new(shared: &Shared, window: &mut Window, cx: &mut App) -> Self {
        let shared = shared.clone();
        Self {
            address: cx.new(|cx| AddressField::new(shared, window, cx)),
            scroll: ScrollHandle::new(),
            picker: cx.focus_handle(),
            heading: cx.focus_handle(),
        }
    }

    /// Whether this server has transcripts, see `LoginOptions.texts`. False until it has said so.
    pub fn has_texts(&self, cx: &App) -> bool {
        let offered = self.address.read(cx).offered.as_ref();
        offered.is_some_and(|offered| offered.texts)
    }

    /// For the keyboard when what had it goes away: to where people are added. `count` is how many are on the list by
    /// then, and `has_others` whether there is somebody left to choose.
    pub fn go_on(&self, count: usize, has_others: bool, window: &mut Window, cx: &mut App) {
        match count < MAX_INVITED {
            true if has_others => self.picker.focus(window, cx),
            true => self
                .address
                .update(cx, |address, cx| address.focus(window, cx)),
            false => self.heading.focus(window, cx),
        }
    }
}

/// The list scrolls in itself if it has more lines than this.
const MOST_AT_ONCE: usize = 7;
const HEADING: &str = "招待する人";

/// Until the server has given somebody on the list an id, their address is it.
pub fn first_id(email: &str) -> InvitedId {
    InvitedId(email.to_owned())
}

/// Whoever can only read the list passes no `people`.
pub fn invited_people(
    invited: &[InvitedPerson],
    people: Option<&People>,
    step: &OnStep,
    keep: &Keep,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let may_change = people.is_some();
    let co_hosts = invited.iter().filter(|one| one.co_host).count();
    let has_room = co_hosts < MAX_CO_HOSTS;
    let is_full = invited.len() >= MAX_INVITED;
    let count = format!("{} / {MAX_INVITED}", invited.len());
    let heading = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(4.))
                .child(
                    div()
                        .track_focus(&keep.heading)
                        .typed(theme::PART)
                        .child(HEADING),
                )
                .when(may_change, |heading| heading.child(quiet("任意"))),
        )
        .child(
            quiet(count.clone())
                .id("invited-count")
                .role(Role::Label)
                .aria_label(count)
                .test_support(),
        );
    // Co-hosts see no addresses, and so nothing of somebody who has never been here.
    let shown = invited
        .iter()
        .filter(|one| may_change || one.display_name.is_some());
    let shown: Vec<_> = shown.collect();
    let not_yet_here = invited.len() - shown.len();
    let lines = shown.iter().enumerate().map(|(at, one)| {
        let is_last = at + 1 == shown.len();
        // Whoever is taken off the list can be chosen again, if the account has invited them before.
        let is_known = people.is_some_and(|people| match people {
            People::Here(people) => people.iter().any(|known| {
                !is_invited(known, invited) || Some(&known.email) == one.email.as_ref()
            }),
            People::Loading | People::Failed => false,
        });
        let remove = {
            let (step, id, keep) = (step.clone(), one.id.clone(), keep.clone());
            move |window: &mut Window, cx: &mut App| {
                keep.go_on(0, is_known, window, cx);
                step(Step::Remove(id.clone()), window, cx);
            }
        };
        line(one, may_change.then_some(step), has_room, remove)
            .when(!is_last, |line| line.border_b_1().border_color(theme::LINE))
    });
    let lines = div()
        .id("invited")
        .role(Role::List)
        .aria_label(HEADING)
        .test_support()
        .px(px(BESIDE))
        .children(lines);
    let lines: Option<AnyElement> = match shown.len() {
        0 => None,
        1..=MOST_AT_ONCE => Some(lines.mx(px(-BESIDE)).into_any_element()),
        _ => Some(
            div()
                .relative()
                .mx(px(-BESIDE))
                .child(
                    lines
                        .max_h(px(474.))
                        .overflow_y_scroll()
                        .track_scroll(&keep.scroll),
                )
                .vertical_scrollbar(&keep.scroll)
                // Shows that the list goes on below it.
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(BESIDE))
                        .right(px(BESIDE))
                        .h(px(1.))
                        .bg(theme::LINE),
                )
                .into_any_element(),
        ),
    };
    let hint = match may_change {
        true => words::INVITED_HINT,
        false => words::HOST_ONLY,
    };
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(heading)
        .when(may_change, |part| {
            let address = keep.address.read(cx);
            let has_problem = address.problem.is_some();
            // What still stands in it counts when a meeting is made, so nobody is left with something they cannot see.
            let is_there = !is_full || !address.is_blank(cx);
            part.when(is_full && !has_problem, |part| {
                part.child(status("invited-full", words::invited_full()))
            })
            .when(is_there, |part| part.child(keep.address.clone()))
        })
        .children(people.and_then(|people| picker(invited, people, step, keep, window, cx)))
        .children(lines)
        .children((not_yet_here > 0).then(|| {
            let text = SharedString::from(words::not_yet_here(not_yet_here));
            div()
                .id("not-yet-here")
                .role(Role::Label)
                .aria_label(text.clone())
                .test_support()
                .typed(theme::BODY)
                .child(text)
        }))
        .when(may_change && !has_room, |part| {
            part.child(status("co-hosts-full", words::co_hosts_full()))
        })
        .child(helper(hint))
}

/// Room for the ring around the last button of a line.
const BESIDE: f32 = 12.;

fn picker(
    invited: &[InvitedPerson],
    people: &People,
    step: &OnStep,
    keep: &Keep,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let others = match people {
        People::Failed => {
            let (step, keep, count) = (step.clone(), keep.clone(), invited.len());
            let failed = div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(9.))
                .child(status("people-problem", words::PEOPLE_FAILED))
                .child(
                    Button::new("people-again", "もう一度試す", Skin::NORMAL)
                        .min_h(px(38.))
                        .px(px(15.))
                        .child("もう一度試す")
                        .on_click(move |_, window, cx| {
                            keep.go_on(count, false, window, cx);
                            step(Step::Retry, window, cx);
                        }),
                );
            return Some(failed.into_any_element());
        }
        _ if invited.len() >= MAX_INVITED => return None,
        People::Loading => None,
        People::Here(people) => {
            let others = people.iter().filter(|one| !is_invited(one, invited));
            let others: Vec<_> = others.collect();
            // There are none, or all of them are on the list.
            if others.is_empty() {
                return None;
            }
            Some(others)
        }
    };
    let face = match others {
        None => words::PEOPLE_LOADING,
        Some(_) => words::KNOWN_PEOPLE,
    };
    let button = Button::new("add-person", words::KNOWN_PEOPLE, SELECT)
        .track_focus(&keep.picker)
        .w_full()
        .min_h(px(44.))
        .px(px(13.))
        .justify_between()
        .child(face)
        .icon(Icon::Down, px(18.));
    let Some(others) = others else {
        return Some(button.enabled(false).into_any_element());
    };
    let (count, has_more) = (invited.len() + 1, others.len() > 1);
    let choices = others
        .into_iter()
        .map(|person| {
            let (person, step, keep) = (person.clone(), step.clone(), keep.clone());
            let name = match &person.display_name {
                Some(name) => words::known_person(name, &person.email),
                None => person.email.clone(),
            };
            Choice::new(
                format!("add-{}", person.email),
                None,
                name,
                move |window, cx| {
                    step(Step::Add(person.clone()), window, cx);
                    if !has_more || count >= MAX_INVITED {
                        // The list from which they were chosen is gone.
                        keep.go_on(count, false, window, cx);
                    }
                },
            )
        })
        .collect();
    // The list is as wide as its button, which has been drawn before it opens.
    let width = window.use_keyed_state("picker-width", cx, |_, _| px(208.));
    let known = *width.read(cx);
    let measure = canvas(
        move |bounds, _, cx| width.update(cx, |width, _| *width = bounds.size.width),
        |_, _, _, _| {},
    );
    let space = Space::of(window, cx);
    Some(
        div()
            .relative()
            .child(measure.absolute().size_full())
            .child(list("people-menu", button, choices, known, space).w_full())
            .into_any_element(),
    )
}

fn is_invited(person: &KnownPerson, invited: &[InvitedPerson]) -> bool {
    let mut emails = invited.iter().filter_map(|one| one.email.as_ref());
    emails.any(|email| *email == person.email)
}

/// Without `step` for whoever can only read the list.
fn line(
    person: &InvitedPerson,
    step: Option<&OnStep>,
    has_room: bool,
    remove: impl Fn(&mut Window, &mut App) + 'static,
) -> impl Styled + ParentElement + IntoElement {
    let InvitedPerson {
        id,
        email,
        display_name,
        co_host,
    } = person;
    let co_host = *co_host;
    // Whoever has neither had an address that somebody else has now.
    let name = display_name.as_ref().or(email.as_ref());
    let name = name.map_or(words::MOVED_PERSON, String::as_str);
    // For the host: which of those with this name it is.
    let which = display_name.as_ref().filter(|_| step.is_some());
    let which = which.map(|_| email.as_deref().unwrap_or(words::HAS_MOVED));
    let mark = co_host.then_some("共同ホスト");
    let what: Vec<&str> = [name].into_iter().chain(which).chain(mark).collect();
    let title = div()
        .typed(Type::new(13., 600., 1.6))
        // Names are cut off, and addresses are not: they only differ at one place.
        .when(display_name.is_some(), |title| title.truncate())
        .child(name.to_owned());
    let which = which.map(|which| {
        div()
            .typed(theme::SMALL)
            .text_color(theme::QUIET)
            .child(which.to_owned())
    });
    let line = div()
        .id(SharedString::from(format!("invited-{id}")))
        .role(Role::ListItem)
        .aria_label(what.join("　"))
        .test_support()
        .flex()
        .items_center()
        .gap(px(11.))
        .py(px(12.))
        .child(face(display_name.as_deref(), email.as_deref()))
        .child(div().flex_1().min_w_0().child(title).children(which));
    let Some(step) = step else {
        return line.when(co_host, |line| line.child(tag("共同ホスト")));
    };
    let called = match display_name {
        Some(name) => words::called(name),
        None => name.to_owned(),
    };
    let mark = {
        let (step, id) = (step.clone(), id.clone());
        Tick::new(
            format!("co-host-{id}"),
            "共同ホスト",
            co_host,
            move |on, window, cx| {
                step(Step::CoHost(id.clone(), on), window, cx);
            },
        )
        .name(words::co_host_mark(&called))
        .enabled(co_host || has_room)
    };
    let remove = Button::new(
        SharedString::from(format!("uninvite-{id}")),
        words::take_off_the_list(&called),
        Skin::QUIET,
    )
    .tip()
    .size(px(36.))
    .mr(px(-6.))
    .icon(Icon::Close, icon::NORMAL)
    .on_click(move |_, window, cx| remove(window, cx));
    line.child(mark).child(remove)
}

/// A letter, or a sign for somebody of whom neither the name nor the address is known.
fn face(name: Option<&str>, email: Option<&str>) -> Div {
    const SIZE: Pixels = px(38.);
    match (name, email) {
        (Some(name), _) => avatar(name, SIZE),
        (None, Some(email)) => avatar(&email.to_uppercase(), SIZE),
        (None, None) => avatar("", SIZE).child(Icon::People.view(icon::NORMAL, theme::WHITE)),
    }
}

fn quiet(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .typed(theme::SMALL)
        .text_color(theme::QUIET)
        .child(text.into())
}

fn status(id: &'static str, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Status)
        .aria_label(text.clone())
        .test_support()
        .typed(theme::SMALL)
        .text_color(theme::QUIET)
        .child(text)
}

/// It looks like an input, because it takes something in.
pub const SELECT: Skin = Skin {
    face: theme::TINT,
    face_hover: theme::OVER,
    line: theme::LINE,
    words: Type::new(14., 400., 1.6),
    ..Skin::BARE
};
