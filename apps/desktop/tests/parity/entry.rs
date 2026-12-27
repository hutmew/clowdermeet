//! The pairs for joining, coming back and the page after a call. `pairs.rs` says what they are.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::call::{CallError, DeviceKind, MediaFailure};
use clowdermeet_desktop::ui::words::entry::*;

use super::{Line, whole};

pub fn pairs() -> Vec<Line> {
    let all = [
        ("entryText.logIn", LOG_IN),
        ("entryText.mustAsk", MUST_ASK),
        ("entryText.waiting", WAITING),
        ("entryText.late", LATE),
        ("entryText.offline", OFFLINE),
        ("entryText.letIn", LET_IN),
        ("entryText.refused", REFUSED),
        ("entryText.ended", ENDED),
        ("entryText.full", FULL),
        ("entryText.closed.title", CLOSED),
        ("entryText.closed.text", CLOSED_TEXT),
        ("entryText.linkUnusable", LINK_UNUSABLE),
        ("awayTooLong", AWAY_TOO_LONG),
        ("endMessage.left", ended::LEFT),
        ("endMessage.duplicate", ended::JOINED_ELSEWHERE),
        ("endMessage.removed", ended::REMOVED),
        ("endMessage.room_closed", ended::ROOM_CLOSED),
        ("endMessage.lost", ended::CONNECTION_LOST),
        ("removedHint", ended::REMOVED_HINT),
    ];
    let filled_in = [
        ("entryText.closed.stranger", not_invited("${name}")),
        (
            "${what}。自動でもう一度試します。",
            returning::trying_again("${what}"),
        ),
    ];
    let failures = [
        ("connectMessage.unreachable", CallError::Unreachable),
        ("connectMessage.rejected", CallError::Rejected),
        ("connectMessage.other", CallError::Other),
    ];
    let failures = failures.map(|(name, error)| (name, Failure::from(error).to_string()));
    whole(all)
        .chain(filled_in)
        .chain(failures)
        .chain(devices())
        .collect()
}

/// The two say in their own words where a device can be allowed. `only-web.txt` and `only-app.txt` have those.
fn devices() -> Vec<Line> {
    use DeviceKind::*;
    use MediaFailure::*;
    use devices::*;
    let names = [
        ("deviceName.microphone", name(Microphone)),
        ("deviceName.camera", name(Camera)),
        ("deviceName.speaker", name(Speaker)),
    ];
    let failed = |failure| failed(Speaker, failure).replace(name(Speaker), "${name}");
    let before_joining = |microphone, camera| {
        let [sentence, _] = before_joining(microphone, camera);
        sentence
            .unwrap()
            .replace("聞くだけで参加できます。", "${listenOnly}")
    };
    let filled_in = [
        ("mediaMessage.not_found", failed(NotFound)),
        ("mediaMessage.in_use", failed(InUse)),
        ("mediaMessage.other", failed(Other)),
        (
            "deviceProblems.listenOnly",
            "聞くだけで参加できます。".to_owned(),
        ),
        (
            "マイクとカメラが許可されていません。${listenOnly}",
            before_joining(Some(Denied), Some(Denied)),
        ),
        (
            "マイクが許可されていません。${listenOnly}",
            before_joining(Some(Denied), None),
        ),
    ];
    whole(names).chain(filled_in).collect()
}
