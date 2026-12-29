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
    // These two say more than the code: `too_often` below, and `address_unknown` beside the other words about inviting.
    let name = |code| match code {
        TooOften | AddressUnknown => unreachable!("{code:?} is no one sentence"),
        CodeWrong => "apiMessage.code_wrong",
        CodeOver => "apiMessage.code_over",
        RegisteringClosed => "apiMessage.registering_closed",
        LinkNeeded => "apiMessage.link_needed",
        AddressNotAllowed => "apiMessage.address_not_allowed",
        AddressTaken => "apiMessage.address_taken",
        MailUnavailable => "apiMessage.mail_unavailable",
        KeyOfAnother => "apiMessage.key_of_another",
        SecretUnreadable => "apiMessage.secret_unreadable",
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
        CodeWrong,
        CodeOver,
        RegisteringClosed,
        LinkNeeded,
        AddressNotAllowed,
        AddressTaken,
        MailUnavailable,
        KeyOfAnother,
        SecretUnreadable,
        Internal,
        Unavailable,
    ];
    let refused = codes.map(|code| (name(code), Failure::Refused(code).to_string()));
    let waits = [
        ("tooOften.minute", 60),
        ("tooOften.hour", 3600),
        ("tooOften.day", 24 * 3600),
    ];
    let too_often = waits.map(|(name, wait_seconds)| {
        let failure = Failure::TooOften { wait_seconds };
        (name, failure.to_string())
    });
    refused
        .into_iter()
        .chain(too_often)
        .chain([("unreachable", Failure::Unreachable.to_string())])
        .collect()
}

fn logging_in() -> Vec<Line> {
    let all = [
        ("loginText.notNeeded", NOT_NEEDED),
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
        ("passwordText.current", CURRENT_PASSWORD),
        ("passwordText.hint", PASSWORD_HINT),
        ("passwordText.endsOthers", ENDS_OTHERS),
        ("passwordText.tooShort", TOO_SHORT),
        ("passwordText.wrongCurrent", WRONG_CURRENT),
        ("passwordText.changed", PASSWORD_CHANGED),
        ("settingsText.nameIsSeen", NAME_IS_SEEN),
        ("settingsText.nameSaved", NAME_SAVED),
        ("settingsText.endOthers", END_OTHERS_TEXT),
        ("settingsText.loginEnded", LOGIN_ENDED),
        ("emailText.change", CHANGE),
        ("emailText.unproven", UNPROVEN),
        ("emailText.unprovenHint", UNPROVEN_TEXT),
        ("emailText.confirm", PROVE),
        ("emailText.title", CHANGE_EMAIL),
        ("emailText.field", NEW_EMAIL),
        ("emailText.noMailHint", EMAIL_WITHOUT_MAIL),
        ("emailText.save", CHANGE_IT),
        ("emailText.changed", EMAIL_CHANGED),
        ("emailText.taken", EMAIL_REFUSED),
        ("emailText.confirmTitle", PROVE_EMAIL),
        ("emailText.confirmed", EMAIL_PROVEN),
    ];
    let filled_in = [
        (
            "settingsText.loginDates",
            login_dates("${used}", "${created}"),
        ),
        ("${label}をログアウトさせる", end_login("${label}")),
        ("emailText.sent", sent_to_new_email("${email}")),
    ];
    whole(all).chain(filled_in).collect()
}

fn accounts() -> Vec<Line> {
    use managed::*;
    let all = [
        ("accountsText.unproven", UNPROVEN),
        ("accountsText.own", OWN_ELSEWHERE),
        ("accountsText.makeAdmin", MAKE_ADMINISTRATOR),
        ("accountsText.removeAdmin", TAKE_ROLE_AWAY),
        ("accountsText.removeAdminConfirm", TAKE_AWAY),
        ("accountsText.resumed", RESUMED),
        ("accountsText.resumedNeedsLink", RESUMED_WITHOUT_MAIL),
        ("accountsText.unprovenHint", ABOUT_UNPROVEN),
        ("accountsText.noMail", ABOUT_NO_MAIL),
    ];
    let (name, email) = ("${name}", "${email}");
    let filled_in = [
        ("accountsText.actions", actions_for(name, email)),
        (
            "accountsText.makeAdminQuestion",
            make_administrator_text(name, email),
        ),
        (
            "accountsText.removeAdminQuestion",
            take_role_away_text(name, email),
        ),
        ("accountsText.stop", stop_text(name, email, false)),
        ("accountsText.stopAdmin", stop_text(name, email, true)),
    ];
    whole(all).chain(filled_in).collect()
}
