//! The two services that make the texts of recordings, in the own settings and on the page of the server.

use clowdermeet_protocol::{KeyTestResult, SpeechService};

use crate::backend::ServiceKind;

pub const TITLE: &str = "発言録と要約のサービス";
const SPEECH: &str = "音声を文章にするサービス";
const SUMMARY: &str = "要約を作るサービス";

pub fn name(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::Speech => SPEECH,
        ServiceKind::Summary => SUMMARY,
    }
}

/// What the card is for, in the own settings.
pub const FOR_OWN: &str = "ここで両方のサービスを設定すると、自分がホストのミーティングの録画から、発言録と要約を作れます。作るときは、録画した音声や発言の文章がそのサービスへ送られます。料金は、API キーのアカウントにかかります。";
/// The same on the page of the server.
pub const FOR_EVERYBODY: &str = "ここで設定したサービスは、このサーバーのすべてのミーティングで使います。それぞれの人は変更できません。設定しないサービスは、それぞれの人が自分の「設定」で決められます。発言録と要約には、両方のサービスが要ります。";
pub const ABOUT_KEYS: &str =
    "API キーはこのサーバーに保存されます。サーバーを運用する人は、読むことができます。";
pub const NONE: &str = "設定していません。";

// What is known of a setting. They stand in one line.

pub fn ending(ending: &str) -> String {
    format!("API キーの末尾 {ending}")
}

pub fn resource_name(name: &str) -> String {
    format!("リソース {name}")
}

pub fn model_name(name: &str) -> String {
    format!("モデル {name}")
}

pub fn hours_per_day(hours: &str) -> String {
    format!("1日{hours}時間まで")
}

pub fn tokens_per_day(tokens: &str) -> String {
    format!("1日{tokens}トークンまで")
}

/// Nobody can change it here.
pub const FIXED: &str = "このサーバー全体で設定されているため、変更できません。";
pub const FIXED_IN_ENV: &str = "サーバーの .env で設定されているため、ここでは変更できません。変えるには、.env を書き直して、サーバーを起動し直してください。";

pub fn unused(service: &str) -> String {
    format!("保存してある {service} の設定は、今は使われません。")
}

pub const LOST: &str =
    "保存した API キーを開けなくなりました。「変更」で、もう一度入力してください。";

/// For the own meetings, below the two, as long as only one of them is set.
pub const NEEDS_BOTH: &str = "発言録と要約は、もう一方のサービスも設定すると作れます。";

/// `service` is the one that has models with such names.
pub fn other_model(service: &str) -> String {
    format!(
        "モデルの名前が {service} のもののようです。このままでは、要約を作れないことがあります。"
    )
}

pub const SET: &str = "設定する";
pub const CHANGE: &str = "変更";
pub const TRY: &str = "試す";
pub const TRYING: &str = "試しています…";
pub const REMOVE: &str = "削除";

/// The name of a button for those who do not see which of the two it belongs to.
pub fn button_of(part: &str, button: &str) -> String {
    format!("{part}：{button}")
}

/// What came of trying a key.
pub fn tried(result: KeyTestResult, kind: ServiceKind, service: &str) -> String {
    match result {
        KeyTestResult::Works => format!("{service} でこの API キーを使えます。"),
        KeyTestResult::Refused => match kind {
            ServiceKind::Speech => format!(
                "{service} が受け付けませんでした。API キーと、キーに許可した操作を確認してください。"
            ),
            ServiceKind::Summary => {
                format!("{service} が受け付けませんでした。API キーとモデルを確認してください。")
            }
        },
        KeyTestResult::UsedUp => format!("{service} の残高か利用枠が足りません。"),
        // A resource that is not there does not answer.
        KeyTestResult::Unanswered if service == SpeechService::Azure.name() => {
            unanswered_resource(service)
        }
        KeyTestResult::Unanswered => format!(
            "{service} から、確かめられる返事がありませんでした。しばらく待ってから、もう一度お試しください。"
        ),
    }
}

pub fn unanswered_resource(service: &str) -> String {
    format!(
        "{service} から、確かめられる返事がありませんでした。リソースの名前を確認するか、しばらく待ってから、もう一度お試しください。"
    )
}

// The dialog.

pub const SERVICE: &str = "サービス";
pub const RESOURCE: &str = "リソースの名前";
pub const RESOURCE_HINT: &str =
    "リソースのアドレス https://名前.cognitiveservices.azure.com の、「名前」のところです。";
pub const MODEL: &str = "モデル";
pub const MODEL_HINT: &str = "空のときは、このサーバーが選んだモデルを使います。";
pub const KEY: &str = "API キー";

/// Below the field for the key.
pub fn keep(ending: &str) -> String {
    format!("空のときは、保存してある末尾 {ending} のキーを使い続けます。")
}

pub const SHOW_KEY: &str = "API キーを表示";
pub const HIDE_KEY: &str = "API キーを隠す";
pub const HOURS: &str = "1日に送る音声の上限（時間）";
pub const HOURS_HINT: &str = "1から1000まで。空のときは20時間です。";
pub const TOKENS: &str = "1日の要約に使うトークンの上限";
pub const TOKENS_HINT: &str = "100万から10億まで。返事の分は5倍に数えます。空のときは250万です。";
pub const SAVE: &str = "保存する";
pub const SAVED: &str = "サービスを保存しました。";

// What is wrong in it.

pub const WRONG_RESOURCE: &str =
    "リソースの名前を確認してください。アドレスではなく、名前だけを半角で入力します。";
pub const WRONG_MODEL: &str = "モデルの名前を確認してください。半角で、空白を入れずに入力します。";
pub const WRONG_KEY: &str =
    "API キーを確認してください。16文字以上で、半角の英数字と記号だけです。";

pub const WRONG_HOURS: &str = "上限は、1から1000までの整数にしてください。";
pub const WRONG_TOKENS: &str = "上限は、1,000,000から1,000,000,000までの整数にしてください。";
/// Somebody has set it for the whole server while the dialog was open.
pub const TOO_LATE: &str = "このサーバー全体で設定されたため、保存できませんでした。";

// Before a setting is removed.

pub const REMOVE_TITLE: &str = "サービスの設定を削除";
pub const REMOVE_IT: &str = "削除する";

pub fn remove_text(service: &str) -> String {
    format!(
        "{service} の API キーと設定を、このサーバーから消します。できている発言録と要約は残ります。削除しますか？"
    )
}

// What else it means, if it is in use.

pub const THEN_NONE: &str = "作りかけの分は止まり、もう一度設定するまで、新しいものは作れません。";
pub const THEN_OWN: &str = "これからは、それぞれの人が自分の「設定」で決めたサービスを使います。作りかけの分は、止まることがあります。";
pub const REMOVED: &str = "サービスの設定を削除しました。";

#[cfg(test)]
mod tests {
    use super::*;
    use clowdermeet_protocol::{
        HOURS_PER_DAY, KEY_LENGTH, MAX_HOURS_PER_DAY, MAX_TOKENS_PER_DAY, MIN_TOKENS_PER_DAY,
        TOKENS_PER_DAY,
    };

    /// The web client has the same sentences, so the numbers stand in them as they are.
    #[test]
    fn the_numbers_are_those_that_the_server_goes_by() {
        assert_eq!((MAX_HOURS_PER_DAY, HOURS_PER_DAY), (1_000, 20));
        assert!(HOURS_HINT.contains("1から1000まで") && HOURS_HINT.contains("20時間"));
        assert!(WRONG_HOURS.contains("1から1000まで"));
        assert_eq!(MIN_TOKENS_PER_DAY, 1_000_000);
        assert_eq!(MAX_TOKENS_PER_DAY, 1_000_000_000);
        assert_eq!(TOKENS_PER_DAY, 2_500_000);
        assert!(TOKENS_HINT.contains("100万から10億まで") && TOKENS_HINT.contains("250万"));
        assert!(WRONG_TOKENS.contains("1,000,000から1,000,000,000まで"));
        assert_eq!(*KEY_LENGTH.start(), 16);
        assert!(WRONG_KEY.contains("16文字以上"));
    }
}
