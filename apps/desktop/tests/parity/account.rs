//! The pairs for logging in, the own settings and the accounts. `pairs.rs` says what they are.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::ui::words::account::*;
use clowdermeet_protocol::ErrorCode;

use super::{Line, whole};

pub fn pairs() -> Vec<Line> {
    let failures = failures().into_iter();
    failures
        .chain(logging_in())
        .chain(own_settings())
        .chain(accounts())
        .collect()
}

/// Every answer of the server that is no success. The compiler does not let one be missing.
fn failures() -> Vec<Line> {
    use ErrorCode::*;
    let name = |code| match code {
        InvalidRequest => "apiMessage.invalid_request",
        WeakPassword => "apiMessage.weak_password",
        Unauthorized => "apiMessage.unauthorized",
        LoginRequired => "apiMessage.login_required",
        LoginFailed => "apiMessage.login_failed",
        MustAsk => "apiMessage.must_ask",
        EntryClosed => "apiMessage.entry_closed",
        Forbidden => "apiMessage.forbidden",
        NotFound => "apiMessage.not_found",
        Conflict => "apiMessage.conflict",
        WaitingFull => "apiMessage.waiting_full",
        TooManyAttempts => "apiMessage.too_many_attempts",
        Internal => "apiMessage.internal",
        Unavailable => "apiMessage.unavailable",
    };
    let codes = [
        InvalidRequest,
        WeakPassword,
        Unauthorized,
        LoginRequired,
        LoginFailed,
        MustAsk,
        EntryClosed,
        Forbidden,
        NotFound,
        Conflict,
        WaitingFull,
        TooManyAttempts,
        Internal,
        Unavailable,
    ];
    let refused = codes.map(|code| (name(code), Failure::Refused(code).to_string()));
    refused
        .into_iter()
        .chain([("unreachable", Failure::Unreachable.to_string())])
        .collect()
}

fn logging_in() -> Vec<Line> {
    let all = [
        ("loginText.notNeeded", NOT_NEEDED),
        ("loginText.help", HELP),
        ("loginText.duringCall", DURING_CALL),
    ];
    let filled_in = [
        ("loggedInAs", logged_in_as("${name}")),
        ("loginText.notInvited", not_invited("${name}")),
        ("アカウント：${name}", button("${name}")),
    ];
    whole(all).chain(filled_in).collect()
}

fn own_settings() -> Vec<Line> {
    use own::*;
    let all = [
        ("passwordText.hint", PASSWORD_HINT),
        ("passwordText.endsOthers", ENDS_OTHERS),
        ("passwordText.tooShort", TOO_SHORT),
        ("passwordText.wrongCurrent", WRONG_CURRENT),
        ("passwordText.changed", PASSWORD_CHANGED),
        ("settingsText.nameIsSeen", NAME_IS_SEEN),
        ("settingsText.nameSaved", NAME_SAVED),
        ("settingsText.nameTaken", NAME_TAKEN),
        ("settingsText.changingEmail", CHANGING_EMAIL),
        ("settingsText.endOthers", END_OTHERS_TEXT),
        ("settingsText.loginEnded", LOGIN_ENDED),
    ];
    let filled_in = [
        (
            "settingsText.loginDates",
            login_dates("${used}", "${created}"),
        ),
        ("${label}をログアウトさせる", end_login("${label}")),
    ];
    whole(all).chain(filled_in).collect()
}

fn accounts() -> Vec<Line> {
    use managed::*;
    let all = [
        ("accountsText.passwordLinkOnce", PASSWORD_LINK_ONCE),
        ("accountsText.taken", TAKEN),
    ];
    let filled_in = [
        ("accountsText.passwordLinkOf", password_link_of("${name}")),
        ("accountsText.stop", stop_text("${name}")),
        ("accountsText.newLink", new_link_text("${name}")),
        ("${name}さんの操作", actions_for("${name}")),
    ];
    whole(all).chain(filled_in).collect()
}
