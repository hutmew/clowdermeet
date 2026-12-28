//! Making an account, a new password for whoever has forgotten theirs, and who may register.

use clowdermeet_protocol::{ErrorCode, WhoMayRegister};

use crate::api::{Failure, Wait};

pub const REGISTER: &str = "アカウントを作る";
pub const FORGOT: &str = "パスワードを忘れた方はこちら";
/// In the place of the button `REGISTER`.
pub const CLOSED: &str = "このサーバーでは、新しい登録を受け付けていません。";

/// Whoever is logged in has come to one of the pages for people without a login.
pub fn logged_in(name: &str) -> String {
    format!(
        "{name}さんでログイン中です。最後まで進むと、この端末のログインは新しいものに替わります。"
    )
}

/// A line that whoever runs the server has set.
pub fn contact(line: &str) -> String {
    format!("問い合わせ先：{line}")
}

/// The answer to too many starts on a server that sends no mail. For the others see `Failure::TooOften`.
pub fn too_often_without_mail(wait: Wait) -> &'static str {
    match wait {
        Wait::Minute => {
            "短い間に続いたため、今は受け付けていません。1分ほど待ってから、もう一度お試しください。"
        }
        Wait::Hour => {
            "短い間に続いたため、今は受け付けていません。1時間ほど待ってから、もう一度お試しください。"
        }
        Wait::Day => "短い間に続いたため、今は受け付けていません。明日、もう一度お試しください。",
    }
}

/// What can be seen without the server of an address that somebody has typed. `mail` is whether this server sends any:
/// that only reaches letters of ASCII before the @.
pub fn wrong_address(typed: &str, mail: bool) -> Option<&'static str> {
    let email = typed.trim();
    let (before, after) = email.split_once('@').unwrap_or_default();
    let is_address = !before.is_empty()
        && !after.is_empty()
        && !after.ends_with('@')
        && !email.contains(char::is_whitespace);
    match is_address {
        false => Some(start::NO_ADDRESS),
        true if mail && !before.bytes().all(|byte| byte.is_ascii_graphic()) => {
            Some(start::NOT_ASCII)
        }
        true => None,
    }
}

/// Why the server has not taken an address. `mail` is whether it sends any.
pub fn address_refused(failure: &Failure, mail: bool) -> String {
    match failure {
        Failure::Refused(ErrorCode::InvalidRequest) => start::NO_ADDRESS.to_owned(),
        Failure::TooOften { wait_seconds } if !mail => {
            too_often_without_mail(Wait::of(*wait_seconds)).to_owned()
        }
        failure => failure.to_string(),
    }
}

/// The first step: the address, and the link for registering.
pub mod start {
    pub const ABOUT: &str =
        "ミーティングを作る人のためのアカウントです。招待リンクで参加するだけなら要りません。";
    pub const LINK: &str = "登録用リンク";
    pub const LINK_HINT: &str = "登録用リンクは、このサーバーの管理者から受け取ってください。ミーティングの招待リンクでは登録できません。";
    pub const EMAIL_HINT: &str = "このメールアドレスに確認コードを送ります。ログインにも使います。";
    pub const EMAIL_HINT_WITHOUT_MAIL: &str = "ログインに使います。このサーバーはメールを送れないため、確認はありません。間違いがないか見直してください。";
    pub const SEND_CODE: &str = "確認コードを送る";
    pub const SENDING: &str = "送っています…";
    pub const NEXT: &str = "次へ";

    pub const CLOSED: &str = "新しい登録は受け付けていません";
    pub const CLOSED_TEXT: &str = "このサーバーでは、今はアカウントを作れません。アカウントを持っている人は、ログインしてください。";

    pub const LINK_USELESS: &str = "この登録用リンクは使えません。期限が切れたか、使える人数に達したか、取り消されています。送ってくれた人に確認してください。";
    /// What was pasted is something else.
    pub const NO_LINK: &str =
        "これは登録用リンクではありません。「/register#」が入ったリンクを貼り付けてください。";
    pub const NO_ADDRESS: &str = "メールアドレスが正しくありません。入力を見直してください。";
    /// On a server that sends mail.
    pub const NOT_ASCII: &str =
        "このメールアドレスには送れません。@ の前が半角の英数字と記号のアドレスを使ってください。";
}

/// The second step, which three ways share: the code from the mail.
pub mod code {
    pub const TITLE: &str = "確認コードを入力";

    pub fn sent_to(address: &str) -> String {
        format!("{address} にメールを送りました。メールにある8桁の確認コードを入力してください。")
    }

    pub const CODE: &str = "確認コード";
    pub const LATE: &str = "数分たっても届かないときは、迷惑メールのフォルダーを見るか、「もう一度送る」を押してください。";
    pub const AGAIN: &str = "もう一度送る";
    pub const OTHER_ADDRESS: &str = "別のメールアドレスにする";
    pub const SENT_AGAIN: &str = "もう一度送りました。前の確認コードは使えません。";
    pub const NO_CODE: &str = "確認コードは8桁の数字です。";
    pub const TOO_LATE: &str =
        "時間がたったため、続きから進めません。もう一度、確認コードを送ってください。";
}

/// The last step of a new account.
pub mod finish {
    pub const TITLE: &str = "名前とパスワードを決める";
    pub const REGISTER: &str = "登録してログイン";
    pub const REGISTERING: &str = "登録しています…";
    pub const LINK_OVER: &str =
        "登録用リンクが途中で使えなくなりました。送ってくれた人に確認してください。";
    pub const BUSY: &str =
        "サーバーが混み合っています。1分ほど待ってから、もう一度お試しください。";
}

/// A new password for whoever has forgotten theirs.
pub mod forgotten {
    pub const TITLE: &str = "パスワードの再設定";
    pub const ABOUT: &str = "登録したメールアドレスを入力してください。確認コードを送ります。";
    pub const NOT_HERE: &str = "ここからは再設定できません";
    pub const NOT_HERE_TEXT: &str = "このサーバーはメールを送れません。サーバーを動かしている人に、パスワード設定用リンクを頼んでください。";

    /// Nobody learns here whether there is an account.
    pub fn sent_to(address: &str) -> String {
        format!(
            "{address} のアカウントがあれば、メールを送りました。メールにある8桁の確認コードを入力してください。"
        )
    }

    pub const NEW_PASSWORD: &str = "新しいパスワードを決める";
    pub const SET: &str = "設定してログイン";
    pub const SETTING: &str = "設定しています…";
}

/// Who may register, for administrators.
pub mod who {
    use super::WhoMayRegister;

    pub const TITLE: &str = "登録できる人";

    pub fn name(who: WhoMayRegister) -> &'static str {
        match who {
            WhoMayRegister::Link => "リンク",
            WhoMayRegister::Domains => "ドメイン",
            WhoMayRegister::Anybody => "だれでも",
            WhoMayRegister::Nobody => "拒否",
        }
    }

    /// What the chosen one means.
    pub fn hint(who: WhoMayRegister) -> &'static str {
        match who {
            WhoMayRegister::Link => "リンク：登録用リンクを受け取った人だけが登録できます。",
            WhoMayRegister::Domains => {
                "ドメイン：下のドメインのメールアドレスで登録できます。見るのは登録のときだけです。ほかの人には、登録用リンクが要ります。"
            }
            WhoMayRegister::Anybody => {
                "だれでも：このサーバーを開ける人なら、だれでも登録できます。"
            }
            WhoMayRegister::Nobody => {
                "拒否：だれも登録できません。登録用リンクも使えません。今あるアカウントは、そのまま使えます。"
            }
        }
    }

    /// The question before `WhoMayRegister::Anybody`.
    pub const ANYBODY_TEXT: &str = "インターネットから開けるサーバーでは、知らない人も登録できます。だれでも登録できるようにしますか？";
    pub const DOMAINS: &str = "ドメイン";
    pub const DOMAINS_HINT: &str =
        "example.com のように書きます。いくつかあるときは、空白で区切ってください。";
    pub const SAVE: &str = "保存する";
    pub const NO_DOMAIN: &str = "ドメインを1つ以上入力してください。";
    pub const NOT_A_DOMAIN: &str = "ドメインは example.com のように書いてください。";

    pub fn too_many_domains() -> String {
        format!(
            "ドメインは{}個までです。",
            clowdermeet_protocol::MAX_DOMAINS
        )
    }

    pub const CHANGED: &str = "登録できる人を変更しました。";
    pub const WITHOUT_MAIL: &str =
        "このサーバーはメールを送れないため、「リンク」と「拒否」だけを選べます。";

    /// What was chosen when the server still sent mail.
    pub fn without_effect(who: WhoMayRegister) -> String {
        format!(
            "このサーバーはメールを送れないため、「{}」は今は働きません。登録には、登録用リンクが要ります。",
            name(who)
        )
    }
}

/// The links for registering, for administrators.
pub mod links {
    pub const TITLE: &str = "登録用リンク";
    pub const MAX_USES: &str = "使える人数";

    pub fn uses(people: u32) -> String {
        format!("{people}人")
    }

    pub const MAKE: &str = "リンクを作る";
    pub const MAKING: &str = "作っています…";

    /// Below a link that was just made.
    pub fn send_it(max_uses: u32) -> String {
        match max_uses {
            1 => "登録してほしい人に送ってください。使えるのは1人だけで、期限は7日です。この画面を離れると、もう一度表示することはできません。".to_owned(),
            people => format!(
                "登録してほしい人に送ってください。{people}人まで使えて、期限は7日です。この画面を離れると、もう一度表示することはできません。"
            ),
        }
    }

    pub fn ending_in(ending: &str) -> String {
        format!("末尾が {ending} のリンク")
    }

    pub fn used(uses: u32, max_uses: u32, expires: &str) -> String {
        format!("{uses} / {max_uses}人が登録・期限 {expires}")
    }

    pub fn made(when: &str, name: &str) -> String {
        format!("作成 {when}・{name}")
    }

    /// For those who do not see which row it stands in.
    pub fn end(ending: &str) -> String {
        format!("末尾が {ending} のリンクを取り消す")
    }

    pub const END: &str = "取り消す";
    pub const ENDED: &str = "登録用リンクを取り消しました。";
    pub const NONE: &str = "使えるリンクはありません。";

    pub fn too_many() -> String {
        format!(
            "登録用リンクは{}個までです。使わないものを取り消してください。",
            clowdermeet_protocol::MAX_REGISTRATION_LINKS
        )
    }

    pub const NOBODY_REGISTERS: &str = "登録を受け付けていないため、リンクは使えません。";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_something_on_both_sides_and_no_space() {
        for mail in [true, false] {
            for right in ["b@example.com", " b+x@example.com ", "b@例え.jp", "a@b"] {
                assert_eq!(wrong_address(right, mail), None, "{right}");
            }
            for wrong in [
                "",
                "b.example.com",
                "@example.com",
                "b@",
                "b@example.com@",
                "b @example.com",
                "b@example.com　c@example.com",
            ] {
                assert_eq!(
                    wrong_address(wrong, mail),
                    Some(start::NO_ADDRESS),
                    "{wrong}"
                );
            }
        }
        // Without a mail it only has to be typed the same way again.
        assert_eq!(wrong_address("参加者@example.com", false), None);
        assert_eq!(
            wrong_address("参加者@example.com", true),
            Some(start::NOT_ASCII)
        );
    }

    #[test]
    fn a_server_without_mail_speaks_of_none() {
        let too_often = Failure::TooOften { wait_seconds: 3600 };
        assert_eq!(address_refused(&too_often, true), too_often.to_string());
        assert_eq!(
            address_refused(&too_often, false),
            too_often_without_mail(Wait::Hour)
        );
        let invalid = Failure::Refused(ErrorCode::InvalidRequest);
        assert_eq!(address_refused(&invalid, true), start::NO_ADDRESS);
    }
}
