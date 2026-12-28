//! What was said in the recordings, as far as the list goes: the row above the files of each, the way to it and back, and
//! what somebody is asked before it is made or stopped. `words::transcript` decides what stands in a row.

use clowdermeet_protocol::{RecordingId, RecordingSummary, TextServices};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, Pixels, Role as Aria, SharedString,
    Subscription, TestSupportExt as _, Window, canvas, div, point, px,
};

use super::{Files, Listing, Place, below_name, button};
use crate::api::Failure;
use crate::backend::TextsOf;
use crate::saving::Saving;
use crate::ui::button::{Button, Skin};
use crate::ui::dates::utc_offset;
use crate::ui::dialog::Opened;
use crate::ui::icon::Icon;
use crate::ui::page::{bring_into_view, problem};
use crate::ui::space::Space;
use crate::ui::transcript::{
    Ask, AskEvent, Asking, Reading, ReadingEvent, loss_by_stopping, stop_question,
};
use crate::ui::words::records::NOT_SAVED;
use crate::ui::words::transcript::{self as words, RowButton, row_buttons, row_text};

/// Somebody wants to read what was said in this recording, and the list stands where there is no room for that:
/// `Place::Titled`.
pub struct Opens(pub RecordingId);

/// What stands in place of the list.
pub(super) enum Reads {
    /// It opens as soon as the list is here.
    Wanted(RecordingId),
    Open {
        recording: RecordingId,
        view: Entity<Reading>,
        _events: [Subscription; 2],
    },
}

/// The dialog that is open over the page or the call.
pub(super) enum Over {
    Make {
        recording: RecordingId,
        dialog: Entity<Ask>,
        /// What had the keyboard before.
        before: Option<FocusHandle>,
        _closed: Subscription,
    },
    Stop {
        recording: RecordingId,
        /// On its way.
        busy: bool,
        problem: Option<SharedString>,
        opened: Opened,
    },
}

impl Over {
    fn recording(&self) -> &RecordingId {
        match self {
            Self::Make { recording, .. } | Self::Stop { recording, .. } => recording,
        }
    }

    fn close(self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Make { before, .. } => {
                if let Some(before) = before {
                    before.focus(window, cx);
                }
            }
            Self::Stop { opened, .. } => opened.close(window, cx),
        }
    }
}

impl Files {
    fn texts_of(&self, recording: &RecordingId) -> TextsOf {
        TextsOf {
            room: self.of.room.clone(),
            recording: recording.clone(),
            session: self.of.session.clone(),
        }
    }

    /// Whether they may have a transcript made, and all that goes with it.
    fn controls(&self) -> bool {
        self.right.role.can_control_recording()
    }

    fn services(&self) -> Option<&TextServices> {
        match self.listing.as_ref()? {
            Listing::Here { services, .. } => services.as_ref(),
            _ => None,
        }
    }

    fn find(&self, recording: &RecordingId) -> Option<&RecordingSummary> {
        self.listing.as_ref()?.find(recording)
    }

    /// What stands in place of the list, if something does. It may not be here yet.
    pub fn reads(&self) -> Option<&RecordingId> {
        self.reads.as_ref().map(|reads| match reads {
            Reads::Wanted(recording) | Reads::Open { recording, .. } => recording,
        })
    }

    fn view(&self) -> Option<&Entity<Reading>> {
        match &self.reads {
            Some(Reads::Open { view, .. }) => Some(view),
            _ => None,
        }
    }

    /// Opens what was said in this recording in place of the list. It waits for the list, and nothing happens if that does
    /// not have the recording any more.
    pub fn read(&mut self, recording: RecordingId, window: &mut Window, cx: &mut Context<Self>) {
        self.close();
        self.not_played = None;
        self.reads = Some(Reads::Wanted(recording));
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.follow_texts(window, cx);
        cx.notify();
    }

    /// Back to the list, whatever has led there.
    pub fn read_no_more(&mut self, cx: &mut Context<Self>) {
        if self.reads.take().is_some() {
            self.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    /// By the button for that. The keyboard goes to the row of the recording from which they come.
    pub fn back_to_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let recording = self.reads().cloned();
        self.read_no_more(cx);
        let Some(recording) = recording else {
            return;
        };
        if let Some([first, _]) = self.rows.get(&recording)
            && !self.buttons(&recording).is_empty()
        {
            first.focus(window, cx);
            self.sought = Some(recording);
        }
    }

    /// The one thing that Escape does here before anything else. False if there is nothing for it to do.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let view = self.view().cloned();
        view.is_some_and(|view| view.update(cx, |view, cx| view.escape(window, cx)))
    }

    /// Whether a letter that somebody presses now belongs into a field of it.
    pub fn types(&self, window: &Window, cx: &App) -> bool {
        self.view()
            .is_some_and(|view| view.read(cx).types(window, cx))
    }

    /// Whether `render_over` has something, which then takes all keys.
    pub fn has_dialog(&self, cx: &App) -> bool {
        self.over.is_some() || self.view().is_some_and(|view| view.read(cx).has_dialog())
    }

    /// A dialog about the transcripts. Whoever shows the list draws it over everything else.
    pub fn render_over(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(over) = &self.over else {
            let view = self.view()?.clone();
            return view.update(cx, |view, cx| view.render_over(window, cx));
        };
        let (recording, busy, problem, opened) = match over {
            Over::Make { dialog, .. } => return Some(dialog.clone().into_any_element()),
            Over::Stop {
                recording,
                busy,
                problem,
                opened,
            } => (recording, *busy, problem, opened),
        };
        let loss = loss_by_stopping(&self.find(recording)?.texts)?;
        let asking = Asking {
            busy,
            problem: problem.clone(),
            opened,
        };
        let files = cx.entity();
        let closing = files.clone();
        let recording = recording.clone();
        let stop = move |window: &mut Window, cx: &mut App| {
            files.update(cx, |files, cx| files.stop(recording.clone(), window, cx));
        };
        let close = move |window: &mut Window, cx: &mut App| {
            closing.update(cx, |files, cx| files.close_over(window, cx));
        };
        Some(stop_question(loss, asking, stop, close, window, cx))
    }

    fn close_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(over) = self.over.take() {
            over.close(window, cx);
            cx.notify();
        }
    }

    /// Whoever may not see the list may not read either.
    pub(super) fn forget_texts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_over(window, cx);
        self.reads = None;
        self.not_stopped = None;
    }

    pub(super) fn close_player_of_texts(&self, cx: &mut Context<Self>) {
        if let Some(view) = self.view().cloned() {
            view.update(cx, |view, cx| {
                view.close_player();
                cx.notify();
            });
        }
    }

    /// The list or the role is another one than before.
    pub(super) fn follow_texts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Listing::Here {
            recordings,
            services,
            ..
        }) = &self.listing
        else {
            return;
        };
        let role = self.right.role;
        let find = |id: &RecordingId| recordings.iter().find(|one| one.id == *id);
        // A dialog goes with the right to it, and a question with what it is about. Neither comes back by itself.
        let makes_sense = self.over.as_ref().is_none_or(|over| {
            let texts = find(over.recording()).map(|one| &one.texts);
            role.can_control_recording()
                && match over {
                    Over::Make { .. } => texts.is_some(),
                    Over::Stop { .. } => texts.and_then(loss_by_stopping).is_some(),
                }
        });
        self.not_stopped = self.not_stopped.take().filter(|(recording, _)| {
            let texts = find(recording).map(|one| &one.texts);
            texts.is_some_and(|texts| {
                row_buttons(texts, role.can_control_recording(), true).contains(&RowButton::Stop)
            })
        });
        self.rows
            .retain(|recording, _| recordings.iter().any(|one| one.id == *recording));
        for one in recordings {
            let buttons = || [cx.focus_handle(), cx.focus_handle()];
            self.rows.entry(one.id.clone()).or_insert_with(buttons);
        }
        let (read, services) = (self.reads().and_then(find).cloned(), services.clone());
        if !makes_sense {
            self.close_over(window, cx);
        }
        let Some(recording) = read else {
            // Nobody reads, or somebody has deleted the recording.
            return self.read_no_more(cx);
        };
        let view = match self.view().cloned() {
            Some(view) => view,
            None => self.open_view(recording.id.clone(), window, cx),
        };
        view.update(cx, |view, cx| {
            view.set_role(role, cx);
            view.take(&recording, services.as_ref(), cx);
        });
    }

    fn open_view(
        &mut self,
        recording: RecordingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Reading> {
        let (of, role) = (self.texts_of(&recording), self.right.role);
        let (place, scroll, shared) = (self.place, self.scroll.clone(), self.shared.clone());
        let view = cx.new(|cx| Reading::new(of, place, role, scroll, shared, window, cx));
        let events = [
            // What it has over the page is drawn from here.
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe_in(&view, window, |this, _, event, window, cx| {
                if let ReadingEvent::Back = event {
                    this.back_to_list(window, cx);
                }
                this.look_again(window, cx);
            }),
        ];
        self.heading.focus(window, cx);
        self.reads = Some(Reads::Open {
            recording,
            view: view.clone(),
            _events: events,
        });
        view
    }

    /// The keyboard goes here when a transcript opens. On a page whoever shows this has a heading for it.
    pub fn heading(&self) -> &FocusHandle {
        &self.heading
    }

    fn buttons(&self, recording: &RecordingId) -> Vec<RowButton> {
        let Some(recording) = self.find(recording) else {
            return Vec::new();
        };
        row_buttons(&recording.texts, self.controls(), self.services().is_some())
    }

    /// If the second button of a row has it and becomes another one, a second press would do something else than the first.
    pub(super) fn keep_keyboard(
        &self,
        before: Option<&Listing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut rows = self.rows.iter();
        let Some((recording, [first, _])) = rows.find(|(_, [_, second])| second.is_focused(window))
        else {
            return;
        };
        let before = before.and_then(|listing| listing.find(recording));
        // Whether the server has a service changes only the first one.
        let before = before.map(|one| row_buttons(&one.texts, self.controls(), true));
        if before.unwrap_or_default().get(1) != self.buttons(recording).get(1) {
            first.focus(window, cx);
        }
    }

    fn press(
        &mut self,
        button: RowButton,
        recording: &RecordingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match button {
            RowButton::Make => self.ask_to_make(recording, window, cx),
            RowButton::Stop => self.ask_to_stop(recording, window, cx),
            RowButton::Open if self.place == Place::Titled => cx.emit(Opens(recording.clone())),
            RowButton::Open => self.read(recording.clone(), window, cx),
            RowButton::Save => {
                let Some(started_at) = self.find(recording).map(|one| one.started_at) else {
                    return;
                };
                let of = self.texts_of(recording);
                let savings = self.shared.savings.clone();
                savings.update(cx, |savings, cx| {
                    savings.save_texts(of, utc_offset(started_at), window, cx);
                });
            }
        }
    }

    fn ask_to_make(
        &mut self,
        recording: &RecordingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let summary = self.find(recording).cloned();
        let (Some(summary), Some(services)) = (summary, self.services().cloned()) else {
            return;
        };
        self.close_over(window, cx);
        let (of, shared) = (self.texts_of(recording), self.shared.clone());
        let (before, opened) = (window.focused(cx), Opened::new(window, cx));
        let dialog = cx.new(|cx| Ask::new(of, &summary, services, shared, opened, window, cx));
        let closed = cx.subscribe_in(&dialog, window, |this, _, event, window, cx| {
            let AskEvent::Closed { begun } = event;
            this.over = None;
            if *begun {
                this.look_again(window, cx);
            }
            cx.notify();
        });
        self.over = Some(Over::Make {
            recording: recording.clone(),
            before,
            dialog,
            _closed: closed,
        });
        cx.notify();
    }

    /// Asks only where something is lost.
    fn ask_to_stop(
        &mut self,
        recording: &RecordingId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.not_stopped = None;
        cx.notify();
        let Some(texts) = self.find(recording).map(|one| &one.texts) else {
            return;
        };
        if loss_by_stopping(texts).is_none() {
            return self.stop(recording.clone(), window, cx);
        }
        self.close_over(window, cx);
        self.over = Some(Over::Stop {
            recording: recording.clone(),
            busy: false,
            problem: None,
            opened: Opened::new(window, cx),
        });
    }

    fn stop(&mut self, recording: RecordingId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Over::Stop { busy, problem, .. }) = &mut self.over {
            if std::mem::replace(busy, true) {
                return;
            }
            *problem = None;
        }
        cx.notify();
        let of = self.texts_of(&recording);
        let answer = self.shared.backend.stop_transcript(of);
        // Whoever goes somewhere else meanwhile has stopped it all the same.
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.take_stopped(recording, answer, window, cx);
            });
        })
        .detach();
    }

    fn take_stopped(
        &mut self,
        stopped: RecordingId,
        answer: Result<(), Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let failed = answer.err().map(|failure| {
            let login = &self.shared.login;
            login.update(cx, |login, cx| login.heard(&failure, cx));
            SharedString::from(words::refused(&failure))
        });
        match (&mut self.over, failed) {
            (
                Some(Over::Stop {
                    recording,
                    busy,
                    problem,
                    ..
                }),
                Some(why),
            ) if *recording == stopped => {
                *busy = false;
                *problem = Some(why);
            }
            (_, Some(why)) => self.not_stopped = Some((stopped, why)),
            (Some(Over::Stop { recording, .. }), None) if *recording == stopped => {
                self.close_over(window, cx);
            }
            (_, None) => {}
        }
        self.look_again(window, cx);
        cx.notify();
    }

    /// Nothing where there is nothing to know.
    pub(super) fn render_texts(
        &self,
        recording: &RecordingSummary,
        can_make: bool,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let RecordingSummary { id: of, texts, .. } = recording;
        let state = row_text(texts, self.controls(), can_make)?;
        let id = |part: &str| SharedString::from(format!("{part}-{of}"));
        let saving = self.shared.savings.read(cx).of_texts(of);
        let is_saving = matches!(saving, Some(Saving::Writing(_)));
        let state = match is_saving {
            true => words::SAVING.to_owned(),
            false => state,
        };
        let buttons = row_buttons(texts, self.controls(), can_make);
        let focus = self.rows.get(of);
        let buttons = buttons.into_iter().enumerate().map(|(at, which)| {
            let word = |id, word: &'static str, name: &'static str| {
                Button::new(id, name, Skin::NORMAL)
                    .min_h(px(38.))
                    .px(px(15.))
                    .child(word)
            };
            let button = match which {
                RowButton::Make => word(id("make-texts"), words::MAKE, words::MAKE_TRANSCRIPT),
                RowButton::Stop => word(id("stop-texts"), words::STOP, words::STOP),
                RowButton::Open => word(id("open-texts"), words::OPEN, words::OPEN_TRANSCRIPT),
                RowButton::Save => {
                    button(id("save-texts"), words::SAVE_TRANSCRIPT, Icon::Download).busy(is_saving)
                }
            };
            let of = of.clone();
            button
                .when_some(
                    focus.and_then(|focus| focus.get(at)),
                    |button, focus: &FocusHandle| button.track_focus(focus),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.press(which, &of, window, cx);
                }))
        });
        let row = self
            .render_row(
                Icon::Note,
                div().truncate().child(words::TRANSCRIPT),
                below_name(id("texts-state"), state),
                space,
            )
            .children(buttons);
        let not_stopped = self.not_stopped.as_ref();
        let not_stopped = not_stopped.filter(|(recording, _)| recording == of);
        let is_sought = self.sought.as_ref() == Some(of);
        Some(
            div()
                .id(id("texts"))
                .role(Aria::Group)
                .aria_label(words::TRANSCRIPT)
                .test_support()
                .relative()
                .child(row)
                .children(not_stopped.map(|(_, why)| problem("not-stopped", why.clone())))
                .when(saving == Some(Saving::Failed), |row| {
                    row.child(problem("texts-not-saved", NOT_SAVED))
                })
                .when(is_sought, |row| row.child(self.render_seek(cx))),
        )
    }

    /// Tab moves what it leads to into view, and the way back does not.
    fn render_seek(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let files = cx.entity();
        canvas(
            move |bounds: Bounds<Pixels>, window, cx| {
                let is_sought = files.update(cx, |files, _| {
                    let is_sought = files.sought.take().is_some();
                    if is_sought {
                        bring_into_view(&files.scroll, bounds);
                    }
                    is_sought
                });
                if is_sought {
                    // This picture is still the one before.
                    window.defer(cx, move |_, cx| files.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

impl Listing {
    fn find(&self, recording: &RecordingId) -> Option<&RecordingSummary> {
        match self {
            Self::Here { recordings, .. } => recordings.iter().find(|one| one.id == *recording),
            _ => None,
        }
    }
}
