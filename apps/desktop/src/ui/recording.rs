//! The recording button and the notice. What they show is decided by plain functions; the server
//! decides again whether a request is allowed.

use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{FailureReason, RecordingMode, RecordingState, Role, UnixMillis};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Window, div, px};

use super::recording_red;
use crate::backend::RecordingRequest;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    /// The red circle.
    Start,
    /// Nothing can be asked for until the server is done.
    Wait(&'static str),
    Stop {
        /// None while the recording is still starting.
        elapsed: Option<Duration>,
        can_add_video: bool,
    },
}

/// `asked` is a request whose effect has not arrived in `state` yet. None for people who may not
/// record, and while nobody knows what there is to control.
pub fn control(
    role: Role,
    state: Option<&RecordingState>,
    asked: Option<RecordingRequest>,
    now: UnixMillis,
) -> Option<Control> {
    let state = state?;
    if !role.can_control_recording() {
        return None;
    }
    let starting = matches!(asked, Some(RecordingRequest::Start(_)));
    Some(match state {
        RecordingState::Stopping => Control::Wait("停止しています"),
        _ if asked == Some(RecordingRequest::Stop) => Control::Wait("停止しています"),
        RecordingState::Idle | RecordingState::Failed { .. } if starting => {
            Control::Wait("開始しています")
        }
        RecordingState::Idle | RecordingState::Failed { .. } => Control::Start,
        // A start that takes long must not keep anybody from stopping.
        RecordingState::Starting => Control::Stop {
            elapsed: None,
            can_add_video: false,
        },
        RecordingState::Recording {
            mode, started_at, ..
        } => Control::Stop {
            elapsed: Some(since(*started_at, now)),
            can_add_video: *mode == RecordingMode::Audio && !starting,
        },
    })
}

/// The two clocks may disagree a little, so the start can lie in the future.
fn since(start: UnixMillis, now: UnixMillis) -> Duration {
    Duration::from_millis(now.0.saturating_sub(start.0))
}

/// What everybody in the room has to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// People may be recorded right now.
    On {
        text: String,
        elapsed: Option<Duration>,
    },
    /// They are not, although somebody wanted it, or we cannot tell.
    Problem { text: &'static str },
}

impl Notice {
    pub fn text(&self) -> &str {
        match self {
            Self::On { text, .. } => text,
            Self::Problem { text } => text,
        }
    }
}

pub fn notice(state: Option<&RecordingState>, now: UnixMillis) -> Option<Notice> {
    let on = |text: &str, elapsed| {
        Some(Notice::On {
            text: text.into(),
            elapsed,
        })
    };
    let problem = |text| Some(Notice::Problem { text });
    let Some(state) = state else {
        return problem("録画の状態を確認できません");
    };
    match state {
        RecordingState::Idle => None,
        RecordingState::Starting => on("録画を開始しています", None),
        RecordingState::Stopping => on("録画を停止しています", None),
        RecordingState::Recording {
            mode,
            started_at,
            video_started_at,
            video_lost,
        } => {
            let recorded = match (mode, video_started_at) {
                (RecordingMode::Audio, _) => "このミーティングは録音中です（音声のみ）",
                (RecordingMode::Video, None) => {
                    "このミーティングは録音中です（映像の録画を準備しています）"
                }
                (RecordingMode::Video, Some(_)) => "このミーティングは録画中です（映像と音声）",
            };
            let lost = match video_lost {
                true => "。失われた映像があります。音声の録音は続いています",
                false => "",
            };
            on(&format!("{recorded}{lost}"), Some(since(*started_at, now)))
        }
        // Without the web client's hint at the list of recordings, which this client does not have.
        RecordingState::Failed { reason } => problem(match reason {
            FailureReason::CouldNotStart => "録画を開始できませんでした。何も記録されていません。",
            FailureReason::AudioIncomplete => {
                "音声の一部が保存できませんでした。今は録画されていません。"
            }
            FailureReason::Interrupted => "録画が途中で終了しました。今は録画されていません。",
            FailureReason::VideoLost => {
                "映像の一部または全部が保存できませんでした。音声はすべて保存されています。今は録画されていません。"
            }
        }),
    }
}

pub fn clock(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

pub type OnRequest = Rc<dyn Fn(RecordingRequest, &mut Window, &mut App)>;

pub fn recording_control(control: Control, ask: OnRequest) -> AnyElement {
    match control {
        Control::Start => Button::new("record")
            .accessibility_label("録画を開始")
            .child(div().size(px(16.)).rounded_full().bg(recording_red()))
            .child("録画")
            .dropdown_menu_with_anchor(Anchor::BottomCenter, move |menu, _, _| {
                let choice = |label: &'static str, mode| {
                    let ask = ask.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        ask(RecordingRequest::Start(mode), window, cx);
                    })
                };
                menu.item(choice("音声のみ", RecordingMode::Audio))
                    .item(choice("映像あり", RecordingMode::Video))
            })
            .into_any_element(),
        Control::Wait(label) => Button::new("record-wait")
            .label(label)
            .loading(true)
            .disabled(true)
            .into_any_element(),
        Control::Stop {
            elapsed,
            can_add_video,
        } => h_flex()
            .gap_2()
            .child(
                Button::new("record-stop")
                    .danger()
                    .accessibility_label("録画を停止")
                    .child(div().size(px(12.)).rounded(px(2.)).bg(gpui_kit::white()))
                    .child(match elapsed {
                        Some(elapsed) => format!("録画を停止 {}", clock(elapsed)),
                        None => "録画を停止".into(),
                    })
                    .on_click({
                        let ask = ask.clone();
                        move |_, window, cx| ask(RecordingRequest::Stop, window, cx)
                    }),
            )
            .when(can_add_video, |this| {
                this.child(
                    Button::new("record-video")
                        .label("映像も録画する")
                        .on_click(move |_, window, cx| {
                            ask(RecordingRequest::Start(RecordingMode::Video), window, cx);
                        }),
                )
            })
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: UnixMillis = UnixMillis(1_000_000);
    const LATER: UnixMillis = UnixMillis(START.0 + 65_000);

    fn recording(mode: RecordingMode, video_started_at: Option<UnixMillis>) -> RecordingState {
        RecordingState::Recording {
            mode,
            started_at: START,
            video_started_at,
            video_lost: false,
        }
    }

    fn stop(can_add_video: bool) -> Option<Control> {
        Some(Control::Stop {
            elapsed: Some(Duration::from_secs(65)),
            can_add_video,
        })
    }

    fn every_state() -> [RecordingState; 7] {
        [
            RecordingState::Idle,
            RecordingState::Starting,
            recording(RecordingMode::Audio, None),
            recording(RecordingMode::Video, None),
            recording(RecordingMode::Video, Some(START)),
            RecordingState::Stopping,
            RecordingState::Failed {
                reason: FailureReason::Interrupted,
            },
        ]
    }

    #[test]
    fn only_hosts_and_co_hosts_get_a_control() {
        for state in every_state() {
            let shown = |role| control(role, Some(&state), None, LATER);
            assert_eq!(shown(Role::Guest), None);
            assert!(shown(Role::Host).is_some());
            assert!(shown(Role::CoHost).is_some());
        }
    }

    #[test]
    fn an_unreadable_state_is_not_taken_for_no_recording() {
        assert_eq!(control(Role::Host, None, None, LATER), None);
        assert!(matches!(notice(None, LATER), Some(Notice::Problem { .. })));
    }

    #[test]
    fn only_an_audio_recording_can_get_video() {
        let shown = |mode| control(Role::Host, Some(&recording(mode, None)), None, LATER);
        assert_eq!(shown(RecordingMode::Audio), stop(true));
        assert_eq!(shown(RecordingMode::Video), stop(false));
    }

    #[test]
    fn a_failed_recording_can_be_started_again() {
        let [.., failed] = every_state();
        assert_eq!(
            control(Role::Host, Some(&failed), None, LATER),
            Some(Control::Start)
        );
    }

    #[test]
    fn a_waiting_start_blocks_a_second_start_but_not_stopping() {
        let asked = Some(RecordingRequest::Start(RecordingMode::Video));
        let shown = |state: &RecordingState| control(Role::Host, Some(state), asked, LATER);
        assert!(matches!(
            shown(&RecordingState::Idle),
            Some(Control::Wait(_))
        ));
        assert!(matches!(
            shown(&RecordingState::Starting),
            Some(Control::Stop { elapsed: None, .. })
        ));
        assert_eq!(shown(&recording(RecordingMode::Audio, None)), stop(false));
    }

    #[test]
    fn a_waiting_stop_blocks_everything() {
        let state = recording(RecordingMode::Audio, None);
        let shown = control(
            Role::Host,
            Some(&state),
            Some(RecordingRequest::Stop),
            LATER,
        );
        assert!(matches!(shown, Some(Control::Wait(_))));
    }

    #[test]
    fn a_start_in_the_future_counts_as_now() {
        assert_eq!(since(LATER, START), Duration::ZERO);
    }

    /// The notice has to say so whenever somebody may be recorded, and only then.
    #[test]
    fn the_notice_follows_the_protocol() {
        for state in every_state() {
            let on = matches!(notice(Some(&state), LATER), Some(Notice::On { .. }));
            assert_eq!(on, state.is_active(), "{state:?}");
        }
    }

    #[test]
    fn hours_appear_only_when_needed() {
        assert_eq!(clock(Duration::from_secs(7)), "0:07");
        assert_eq!(clock(Duration::from_secs(3599)), "59:59");
        assert_eq!(clock(Duration::from_secs(3661)), "1:01:01");
    }
}
