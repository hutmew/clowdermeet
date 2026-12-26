//! The link of a meeting and who may do what in it. The same parts stand on the page of a meeting and in a dialog
//! during the call. Every change is saved at once.

use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{ErrorCode, InvitedPerson, Meeting, RecordingAccess};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, SharedString, Task, Window, div, px,
};

use super::account::Login;
use super::button::{Button, Skin};
use super::choice::{RECORDING_ACCESS, guest_entry, helper, part, recording_access};
use super::dates::date_and_time;
use super::dialog::{Opened, Question};
use super::field::link_field;
use super::icon::{self, Icon};
use super::page::{hint, problem};
use super::people_picker::{Keep, OnStep, People, Step, invited_people};
use super::theme::{self, Typed as _};
use super::toast::Toast;
use super::words::{self, LINK_COPIED};
use crate::api::Failure;
use crate::backend::{Backend, MeetingChange};

/// After the server has not said how the meeting is.
const ASK_AGAIN: Duration = Duration::from_secs(5);

pub struct MeetingSettings {
    backend: Rc<dyn Backend>,
    login: Entity<Login>,
    toast: Entity<Toast>,
    /// As the server had it last.
    meeting: Meeting,
    /// What the person has changed since then. The first one is on its way, and the others wait for it.
    changes: VecDeque<MeetingChange>,
    saving: Task<()>,
    /// Whether somebody wants to know how the meeting is, once nothing is on its way any more.
    unsure: bool,
    /// The last change, if that did not work.
    failed: Option<MeetingChange>,
    people: People,
    asking: Task<()>,
    looking: Task<()>,
    link: Entity<InputState>,
    question: Option<NewLink>,
    keep: Keep,
    new_link: FocusHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Link,
    GuestEntry,
    Invited,
    Access,
}

/// The question that comes before a new link.
struct NewLink {
    opened: Opened,
    failed: bool,
}

pub enum SettingsEvent {
    /// The meeting is not for this account any more.
    Gone,
}

impl EventEmitter<SettingsEvent> for MeetingSettings {}

impl MeetingSettings {
    pub fn new(
        meeting: Meeting,
        backend: Rc<dyn Backend>,
        login: Entity<Login>,
        toast: Entity<Toast>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let link = cx.new(|cx| InputState::new(window, cx).default_value(meeting.url.clone()));
        let mut settings = Self {
            backend,
            login,
            toast,
            meeting,
            changes: VecDeque::new(),
            saving: Task::ready(()),
            unsure: false,
            failed: None,
            people: People::Loading,
            asking: Task::ready(()),
            looking: Task::ready(()),
            link,
            question: None,
            keep: Keep::new(cx),
            new_link: cx.focus_handle(),
        };
        if settings.may_change_all() {
            settings.ask_for_people(cx);
        }
        settings
    }

    /// With what has been changed here, also if the server has not said yet that it is saved.
    pub fn meeting(&self) -> Meeting {
        let mut meeting = self.meeting.clone();
        for change in &self.changes {
            apply(&mut meeting, change, &self.people);
        }
        meeting
    }

    /// The host alone changes who is invited, and who has the recordings.
    fn may_change_all(&self) -> bool {
        self.meeting.role.can_change_recording_access()
    }

    fn ask_for_people(&mut self, cx: &mut Context<Self>) {
        self.people = People::Loading;
        let answer = self.backend.people();
        self.asking = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.people = match answer {
                    Ok(people) => People::Here(people),
                    Err(failure) => {
                        this.hear(&failure, cx);
                        People::Failed
                    }
                };
                cx.notify();
            });
        });
        cx.notify();
    }

    fn hear(&self, failure: &Failure, cx: &mut Context<Self>) {
        self.login.update(cx, |login, cx| login.heard(failure, cx));
    }

    /// Asks the server how the meeting is now, until it says so. Somebody else may have changed it.
    pub fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The answer could be from before what is on its way.
        self.unsure = !self.changes.is_empty();
        if self.unsure {
            return;
        }
        self.looking = cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(answer) = this.update(cx, |this, _| {
                    this.backend.meeting(this.meeting.room_id.clone())
                }) else {
                    return;
                };
                let answer = answer.await;
                let is_known = this.update_in(cx, |this, window, cx| {
                    match answer {
                        Ok(meeting) => this.find_out(meeting, window, cx),
                        Err(Failure::Refused(ErrorCode::Forbidden | ErrorCode::NotFound)) => {
                            cx.emit(SettingsEvent::Gone);
                        }
                        Err(failure) => {
                            this.hear(&failure, cx);
                            return false;
                        }
                    }
                    true
                });
                if is_known.unwrap_or(true) {
                    return;
                }
                cx.background_executor().timer(ASK_AGAIN).await;
            }
        });
    }

    /// What looks like a failure may have been saved, if only the answer was lost.
    fn find_out(&mut self, meeting: Meeting, window: &mut Window, cx: &mut Context<Self>) {
        let has_new_link = meeting.url != self.meeting.url;
        if let Some(failed) = &self.failed {
            let mut with = meeting.clone();
            apply(&mut with, failed, &self.people);
            let is_saved = match failed {
                MeetingChange::NewLink => has_new_link,
                _ => with == meeting,
            };
            if is_saved {
                self.failed = None;
            }
        }
        if has_new_link
            && self
                .question
                .as_ref()
                .is_some_and(|new_link| new_link.failed)
        {
            self.close_question(window, cx);
        }
        self.take(meeting, window, cx);
    }

    fn take(&mut self, meeting: Meeting, window: &mut Window, cx: &mut Context<Self>) {
        if meeting.control.is_none() {
            cx.emit(SettingsEvent::Gone);
            return;
        }
        if meeting.url != self.meeting.url {
            let url = meeting.url.clone();
            self.link
                .update(cx, |link, cx| link.set_value(url, window, cx));
        }
        let could_change_all = self.may_change_all();
        self.meeting = meeting;
        if self.may_change_all() && !could_change_all {
            self.ask_for_people(cx);
        }
        cx.notify();
    }

    fn change(&mut self, change: MeetingChange, window: &mut Window, cx: &mut Context<Self>) {
        self.failed = None;
        // The answer to the change says the same, and later.
        self.looking = Task::ready(());
        self.changes.push_back(change);
        if self.changes.len() == 1 {
            self.save(window, cx);
        }
        cx.notify();
    }

    /// One after the other, so that the last one that was chosen is the last one that is saved.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.changes.front().cloned() else {
            if self.unsure {
                self.look_again(window, cx);
            }
            return;
        };
        let answer = self.backend.change(self.meeting.room_id.clone(), change);
        self.saving = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let change = this.changes.pop_front();
                let is_new_link = change == Some(MeetingChange::NewLink);
                match answer {
                    Ok(meeting) => {
                        this.take(meeting, window, cx);
                        if is_new_link {
                            this.close_question(window, cx);
                        }
                        this.save(window, cx);
                    }
                    Err(failure) => {
                        this.changes.clear();
                        match &mut this.question {
                            Some(question) if is_new_link => question.failed = true,
                            _ => this.failed = change,
                        }
                        this.hear(&failure, cx);
                        this.look_again(window, cx);
                    }
                }
                cx.notify();
            });
        });
    }

    fn step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let change = match step {
            Step::Add(person) => MeetingChange::Invite {
                account: person.id,
                co_host: false,
            },
            Step::CoHost(account, co_host) => MeetingChange::Invite { account, co_host },
            Step::Remove(account) => MeetingChange::Uninvite(account),
            Step::Retry => return self.ask_for_people(cx),
        };
        self.change(change, window, cx);
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let copy = self.login.read(cx).outside().copy.clone();
        copy(self.meeting.url.clone(), cx);
        self.toast
            .update(cx, |toast, cx| toast.say(LINK_COPIED, cx));
    }

    fn close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = self.question.take() {
            question.opened.close(window, cx);
            cx.notify();
        }
    }

    /// Whoever shows the settings shows this too, over them or in their place.
    pub fn render_question(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let question = self.question.as_ref()?;
        let (confirming, closing) = (cx.entity(), cx.entity());
        let shown = Question {
            id: "new-link-question",
            title: words::meeting::NEW_LINK.into(),
            confirm: ("作り直す", "new-link-confirm"),
            cancel: "new-link-cancel",
            busy: self.changes.contains(&MeetingChange::NewLink),
            problem: question
                .failed
                .then(|| words::meeting::CHANGE_FAILED.into()),
            opened: &question.opened,
        };
        let shown = shown.render(
            div().child(words::meeting::NEW_LINK_TEXT),
            move |window, cx| {
                confirming.update(cx, |this, cx| {
                    if let Some(question) = &mut this.question {
                        question.failed = false;
                    }
                    this.change(MeetingChange::NewLink, window, cx);
                });
            },
            move |window, cx| closing.update(cx, |this, cx| this.close_question(window, cx)),
            window,
            cx,
        );
        Some(shown.into_any_element())
    }
}

impl Part {
    fn of(change: &MeetingChange) -> Self {
        match change {
            MeetingChange::NewLink => Self::Link,
            MeetingChange::GuestEntry(_) => Self::GuestEntry,
            MeetingChange::Invite { .. } | MeetingChange::Uninvite(_) => Self::Invited,
            MeetingChange::RecordingAccess(_) => Self::Access,
        }
    }
}

/// What the server will make of the change.
fn apply(meeting: &mut Meeting, change: &MeetingChange, people: &People) {
    let Some(control) = &mut meeting.control else {
        return;
    };
    match change {
        MeetingChange::GuestEntry(guest_entry) => control.guest_entry = *guest_entry,
        MeetingChange::RecordingAccess(access) => meeting.recording_access = *access,
        MeetingChange::Uninvite(account) => {
            control.invited.retain(|one| one.person.id != *account);
        }
        MeetingChange::Invite { account, co_host } => {
            let invited = &mut control.invited;
            if let Some(one) = invited.iter_mut().find(|one| one.person.id == *account) {
                one.co_host = *co_host;
            } else if let People::Here(people) = people {
                let person = people.iter().find(|person| person.id == *account).cloned();
                invited.extend(person.map(|person| InvitedPerson {
                    person,
                    co_host: *co_host,
                }));
            }
        }
        // Nobody knows it before the server says it.
        MeetingChange::NewLink => {}
    }
}

impl Render for MeetingSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let meeting = self.meeting();
        let may_change_all = self.may_change_all();
        let settings = cx.entity();
        let failed = |part| {
            (self.failed.as_ref().map(Part::of) == Some(part))
                .then(|| problem("change-problem", words::meeting::CHANGE_FAILED))
        };
        // Only the host and the co-hosts get here, and they have it.
        let Some(control) = meeting.control else {
            return div();
        };

        let replaced = control.link_replaced.map(|replaced| {
            let when = date_and_time(replaced.at);
            hint(
                "link-replaced",
                words::meeting::link_replaced(&when, &replaced.by.display_name),
            )
        });
        let copying = settings.clone();
        let link = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(link_field(
                "invite-link",
                "招待リンク",
                &self.link,
                move |_, cx| copying.update(cx, |this, cx| this.copy(cx)),
                window,
                cx,
            ))
            .child(helper(words::meeting::SAME_LINK))
            .children(replaced)
            .child(
                Button::new("new-link", NEW_LINK, PLAIN)
                    .track_focus(&self.new_link)
                    .self_start()
                    .min_h(px(32.))
                    .py(px(8.))
                    .icon(Icon::Link, icon::SMALL)
                    .child(NEW_LINK)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let opened = Opened::new(window, cx).back_to(&this.new_link);
                        this.question = Some(NewLink {
                            opened,
                            failed: false,
                        });
                        cx.notify();
                    })),
            )
            .children(failed(Part::Link));

        let entry = {
            let settings = settings.clone();
            guest_entry(
                control.guest_entry,
                Rc::new(move |entry, window, cx| {
                    settings.update(cx, |this, cx| {
                        this.change(MeetingChange::GuestEntry(entry), window, cx);
                    });
                }),
                window,
                cx,
            )
            .children(failed(Part::GuestEntry))
        };

        let step: OnStep = {
            let settings = settings.clone();
            Rc::new(move |step, window, cx| {
                settings.update(cx, |this, cx| this.step(step, window, cx));
            })
        };
        let people = may_change_all.then_some(&self.people);
        let invited = invited_people(&control.invited, people, &step, &self.keep, window, cx)
            .children(failed(Part::Invited));

        let access =
            match may_change_all {
                true => recording_access(
                    meeting.recording_access,
                    Rc::new(move |access: RecordingAccess, window, cx| {
                        settings.update(cx, |this, cx| {
                            this.change(MeetingChange::RecordingAccess(access), window, cx);
                        });
                    }),
                    window,
                    cx,
                ),
                false => {
                    part(RECORDING_ACCESS)
                        .child(div().typed(theme::BODY).child(SharedString::from(
                            words::access_name(meeting.recording_access),
                        )))
                        .child(helper(words::meeting::HOST_ONLY))
                }
            }
            .children(failed(Part::Access));

        div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .child(link)
            .child(entry)
            .child(invited)
            .child(access)
    }
}

const NEW_LINK: &str = "招待リンクを作り直す";

/// Only its words, for what few people need.
const PLAIN: Skin = Skin {
    face_hover: theme::CLEAR,
    ink: theme::ACCENT,
    ink_hover: theme::ACCENT,
    ..Skin::BARE
};
