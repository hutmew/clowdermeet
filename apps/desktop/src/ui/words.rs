//! The sentences that several screens share, or that the web client says too. A word that stands at one place only is
//! written there.

use clowdermeet_protocol::{GuestEntry, MAX_CO_HOSTS, MAX_INVITED, RecordingAccess, Role};

pub mod account;
pub mod entry;
pub mod records;
pub mod room;

pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Host => "ホスト",
        Role::CoHost => "共同ホスト",
        Role::Invited => "招待メンバー",
        Role::Guest => "ゲスト",
    }
}

/// For a moment, whenever the own role in a call becomes another one.
pub fn role_changed(role: Role) -> String {
    format!("あなたの役割が「{}」に変わりました。", role_name(role))
}

pub const LINK_COPIED: &str = "リンクをコピーしました";
/// A button beside what it copies.
pub fn copy(what: &str) -> String {
    format!("{what}をコピー")
}
/// Whatever was typed there cannot be a link to a meeting.
pub const NO_LINK: &str = "招待リンクが無効です。送信者に確認してください。";
pub const GO_HOME: &str = "ホームに戻る";
pub const COPY_LINK: &str = "招待リンクをコピー";
pub const SETTINGS: &str = "ミーティングの設定";
pub const RECORDINGS: &str = "録画一覧";
pub const DEVICES: &str = "機器の設定";
/// With the name of the product, for those who do not see that it is a button.
pub const TO_HOME: &str = "clowdermeet  ホーム";
pub const SOURCE: &str = "ソースコード";

/// A page that has nothing to show, or not for this account.
pub mod page {
    pub const LOADING: &str = "読み込んでいます";
    pub const FAILED: &str = "読み込めませんでした";
    pub const FORBIDDEN: &str = "このページは表示できません";
    pub const FORBIDDEN_TEXT: &str = "このアカウントでは開けないページです。";
}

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

/// The dashboard.
pub mod home {
    use super::{Role, role_name};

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

    /// The small line below the title of a meeting. The host does not have to be told who that is.
    pub fn about(role: Role, host: &str, when: &str) -> String {
        match role {
            Role::Host => format!("ホスト・{when}"),
            role => format!("ホスト：{host}・{}・{when}", role_name(role)),
        }
    }

    // The buttons of a meeting. For those who do not see which one they stand beside, they say its title.

    pub fn join(title: &str) -> String {
        format!("{title}に参加する")
    }

    pub fn recordings_of(title: &str) -> String {
        format!("{title}の録画一覧")
    }

    pub fn copy_link_of(title: &str) -> String {
        format!("{title}の招待リンクをコピー")
    }

    pub fn settings_of(title: &str) -> String {
        format!("{title}の設定")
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

    /// Beside somebody on the list of invited people.
    pub fn co_host_mark(name: &str) -> String {
        format!("{name}さん：共同ホスト")
    }

    pub fn take_off_the_list(name: &str) -> String {
        format!("{name}さんを外す")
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
