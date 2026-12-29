//! Sentences side by side: what the web client says, and what the app says in its place. So none can take the place of
//! another, and where something is filled in it is the right thing at the right place.
//!
//! The first is the name of the sentence in `apps/web/src/logic/messages.ts`, such as `homeText.none`. For one that
//! stands elsewhere it is the text itself as it stands there, with what it fills in. The second is what the app says,
//! made by the same function that its screens use, with the names of the web client filled in, such as
//! `words::room::requests::line("${count}")`. A sentence that a view puts together becomes a function in
//! `src/ui/words/` for that.

use std::sync::LazyLock;

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::ui::words;
use clowdermeet_protocol::{GuestEntry, RecordingAccess, Role};

use super::clients::WEB;
use super::text::is_japanese;

pub mod account;
pub mod call;
pub mod entry;
pub mod records;
pub mod registering;
pub mod services;
pub mod transcript;

pub struct Pair {
    pub name: &'static str,
    pub web: String,
    pub app: String,
}

/// Name or text on the web, and the sentence of the app.
pub type Line = (&'static str, String);

/// What stands for a number in the source of the web client can be filled in only afterwards.
const NUMBER: u32 = 77;

fn with(sentence: String, name: &str) -> String {
    sentence.replace(&NUMBER.to_string(), name)
}

pub fn pairs() -> &'static [Pair] {
    static PAIRS: LazyLock<Vec<Pair>> = LazyLock::new(|| {
        let parts = [
            general(),
            home(),
            meeting(),
            account::pairs(),
            registering::pairs(),
            entry::pairs(),
            records::pairs(),
            call::pairs(),
            transcript::pairs(),
            services::pairs(),
        ];
        let lines = parts.into_iter().flatten();
        lines.map(|(name, app)| pair(name, app)).collect()
    });
    &PAIRS
}

fn pair(name: &'static str, app: String) -> Pair {
    let web = match is_japanese(name) {
        false => WEB.named(name),
        true => {
            let is_there = WEB.texts().any(|(_, text)| text == name);
            assert!(is_there, "not on the web: {name}");
            name.to_owned()
        }
    };
    Pair { name, web, app }
}

fn general() -> Vec<Line> {
    use words::*;
    let all = [
        ("roleName.host", role_name(Role::Host)),
        ("roleName.co_host", role_name(Role::CoHost)),
        ("roleName.invited", role_name(Role::Invited)),
        ("roleName.guest", role_name(Role::Guest)),
        ("guestEntryName.open", guest_entry_name(GuestEntry::Open)),
        ("guestEntryName.ask", guest_entry_name(GuestEntry::Ask)),
        (
            "guestEntryName.closed",
            guest_entry_name(GuestEntry::Closed),
        ),
        ("guestEntryHint.open", guest_entry_hint(GuestEntry::Open)),
        ("guestEntryHint.ask", guest_entry_hint(GuestEntry::Ask)),
        (
            "guestEntryHint.closed",
            guest_entry_hint(GuestEntry::Closed),
        ),
        ("accessName.hosts", access_name(RecordingAccess::Hosts)),
        (
            "accessName.everyone",
            access_name(RecordingAccess::Everyone),
        ),
        ("pageText.loading", page::LOADING),
        ("pageText.failed", page::FAILED),
        ("pageText.forbidden.title", page::FORBIDDEN),
        ("pageText.forbidden.text", page::FORBIDDEN_TEXT),
        ("linkCopied", LINK_COPIED),
        ("linkUnusable", NO_LINK),
    ];
    // On the web the second has a name of its own, and comes behind the first.
    let of_recordings = access_hint(false);
    let of_texts = access_hint(true).replace(&of_recordings, "");
    let filled_in = [
        ("accessHints.recordings", of_recordings),
        ("accessHints.texts", of_texts),
        (
            "roleChanged",
            role_changed(Role::Guest).replace("ゲスト", "${roleName[role]}"),
        ),
        ("${label}をコピー", copy("${label}")),
    ];
    whole(all).chain(filled_in).collect()
}

/// Sentences without anything filled in.
fn whole<const COUNT: usize>(
    lines: [(&'static str, &'static str); COUNT],
) -> impl Iterator<Item = Line> {
    lines.into_iter().map(|(name, app)| (name, app.to_owned()))
}

fn home() -> Vec<Line> {
    use words::home::*;
    let all = [
        ("homeText.loading", LOADING),
        ("homeText.failed", FAILED),
        ("homeText.stale", STALE),
        ("homeText.none", NONE),
        ("homeText.joinToAnswer", JOIN_TO_ANSWER),
    ];
    let of_somebody_else = about(Role::Guest, "${host.display_name}", "${date}");
    let filled_in = [
        ("homeText.inCall", with(in_call(NUMBER), "${people}")),
        ("homeText.requests", with(requests(NUMBER), "${count}")),
        ("ホスト・${date}", about(Role::Host, "", "${date}")),
        (
            "ホスト：${host.display_name}・${roleName[role]}・${date}",
            of_somebody_else.replace("ゲスト", "${roleName[role]}"),
        ),
        ("${title}に参加する", join("${title}")),
        ("${title}の録画一覧", recordings_of("${title}")),
        ("${title}の招待リンクをコピー", copy_link_of("${title}")),
        ("${title}の設定", settings_of("${title}")),
    ];
    whole(all).chain(filled_in).collect()
}

fn meeting() -> Vec<Line> {
    use words::meeting::*;
    let all = [
        ("meetingText.aboutCreating", ABOUT_CREATING),
        ("meetingText.createFailed", CREATE_FAILED),
        ("meetingText.created", CREATED),
        ("meetingText.invitedHint", INVITED_HINT),
        ("meetingText.peopleLoading", PEOPLE_LOADING),
        ("meetingText.peopleFailed", PEOPLE_FAILED),
        ("meetingText.sameLink", SAME_LINK),
        ("meetingText.newLink.question", NEW_LINK),
        ("meetingText.newLink.text", NEW_LINK_TEXT),
        ("meetingText.hostOnly", HOST_ONLY),
        ("meetingText.changeFailed", CHANGE_FAILED),
        ("invitedText.address", INVITED_EMAIL),
        ("invitedText.add", ADD),
        ("invitedText.withMail", NO_ACCOUNT_NEEDED),
        ("invitedText.noMail", ONLY_ACCOUNTS),
        ("invitedText.choose", KNOWN_PEOPLE),
        ("invitedText.moved", HAS_MOVED),
        ("invitedText.movedAway", MOVED_PERSON),
        ("invitedText.own", OWN_ADDRESS),
        ("invitedText.already", INVITED_ALREADY),
    ];
    let unknown = Failure::AddressUnknown("${email}".to_owned());
    let filled_in = [
        ("meetingText.firstTitle", first_title("${name}")),
        // The app has these numbers from the protocol, and the web client writes them out.
        ("meetingText.invitedFull", invited_full()),
        ("meetingText.coHostsFull", co_hosts_full()),
        (
            "meetingText.linkReplaced",
            link_replaced("${when}", "${name}"),
        ),
        (
            "invitedText.notYetHere",
            not_yet_here(NUMBER as usize).replace(&NUMBER.to_string(), "${count}"),
        ),
        ("invitedText.unknown", unknown.to_string()),
        ("${name}さん", called("${name}")),
        ("${called}：共同ホスト", co_host_mark("${called}")),
        ("${called}を外す", take_off_the_list("${called}")),
    ];
    whole(all).chain(filled_in).collect()
}
