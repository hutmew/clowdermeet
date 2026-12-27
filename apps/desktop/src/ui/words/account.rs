//! Logging in, the own settings, and the administration of the accounts.

pub fn logged_in_as(name: &str) -> String {
    format!("{name}さんでログイン中")
}

/// The button that opens the account menu.
pub fn button(name: &str) -> String {
    format!("アカウント：{name}")
}

pub const DURING_CALL: &str = "通話はつながったままです。";

/// Somebody has logged in during a call and stays a guest.
pub fn not_invited(name: &str) -> String {
    format!(
        "{name}さんは、このミーティングに招待されていません。ホストに招待してもらってください。"
    )
}

pub const LOG_IN: &str = "ログイン";
pub const OTHER_ACCOUNT: &str = "別のアカウントでログイン";
pub const LOG_OUT: &str = "ログアウト";
pub const SETTINGS: &str = "設定";
pub const ACCOUNTS: &str = "アカウント管理";

pub const EMAIL: &str = "メールアドレス";
pub const NAME: &str = "名前";
pub const NAME_IS_SEEN: &str = "ほかの人にも表示されます。";
pub const CHECKING: &str = "確認しています…";
pub const NOT_NEEDED: &str =
    "ミーティングに参加するだけなら、ログインは要りません。受け取った招待リンクを開いてください。";
pub const HELP: &str = "パスワードを忘れた人と、アカウントがない人は、管理者に連絡してください。";

// The web client has no place for the next two.
pub const IN_THE_BROWSER: &str = "ブラウザでログイン";
pub const GO_ON: &str = "ブラウザでログインを続けてください。";

/// What somebody changes about their own account.
pub mod own {
    pub const NAME_SAVED: &str = "名前を変更しました。";
    pub const NAME_TAKEN: &str = "この名前はほかの人が使っています。別の名前にしてください。";
    pub const CHANGING_EMAIL: &str = "メールアドレスの変更は、管理者に頼んでください。";

    pub const CHANGE_PASSWORD: &str = "パスワードを変更";
    pub const PASSWORD_HINT: &str =
        "15文字以上。関係のない言葉をいくつか並べると、覚えやすく、推測されにくくなります。";
    pub const ENDS_OTHERS: &str = "設定すると、ほかの端末でのログインは終了します。";
    pub const TOO_SHORT: &str = "パスワードは15文字以上にしてください。";
    pub const WRONG_CURRENT: &str = "現在のパスワードが違います。";
    pub const PASSWORD_CHANGED: &str =
        "パスワードを変更しました。ほかの端末はすべてログアウトしました。";

    pub const LOGINS: &str = "ログイン中の端末";

    pub fn login_dates(used: &str, created: &str) -> String {
        format!("最終利用 {used}・ログイン {created}")
    }

    pub const END: &str = "ログアウトさせる";

    /// For those who do not see which row it stands in.
    pub fn end_login(label: &str) -> String {
        format!("{label}をログアウトさせる")
    }

    pub const LOGIN_ENDED: &str = "ログアウトさせました。";
    pub const END_OTHERS: &str = "ほかの端末をすべてログアウト";
    pub const END_OTHERS_TEXT: &str = "この端末のほかは、すべてログアウトします。通話中の端末は、ゲストになります。よろしいですか？";
}

/// What an administrator does about all accounts.
pub mod managed {
    pub const CREATE: &str = "アカウントを作成";
    pub const TAKEN: &str = "同じメールアドレスか名前のアカウントがあります。";

    pub fn password_link_of(name: &str) -> String {
        format!("{name}さんのパスワード設定用リンク")
    }

    pub const PASSWORD_LINK_ONCE: &str = "このリンクを本人だけに送ってください。使えるのは一度だけで、期限は3日です。この画面を離れると、もう一度表示することはできません。";

    pub const LIST: &str = "アカウント";

    pub fn actions_for(name: &str) -> String {
        format!("{name}さんの操作")
    }

    pub const CHANGE: &str = "変更";
    pub const CHANGE_ACCOUNT: &str = "アカウントを変更";
    pub const NEW_LINK: &str = "パスワード設定用リンクを発行";

    /// For an account that has a password.
    pub fn new_link_text(name: &str) -> String {
        format!(
            "{name}さんの今のパスワードはすぐに使えなくなり、すべての端末がログアウトします。参加中のミーティングではゲストになります。リンクを発行しますか？"
        )
    }

    pub const STOP_ACCOUNT: &str = "アカウントを停止";
    pub const STOP: &str = "停止する";

    pub fn stop_text(name: &str) -> String {
        format!(
            "{name}さんはログインできなくなり、参加中のミーティングではゲストになります。ミーティングと録画は残ります。停止しますか？"
        )
    }

    pub const RESUME: &str = "再開する";
}
