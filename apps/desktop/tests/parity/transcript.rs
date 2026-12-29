//! The pairs for the transcripts and their summaries. `pairs.rs` says what they are.

use clowdermeet_desktop::ui::words::transcript::*;
use clowdermeet_protocol::{TermsProblem, TextFailure, TextService, TextServices};

use super::{Line, whole, with};

/// What the functions take where the web client fills in a number of lines or percent.
const PERCENT: u8 = super::NUMBER as u8;
const COUNT: usize = super::NUMBER as usize;

pub fn pairs() -> Vec<Line> {
    [
        view(),
        lines(),
        dialogs(),
        about_summary(),
        told(),
        reasons(),
    ]
    .concat()
}

fn view() -> Vec<Line> {
    let all = [
        ("transcriptText.title", TRANSCRIPT),
        ("transcriptText.back", BACK_TO_LIST),
        ("transcriptText.open", OPEN),
        ("transcriptText.openThis", OPEN_TRANSCRIPT),
        ("transcriptText.save", SAVE),
        ("transcriptText.saveThis", SAVE_TRANSCRIPT),
        ("transcriptText.stop", STOP),
        ("transcriptText.cancel", CANCEL),
        ("transcriptText.close", parts::CLOSE),
        ("transcriptText.tryAgain", TRY_AGAIN),
        ("transcriptText.more", MORE),
        ("transcriptText.makeIt", MAKE),
        ("transcriptText.make", MAKE_TRANSCRIPT),
        ("transcriptText.makeAgain", MAKE_TRANSCRIPT_AGAIN),
        ("transcriptText.makeAgainIt", MAKE_AGAIN),
        ("transcriptText.row.notMade", row::NONE),
        ("transcriptText.row.waiting", row::WAITING),
        ("transcriptText.row.silent", row::NOBODY_SPOKE),
        ("transcriptText.row.nothingWritten", row::ONLY_HOLES),
        ("transcriptText.row.failed", row::FAILED),
        ("transcriptText.row.againWaiting", row::AGAIN_WAITING),
        ("transcriptText.row.againFailed", row::AGAIN_FAILED),
        ("transcriptText.loading", LOADING),
        ("transcriptText.loadFailed", FAILED),
        ("transcriptText.reload", RELOAD),
        ("transcriptText.none", NONE),
        ("transcriptText.waiting", WAITING),
        ("transcriptText.goesOn", GOES_ON),
        ("transcriptText.silent", NOBODY_SPOKE),
        ("transcriptText.byAi", ABOUT_AI),
        ("transcriptText.again.waiting", again::WAITING),
        ("transcriptText.again.keeps", again::OLD_STAYS),
        ("transcriptText.again.failed", again::FAILED),
        ("transcriptText.again.keep", again::KEEP_OLD),
        ("transcriptText.parts.waiting", parts::WAITING),
        ("transcriptText.parts.failed", parts::FAILED),
    ];
    let percent = |text| with(text, "${percent}");
    let count = |text| with(text, "${count}");
    let filled_in = [
        ("transcriptText.row.working", percent(row::working(PERCENT))),
        ("transcriptText.row.lines", count(row::lines(super::NUMBER))),
        (
            "transcriptText.row.linesAndSummary",
            count(row::lines_and_summary(super::NUMBER)),
        ),
        (
            "transcriptText.row.againWorking",
            percent(row::again_working(PERCENT)),
        ),
        (
            "transcriptText.row.partsWorking",
            percent(row::parts_working(PERCENT)),
        ),
        ("transcriptText.working", percent(working(PERCENT))),
        ("transcriptText.holes", holes("${which}")),
        (
            "transcriptText.again.working",
            percent(again::working(PERCENT)),
        ),
        (
            "transcriptText.parts.working",
            percent(parts::working(PERCENT)),
        ),
    ];
    whole(all).chain(filled_in).collect()
}

fn lines() -> Vec<Line> {
    use lines::*;
    let all = [
        ("transcriptText.lines.title", LINES),
        ("transcriptText.lines.corrected", CORRECTED),
        ("transcriptText.lines.search", SEARCH),
        ("transcriptText.lines.notFound", NOTHING_FOUND),
        ("transcriptText.lines.around", SHOW_AROUND),
        ("transcriptText.lines.correct", CORRECT),
        ("transcriptText.lines.save", CHANGE),
        ("transcriptText.lines.emptyHint", EMPTY_HINT),
        ("transcriptText.replace.open", REPLACE),
        ("transcriptText.replace.field", NEW_WORD),
        ("transcriptText.replace.hint", REPLACE_HINT),
    ];
    let count = |text| with(text, "${count}");
    let filled_in = [
        // In the app the function writes the time too.
        (
            "transcriptText.lines.playFrom",
            play_from(7_000).replace("7秒", "${time}"),
        ),
        ("transcriptText.lines.found", count(found(COUNT))),
        ("transcriptText.lines.late", somebody_was_quicker("${text}")),
        ("transcriptText.replace.confirm", count(replace(COUNT))),
        ("transcriptText.replace.done", count(replaced(COUNT))),
        ("transcriptText.replace.notDone", count(not_replaced(COUNT))),
    ];
    whole(all).chain(filled_in).collect()
}

fn dialogs() -> Vec<Line> {
    // Behind the sentence that has a name of its own on the web, and in the same text here.
    let behind = |text: String, first: &str| {
        let rest = text.strip_prefix(first);
        rest.unwrap_or_else(|| panic!("{text} does not begin with {first}"))
            .to_owned()
    };
    let all = [
        ("transcriptText.ask.about", ask::ABOUT),
        ("transcriptText.ask.staysHere", ask::STAYS_HERE),
        ("transcriptText.ask.untold", ask::NOT_TOLD),
        ("transcriptText.ask.replaces", ask::REPLACES),
        ("transcriptText.ask.terms", ask::TERMS),
        ("transcriptText.ask.termsHint", ask::TERMS_HINT),
        ("transcriptText.ask.summaryToo", ask::ALSO_SUMMARY),
        ("transcriptText.ask.others", ask::TOO_LATE),
        ("transcriptText.ask.otherServices", ask::OTHER_SERVICES),
        ("transcriptText.stopFirst.question", questions::STOP),
        ("transcriptText.stopFirst.confirm", questions::CONFIRM_STOP),
        ("transcriptText.stopAgain.question", questions::STOP_AGAIN),
        (
            "transcriptText.stopAgain.confirm",
            questions::CONFIRM_STOP_AGAIN,
        ),
        ("transcriptText.delete.open", DELETE),
        ("transcriptText.delete.question", questions::DELETE),
        ("transcriptText.delete.confirm", questions::CONFIRM_DELETING),
        ("transcriptText.delete.done", DELETED),
        ("summaryText.delete.question", questions::DELETE_SUMMARY),
        ("summaryText.delete.text", questions::DELETE_SUMMARY_TEXT),
    ];
    let lost = questions::stop_text(false);
    let gone = questions::delete_text(false);
    let filled_in = [
        ("transcriptText.ask.sends", ask::sends("${speech}")),
        // The app has these numbers from the protocol, and the web client writes them out.
        (
            "transcriptText.terms.tooMany",
            ask::terms_problem(TermsProblem::TooMany),
        ),
        (
            "transcriptText.terms.tooLong",
            ask::terms_problem(TermsProblem::TooLong),
        ),
        (
            "transcriptText.terms.tooManyWords",
            ask::terms_problem(TermsProblem::TooManyWords),
        ),
        (
            "transcriptText.terms.wrongSign",
            ask::terms_problem(TermsProblem::WrongSign),
        ),
        (
            "transcriptText.stopAgain.text",
            behind(questions::stop_text(true), &lost),
        ),
        (
            "transcriptText.delete.canMakeAgain",
            behind(questions::delete_text(true), &gone),
        ),
        ("transcriptText.stopFirst.text", lost),
        ("transcriptText.delete.text", gone),
    ];
    whole(all).chain(filled_in).collect()
}

fn about_summary() -> Vec<Line> {
    use summary::*;
    let all = [
        ("summaryText.title", SUMMARY),
        ("summaryText.topics", TOPICS),
        ("summaryText.mentions", MENTIONS),
        ("summaryText.decisions", DECISIONS),
        ("summaryText.actions", ACTIONS),
        ("summaryText.outdated", OLD),
        ("summaryText.working", WORKING),
        ("summaryText.none", NONE),
        ("summaryText.make", MAKE),
        ("summaryText.staysHere", STAYS_HERE),
        ("summaryText.untold", NOT_TOLD),
        ("summaryText.failed", FAILED),
        ("summaryText.makeAgain", MAKE_AGAIN),
        ("summaryText.again.question", MAKE_AGAIN_QUESTION),
        ("summaryText.again.replaces", REPLACES),
        ("summaryText.delete.open", DELETE),
    ];
    let filled_in = [
        ("summaryText.made", made("${when}")),
        ("summaryText.sends", sends("${summary}")),
    ];
    whole(all).chain(filled_in).collect()
}

/// Two services outside, with these names.
fn services(speech: &str, summary: &str) -> TextServices {
    let service = |name: &str| TextService {
        name: name.to_owned(),
        outside: true,
    };
    TextServices {
        speech: service(speech),
        summary: Some(service(summary)),
    }
}

fn told() -> Vec<Line> {
    let both = services("${speech}", "${summary}");
    let mut only_speech = both.clone();
    only_speech.summary = None;
    let mut only_summary = both.clone();
    only_summary.speech.outside = false;
    [
        ("toldText.both", both),
        ("toldText.onlySpeech", only_speech),
        ("toldText.onlySummary", only_summary),
    ]
    .map(|(name, services)| (name, told_sentence(Some(&services)).expect(name)))
    .into()
}

fn reasons() -> Vec<Line> {
    // Whichever kind it is about, its own service has to be named.
    let transcript = |reason, again| {
        let services = services("${service}", "the other one");
        reason_text(Kind::Transcript, reason, Some(&services), false, again)
    };
    let summary = |reason| {
        let services = services("the other one", "${service}");
        reason_text(Kind::Summary, reason, Some(&services), false, None)
    };
    let of_host = |reason| {
        let services = services("${service}", "the other one");
        reason_text(Kind::Transcript, reason, Some(&services), true, None)
    };
    vec![
        (
            "textFailureMessage.service_refused",
            transcript(TextFailure::ServiceRefused, None),
        ),
        (
            "textFailureMessage.service_limit",
            summary(TextFailure::ServiceLimit),
        ),
        (
            "textFailureMessage.host_refused",
            of_host(TextFailure::ServiceRefused),
        ),
        (
            "textFailureMessage.host_limit",
            of_host(TextFailure::ServiceLimit),
        ),
        (
            "textFailureMessage.host_changed",
            of_host(TextFailure::ServiceChanged),
        ),
        (
            "textFailureMessage.service_unavailable",
            transcript(TextFailure::ServiceUnavailable, None),
        ),
        (
            "textFailureMessage.service_changed",
            transcript(TextFailure::ServiceChanged, None),
        ),
        (
            "textFailureMessage.no_speech_service",
            transcript(TextFailure::NoService, None),
        ),
        (
            "textFailureMessage.no_summary_service",
            summary(TextFailure::NoService),
        ),
        (
            "textFailureMessage.daily_limit",
            transcript(TextFailure::DailyLimit, Some("${when}")),
        ),
        (
            "textFailureMessage.daily_limit_over",
            transcript(TextFailure::DailyLimit, None),
        ),
        (
            "textFailureMessage.files_missing",
            transcript(TextFailure::FilesMissing, None),
        ),
        ("textFailureMessage.too_long", summary(TextFailure::TooLong)),
        (
            "textFailureMessage.declined",
            summary(TextFailure::Declined),
        ),
        (
            "textFailureMessage.internal",
            transcript(TextFailure::Internal, None),
        ),
    ]
}
