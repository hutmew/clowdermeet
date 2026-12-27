//! Coming in by a link, coming back, and the page after the call.

pub const LOG_IN: &str = "ホストと招待された人は、ログインしてください。";
pub const MUST_ASK: &str = "参加にはホストの許可が必要です。";
pub const ASK: &str = "参加をリクエスト";
pub const ASK_AGAIN: &str = "もう一度リクエスト";
pub const ASK_LATER: &str = "1分後にもう一度リクエストできます";
pub const ASKED: &str = "許可を待っています…";
/// Takes the request back.
pub const STOP_ASKING: &str = "やめる";
pub const WAITING: &str = "参加をリクエストしました。ホストか共同ホストが許可すると、そのまま通話に入ります。このままお待ちください。";
pub const LATE: &str = "まだ返事がありません。急ぐときは、招待してくれた人に連絡してください。";
pub const OFFLINE: &str =
    "サーバーに接続できません。自動でもう一度試します。リクエストは2分ほど残ります。";
pub const LET_IN: &str = "参加が許可されました。";
pub const REFUSED: &str = "参加は許可されませんでした。";
pub const ENDED: &str = "リクエストの期限が切れました。もう一度リクエストしてください。";
pub const FULL: &str =
    "参加のリクエストが多いため、今は受け付けられません。少し待ってから、もう一度お試しください。";
pub const CLOSED: &str = "招待された人だけが参加できます";
pub const CLOSED_TEXT: &str =
    "ホストが、ゲストの参加を受け付けていません。招待された人は、ログインしてください。";

pub fn not_invited(name: &str) -> String {
    format!("{name}さんは、このミーティングに招待されていません。ホストに確認してください。")
}

/// What the link leads to, as long as the server has not said it.
pub const CHECKING: &str = "招待を確認しています";
pub const CHECKING_TEXT: &str = "会議の情報と参加する役割を確認しています。";
pub const LINK_UNUSABLE_TITLE: &str = "この招待リンクは使えません";
pub const LINK_UNUSABLE: &str =
    "リンクが新しくなったか、途中で切れている可能性があります。送ってくれた人に確認してください。";
/// Nobody could tell whether the link works.
pub const NOT_CHECKED: &str = "招待を確認できませんでした";
pub const CHECK_AGAIN: &str = "招待を再確認";

pub const GET_READY: &str = "参加の準備";
pub const NOT_RECORDED: &str = "現在、録画はしていません。";
pub const RECORDED_JOIN: &str = "録画中の会議に参加";
pub const CONNECTING: &str = "接続しています…";

pub const BY_LINK: &str = "リンクで参加";
pub const JOIN_TITLE: &str = "ミーティングに参加";
pub const JOIN_TEXT: &str = "招待リンクを貼り付けて、参加する会議と自分の役割を確認してください。";
pub const PASTE: &str = "招待リンクを貼り付けてください。";
pub const JOIN: &str = "参加する";
pub const JOIN_AGAIN: &str = "もう一度参加する";
/// In another window.
pub const OTHER_CALL: &str =
    "ほかの通話に参加しています。参加するには、先にその通話から退出してください。";
pub const AWAY_TOO_LONG: &str = "長い間接続できませんでした。もう一度参加してください。";

/// The own camera and microphone before joining.
pub mod preview {
    pub const PREVIEW: &str = "カメラのプレビュー";
    pub const ONLY_FOR_YOU: &str = "このプレビューは自分にだけ表示されます。";
    /// Stands for the first letter of a name that nobody has typed yet.
    pub const YOU: &str = "私";

    pub fn microphone(is_on: bool) -> &'static str {
        match is_on {
            true => "マイクをオフ",
            false => "マイクをオン",
        }
    }

    pub fn camera(is_on: bool) -> &'static str {
        match is_on {
            true => "カメラをオフ",
            false => "カメラをオン",
        }
    }
}

/// Choosing them, and why one does not work.
pub mod devices {
    use crate::call::{DeviceKind, MediaFailure};

    pub const NONE: &str = "使える機器がありません";
    /// For a moment, after somebody has tried to switch one on.
    pub const REFUSED: &str = "機器へのアクセスが許可されていません";
    const LISTEN_ONLY: &str = "聞くだけで参加できます。";

    pub fn name(kind: DeviceKind) -> &'static str {
        match kind {
            DeviceKind::Microphone => "マイク",
            DeviceKind::Camera => "カメラ",
            DeviceKind::Speaker => "スピーカー",
        }
    }

    pub fn failed(kind: DeviceKind, failure: MediaFailure) -> String {
        let name = name(kind);
        match failure {
            MediaFailure::Denied => format!(
                "{name}の使用が許可されていません。システム設定の「プライバシーとセキュリティ」で許可してから、もう一度オンにしてください。"
            ),
            MediaFailure::NotFound => {
                format!("{name}が見つかりません。機器の接続を確認してください。")
            }
            MediaFailure::InUse => {
                format!("{name}を使えません。ほかのアプリが使用中かもしれません。")
            }
            MediaFailure::Other => format!("{name}を使えませんでした。"),
        }
    }

    /// What is wrong with the microphone and the camera of somebody who is about to join, and that joining works
    /// without them. If macOS allows neither, one sentence says so for both.
    pub fn before_joining(
        microphone: Option<MediaFailure>,
        camera: Option<MediaFailure>,
    ) -> [Option<String>; 2] {
        const DENIED: Option<MediaFailure> = Some(MediaFailure::Denied);
        if (microphone, camera) == (DENIED, DENIED) {
            let both = format!("マイクとカメラが許可されていません。{LISTEN_ONLY}");
            return [Some(both), None];
        }
        let microphone = microphone.map(|failure| match failure {
            MediaFailure::Denied => format!("マイクが許可されていません。{LISTEN_ONLY}"),
            failure => failed(DeviceKind::Microphone, failure) + LISTEN_ONLY,
        });
        [
            microphone,
            camera.map(|failure| failed(DeviceKind::Camera, failure)),
        ]
    }
}

/// Why the call is over for this person.
pub mod ended {
    pub const LEFT: &str = "会議から退出しました";
    pub const JOINED_ELSEWHERE: &str = "別の端末で参加しています";
    pub const REMOVED: &str = "会議から退出させられました";
    pub const ROOM_CLOSED: &str = "会議が終了しました";
    pub const CONNECTION_LOST: &str = "接続が切れました";
    pub const OPEN_RECORDINGS: &str = "録画一覧を開く";

    pub const REMOVED_HINT: &str = "ホストか共同ホストの操作によるか、参加してから24時間が過ぎたためです。もう一度参加したいときは、招待してくれた人に確認してください。";
    pub const LOST_HINT: &str = "再接続できませんでした。通信環境を確認してください。";
}

/// Somebody whose connection was lost, on the way back.
pub mod returning {
    pub const TITLE: &str = "ミーティングに戻っています";
    pub const CONNECTING: &str = "接続しています…";
    pub const GIVE_UP: &str = "戻るのをやめる";

    /// `problem` can go on with an advice. That is left out, because the page does by itself what there is to do.
    pub fn trying_again(problem: &str) -> String {
        let what = problem.split('。').next().unwrap_or_default();
        format!("{what}。自動でもう一度試します。")
    }
}
