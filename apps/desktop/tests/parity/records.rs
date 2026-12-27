//! The pairs for the recordings. `pairs.rs` says what they are.

use std::time::Duration;

use clowdermeet_desktop::ui::words::records::*;
use clowdermeet_protocol::{ParticipantId, RecordingFileKind};

use super::Line;

pub fn pairs() -> Vec<Line> {
    let voice = RecordingFileKind::ParticipantAudio {
        participant_id: ParticipantId("1".into()),
        display_name: "${kind.display_name}".into(),
    };
    let second = "${labels.slice(0, i + 1).filter((other) => other === label).length}";
    // 5 hours, 6 minutes and 7 seconds, as far as they are there.
    let length = |seconds| {
        let parts = [
            ("7秒", "${rest}"),
            ("6分", "${minutes}分"),
            ("5時間", "${hours}時間"),
        ];
        let whole = length(Duration::from_secs(seconds));
        parts
            .iter()
            .fold(whole, |length, (number, name)| length.replace(number, name))
    };
    vec![
        ("fileLabel.participant_audio", file(&voice)),
        (
            "fileLabel.mixed_audio",
            file(&RecordingFileKind::MixedAudio),
        ),
        (
            "fileLabel.composite_video",
            file(&RecordingFileKind::CompositeVideo),
        ),
        ("fileLabel.manifest", file(&RecordingFileKind::Manifest)),
        (
            "${label}その${labels.slice(0, i + 1).filter((other) => other === label).length}",
            numbered("${label}", 77).replace("77", second),
        ),
        ("${label}を再生", play("${label}")),
        ("${label}を保存", save("${label}")),
        (
            "${total % 60}秒",
            length(7).replace("${rest}", "${total % 60}秒"),
        ),
        ("${minutes}分${rest}", length(6 * 60 + 7)),
        (
            "${hours}時間${minutes % 60}分${rest}",
            length((5 * 60 + 6) * 60 + 7).replace("${minutes}", "${minutes % 60}"),
        ),
    ]
}
