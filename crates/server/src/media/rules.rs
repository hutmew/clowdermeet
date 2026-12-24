//! The rules of a running recording, free of input and output.

use std::time::{Duration, Instant};

use clowdermeet_protocol::{RecordingMode, RecordingState, UnixMillis};

use super::backends::VideoStatus;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoJob {
    pub id: String,
    pub file: String,
}

/// The video part of a recording. Audio is recorded as long as the recording exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Video {
    Off,
    Starting(VideoJob),
    Running(VideoJob, UnixMillis),
}

impl Video {
    pub fn job(&self) -> Option<&VideoJob> {
        match self {
            Self::Off => None,
            Self::Starting(job) | Self::Running(job, _) => Some(job),
        }
    }

    /// What everyone is told while this recording runs.
    pub fn recording_state(&self, started_at: UnixMillis, video_lost: bool) -> RecordingState {
        let (mode, video_started_at) = match self {
            Self::Off => (RecordingMode::Audio, None),
            Self::Starting(_) => (RecordingMode::Video, None),
            Self::Running(_, at) => (RecordingMode::Video, Some(*at)),
        };
        RecordingState::Recording {
            mode,
            started_at,
            video_started_at,
            video_lost,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum VideoStep {
    Wait,
    BeganRecording(UnixMillis),
    /// The job ended on its own and left a file.
    Finished,
    Lost(String),
}

pub fn video_step(video: &Video, status: VideoStatus) -> VideoStep {
    match (video, status) {
        (Video::Off, _) => VideoStep::Wait,
        (Video::Starting(_), VideoStatus::Active { started_at }) => {
            VideoStep::BeganRecording(started_at)
        }
        // Whether a forgotten one still records is seen in the room.
        (
            _,
            VideoStatus::Starting
            | VideoStatus::Active { .. }
            | VideoStatus::Ending
            | VideoStatus::Forgotten,
        ) => VideoStep::Wait,
        (_, VideoStatus::Complete) => VideoStep::Finished,
        (_, VideoStatus::Failed { reason }) => VideoStep::Lost(reason),
        (_, VideoStatus::Aborted) => VideoStep::Lost("aborted before it began".to_owned()),
    }
}

/// Notices that somebody has stayed away from the room. A short absence, such as a page reload,
/// does not count.
#[derive(Debug, Default)]
pub struct Absence(Option<Instant>);

impl Absence {
    /// True once they have been away for `grace` without interruption.
    pub fn observe(&mut self, present: bool, now: Instant, grace: Duration) -> bool {
        if present {
            self.0 = None;
            return false;
        }
        now.duration_since(*self.0.get_or_insert(now)) >= grace
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> VideoJob {
        VideoJob {
            id: "eg".into(),
            file: "video.mp4".into(),
        }
    }

    #[test]
    fn the_video_start_is_reported_once() {
        let at = UnixMillis(5);
        let active = VideoStatus::Active { started_at: at };
        assert_eq!(
            video_step(&Video::Starting(job()), active.clone()),
            VideoStep::BeganRecording(at)
        );
        assert_eq!(
            video_step(&Video::Running(job(), at), active),
            VideoStep::Wait
        );
    }

    #[test]
    fn video_mode_has_no_video_start_until_the_video_runs() {
        let started_at = UnixMillis(1);
        assert_eq!(
            Video::Starting(job()).recording_state(started_at, false),
            RecordingState::Recording {
                mode: RecordingMode::Video,
                started_at,
                video_started_at: None,
                video_lost: false,
            }
        );
    }

    #[test]
    fn only_an_absence_without_interruption_counts() {
        let grace = Duration::from_secs(10);
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut room = Absence::default();
        assert!(!room.observe(false, at(0), grace));
        assert!(!room.observe(true, at(5), grace));
        assert!(!room.observe(false, at(11), grace));
        assert!(!room.observe(false, at(20), grace));
        assert!(room.observe(false, at(21), grace));
    }
}
