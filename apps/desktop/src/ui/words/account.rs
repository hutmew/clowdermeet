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
pub const SERVER: &str = "サーバーの設定";

pub const EMAIL: &str = "メールアドレス";
pub const NAME: &str = "名前";
pub const NAME_IS_SEEN: &str = "ほかの人にも表示されます。";
pub const CHECKING: &str = "確認しています…";
pub const NOT_NEEDED: &str =
    "ミーティングに参加するだけなら、ログインは要りません。受け取った招待リンクを開いてください。";

// The web client has no place for the next two.
pub const IN_THE_BROWSER: &str = "ブラウザでログイン";
pub const GO_ON: &str = "ブラウザでログインを続けてください。";

/// What somebody changes about their own account.
pub mod own {
    pub const NAME_SAVED: &str = "名前を変更しました。";

    /// Beside the address, until a mail has reached the person there.
    pub const UNPROVEN: &str = "未確認";
    pub const UNPROVEN_TEXT: &str =
        "まだ確認されていません。確認するまで、パスワードを忘れたときにメールで再設定できません。";
    pub const PROVE: &str = "確認する";
    pub const CHANGE: &str = "変更";
    pub const CHANGE_EMAIL: &str = "メールアドレスを変更";
    pub const NEW_EMAIL: &str = "新しいメールアドレス";
    pub const CHANGE_IT: &str = "変更する";
    pub const EMAIL_WITHOUT_MAIL: &str = "このサーバーはメールを送れないため、確認はありません。間違えると、このアカウントにログインできなくなることがあります。";

    pub fn sent_to_new_email(address: &str) -> String {
        format!(
            "{address} にメールを送りました。メールにある8桁の確認コードを入力してください。変更するまでは、今のメールアドレスのままです。"
        )
    }

    pub const EMAIL_CHANGED: &str = "メールアドレスを変更しました。";
    pub const EMAIL_REFUSED: &str =
        "このメールアドレスは使えません。別のメールアドレスにしてください。";
    pub const PROVE_EMAIL: &str = "メールアドレスを確認";
    pub const EMAIL_PROVEN: &str = "メールアドレスを確認しました。";

    pub const CURRENT_PASSWORD: &str = "現在のパスワード";
    pub const NEW_PASSWORD: &str = "新しいパスワード";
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
    pub const LIST: &str = "アカウント";
    /// Beside somebody whom no mail has reached yet.
    pub const UNPROVEN: &str = "メール未確認";
    pub const OWN_ELSEWHERE: &str = "自分の名前やメールアドレスは「設定」で変えられます。";

    // Names can be the same, addresses cannot. So all of these say both.

    pub fn actions_for(name: &str, email: &str) -> String {
        format!("{name}さん（{email}）の操作")
    }

    pub const MAKE_ADMINISTRATOR: &str = "管理者にする";

    pub fn make_administrator_text(name: &str, email: &str) -> String {
        format!(
            "{name}さん（{email}）は、登録できる人を決めたり、ほかの人のアカウントを停止したりできるようになります。管理者にしますか？"
        )
    }

    pub const TAKE_ROLE_AWAY: &str = "管理者から外す";
    pub const TAKE_AWAY: &str = "外す";

    pub fn take_role_away_text(name: &str, email: &str) -> String {
        format!(
            "{name}さん（{email}）は、このページを開けなくなります。{name}さんが作った登録用リンクも使えなくなります。管理者から外しますか？"
        )
    }

    pub const STOP_ACCOUNT: &str = "アカウントを停止";
    pub const STOP: &str = "停止する";

    pub fn stop_text(name: &str, email: &str, is_admin: bool) -> String {
        match is_admin {
            true => format!(
                "{name}さん（{email}）はログインできなくなり、参加中のミーティングではゲストになります。今のパスワードは、再開したあとも使えません。管理者からも外れます。{name}さんが作った登録用リンクも使えなくなります。ミーティングと録画は残ります。停止しますか？"
            ),
            false => format!(
                "{name}さん（{email}）はログインできなくなり、参加中のミーティングではゲストになります。今のパスワードは、再開したあとも使えません。ミーティングと録画は残ります。停止しますか？"
            ),
        }
    }

    pub const RESUME: &str = "再開する";
    pub const RESUMED: &str = "再開しました。本人が「パスワードを忘れた方はこちら」から、新しいパスワードを決められます。";
    /// Without mail, or while no mail has reached the person.
    pub const RESUMED_WITHOUT_MAIL: &str =
        "再開しました。ログインするには、サーバーのコマンド password-link で作るリンクが要ります。";
    /// Below the list.
    pub const ABOUT_UNPROVEN: &str = "「メール未確認」の人は、パスワードを忘れても、メールでは再設定できません。本人が「設定」の「確認する」で確認できます。";
    pub const ABOUT_NO_MAIL: &str = "このサーバーはメールを送れないため、パスワードを忘れた人は、自分では再設定できません。サーバーのコマンド password-link で、本人に渡すリンクを作れます。";
}
