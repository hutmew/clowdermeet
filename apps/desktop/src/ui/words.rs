//! The sentences that several screens share, or that the web client says too. A word that stands at one place only is
//! written there.

use clowdermeet_protocol::{GuestEntry, MAX_CO_HOSTS, MAX_INVITED, RecordingAccess, Role};

use super::role_name;

/// For a moment, whenever the own role in a call becomes another one.
pub fn role_changed(role: Role) -> String {
    format!("あなたの役割が「{}」に変わりました。", role_name(role))
}

pub const LINK_COPIED: &str = "リンクをコピーしました";
/// Whatever was typed there cannot be a link to a meeting.
pub const NO_LINK: &str = "招待リンクが無効です。送信者に確認してください。";
pub const GO_HOME: &str = "ホームに戻る";
pub const COPY_LINK: &str = "招待リンクをコピー";
pub const SETTINGS: &str = "ミーティングの設定";
/// Somebody has been taken off the list of the meeting.
pub const NOT_YOURS: &str = "このページは表示できません";

pub fn guest_entry_name(entry: GuestEntry) -> &'static str {
    match entry {
        GuestEntry::Open => "許可",
        GuestEntry::Ask => "リクエスト",
        GuestEntry::Closed => "拒否",
    }
}

/// What the chosen one means.
pub fn guest_entry_hint(entry: GuestEntry) -> &'static str {
    match entry {
        GuestEntry::Open => "許可：リンクを知っている人は、だれでもすぐに参加できます。",
        GuestEntry::Ask => "リクエスト：ホストか共同ホストが許可した人だけが参加できます。",
        GuestEntry::Closed => "拒否：招待した人だけが参加できます。",
    }
}

pub fn access_name(access: RecordingAccess) -> &'static str {
    match access {
        RecordingAccess::Hosts => "ホストと共同ホストのみ",
        RecordingAccess::Everyone => "参加者全員",
    }
}

pub const ACCESS_HINT: &str =
    "参加した人は、このミーティングのすべての録画を見たり保存したりできます。";

pub mod login {
    pub fn logged_in_as(name: &str) -> String {
        format!("{name}さんでログイン中")
    }

    pub const DURING_CALL: &str = "通話はつながったままです。";

    /// Somebody has logged in during a call and stays a guest.
    pub fn not_invited(name: &str) -> String {
        format!(
            "{name}さんは、このミーティングに招待されていません。ホストに招待してもらってください。"
        )
    }

    // The web client has no place for the rest.
    pub const LOG_IN: &str = "ログイン";
    pub const OTHER_ACCOUNT: &str = "別のアカウントでログイン";
    pub const LOG_OUT: &str = "ログアウト";
    pub const WHAT_FOR: &str =
        "ログインすると、ミーティングを作成したり、一覧から参加したりできます。";
    pub const GO_ON: &str = "ブラウザでログインを続けてください。";
}

/// The dashboard.
pub mod home {
    pub const LOADING: &str = "ミーティングを読み込んでいます…";
    pub const FAILED: &str = "ミーティングを取得できませんでした。";
    pub const STALE: &str =
        "サーバーに接続できません。表示は最新ではない可能性があります。自動でもう一度試します。";
    pub const NONE: &str = "まだミーティングはありません。「新しいミーティング」から始めるか、招待リンクで参加してください。";
    pub const JOIN_TO_ANSWER: &str = "参加のリクエストには、参加すると答えられます。";

    pub fn in_call(people: u32) -> String {
        format!("通話中 {people}人")
    }

    pub fn requests(count: u32) -> String {
        format!("リクエスト {count}件")
    }
}

/// Creating a meeting, and its settings afterwards.
pub mod meeting {
    use super::{MAX_CO_HOSTS, MAX_INVITED};

    pub const ABOUT_CREATING: &str =
        "作成すると、すぐに参加できます。招待リンクは全員に同じものを送れます。";

    pub fn first_title(name: &str) -> String {
        format!("{name}さんのミーティング")
    }

    pub const CREATE_FAILED: &str = "ミーティングを作成できませんでした。もう一度お試しください。";
    pub const CREATED: &str = "ミーティングを作成しました。招待リンクを送って、参加してください。";
    pub const INVITED_HINT: &str = "招待した人は、ログインしていれば許可なしで参加できます。共同ホストは、録画、参加のリクエスト、ゲストの退出も操作できます。";
    pub const NOBODY_TO_INVITE: &str =
        "ほかのアカウントはまだありません。管理者がアカウントを作ると、ここで選べます。";
    pub const PEOPLE_LOADING: &str = "読み込んでいます…";
    pub const PEOPLE_FAILED: &str = "招待できる人を取得できませんでした。";

    pub fn invited_full() -> String {
        format!("招待できるのは{MAX_INVITED}人までです。")
    }

    pub fn co_hosts_full() -> String {
        format!("共同ホストは{MAX_CO_HOSTS}人までです。")
    }

    pub const SAME_LINK: &str =
        "全員に同じリンクを送ってください。ホストと招待した人は、ログインで見分けます。";

    pub fn link_replaced(when: &str, name: &str) -> String {
        format!("{when}に{name}さんが招待リンクを作り直しました。前のリンクは使えません。")
    }

    pub const NEW_LINK: &str = "招待リンクを作り直しますか？";
    pub const NEW_LINK_TEXT: &str = "今のリンクは使えなくなります。今参加している人はそのまま続けられます。すでに抜けたゲスト、接続が切れているゲスト、許可を待っている人は、新しいリンクがないと参加できません。招待した人は、一覧からいつでも参加できます。";
    pub const HOST_ONLY: &str = "変更できるのはホストだけです。";
    pub const CHANGE_FAILED: &str = "変更できませんでした。もう一度お試しください。";
}

/// The lobby: who may come in, and asking for it.
pub mod entry {
    pub const LOG_IN: &str = "ホストと招待された人は、ログインしてください。";
    pub const MUST_ASK: &str = "参加にはホストの許可が必要です。";
    pub const WAITING: &str = "参加をリクエストしました。ホストか共同ホストが許可すると、そのまま通話に入ります。このままお待ちください。";
    pub const LATE: &str = "まだ返事がありません。急ぐときは、招待してくれた人に連絡してください。";
    pub const OFFLINE: &str =
        "サーバーに接続できません。自動でもう一度試します。リクエストは2分ほど残ります。";
    pub const LET_IN: &str = "参加が許可されました。";
    pub const REFUSED: &str = "参加は許可されませんでした。";
    pub const ENDED: &str = "リクエストの期限が切れました。もう一度リクエストしてください。";
    pub const FULL: &str = "参加のリクエストが多いため、今は受け付けられません。少し待ってから、もう一度お試しください。";
    pub const CLOSED: &str = "招待された人だけが参加できます";
    pub const CLOSED_TEXT: &str =
        "ホストが、ゲストの参加を受け付けていません。招待された人は、ログインしてください。";

    pub fn not_invited(name: &str) -> String {
        format!("{name}さんは、このミーティングに招待されていません。ホストに確認してください。")
    }

    pub const LINK_UNUSABLE: &str = "リンクが新しくなったか、途中で切れている可能性があります。送ってくれた人に確認してください。";
}

/// Requests to come in, as the host and the co-hosts see them in the call.
pub mod requests {
    /// Without a name, because that is whatever a stranger has typed.
    pub fn line(count: usize) -> String {
        format!("参加のリクエストが{count}件あります。")
    }

    pub const TYPED: &str = "ゲスト（名前は本人が入力）";
    /// The name of the account comes behind it.
    pub const LOGGED_IN: &str = "ログイン中のアカウント：";
    pub const ANSWER_FAILED: &str = "返事を送れませんでした。もう一度お試しください。";
}

/// Taking somebody out of the call.
pub mod removal {
    use clowdermeet_protocol::GuestEntry;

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
