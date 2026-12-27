//! What is said about the recording and who can do what with it, decided by plain functions. The
//! server decides again whether a request is allowed.

use std::time::Duration;

use clowdermeet_protocol::{FailureReason, RecordingMode, RecordingState, Role, UnixMillis};

use crate::backend::RecordingRequest;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Start,
    /// Nothing can be asked for until the server is done.
    Wait,
    Stop {
        can_add_video: bool,
    },
}

/// `asked` is a request whose effect has not arrived in `state` yet. None for people who may not
/// record, and while nobody knows what there is to control.
pub fn control(
    role: Role,
    state: Option<&RecordingState>,
    asked: Option<RecordingRequest>,
) -> Option<Control> {
    let state = state?;
    if !role.can_control_recording() {
        return None;
    }
    let starting = matches!(asked, Some(RecordingRequest::Start(_)));
    Some(match state {
        RecordingState::Stopping => Control::Wait,
        _ if asked == Some(RecordingRequest::Stop) => Control::Wait,
        RecordingState::Idle | RecordingState::Failed { .. } if starting => Control::Wait,
        RecordingState::Idle | RecordingState::Failed { .. } => Control::Start,
        // A start that takes long must not keep anybody from stopping.
        RecordingState::Starting => Control::Stop {
            can_add_video: false,
        },
        RecordingState::Recording { mode, .. } => Control::Stop {
            can_add_video: *mode == RecordingMode::Audio && !starting,
        },
    })
}

/// How far the recording is, as the top bar shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Starting,
    Audio,
    /// The sound is recorded and the picture is not yet.
    Preparing,
    Video,
    Stopping,
    Failed,
    /// Which must not look like `Idle`.
    Unknown,
}

impl Phase {
    /// What we have asked for ourselves counts as under way.
    pub fn of(state: Option<&RecordingState>, asked: Option<RecordingRequest>) -> Self {
        let Some(state) = state else {
            return Self::Unknown;
        };
        match state {
            RecordingState::Stopping => Self::Stopping,
            _ if asked == Some(RecordingRequest::Stop) => Self::Stopping,
            RecordingState::Idle | RecordingState::Failed { .. } if asked.is_some() => {
                Self::Starting
            }
            RecordingState::Idle => Self::Idle,
            RecordingState::Failed { .. } => Self::Failed,
            RecordingState::Starting => Self::Starting,
            RecordingState::Recording {
                mode: RecordingMode::Audio,
                ..
            } => Self::Audio,
            RecordingState::Recording {
                video_started_at: None,
                ..
            } => Self::Preparing,
            RecordingState::Recording { .. } => Self::Video,
        }
    }

    /// Whether people may be recorded right now.
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Idle | Self::Failed | Self::Unknown)
    }

    pub fn shown(self) -> &'static str {
        match self {
            Self::Idle => "録画",
            Self::Starting => "録画開始中",
            Self::Audio => "録音中",
            Self::Preparing => "録音中・映像準備中",
            Self::Video => "録画中",
            Self::Stopping => "録画停止中",
            Self::Failed => "録画失敗",
            Self::Unknown => "録画状態不明",
        }
    }

    /// For those who do not see where it stands.
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "録画を開始",
            Self::Audio => "音声のみを録音中",
            Self::Video => "映像と音声を録画中",
            _ => self.shown(),
        }
    }

    /// Above the menu, which says what can be done about it.
    pub fn menu(self) -> &'static str {
        match self {
            Self::Audio => "音声のみ",
            Self::Video => "映像と音声",
            Self::Failed => Self::Idle.name(),
            _ => self.name(),
        }
    }
}

/// How long the recording has been running. None while it does not.
pub fn elapsed(state: Option<&RecordingState>, now: UnixMillis) -> Option<Duration> {
    match state? {
        RecordingState::Recording { started_at, .. } => Some(since(*started_at, now)),
        _ => None,
    }
}

/// The two clocks may disagree a little, so the start can lie in the future.
fn since(start: UnixMillis, now: UnixMillis) -> Duration {
    Duration::from_millis(now.0.saturating_sub(start.0))
}

/// What went wrong with it, for one person in the room. If they may see the list of recordings, it also says what they
/// find there.
pub fn problem_for(state: Option<&RecordingState>, may_see: bool) -> Option<String> {
    let text = problem(state)?;
    let in_list = match state {
        Some(RecordingState::Failed { reason }) if may_see => match reason {
            FailureReason::CouldNotStart => "",
            FailureReason::AudioIncomplete => "保存できた分は録画一覧から確認できます。",
            FailureReason::Interrupted => "そこまでの音声は録画一覧から確認できます。",
            FailureReason::VideoLost => "録画一覧から確認できます。",
        },
        _ => "",
    };
    Some(format!("{text}{in_list}"))
}

/// The part that is the same for everybody in the room.
pub fn problem(state: Option<&RecordingState>) -> Option<&'static str> {
    let Some(state) = state else {
        return Some("録画の状態を確認できません。");
    };
    match state {
        RecordingState::Recording {
            video_lost: true, ..
        } => Some("失われた映像があります。音声の録音は続いています。"),
        RecordingState::Failed { reason } => Some(match reason {
            FailureReason::CouldNotStart => "録画を開始できませんでした。何も記録されていません。",
            FailureReason::AudioIncomplete => {
                "音声の一部が保存できませんでした。今は録画されていません。"
            }
            FailureReason::Interrupted => "録画が途中で終了しました。今は録画されていません。",
            FailureReason::VideoLost => {
                "映像の一部または全部が保存できませんでした。音声はすべて保存されています。今は録画されていません。"
            }
        }),
        _ => None,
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
        Some(Control::Stop { can_add_video })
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
            let shown = |role| control(role, Some(&state), None);
            assert_eq!(shown(Role::Guest), None);
            assert!(shown(Role::Host).is_some());
            assert!(shown(Role::CoHost).is_some());
        }
    }

    #[test]
    fn an_unreadable_state_is_not_taken_for_no_recording() {
        assert_eq!(control(Role::Host, None, None), None);
        assert_ne!(Phase::of(None, None), Phase::Idle);
        assert!(problem(None).is_some());
    }

    #[test]
    fn only_an_audio_recording_can_get_video() {
        let shown = |mode| control(Role::Host, Some(&recording(mode, None)), None);
        assert_eq!(shown(RecordingMode::Audio), stop(true));
        assert_eq!(shown(RecordingMode::Video), stop(false));
    }

    #[test]
    fn a_failed_recording_can_be_started_again() {
        let [.., failed] = every_state();
        assert_eq!(
            control(Role::Host, Some(&failed), None),
            Some(Control::Start)
        );
    }

    #[test]
    fn a_waiting_start_blocks_a_second_start_but_not_stopping() {
        let asked = Some(RecordingRequest::Start(RecordingMode::Video));
        let shown = |state: &RecordingState| control(Role::Host, Some(state), asked);
        assert_eq!(shown(&RecordingState::Idle), Some(Control::Wait));
        assert_eq!(shown(&RecordingState::Starting), stop(false));
        assert_eq!(shown(&recording(RecordingMode::Audio, None)), stop(false));
    }

    #[test]
    fn a_waiting_stop_blocks_everything() {
        let state = recording(RecordingMode::Audio, None);
        let asked = Some(RecordingRequest::Stop);
        let shown = control(Role::Host, Some(&state), asked);
        assert_eq!(shown, Some(Control::Wait));
        assert_eq!(Phase::of(Some(&state), asked), Phase::Stopping);
    }

    #[test]
    fn each_state_has_a_phase_of_its_own() {
        use Phase::*;
        let shown = every_state().map(|state| Phase::of(Some(&state), None));
        assert_eq!(
            shown,
            [Idle, Starting, Audio, Preparing, Video, Stopping, Failed]
        );
        assert_eq!(Phase::of(None, None), Unknown);
        let asked = Some(RecordingRequest::Start(RecordingMode::Audio));
        assert_eq!(Phase::of(Some(&RecordingState::Idle), asked), Starting);
    }

    #[test]
    fn time_passes_only_while_something_is_recorded() {
        let running = Some(Duration::from_secs(65));
        let shown = every_state().map(|state| elapsed(Some(&state), LATER));
        assert_eq!(shown, [None, None, running, running, running, None, None]);
    }

    #[test]
    fn a_start_in_the_future_counts_as_now() {
        assert_eq!(since(LATER, START), Duration::ZERO);
    }

    /// The top bar has to say so whenever somebody may be recorded, and only then.
    #[test]
    fn the_phase_follows_the_protocol() {
        for state in every_state() {
            let phase = Phase::of(Some(&state), None);
            assert_eq!(phase.is_active(), state.is_active(), "{state:?}");
        }
    }

    #[test]
    fn whoever_may_see_the_list_hears_what_is_in_it() {
        let failed = |reason| RecordingState::Failed { reason };
        let said = |state: &RecordingState, may_see| problem_for(Some(state), may_see).unwrap();
        for reason in [
            FailureReason::AudioIncomplete,
            FailureReason::Interrupted,
            FailureReason::VideoLost,
        ] {
            let state = failed(reason);
            let everybody = problem(Some(&state)).unwrap();
            assert_eq!(said(&state, false), everybody);
            let more = said(&state, true);
            let more = more.strip_prefix(everybody).unwrap();
            assert!(more.contains("録画一覧"), "{state:?}: {more}");
        }
        // Nothing was recorded, so there is nothing to find.
        let state = failed(FailureReason::CouldNotStart);
        assert_eq!(said(&state, true), said(&state, false));
        assert_eq!(problem_for(Some(&RecordingState::Idle), true), None);
        assert!(problem_for(None, true).is_some());
    }

    #[test]
    fn hours_appear_only_when_needed() {
        assert_eq!(clock(Duration::from_secs(7)), "0:07");
        assert_eq!(clock(Duration::from_secs(3599)), "59:59");
        assert_eq!(clock(Duration::from_secs(3661)), "1:01:01");
    }
}
