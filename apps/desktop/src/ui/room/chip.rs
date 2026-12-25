//! Says in the top bar how far the recording is. For those who may record, its menu starts and stops it.

use std::rc::Rc;

use clowdermeet_protocol::{RecordingMode, RecordingState, Role, UnixMillis};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, FocusHandle, Role as Aria, TestSupportExt as _, Window, div, px};

use crate::backend::RecordingRequest;
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::parts::running_time;
use crate::ui::popup::{Choice, menu};
use crate::ui::recording::{Control, Phase, clock, control, elapsed};
use crate::ui::space::Space;
use crate::ui::theme::{self, Type, Typed as _};

pub(super) type OnRequest = Rc<dyn Fn(RecordingRequest, &mut Window, &mut App)>;

/// None if there is nothing to tell: nothing is recorded, and this person may not change that.
pub(super) fn chip(
    role: Role,
    state: Option<&RecordingState>,
    asked: Option<RecordingRequest>,
    now: UnixMillis,
    space: Space,
    focus: &FocusHandle,
    ask: OnRequest,
) -> Option<AnyElement> {
    let phase = Phase::of(state, asked);
    if phase == Phase::Idle && !role.can_control_recording() {
        return None;
    }
    let control = control(role, state, asked);
    let skin = match phase {
        Phase::Idle => IDLE,
        _ => ACTIVE,
    };
    let (size, weight) = match space {
        _ if space.is_small() => (11., 500.),
        _ if space.is_narrow() => (11., 600.),
        _ => (12., 600.),
    };
    let skin = Skin {
        words: Type::new(size, weight, 1.6),
        ..skin
    };
    let arrow = matches!(control, Some(Control::Start | Control::Stop { .. })) && !space.is_small();
    let running = elapsed(state, now).map(clock).map(|elapsed| {
        running_time(elapsed.clone(), Type::new(size, 500., 1.6))
            .id("elapsed")
            .role(Aria::Timer)
            .aria_label(elapsed)
            .test_support()
    });
    let small_icon = |icon: Icon| icon.view(icon::SMALL, skin.ink);
    let parts = [
        Some(match phase {
            Phase::Idle => small_icon(Icon::Record).into_any_element(),
            Phase::Failed | Phase::Unknown => small_icon(Icon::Info).into_any_element(),
            _ => light(if space.is_small() { 6. } else { 7. }).into_any_element(),
        }),
        Some(phase.shown().into_any_element()),
        running.map(IntoElement::into_any_element),
        arrow.then(|| small_icon(Icon::Down).into_any_element()),
    ];
    let parts: Vec<AnyElement> = parts.into_iter().flatten().collect();

    let button = |id: &'static str, parts| {
        dress(Button::new(id, phase.name(), skin), space)
            .track_focus(focus)
            .children(parts)
    };
    let line = |id, icon, name: &'static str, request| {
        let ask = ask.clone();
        Choice {
            id,
            icon,
            name: name.into(),
            chosen: None,
            choose: Rc::new(move |window, cx| ask(request, window, cx)),
        }
    };
    let start = RecordingRequest::Start;
    Some(match control {
        Some(Control::Start) => menu(
            "start-menu",
            button("record", parts),
            false,
            Some(Phase::Idle.name().into()),
            vec![
                line(
                    "record-audio",
                    Icon::Mic,
                    "音声のみ",
                    start(RecordingMode::Audio),
                ),
                line(
                    "record-both",
                    Icon::Camera,
                    "映像あり",
                    start(RecordingMode::Video),
                ),
            ],
            space,
        )
        .into_any_element(),
        Some(Control::Stop { can_add_video }) => {
            let title = match phase {
                Phase::Audio => "音声のみ",
                Phase::Video => "映像と音声",
                _ => phase.shown(),
            };
            let add_video = can_add_video.then(|| {
                line(
                    "record-video",
                    Icon::Camera,
                    "映像も録画する",
                    start(RecordingMode::Video),
                )
            });
            let stop = line(
                "record-stop",
                Icon::Stop,
                "録画を停止",
                RecordingRequest::Stop,
            );
            menu(
                "stop-menu",
                button("recording", parts),
                false,
                Some(title.into()),
                add_video.into_iter().chain([stop]).collect(),
                space,
            )
            .into_any_element()
        }
        Some(Control::Wait) => button("record-wait", parts).busy(true).into_any_element(),
        None => dress(div().flex().flex_none().items_center(), space)
            .rounded(skin.radius)
            .bg(skin.face)
            .text_color(skin.ink)
            .typed(skin.words)
            .children(parts)
            .into_any_element(),
    })
}

fn dress<T: Styled>(chip: T, space: Space) -> T {
    let [gap, beside, above] = match space {
        _ if space.is_small() => [6., 7., 5.],
        _ if space.is_narrow() => [6., 9., 6.],
        _ => [8., 12., 7.],
    };
    chip.gap(px(gap)).px(px(beside)).py(px(above))
}

fn light(size: f32) -> impl IntoElement {
    div().relative().flex_none().size(px(size)).children([
        div()
            .absolute()
            .inset(px(-3.))
            .rounded_full()
            .bg(theme::REC_HALO),
        div().absolute().inset_0().rounded_full().bg(theme::REC_DOT),
    ])
}

const ACTIVE: Skin = Skin {
    face: theme::RED_BG,
    face_hover: theme::OVER,
    ink: theme::RED,
    ink_hover: theme::RED,
    radius: px(24.),
    ..Skin::BARE
};
const IDLE: Skin = Skin {
    face: theme::OVER,
    ink: theme::TEXT,
    ink_hover: theme::TEXT,
    ..ACTIVE
};
