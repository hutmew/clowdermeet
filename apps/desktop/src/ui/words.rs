//! The sentences that several screens share, or that the web client says too. A word that stands at one place only is
//! written there.

use clowdermeet_protocol::{GuestEntry, MAX_CO_HOSTS, MAX_INVITED, RecordingAccess, Role};

pub mod account;
pub mod entry;
pub mod records;
pub mod registering;
pub mod room;
pub mod services;
pub mod transcript;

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

const ACCESS_HINT: &str =
    "参加した人は、このミーティングのすべての録画を見たり保存したりできます。";
const ACCESS_HINT_TEXTS: &str = "発言録と要約があれば、それも読めます。";

/// What it means that everybody may see the recordings. `texts` is `Meeting.texts`: they can get transcripts, or there are
/// some from before.
pub fn access_hint(texts: bool) -> String {
    match texts {
        true => format!("{ACCESS_HINT}{ACCESS_HINT_TEXTS}"),
        false => ACCESS_HINT.to_owned(),
    }
}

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
    pub const INVITED_HINT: &str = "招待した人は、そのメールアドレスのアカウントでログインすると、許可なしで参加できます。共同ホストは、録画、参加のリクエスト、ゲストの退出も操作できます。";
    pub const INVITED_EMAIL: &str = "招待する人のメールアドレス";
    pub const ADD: &str = "追加";
    pub const NO_ACCOUNT_NEEDED: &str = "アカウントがまだない人も招待できます。招待のメールは送りません。招待リンクは自分で送ってください。";
    /// On a server that sends no mail.
    pub const ONLY_ACCOUNTS: &str = "登録した人だけを招待できます。招待のメールは送りません。招待リンクは自分で送ってください。";
    pub const KNOWN_PEOPLE: &str = "前に招待した人から選ぶ";
    pub const PEOPLE_LOADING: &str = "読み込んでいます…";
    pub const PEOPLE_FAILED: &str =
        "前に招待した人を読み込めませんでした。メールアドレスでは追加できます。";
    pub const OWN_ADDRESS: &str = "自分は招待しなくても、ホストとして参加できます。";
    pub const INVITED_ALREADY: &str = "このメールアドレスは、もう招待しています。";

    /// The answer of a server that sends no mail. `Failure::AddressUnknown` says it.
    pub fn unknown_person(email: &str) -> String {
        format!(
            "{email} のアカウントはまだありません。このサーバーでは、登録した人だけを招待できます。"
        )
    }

    /// Somebody whom the account has invited before.
    pub fn known_person(name: &str, email: &str) -> String {
        format!("{name}（{email}）")
    }

    /// Below the name of somebody whose old address is somebody else's now.
    pub const HAS_MOVED: &str = "今は別のメールアドレスを使っています";
    /// In the place of the name, if nobody knows that either.
    pub const MOVED_PERSON: &str = "メールアドレスを変更した人";

    /// For co-hosts, who see no addresses.
    pub fn not_yet_here(people: usize) -> String {
        format!("ほかに、まだ参加していない人が{people}人います。")
    }

    pub fn invited_full() -> String {
        format!("招待できるのは{MAX_INVITED}人までです。")
    }

    pub fn co_hosts_full() -> String {
        format!("共同ホストは{MAX_CO_HOSTS}人までです。")
    }

    // Beside somebody on the list of invited people.

    /// How the next two call somebody whose name is known. All others have only an address, or `MOVED_PERSON`.
    pub fn called(name: &str) -> String {
        format!("{name}さん")
    }

    pub fn co_host_mark(called: &str) -> String {
        format!("{called}：共同ホスト")
    }

    pub fn take_off_the_list(called: &str) -> String {
        format!("{called}を外す")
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
