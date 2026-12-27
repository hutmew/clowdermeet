//! The list of recordings, playing and saving them.

use std::time::Duration;

use clowdermeet_protocol::{RecordedVideo, RecordingFileKind};

pub const BACK_TO_END: &str = "退出画面に戻る";

pub const LOADING: &str = "録画を読み込んでいます…";
pub const FAILED: &str = "録画一覧を取得できませんでした。";
pub const NONE: &str = "完了した録画はまだありません。";
pub const INTERRUPTED: &str =
    "この録画は途中で中断されました。中断するまでの分が保存されています。";

/// What became of the video, in short.
pub fn video(video: RecordedVideo) -> &'static str {
    match video {
        RecordedVideo::None => "音声のみ",
        RecordedVideo::Finishing => "映像を処理中",
        RecordedVideo::Complete | RecordedVideo::WithoutSound => "映像あり",
        RecordedVideo::Lost => "映像に欠けあり",
    }
}

/// What there is to know about it.
pub fn video_note(video: RecordedVideo) -> Option<&'static str> {
    match video {
        RecordedVideo::WithoutSound => {
            Some("映像ファイルに音声は入っていません。音声は別のファイルにあります。")
        }
        RecordedVideo::Lost => Some("映像の一部または全部がありません。"),
        RecordedVideo::None | RecordedVideo::Finishing | RecordedVideo::Complete => None,
    }
}

/// How long something was, for a length that stands still.
pub fn length(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let rest = format!("{seconds}秒");
    match (hours, minutes) {
        (0, 0) => rest,
        (0, _) => format!("{minutes}分{rest}"),
        _ => format!("{hours}時間{minutes}分{rest}"),
    }
}

pub fn file(kind: &RecordingFileKind) -> String {
    match kind {
        RecordingFileKind::ParticipantAudio { display_name, .. } => {
            format!("{display_name}の音声")
        }
        RecordingFileKind::MixedAudio => "全員の音声（ミックス）".into(),
        RecordingFileKind::CompositeVideo => "映像（全員）".into(),
        RecordingFileKind::Manifest => "録画情報（manifest）".into(),
    }
}

/// One of several files that would have the same name.
pub fn numbered(file: &str, number: usize) -> String {
    format!("{file}その{number}")
}

pub fn play(file: &str) -> String {
    format!("{file}を再生")
}

pub fn save(file: &str) -> String {
    format!("{file}を保存")
}

pub fn stop_saving(file: &str) -> String {
    format!("{file}の保存をやめる")
}

pub fn saving(percent: u8) -> String {
    format!("保存しています… {percent}%")
}

pub const SAVED: &str = "保存しました";
pub const NOT_SAVED: &str = "ファイルを保存できませんでした。もう一度お試しください。";
pub const NOT_PLAYED: &str = "ファイルを開けませんでした。もう一度再生してください。";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_has_only_the_units_that_it_needs() {
        let length = |seconds| length(Duration::from_secs(seconds));
        assert_eq!(length(0), "0秒");
        assert_eq!(length(59), "59秒");
        assert_eq!(length(852), "14分12秒");
        assert_eq!(length(3600), "1時間0分0秒");
    }
}
