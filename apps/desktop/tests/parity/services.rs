//! The pairs for the services that make the texts. `pairs.rs` says what they are.

use clowdermeet_desktop::backend::ServiceKind;
use clowdermeet_desktop::ui::words::services::*;
use clowdermeet_protocol::KeyTestResult;

use super::{Line, whole};

pub fn pairs() -> Vec<Line> {
    [card(), dialog(), trying()].concat()
}

fn card() -> Vec<Line> {
    let all = [
        ("servicesText.title", TITLE),
        ("servicesText.speech", name(ServiceKind::Speech)),
        ("servicesText.summary", name(ServiceKind::Summary)),
        ("servicesText.own", FOR_OWN),
        ("servicesText.server", FOR_EVERYBODY),
        ("servicesText.keys", ABOUT_KEYS),
        ("servicesText.none", NONE),
        ("servicesText.fixed", FIXED),
        ("servicesText.fixedInEnv", FIXED_IN_ENV),
        ("servicesText.lost", LOST),
        ("servicesText.needsBoth", NEEDS_BOTH),
        ("servicesText.set", SET),
        ("servicesText.change", CHANGE),
        ("servicesText.test", TRY),
        ("servicesText.testing", TRYING),
        ("servicesText.remove", REMOVE),
    ];
    let filled_in = [
        ("servicesText.ending", ending("${ending}")),
        ("servicesText.resourceName", resource_name("${name}")),
        ("servicesText.modelName", model_name("${name}")),
        ("servicesText.hoursPerDay", hours_per_day("${hours}")),
        ("servicesText.tokensPerDay", tokens_per_day("${tokens}")),
        ("servicesText.unused", unused("${service}")),
        ("servicesText.otherModel", other_model("${service}")),
    ];
    whole(all).chain(filled_in).collect()
}

fn dialog() -> Vec<Line> {
    let all = [
        ("servicesText.service", SERVICE),
        ("servicesText.resource", RESOURCE),
        ("servicesText.resourceHint", RESOURCE_HINT),
        ("servicesText.model", MODEL),
        ("servicesText.modelHint", MODEL_HINT),
        ("servicesText.key", KEY),
        ("servicesText.showKey", SHOW_KEY),
        ("servicesText.hideKey", HIDE_KEY),
        ("servicesText.hours", HOURS),
        ("servicesText.hoursHint", HOURS_HINT),
        ("servicesText.tokens", TOKENS),
        ("servicesText.tokensHint", TOKENS_HINT),
        ("servicesText.save", SAVE),
        ("servicesText.saved", SAVED),
        ("servicesText.wrongResource", WRONG_RESOURCE),
        ("servicesText.wrongModel", WRONG_MODEL),
        ("servicesText.wrongKey", WRONG_KEY),
        ("servicesText.wrongHours", WRONG_HOURS),
        ("servicesText.wrongTokens", WRONG_TOKENS),
        ("servicesText.tooLate", TOO_LATE),
        ("servicesText.removeTitle", REMOVE_TITLE),
        ("servicesText.removeConfirm", REMOVE_IT),
        ("servicesText.thenNone", THEN_NONE),
        ("servicesText.thenOwn", THEN_OWN),
        ("servicesText.removed", REMOVED),
    ];
    let filled_in = [
        ("servicesText.keep", keep("${ending}")),
        ("servicesText.removeQuestion", remove_text("${service}")),
    ];
    whole(all).chain(filled_in).collect()
}

fn trying() -> Vec<Line> {
    use KeyTestResult::*;
    let of = |result, kind| tried(result, kind, "${service}");
    vec![
        ("servicesText.works", of(Works, ServiceKind::Speech)),
        (
            "servicesText.refusedSpeech",
            of(Refused, ServiceKind::Speech),
        ),
        (
            "servicesText.refusedSummary",
            of(Refused, ServiceKind::Summary),
        ),
        ("servicesText.usedUp", of(UsedUp, ServiceKind::Summary)),
        (
            "servicesText.unanswered",
            of(Unanswered, ServiceKind::Summary),
        ),
        (
            "servicesText.unansweredResource",
            unanswered_resource("${service}"),
        ),
    ]
}
