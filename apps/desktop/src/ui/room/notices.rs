//! What everybody in the call should know now, between the top bar and the pictures.

use clowdermeet_protocol::{FailureReason, RecordingState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, FocusHandle, Rgba, Role, SharedString, TestSupportExt as _, Window, div,
    px,
};

use super::{RoomView, is_recorded};
use crate::call::{CallState, Camera, Command, MediaFailure, Microphone};
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::parts::Tone;
use crate::ui::recording;
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::RECORDINGS;
use crate::ui::words::room::{devices, requests};
use crate::ui::words::transcript::told_sentence;

const RECONNECTING: &str = "接続が不安定です。再接続しています。";
const CLOSE: &str = "閉じる";
const AGAIN: &str = "もう一度試す";

/// The ids of all the buttons that a notice can have.
pub(super) const BUTTONS: [&str; 10] = [
    "close-connection",
    "close-microphone",
    "try-microphone",
    "close-camera",
    "try-camera",
    "show-records",
    "show-requests",
    "close-requests",
    "close-request",
    "close-told",
];

/// Which notices somebody has closed. Each comes back when it has something new to say.
#[derive(Default)]
pub(super) struct Closed {
    pub(super) reconnecting: bool,
    pub(super) microphone: Option<Microphone>,
    pub(super) camera: bool,
}

struct Notice<'a> {
    id: &'static str,
    text: SharedString,
    tone: Tone,
    /// How urgent it is for those who do not see it.
    role: Role,
    buttons: Vec<Action>,
    /// The control that it is about. The keyboard goes there when the notice goes away.
    about: Option<&'a FocusHandle>,
    /// Too urgent to lie behind a recording that is played over the whole window.
    is_urgent: bool,
}

impl Notice<'_> {
    /// Of what it stands on, and of its words.
    fn colors(&self) -> (Rgba, Rgba) {
        match self.tone {
            Tone::Calm => (theme::SOFT, theme::ACCENT),
            Tone::Problem => (theme::RED_BG, theme::RED),
        }
    }
}

struct Action {
    id: &'static str,
    name: &'static str,
    act: Act,
}

type Act = fn(&mut RoomView, &mut Window, &mut Context<RoomView>);

impl Action {
    fn new(id: &'static str, name: &'static str, act: Act) -> Self {
        Self { id, name, act }
    }
}

/// What stands between the others and our voice, and what somebody can do about it.
fn microphone_problem(state: &CallState) -> Option<(SharedString, Tone, Vec<Action>)> {
    let again = || {
        Action::new("try-microphone", AGAIN, |room, _, cx| {
            room.closed.microphone = None;
            room.control.send(Command::TryMicrophone);
            cx.notify();
        })
    };
    let only_listen = || {
        Action::new("close-microphone", CLOSE, |room, _, cx| {
            room.closed.microphone = Some(room.state.microphone);
            room.control.send(Command::OnlyListen);
            cx.notify();
        })
    };
    let failure = match state.microphone {
        Microphone::Muted => return None,
        Microphone::Refused => Some(MediaFailure::Denied),
        Microphone::Undecided => return Some((devices::UNDECIDED.into(), Tone::Calm, Vec::new())),
        Microphone::Unavailable { .. } => {
            let close = Action::new("close-microphone", CLOSE, |room, _, cx| {
                room.closed.microphone = Some(room.state.microphone);
                cx.notify();
            });
            return Some((devices::NO_SOUND.into(), Tone::Calm, vec![close]));
        }
        Microphone::On => state.microphone_failure,
        Microphone::Unsent { .. } => state.microphone_failure.or(Some(MediaFailure::Other)),
    };
    let failure = failure?;
    let (tone, buttons) = match failure {
        MediaFailure::Denied => (Tone::Calm, vec![only_listen(), again()]),
        MediaFailure::NotFound => (Tone::Calm, vec![again()]),
        // Whoever believes to be heard and is not must not lose sight of it, so nothing closes it. The call tries again
        // by itself.
        MediaFailure::InUse | MediaFailure::Other => (Tone::Problem, Vec::new()),
    };
    Some((devices::microphone(failure).into(), tone, buttons))
}

/// Why our camera did not go on. Nobody tries again but the person.
fn camera_problem(camera: Camera) -> Option<(SharedString, Tone)> {
    let failure = match camera {
        Camera::Off | Camera::Opening | Camera::On => return None,
        Camera::Refused => MediaFailure::Denied,
        Camera::Failed(failure) => failure,
    };
    let tone = match failure {
        // Not allowed, or only not plugged in.
        MediaFailure::Denied | MediaFailure::NotFound => Tone::Calm,
        MediaFailure::InUse | MediaFailure::Other => Tone::Problem,
    };
    Some((devices::camera(failure).into(), tone))
}

impl RoomView {
    /// Everything that somebody has to know right now, in the order in which it is shown.
    fn notices(&self) -> Vec<Notice<'_>> {
        let mut notices = Vec::new();
        if self.is_reconnecting() && !self.closed.reconnecting {
            let close = Action::new("close-connection", CLOSE, |room, _, cx| {
                room.closed.reconnecting = true;
                cx.notify();
            });
            notices.push(Notice {
                id: "connection-notice",
                text: RECONNECTING.into(),
                tone: Tone::Calm,
                role: Role::Alert,
                buttons: vec![close],
                about: None,
                is_urgent: true,
            });
        }
        let microphone = self.state.microphone;
        let problem =
            microphone_problem(&self.state).filter(|_| self.closed.microphone != Some(microphone));
        if let Some((text, tone, buttons)) = problem {
            notices.push(Notice {
                id: "microphone-notice",
                text,
                tone,
                role: Role::Alert,
                buttons,
                about: Some(&self.focus.microphone),
                is_urgent: false,
            });
        }
        let problem = camera_problem(self.state.camera).filter(|_| !self.closed.camera);
        if let Some((text, tone)) = problem {
            let close = Action::new("close-camera", CLOSE, |room, _, cx| {
                room.closed.camera = true;
                cx.notify();
            });
            let again = Action::new("try-camera", AGAIN, |room, _, cx| room.set_camera(true, cx));
            notices.push(Notice {
                id: "camera-notice",
                text,
                tone,
                role: Role::Alert,
                buttons: vec![close, again],
                about: Some(&self.focus.camera),
                is_urgent: false,
            });
        }
        let (recording, may_see) = (self.state.recording.as_ref(), self.right().is_given());
        if let Some(text) = recording::problem_for(recording, may_see) {
            // While the recording goes on, the mark in the top bar has the other name.
            let id = match self.recording().is_active() {
                true => "video-lost",
                false => "recording-notice",
            };
            let has_files = matches!(
                recording,
                Some(RecordingState::Failed { reason }) if *reason != FailureReason::CouldNotStart
            );
            let show = (has_files && may_see)
                .then(|| Action::new("show-records", RECORDINGS, RoomView::open_records));
            notices.push(Notice {
                id,
                text: text.into(),
                tone: Tone::Problem,
                role: Role::Alert,
                buttons: show.into_iter().collect(),
                about: None,
                is_urgent: false,
            });
        }
        if let Some(count) = self.announced() {
            let show = Action::new("show-requests", "確認する", RoomView::open_requests);
            let close = Action::new("close-requests", CLOSE, |room, _, cx| {
                room.close_announcement();
                cx.notify();
            });
            notices.push(Notice {
                id: "requests-notice",
                text: requests::line(count).into(),
                tone: Tone::Calm,
                role: Role::Status,
                buttons: vec![show, close],
                about: Some(&self.focus.people),
                is_urgent: true,
            });
        }
        if let Some(problem) = &self.problem {
            let close = Action::new("close-request", CLOSE, |room, _, cx| {
                room.problem = None;
                cx.notify();
            });
            notices.push(Notice {
                id: "request-notice",
                text: problem.clone(),
                tone: Tone::Problem,
                role: Role::Alert,
                buttons: vec![close],
                about: None,
                is_urgent: false,
            });
        }
        if let Some(text) = self.untold() {
            let close = Action::new("close-told", CLOSE, |room, _, cx| {
                room.told = room.untold();
                cx.notify();
            });
            notices.push(Notice {
                id: "told-notice",
                text,
                tone: Tone::Calm,
                role: Role::Status,
                buttons: vec![close],
                about: None,
                is_urgent: false,
            });
        }
        notices
    }

    /// Where audio and words may go while the call is recorded, unless they have closed this already. Everybody who is
    /// recorded has to know it, whatever their role is, also whoever comes in later: the same stood on the page before, but
    /// in a small window nobody has to pass it there.
    fn untold(&self) -> Option<SharedString> {
        if !is_recorded(&self.state) {
            return None;
        }
        let sentence = SharedString::from(told_sentence(self.state.text_services.as_ref())?);
        (self.told.as_ref() != Some(&sentence)).then_some(sentence)
    }

    /// Keeps in mind which notice has the keyboard, because nobody can ask it once it is gone.
    pub(super) fn look_for_notice(&mut self, window: &Window) {
        let has_keyboard = |id: &str| {
            let focus = self.focus.notices.get(id);
            focus.is_some_and(|focus| focus.is_focused(window))
        };
        if !BUTTONS.iter().any(|id| has_keyboard(id)) {
            self.focus.after_notice = None;
            return;
        }
        let notices = self.notices();
        let present = notices
            .iter()
            .find(|notice| notice.buttons.iter().any(|button| has_keyboard(button.id)));
        let about = present.map(|notice| notice.about.unwrap_or(&self.focus.room).clone());
        if about.is_some() {
            self.focus.after_notice = about;
        }
    }

    /// Of those that nothing covers.
    pub(super) fn first_notice_button(&self) -> Option<FocusHandle> {
        let notices = self.notices();
        let mut in_sight = notices
            .iter()
            .filter(|notice| notice.is_urgent || !self.plays_large);
        let first = in_sight.find_map(|notice| notice.buttons.first())?;
        self.focus.notices.get(first.id).cloned()
    }

    /// Between the top bar and the pictures. Those that stand above a large player are not here meanwhile.
    pub(super) fn render_notices(&self, space: Space, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let notices = self.notices().into_iter();
        notices
            .filter(|notice| !(notice.is_urgent && self.plays_large))
            .map(|notice| self.render_notice(notice, space, cx).into_any_element())
            .collect()
    }

    /// Above a recording that is played over the whole window.
    pub(super) fn render_urgent_notices(
        &self,
        space: Space,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let urgent = self.notices().into_iter().filter(|notice| notice.is_urgent);
        urgent
            .map(|notice| {
                let face = notice.colors().0;
                self.render_notice(notice, space, cx)
                    // Otherwise the picture would be seen through it.
                    .bg(theme::blend(face, theme::BG, face.a))
                    .into_any_element()
            })
            .collect()
    }

    fn render_notice(
        &self,
        notice: Notice,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl Styled + IntoElement + use<> {
        let (face, ink) = notice.colors();
        let Notice {
            id,
            text,
            role,
            buttons,
            ..
        } = notice;
        let skin = Skin {
            ink,
            ink_hover: ink,
            words: Type::new(if space.is_small() { 11. } else { 13. }, 550., 1.4),
            ..Skin::NORMAL
        };
        let buttons = buttons.into_iter().enumerate().map(|(at, action)| {
            let Action { id, name, act } = action;
            Button::new(id, name, skin)
                .min_h(px(28.))
                .px(px(if space.is_small() { 7. } else { 16. }))
                // All of them stand at the end.
                .when(at == 0, |button| button.ml_auto())
                .when_some(self.focus.notices.get(id), |button, focus| {
                    button.track_focus(focus)
                })
                .child(name)
                .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
        });
        let ([beside, above, gap, below], size, icon) = match space.is_small() {
            true => ([8., 5., 6., 6.], 11., px(15.)),
            false => ([14., 6., 9., 10.], 13., icon::NORMAL),
        };
        div()
            .id(id)
            .role(role)
            .aria_label(text.clone())
            .test_support()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(gap))
            .mx(space.margin())
            .mb(px(below))
            .px(px(beside))
            .py(px(above))
            .rounded(theme::SMALL_RADIUS)
            .bg(face)
            .typed(Type::new(size, 400., 1.7))
            .text_color(ink)
            .child(Icon::Info.view(icon, ink).mt(px(1.)))
            .child(div().min_w_0().child(text))
            .children(buttons)
    }
}
