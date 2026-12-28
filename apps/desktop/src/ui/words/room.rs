//! What is said during a call.

use clowdermeet_protocol::RecordingAccess;

use super::access_name;
use crate::call::Voice;

/// Our own name, for places without a mark of its own for ourselves.
pub fn ourselves(name: &str) -> String {
    format!("{name}（あなた）")
}

pub fn camera_of(name: &str) -> String {
    format!("{name}の映像")
}

pub fn screen_of(name: &str) -> String {
    format!("{name}の画面")
}

/// On a shared screen, where every name stands by itself.
pub fn screen_plate(name: &str) -> String {
    format!("{name} の画面")
}

/// On a picture. The button leads back from there by another name.
pub fn make_large(name: &str) -> String {
    format!("{name}を大きく表示")
}

/// The button that opens the list of people.
pub fn people_button(count: &str) -> String {
    format!("参加者 {count}")
}

/// Above the list. `others` are those who are no people.
pub fn people_title(count: &str, others: &str) -> String {
    format!("参加者　{count}人{others}")
}

/// For those who do not see the sign for it.
pub fn voice(voice: Voice) -> &'static str {
    match voice {
        Voice::Absent => "音声なし",
        Voice::Muted => "ミュート中",
        Voice::Quiet => "マイクON",
        Voice::Speaking => "発言中",
    }
}

/// The small button beside the microphone or the camera.
pub fn choose(device: &str) -> String {
    format!("{device}を選択")
}

/// For those who cannot change it.
pub fn who_may_see(access: RecordingAccess) -> String {
    format!("録画を見たり保存したりできる人: {}", access_name(access))
}

/// What the AI participant does, in the list of people.
pub fn joined_by_voice(state: &str) -> String {
    format!("音声で参加　{state}")
}

/// The button that takes the word from the AI participant.
pub fn stop_speaking(name: &str) -> String {
    format!("{name}の発言を止める")
}

/// Why something that somebody uses in the call does not work.
pub mod devices {
    use crate::call::{DeviceKind, MediaFailure};
    use crate::ui::words::entry::devices::{failed, name};

    fn not_allowed(kind: DeviceKind) -> String {
        let name = name(kind);
        format!("{name}が使えません。設定で{name}を許可してください。")
    }

    /// macOS is asking.
    pub const UNDECIDED: &str = "マイクの使用がまだ許可されていません。macOS の確認画面で許可するまで、あなたの声は届きません。";
    pub const NO_SOUND: &str =
        "マイクとスピーカーを使えません。声を届けることも、聞くこともできません。";

    /// Shown for as long as nobody hears somebody whose microphone is meant to be on.
    pub fn microphone(failure: MediaFailure) -> String {
        match failure {
            MediaFailure::Denied => not_allowed(DeviceKind::Microphone),
            MediaFailure::NotFound => "マイクが見つからないため、あなたの声は誰にも届いていません。機器を接続してから、もう一度お試しください。".into(),
            MediaFailure::InUse => "マイクを使えないため、あなたの声は誰にも届いていません。ほかのアプリが使用中かもしれません。自動でもう一度試します。".into(),
            MediaFailure::Other => "マイクの音声を送信できていないため、あなたの声は誰にも届いていません。自動でもう一度試します。".into(),
        }
    }

    pub fn camera(failure: MediaFailure) -> String {
        match failure {
            MediaFailure::Denied => not_allowed(DeviceKind::Camera),
            failure => failed(DeviceKind::Camera, failure),
        }
    }

    pub const SCREEN: &str = "画面共有";

    pub fn screen(failure: MediaFailure) -> String {
        match failure {
            MediaFailure::Denied => "画面共有は開始されませんでした。".into(),
            _ => format!("{SCREEN}を使えませんでした。"),
        }
    }
}

/// Requests to come in, as the host and the co-hosts see them in the call.
pub mod requests {
    /// Without a name, because that is whatever a stranger has typed.
    pub fn line(count: usize) -> String {
        format!("参加のリクエストが{count}件あります。")
    }

    pub const TYPED: &str = "ゲスト（名前は本人が入力）";
    /// The name of the account comes behind it.
    pub const LOGGED_IN: &str = "ログイン中のアカウント（名前は本人が設定）：";
    pub const ANSWER_FAILED: &str = "返事を送れませんでした。もう一度お試しください。";

    pub fn let_in(name: &str) -> String {
        format!("{name}さんの参加を許可")
    }

    pub fn refuse(name: &str) -> String {
        format!("{name}さんの参加を拒否")
    }
}

/// Taking somebody out of the call.
pub mod removal {
    use clowdermeet_protocol::GuestEntry;

    /// The button in the line of the person.
    pub fn remove(name: &str) -> String {
        format!("{name}さんを退出させる")
    }

    pub fn question(name: &str) -> String {
        format!("{name}さんを退出させますか？")
    }

    /// What it means for somebody who has the link.
    pub fn effect(entry: GuestEntry) -> &'static str {
        match entry {
            GuestEntry::Open => {
                "今はゲストの参加が「許可」のため、同じリンクからまたすぐに参加できます。"
            }
            GuestEntry::Ask => "もう一度参加するには、ホストか共同ホストの許可が必要です。",
            GuestEntry::Closed => "同じリンクからは、もう参加できません。",
        }
    }

    pub const ASK_FROM_NOW_ON: &str = "ゲストの参加を「リクエスト」に変える";
    pub const ASK_FROM_NOW_ON_HINT: &str = "次からは、ホストか共同ホストが許可した人だけが参加できます。今参加しているほかの人は、そのまま続けられます。";
    pub const ALSO_OFF_THE_LIST: &str =
        "招待する人からも外れます。ほかの端末で参加している場合は、その端末も退出します。";

    pub fn done(name: &str) -> String {
        format!("{name}さんを退出させました。")
    }

    pub fn done_and_asking(name: &str) -> String {
        format!("{name}さんを退出させ、ゲストの参加を「リクエスト」に変えました。")
    }
}
