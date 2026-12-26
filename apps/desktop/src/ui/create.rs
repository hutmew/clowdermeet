//! The page on which somebody makes a meeting.

use std::rc::Rc;

use clowdermeet_protocol::{
    CreateRoomRequest, ErrorCode, GuestEntry, InvitedAccount, InvitedPerson, Meeting,
    RecordingAccess,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, EventEmitter, SharedString, Subscription, Task, Window, div, px};

use super::account::Login;
use super::account::view::account_menu;
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::choice::{guest_entry, recording_access};
use super::field::{State, field};
use super::icon::{self, Icon};
use super::page::{Page, home_button, intro, landing, problem, sentences};
use super::people_picker::{Keep, OnStep, People, Step, invited_people};
use super::space::Space;
use super::words::meeting as words;
use crate::api::Failure;
use crate::backend::Backend;

pub struct Create {
    backend: Rc<dyn Backend>,
    login: Entity<Login>,
    title: Entity<InputState>,
    /// Somebody wanted to make a meeting without a name.
    missing: bool,
    invited: Vec<InvitedPerson>,
    people: People,
    asking: Task<()>,
    guest_entry: GuestEntry,
    recording_access: RecordingAccess,
    creating: Option<Task<()>>,
    failed: Option<SharedString>,
    keep: Keep,
    page: Page,
    _subscriptions: [Subscription; 2],
}

pub enum CreateEvent {
    Created(Box<Meeting>),
    /// Back to the dashboard.
    Home,
}

impl EventEmitter<CreateEvent> for Create {}

impl Create {
    pub fn new(
        backend: Rc<dyn Backend>,
        login: Entity<Login>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let first_title = login.read(cx).name().map(words::first_title);
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例　プロダクトデザイン定例")
                .default_value(first_title.unwrap_or_default())
        });
        // Somebody types another name over the one that is there, or goes on.
        title.update(cx, |title, cx| {
            title.focus(window, cx);
            title.select_all(window, cx);
        });
        let subscriptions = [
            cx.subscribe_in(&title, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.missing = false;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.create(window, cx),
                _ => {}
            }),
            cx.observe(&login, |_, _, cx| cx.notify()),
        ];
        let mut create = Self {
            backend,
            login,
            title,
            missing: false,
            invited: Vec::new(),
            people: People::Loading,
            asking: Task::ready(()),
            // Whatever was chosen last time. A remembered `open` would open a private meeting without a word.
            guest_entry: GuestEntry::Ask,
            recording_access: RecordingAccess::Hosts,
            creating: None,
            failed: None,
            keep: Keep::new(cx),
            page: Page::new(Behind::Lines, cx),
            _subscriptions: subscriptions,
        };
        create.ask_for_people(cx);
        create
    }

    pub fn title_input(&self) -> &Entity<InputState> {
        &self.title
    }

    /// Creating works without them.
    fn ask_for_people(&mut self, cx: &mut Context<Self>) {
        self.people = People::Loading;
        let answer = self.backend.people();
        self.asking = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.people = match answer {
                    Ok(people) => People::Here(people),
                    Err(failure) => {
                        this.login.update(cx, |login, cx| login.heard(&failure, cx));
                        People::Failed
                    }
                };
                cx.notify();
            });
        });
        cx.notify();
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Add(person) => self.invited.push(InvitedPerson {
                person,
                co_host: false,
            }),
            Step::CoHost(account, co_host) => {
                let mut invited = self.invited.iter_mut();
                if let Some(one) = invited.find(|one| one.person.id == account) {
                    one.co_host = co_host;
                }
            }
            Step::Remove(account) => self.invited.retain(|one| one.person.id != account),
            Step::Retry => self.ask_for_people(cx),
        }
        cx.notify();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An Enter that the input method hands back must not send half a name.
        if self.creating.is_some() || self.title.read(cx).is_composing() {
            return;
        }
        let title = self.title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            self.missing = true;
            self.title.update(cx, |title, cx| title.focus(window, cx));
            cx.notify();
            return;
        }
        let answer = self.backend.create(CreateRoomRequest {
            title,
            invited: self.invited.iter().map(as_account).collect(),
            guest_entry: self.guest_entry,
            recording_access: self.recording_access,
        });
        self.failed = None;
        self.creating = Some(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.creating = None;
                match answer {
                    Ok(meeting) => cx.emit(CreateEvent::Created(Box::new(meeting))),
                    Err(failure) => {
                        this.failed = Some(match failure {
                            // Trying again would not help: the name is too long.
                            Failure::Refused(ErrorCode::InvalidRequest) => {
                                failure.to_string().into()
                            }
                            _ => words::CREATE_FAILED.into(),
                        });
                        this.login.update(cx, |login, cx| login.heard(&failure, cx));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

fn as_account(InvitedPerson { person, co_host }: &InvitedPerson) -> InvitedAccount {
    InvitedAccount {
        account_id: person.id.clone(),
        co_host: *co_host,
    }
}

impl Render for Create {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let creating = self.creating.is_some();
        let create = cx.entity();
        let step: OnStep = {
            let create = create.clone();
            Rc::new(move |step, _, cx| create.update(cx, |this, cx| this.step(step, cx)))
        };
        let title = field(
            "meeting-title",
            "ミーティング名",
            &self.title,
            State::missing(self.missing),
            window,
            cx,
        );
        let invited = invited_people(
            &self.invited,
            Some(&self.people),
            &step,
            &self.keep,
            window,
            cx,
        );
        let entry = {
            let create = create.clone();
            guest_entry(
                self.guest_entry,
                Rc::new(move |entry, _, cx| {
                    create.update(cx, |this, cx| {
                        this.guest_entry = entry;
                        cx.notify();
                    });
                }),
                window,
                cx,
            )
        };
        let access = recording_access(
            self.recording_access,
            Rc::new(move |access, _, cx| {
                create.update(cx, |this, cx| {
                    this.recording_access = access;
                    cx.notify();
                });
            }),
            window,
            cx,
        );
        let word = if creating {
            "作成しています…"
        } else {
            "作成する"
        };
        let button = Button::new("create", word, Skin::PRIMARY)
            .w_full()
            .h(px(46.))
            .busy(creating)
            .child(word)
            .when(!creating, |button| button.icon(Icon::Right, icon::SMALL))
            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx)));
        let failed = self
            .failed
            .clone()
            .map(|text| problem("create-problem", text).into_any_element());
        let parts = [
            title.into_any_element(),
            invited.into_any_element(),
            entry.into_any_element(),
            access.into_any_element(),
        ];
        let parts = parts
            .into_iter()
            .chain(failed)
            .chain([button.into_any_element()]);
        let form = self.page.form(window, parts);
        let intro = intro(
            Icon::Camera,
            "新しいミーティング",
            "ミーティングを作成",
            sentences(words::ABOUT_CREATING),
            window,
        );
        let beside = div()
            .flex()
            .items_center()
            .gap(px(if space.is_small() { 10. } else { 18. }))
            .child(home_button().on_click(cx.listener(|_, _, _, cx| cx.emit(CreateEvent::Home))))
            .child(account_menu(&self.login, &self.page.toast, space, cx));
        let content = landing(intro, form, window);
        self.page.render("create-page", beside, content, window, cx)
    }
}
