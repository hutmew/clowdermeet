//! The page on which somebody makes a meeting.

use std::rc::Rc;

use clowdermeet_protocol::{
    CreateRoomRequest, ErrorCode, GuestEntry, InvitedAddress, InvitedPerson, KnownPerson,
    RecordingAccess,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, EventEmitter, SharedString, Subscription, Task, Window, div, px};

use super::Go;
use super::backdrop::Behind;
use super::button::{Button, Skin};
use super::choice::{guest_entry, recording_access};
use super::field::{State, field};
use super::icon::{self, Icon};
use super::page::{Page, home_button, intro, landing, problem, sentences};
use super::people_picker::{
    Invite, Keep, OnStep, People, Step, first_id, invited_people, refused_address,
};
use super::shared::Shared;
use super::space::Space;
use super::words::meeting as words;
use crate::api::Failure;
use crate::backend::ServicesOf;

pub struct Create {
    shared: Shared,
    title: Entity<InputState>,
    /// Somebody wanted to make a meeting without a name.
    missing: bool,
    invited: Vec<InvitedPerson>,
    people: People,
    asking: Task<()>,
    guest_entry: GuestEntry,
    recording_access: RecordingAccess,
    /// Whether recordings of the own meetings get texts. False until the server has said so.
    texts: bool,
    creating: Option<Task<()>>,
    failed: Option<SharedString>,
    keep: Keep,
    page: Page,
    _asking_for_texts: Task<()>,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<Go> for Create {}

impl Create {
    pub fn new(shared: Shared, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let login = &shared.login;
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
        let keep = Keep::new(&shared, window, cx);
        let subscriptions = [
            cx.subscribe_in(&title, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.missing = false;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.create(window, cx),
                _ => {}
            }),
            cx.observe(login, |_, _, cx| cx.notify()),
            cx.subscribe_in(&keep.address, window, |this, _, Invite, window, cx| {
                if this.invite_typed(window, cx) {
                    // The field goes away with the last one.
                    this.keep.go_on(this.invited.len(), false, window, cx);
                }
            }),
            cx.observe(&keep.address, |_, _, cx| cx.notify()),
        ];
        let page = Page::new(Behind::Lines, &shared, cx);
        let mut create = Self {
            title,
            missing: false,
            invited: Vec::new(),
            people: People::Loading,
            asking: Task::ready(()),
            // Whatever was chosen last time. A remembered `open` would open a private meeting without a word.
            guest_entry: GuestEntry::Ask,
            recording_access: RecordingAccess::Hosts,
            texts: false,
            creating: None,
            failed: None,
            keep,
            page,
            _asking_for_texts: Self::ask_for_texts(&shared, cx),
            shared,
            _subscriptions: subscriptions,
        };
        create.ask_for_people(cx);
        create
    }

    pub fn title_input(&self) -> &Entity<InputState> {
        &self.title
    }

    /// Whoever creates a meeting is its host, so what counts for them counts for it.
    fn ask_for_texts(shared: &Shared, cx: &mut Context<Self>) -> Task<()> {
        let answer = shared.backend.services(ServicesOf::Own);
        cx.spawn(async move |this, cx| {
            let Ok(settings) = answer.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.texts = settings.ready;
                cx.notify();
            });
        })
    }

    /// Creating works without them.
    fn ask_for_people(&mut self, cx: &mut Context<Self>) {
        self.people = People::Loading;
        let answer = self.shared.backend.people();
        self.asking = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.people = match answer {
                    Ok(people) => People::Here(people),
                    Err(failure) => {
                        this.shared
                            .login
                            .update(cx, |login, cx| login.heard(&failure, cx));
                        People::Failed
                    }
                };
                cx.notify();
            });
        });
        cx.notify();
    }

    fn add(&mut self, person: KnownPerson) {
        self.invited.push(InvitedPerson {
            id: first_id(&person.email),
            email: Some(person.email),
            display_name: person.display_name,
            co_host: false,
        });
    }

    /// Whoever has the address in the field. False if nobody can be invited by that.
    fn invite_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let person = self.keep.address.update(cx, |address, cx| {
            address.take(&self.invited, &self.people, window, cx)
        });
        let Some(person) = person else {
            return false;
        };
        self.add(person);
        cx.notify();
        true
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        // It was about the list as it was.
        let address = &self.keep.address;
        address.update(cx, |address, cx| address.refuse(None, cx));
        match step {
            Step::Add(person) => self.add(person),
            Step::CoHost(id, co_host) => {
                let mut invited = self.invited.iter_mut();
                if let Some(one) = invited.find(|one| one.id == id) {
                    one.co_host = co_host;
                }
            }
            Step::Remove(id) => self.invited.retain(|one| one.id != id),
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
        // Otherwise there would be a meeting without somebody who was typed, and nothing would say so.
        let address = self.keep.address.clone();
        if !address.read(cx).is_blank(cx) && !self.invite_typed(window, cx) {
            return address.update(cx, |address, cx| address.focus(window, cx));
        }
        address.update(cx, |address, cx| address.refuse(None, cx));
        let answer = self.shared.backend.create(CreateRoomRequest {
            title,
            invited: self.invited.iter().filter_map(as_address).collect(),
            guest_entry: self.guest_entry,
            recording_access: self.recording_access,
        });
        self.failed = None;
        self.creating = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.creating = None;
                match answer {
                    Ok(meeting) => cx.emit(Go::Meeting {
                        meeting: Box::new(meeting),
                        is_new: true,
                    }),
                    Err(failure) => {
                        this.explain(&failure, window, cx);
                        this.shared
                            .login
                            .update(cx, |login, cx| login.heard(&failure, cx));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Says it at the field for an address if it is about one of those.
    fn explain(&mut self, failure: &Failure, window: &mut Window, cx: &mut Context<Self>) {
        let refused = refused_address(failure).filter(|_| !self.invited.is_empty());
        if refused.is_some() {
            return self.keep.address.update(cx, |address, cx| {
                address.refuse(refused, cx);
                address.focus(window, cx);
            });
        }
        self.failed = Some(match failure {
            // The server itself does not know why.
            Failure::Refused(ErrorCode::Internal) => words::CREATE_FAILED.into(),
            failure => failure.to_string().into(),
        });
    }
}

/// Everybody has one here, because nobody gets on the list in another way.
fn as_address(InvitedPerson { email, co_host, .. }: &InvitedPerson) -> Option<InvitedAddress> {
    Some(InvitedAddress {
        email: email.clone()?,
        co_host: *co_host,
    })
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
            self.texts,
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
            Some(sentences(words::ABOUT_CREATING)),
            window,
        );
        let beside = div()
            .flex()
            .items_center()
            .gap(px(if space.is_small() { 10. } else { 18. }))
            .child(self.page.leads(home_button(), Go::Home))
            .child(self.page.account(space, cx));
        let content = landing(intro, form, window);
        self.page.render("create-page", beside, content, window, cx)
    }
}
