//! The pairs for making an account, for a forgotten password, and for who may register. `pairs.rs` says what they are.

use clowdermeet_desktop::api::Wait;
use clowdermeet_desktop::ui::words::registering::*;
use clowdermeet_protocol::WhoMayRegister;

use super::{Line, NUMBER, whole, with};

pub fn pairs() -> Vec<Line> {
    let parts = [beginning(), code(), end(), who_may(), of_links()];
    parts.into_iter().flatten().collect()
}

/// The ways there, and the first step.
fn beginning() -> Vec<Line> {
    use start::*;
    let all = [
        ("loginText.forgotten", FORGOT),
        ("loginText.closed", super::words::registering::CLOSED),
        ("addressText.wrong", NO_ADDRESS),
        ("addressText.notReachable", NOT_ASCII),
        ("registerText.title", REGISTER),
        ("registerText.about", ABOUT),
        ("registerText.link", LINK),
        ("registerText.linkHint", LINK_HINT),
        ("registerText.emailHint", EMAIL_HINT),
        ("registerText.emailHintNoMail", EMAIL_HINT_WITHOUT_MAIL),
        ("registerText.closed.title", start::CLOSED),
        ("registerText.closed.text", CLOSED_TEXT),
        ("registerText.pastedUnusable", LINK_USELESS),
        ("registerText.notALink", NO_LINK),
        ("forgotText.title", forgotten::TITLE),
        ("forgotText.about", forgotten::ABOUT),
        ("forgotText.noMail.title", forgotten::NOT_HERE),
        ("forgotText.noMail.text", forgotten::NOT_HERE_TEXT),
        (
            "tooOftenNoMail.minute",
            too_often_without_mail(Wait::Minute),
        ),
        ("tooOftenNoMail.hour", too_often_without_mail(Wait::Hour)),
        ("tooOftenNoMail.day", too_often_without_mail(Wait::Day)),
    ];
    let filled_in = [
        ("loginText.willBeReplaced", logged_in("${name}")),
        ("contactLine", contact("${contact}")),
    ];
    whole(all).chain(filled_in).collect()
}

fn code() -> Vec<Line> {
    use code::*;
    let all = [
        ("codeText.send", start::SEND_CODE),
        ("codeText.sending", start::SENDING),
        ("codeText.title", TITLE),
        ("codeText.field", CODE),
        ("codeText.next", start::NEXT),
        ("codeText.checking", super::words::account::CHECKING),
        ("codeText.notThere", LATE),
        ("codeText.sendAgain", AGAIN),
        ("codeText.otherAddress", OTHER_ADDRESS),
        ("codeText.sentAgain", SENT_AGAIN),
        ("codeText.notEightDigits", NO_CODE),
        ("codeText.tooLate", TOO_LATE),
    ];
    let filled_in = [
        ("codeText.sent", sent_to("${email}")),
        ("forgotText.sent", forgotten::sent_to("${email}")),
    ];
    whole(all).chain(filled_in).collect()
}

/// The last step, with the password.
fn end() -> Vec<Line> {
    let all = [
        ("registerText.nameTitle", finish::TITLE),
        ("registerText.finish", finish::REGISTER),
        ("registerText.finishing", finish::REGISTERING),
        ("registerText.linkGone", finish::LINK_OVER),
        ("forgotText.passwordTitle", forgotten::NEW_PASSWORD),
        ("passwordText.set", forgotten::SET),
        ("passwordText.setting", forgotten::SETTING),
        ("passwordText.busy", finish::BUSY),
    ];
    whole(all).collect()
}

fn who_may() -> Vec<Line> {
    use WhoMayRegister::*;
    use who::*;
    let all = [
        ("whoMayRegister.link", name(Link)),
        ("whoMayRegister.domains", name(Domains)),
        ("whoMayRegister.anybody", name(Anybody)),
        ("whoMayRegister.nobody", name(Nobody)),
        ("whoMayRegisterHint.link", hint(Link)),
        ("whoMayRegisterHint.domains", hint(Domains)),
        ("whoMayRegisterHint.anybody", hint(Anybody)),
        ("whoMayRegisterHint.nobody", hint(Nobody)),
        ("registeringText.title", TITLE),
        ("registeringText.anybody", ANYBODY_TEXT),
        (
            "registeringText.anybodyConfirm",
            super::words::account::own::CHANGE_IT,
        ),
        ("registeringText.domainsHint", DOMAINS_HINT),
        ("registeringText.noDomain", NO_DOMAIN),
        ("registeringText.notADomain", NOT_A_DOMAIN),
        ("registeringText.changed", CHANGED),
        ("registeringText.noMail", WITHOUT_MAIL),
    ];
    let filled_in = [
        // The app has this number from the protocol, and the web client writes it out.
        ("registeringText.tooManyDomains", too_many_domains()),
        (
            "registeringText.withoutEffect",
            without_effect(Domains).replace(name(Domains), "${choice}"),
        ),
    ];
    whole(all).chain(filled_in).collect()
}

fn of_links() -> Vec<Line> {
    use links::*;
    let all = [
        ("linksText.uses", MAX_USES),
        ("linksText.make", MAKE),
        ("linksText.making", MAKING),
        ("linksText.end", END),
        ("linksText.ended", ENDED),
        ("linksText.none", NONE),
        ("linksText.closed", NOBODY_REGISTERS),
    ];
    let ending = "${ending}";
    let most = with(used(NUMBER, 88, "${until}"), "${uses}").replace("88", "${most}");
    let filled_in = [
        ("linksText.people", with(uses(NUMBER), "${count}")),
        ("linksText.newForOne", send_it(1)),
        ("linksText.newForMore", with(send_it(NUMBER), "${count}")),
        ("linksText.one", ending_in(ending)),
        ("linksText.used", most),
        ("linksText.made", made("${when}", "${name}")),
        ("linksText.endThis", links::end(ending)),
        ("linksText.full", too_many()),
    ];
    whole(all).chain(filled_in).collect()
}
