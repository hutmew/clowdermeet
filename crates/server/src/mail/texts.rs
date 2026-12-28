//! Every mail that this server ever sends.
//!
//! None of them has anything in it that somebody has typed, not even the name of an account. Otherwise people could put a
//! message into a name and let this server send it to anybody. `CONTACT` is from whoever runs the server.
//!
//! The code stands neither in the subject nor in the first lines, because a phone or a laptop shows those of a new mail to
//! whoever looks at the screen. So the text begins with what the code is for, and that nobody else may have it.

use clowdermeet_protocol::MailCode;

use super::Mail;

/// What a mail is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Letter {
    /// The code for registering.
    RegisterCode(MailCode),
    /// Somebody has begun to register with this address, or to change to it, and it has an account already.
    AccountExists,
    /// The code for a new password.
    ResetCode(MailCode),
    /// Somebody has asked for a new password, but the account is stopped.
    AccountStopped,
    /// Somebody has asked for a new password, but nobody has proven yet that the address is theirs.
    NotByMail,
    /// The code for a new address of an account.
    NewEmailCode(MailCode),
    /// To the address that the account has given up.
    EmailChanged,
    PasswordChanged,
    /// What the command `mail-test` sends.
    Test,
}

impl Letter {
    /// Subject and text. The code goes where `{code}` stands.
    fn words(&self) -> (&'static str, &'static str) {
        match self {
            Self::RegisterCode(_) => (
                "登録の確認コード",
                "clowdermeet に登録するための確認コードをお送りします。登録の画面に入力してください。30分たつと使えなくなります。\n\n\
                 このコードは、だれにも教えないでください。サーバーを動かしている人が尋ねることもありません。\
                 コードを知った人は、あなたのメールアドレスで登録できます。\n\n\
                 \x20 {code}\n\n\
                 心当たりがないときは、このメールを無視してください。だれかが、あなたのメールアドレスを入力しただけです。まだ何も登録されていません。",
            ),
            Self::AccountExists => (
                "このメールアドレスのアカウントはもうあります",
                "このメールアドレスを使おうとした人がいます。このメールアドレスのアカウントはもうあるため、確認コードは送っていません。\n\n\
                 あなたが入力したときは、このメールアドレスでログインしてください。\
                 パスワードを忘れたときは、ログインの画面の「パスワードを忘れた方はこちら」から再設定できます。\n\n\
                 心当たりがないときは、このメールを無視してください。アカウントは何も変わっていません。",
            ),
            Self::ResetCode(_) => (
                "パスワード再設定の確認コード",
                "パスワードを再設定するための確認コードをお送りします。再設定の画面に入力してください。30分たつと使えなくなります。\n\n\
                 このコードは、だれにも教えないでください。サーバーを動かしている人が尋ねることもありません。\
                 コードを知った人は、あなたのアカウントを使えるようになります。\n\n\
                 \x20 {code}\n\n\
                 心当たりがないときは、このメールを無視してください。パスワードは変わっていません。",
            ),
            Self::AccountStopped => (
                "パスワードは再設定できません",
                "このメールアドレスのパスワードを再設定しようとした人がいます。このアカウントは停止中のため、再設定できません。\n\n\
                 使えるようにしたいときは、サーバーの管理者に連絡してください。\n\n\
                 心当たりがないときは、このメールを無視してください。",
            ),
            Self::NotByMail => (
                "メールでは再設定できません",
                "このメールアドレスのパスワードを再設定しようとした人がいます。\
                 このメールアドレスは、アカウントを使っている人のものだとまだ確認されていないため、メールでは再設定できません。\n\n\
                 ログインしたままの端末があれば、「設定」の「確認する」で確認すると、再設定できるようになります。\
                 ないときは、サーバーを動かしている人に連絡してください。\n\n\
                 心当たりがないときは、このメールを無視してください。",
            ),
            Self::NewEmailCode(_) => (
                "メールアドレスの確認コード",
                "このメールアドレスを、clowdermeet のアカウントで使うための確認コードをお送りします。設定の画面に入力してください。\
                 30分たつと使えなくなります。\n\n\
                 このコードは、だれにも教えないでください。サーバーを動かしている人が尋ねることもありません。\
                 コードを知った人は、あなたのメールアドレスを自分のアカウントで使えます。\n\n\
                 \x20 {code}\n\n\
                 心当たりがないときは、このメールを無視してください。まだ何も変わっていません。",
            ),
            Self::EmailChanged => (
                "メールアドレスが変更されました",
                "あなたのアカウントのメールアドレスが、別のものに変更されました。これからは、新しいメールアドレスでログインします。\
                 このメールアドレスには、もうお知らせは届きません。\n\n\
                 自分で変更していないときは、すぐにサーバーを動かしている人に連絡してください。30日以内なら、元のメールアドレスに戻せます。",
            ),
            Self::PasswordChanged => (
                "パスワードが変更されました",
                "あなたのアカウントのパスワードが変更されました。変更した端末のほかは、すべてログアウトしました。\n\n\
                 自分で変更していないときは、ログインの画面の「パスワードを忘れた方はこちら」から、すぐに再設定してください。",
            ),
            Self::Test => (
                "メールのテスト",
                "このメールが届いたら、メールを送る設定は正しく動いています。",
            ),
        }
    }

    fn code(&self) -> Option<&MailCode> {
        match self {
            Self::RegisterCode(code) | Self::ResetCode(code) | Self::NewEmailCode(code) => {
                Some(code)
            }
            _ => None,
        }
    }
}

/// Writes the mails of one server. All of them end with its address.
#[derive(Clone, Debug)]
pub struct Texts {
    web_origin: String,
    contact: Option<String>,
}

impl Texts {
    pub fn new(web_origin: &str, contact: Option<&str>) -> Self {
        Self {
            web_origin: web_origin.to_owned(),
            contact: contact.map(ToOwned::to_owned),
        }
    }

    pub fn mail(&self, to: &str, letter: &Letter) -> Mail {
        let (subject, text) = letter.words();
        let mut text = text.to_owned();
        if let Some(code) = letter.code() {
            text = text.replace("{code}", &in_two_parts(code));
        }
        text += &format!("\n\nclowdermeet\n{}\n", self.web_origin);
        if let Some(contact) = &self.contact {
            text += &format!("問い合わせ先: {contact}\n");
        }
        Mail {
            to: to.to_owned(),
            subject: format!("【clowdermeet】{subject}"),
            text,
            has_code: letter.code().is_some(),
        }
    }
}

/// `1234 5678`
fn in_two_parts(code: &MailCode) -> String {
    let digits: Vec<char> = code.digits().chars().collect();
    let parts = digits.chunks(4).map(String::from_iter);
    parts.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_ends_with_the_server_and_whom_to_ask() {
        let code = Letter::RegisterCode(MailCode("12345678".into()));
        let texts = Texts::new("https://meet.example.com", None);
        let mail = texts.mail("sanka.a@example.com", &code);
        assert_eq!(mail.to, "sanka.a@example.com");
        assert_eq!(mail.subject, "【clowdermeet】登録の確認コード");
        assert!(mail.text.contains("\n\n  1234 5678\n\n"), "{}", mail.text);
        let end = "まだ何も登録されていません。\n\nclowdermeet\nhttps://meet.example.com\n";
        assert!(mail.text.ends_with(end), "{}", mail.text);
        let texts = Texts::new("https://meet.example.com", Some("help@example.com"));
        let mail = texts.mail("sanka.a@example.com", &Letter::Test);
        let end = "\nhttps://meet.example.com\n問い合わせ先: help@example.com\n";
        assert!(mail.text.ends_with(end), "{}", mail.text);
    }
}
