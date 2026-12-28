//! Coming in: guest entry, asking, being let in and coming back, with a fake media server.

use std::time::Duration;

use clowdermeet_protocol::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

mod support;
use support::fakes::*;

const LET_IN: EntryAnswer = EntryAnswer::LetIn {
    recording_active: false,
};

type Refused<'a> = (u16, &'a str);
const MUST_ASK: Refused<'_> = (403, "must_ask");
const ENTRY_CLOSED: Refused<'_> = (403, "entry_closed");
const NOT_NEEDED: Refused<'_> = (409, "conflict");
const FULL: Refused<'_> = (409, "waiting_full");
const NOT_FOUND: Refused<'_> = (404, "not_found");
const INVALID: Refused<'_> = (400, "invalid_request");

fn why((status, value): &(StatusCode, Value)) -> Refused<'_> {
    (status.as_u16(), value["code"].as_str().unwrap_or(""))
}

/// A meeting seen from outside, with the link that somebody has.
struct Door<'a> {
    server: &'a Server,
    invite: InviteToken,
}

impl<'a> Door<'a> {
    fn of(server: &'a Server, room: &Room) -> Self {
        let invite = room.invite.clone();
        Self { server, invite }
    }

    async fn call(&self, rest: &str, who: impl Into<Caller>, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/invites/{}/{rest}", self.invite.0);
        self.server.call(Method::POST, &path, who, Some(body)).await
    }

    async fn try_to_ask(&self, who: impl Into<Caller>, name: &str) -> (StatusCode, Value) {
        let body = json!({ "display_name": name });
        self.call("requests", who, body).await
    }

    async fn ask(&self, who: impl Into<Caller>, name: &str) -> RequestToken {
        let (status, value) = self.try_to_ask(who, name).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let created: EntryRequestCreated = serde_json::from_value(value).unwrap();
        created.request
    }

    async fn check(&self, who: impl Into<Caller>, request: &RequestToken) -> EntryAnswer {
        let body = json!({ "request": request });
        let (status, value) = self.call("requests/check", who, body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        serde_json::from_value(value).unwrap()
    }

    async fn withdraw(&self, request: &RequestToken) {
        let body = json!({ "request": request });
        let (status, value) = self.call("requests/withdraw", (), body).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{value}");
    }

    async fn join(
        &self,
        who: impl Into<Caller>,
        request: Option<&RequestToken>,
    ) -> (StatusCode, Value) {
        self.server.try_to_join(&self.invite, who, request).await
    }

    async fn info(&self, who: impl Into<Caller>) -> InviteInfo {
        let path = format!("/api/invites/{}", self.invite.0);
        self.server.ask(Method::GET, &path, who, None).await
    }
}

async fn waiting(server: &Server, room: &Room) -> Vec<EntryRequest> {
    let path = room.path("requests");
    let list: EntryRequestList = server.ask(Method::GET, &path, &room.host, None).await;
    let meeting = server.meeting(&room.host, &room.id).await;
    assert_eq!(
        meeting.control.unwrap().waiting as usize,
        list.requests.len()
    );
    list.requests
}

async fn names(server: &Server, room: &Room) -> Vec<String> {
    let requests = waiting(server, room).await;
    requests
        .into_iter()
        .map(|request| request.display_name)
        .collect()
}

async fn answer(
    server: &Server,
    room: &Room,
    who: &InCall,
    requests: &[EntryRequestId],
    let_in: bool,
) -> Vec<EntryRequest> {
    let body = json!({"requests": requests, "let_in": let_in});
    let path = room.path("requests/answer");
    let list: EntryRequestList = server.ask(Method::POST, &path, who, Some(body)).await;
    list.requests
}

/// Lets in, or refuses, everybody who waits.
async fn answer_all(server: &Server, room: &Room, let_in: bool) {
    let ids: Vec<_> = (waiting(server, room).await.into_iter())
        .map(|request| request.id)
        .collect();
    assert!(!ids.is_empty(), "nobody waits");
    let left = answer(server, room, &room.host, &ids, let_in).await;
    assert_eq!(left, []);
}

/// A meeting with everybody inside, where guests from now on have to ask.
async fn asking() -> (Server, Room) {
    let server = server().await;
    let room = server.room().await;
    server.set_guest_entry(&room, "ask").await;
    (server, room)
}

fn joined(answer: (StatusCode, Value)) -> JoinResponse {
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    serde_json::from_value(answer.1).unwrap()
}

#[tokio::test]
async fn nobody_gets_anything_before_being_let_in() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let stranger = server.account().await;
    let participants = "select count(*) from participants";
    let before = (server.media.calls(), server.count(participants).await);
    let mut answers = Vec::new();
    for guest_entry in ["ask", "closed"] {
        server
            .sql(&format!("update rooms set guest_entry = '{guest_entry}'"))
            .await;
        for who in [Caller::default(), (&stranger).into(), room.guest.session()] {
            let asked = door.try_to_ask(&who, "参加者F").await;
            let made_up = RequestToken("made up".into());
            let request = asked.1["request"].as_str().map(|r| RequestToken(r.into()));
            let request = request.unwrap_or(made_up);
            let body = json!({ "request": request });
            answers.push(door.call("requests/check", &who, body).await.1);
            let refused = door.join(&who, Some(&request)).await;
            let expected = if guest_entry == "ask" {
                MUST_ASK
            } else {
                ENTRY_CLOSED
            };
            assert_eq!(why(&refused), expected);
            answers.extend([asked.1, refused.1, door.join(&who, None).await.1]);
        }
    }
    for value in answers {
        let text = value.to_string();
        assert!(!text.contains("token") && !text.contains("eyJ"), "{text}");
    }
    let after = (server.media.calls(), server.count(participants).await);
    assert_eq!(after, before);
}

#[tokio::test]
async fn the_way_in() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let request = door.ask((), "参加者E").await;
    assert_eq!(door.check((), &request).await, EntryAnswer::Waiting);
    assert_eq!(why(&door.join((), Some(&request)).await), MUST_ASK);
    let list = waiting(&server, &room).await;
    let [entry] = &list[..] else {
        panic!("{list:?}")
    };
    assert_eq!(
        (&*entry.display_name, &entry.account_name),
        ("参加者E", &None)
    );
    let now = UnixMillis::from(std::time::SystemTime::now()).0;
    assert!(entry.asked_at.0.abs_diff(now) < 60_000);
    // The co-host answers too.
    let left = answer(
        &server,
        &room,
        &room.co_host,
        std::slice::from_ref(&entry.id),
        true,
    )
    .await;
    assert_eq!(left, []);
    assert_eq!(door.check((), &request).await, LET_IN);
    server.put(&room.host, "audio").await;
    let recorded = EntryAnswer::LetIn {
        recording_active: true,
    };
    assert_eq!(door.check((), &request).await, recorded);

    // `join` says "Someone". The host has decided about another name.
    let guest = joined(door.join((), Some(&request)).await);
    assert_eq!(guest.role, Role::Guest);
    let name = format!(
        "select count(*) from participants where id = '{}' and display_name = '参加者E'",
        guest.participant_id
    );
    assert_eq!(server.count(&name).await, 1);
    assert_eq!(
        why(&door.join((), Some(&request)).await),
        MUST_ASK,
        "it was used"
    );
    assert_eq!(door.check((), &request).await, EntryAnswer::Ended);
}

#[tokio::test]
async fn guest_entry_decides_who_has_to_ask() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let made_up = RequestToken("made up".into());
    let everybody = [
        room.host.login(),
        room.co_host.login(),
        room.invited.login(),
    ];
    server.set_guest_entry(&room, "open").await;
    for who in everybody.iter().chain([&Caller::default()]) {
        assert_eq!(why(&door.try_to_ask(who, "N").await), NOT_NEEDED);
        assert_eq!(door.check(who, &made_up).await, LET_IN);
    }
    server.set_guest_entry(&room, "closed").await;
    for who in &everybody {
        assert_eq!(why(&door.try_to_ask(who, "N").await), NOT_NEEDED);
        assert_eq!(door.check(who, &made_up).await, LET_IN);
    }
    assert_eq!(why(&door.try_to_ask((), "N").await), ENTRY_CLOSED);
    assert_eq!(door.check((), &made_up).await, EntryAnswer::Closed);
}

#[tokio::test]
async fn whoever_was_refused_can_ask_again() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let first = door.ask((), "参加者E").await;
    let before = waiting(&server, &room).await.remove(0);
    answer_all(&server, &room, false).await;
    assert_eq!(door.check((), &first).await, EntryAnswer::Refused);
    assert_eq!(why(&door.join((), Some(&first)).await), MUST_ASK);
    let second = door.ask((), "参加者E").await;
    let after = waiting(&server, &room).await.remove(0);
    assert_ne!(after.id, before.id);
    assert_eq!(door.check((), &second).await, EntryAnswer::Waiting);
    assert_eq!(door.check((), &first).await, EntryAnswer::Refused);
}

#[tokio::test]
async fn a_request_is_for_one_meeting() {
    let (server, room) = asking().await;
    let other = server.room().await;
    server.set_guest_entry(&other, "ask").await;
    let (here, there) = (Door::of(&server, &room), Door::of(&server, &other));
    let request = here.ask((), "参加者E").await;
    let ids = [waiting(&server, &room).await.remove(0).id];
    answer(&server, &other, &other.host, &ids, true).await;
    assert_eq!(here.check((), &request).await, EntryAnswer::Waiting);
    answer(&server, &other, &other.host, &ids, false).await;
    there.withdraw(&request).await;
    assert_eq!(here.check((), &request).await, EntryAnswer::Waiting);

    answer(&server, &room, &room.host, &ids, true).await;
    assert_eq!(why(&there.join((), Some(&request)).await), MUST_ASK);
    assert_eq!(there.check((), &request).await, EntryAnswer::Ended);
    // Trying it at the wrong door does not use it up.
    joined(here.join((), Some(&request)).await);
}

#[tokio::test]
async fn several_are_answered_at_once() {
    let (server, room) = asking().await;
    let other = server.room().await;
    server.set_guest_entry(&other, "ask").await;
    let door = Door::of(&server, &room);
    let elsewhere = Door::of(&server, &other).ask((), "参加者F").await;
    let foreign = waiting(&server, &other).await.remove(0).id;
    let mut requests = Vec::new();
    for name in ["参加者A", "参加者B", "参加者C"] {
        requests.push(door.ask((), name).await);
    }
    let list = waiting(&server, &room).await;
    let shown: Vec<_> = list.iter().map(|request| &*request.display_name).collect();
    assert_eq!(shown, ["参加者A", "参加者B", "参加者C"]);
    let id = |n: usize| list[n].id.clone();
    let left = answer(&server, &room, &room.host, &[id(0)], false).await;
    assert_eq!(left.len(), 2);
    // One that has its answer already, a made-up one and one of another meeting are skipped.
    let made_up = EntryRequestId("made up".into());
    let ids = [id(0), made_up, foreign, id(1), id(1)];
    let left = answer(&server, &room, &room.host, &ids, true).await;
    assert_eq!(left, [list[2].clone()]);
    let found = [
        door.check((), &requests[0]).await,
        door.check((), &requests[1]).await,
        door.check((), &requests[2]).await,
        Door::of(&server, &other).check((), &elsewhere).await,
    ];
    let expected = [
        EntryAnswer::Refused,
        LET_IN,
        EntryAnswer::Waiting,
        EntryAnswer::Waiting,
    ];
    assert_eq!(found, expected);

    // Host and co-host at the same moment: the first answer counts, for all of them.
    for round in 0..10 {
        server.sql("delete from entry_requests").await;
        let requests = [door.ask((), "参加者A").await, door.ask((), "参加者B").await];
        let ids: Vec<_> = waiting(&server, &room)
            .await
            .into_iter()
            .map(|r| r.id)
            .collect();
        tokio::join!(
            answer(&server, &room, &room.host, &ids, true),
            answer(&server, &room, &room.co_host, &ids, false),
        );
        let (a, b) = (
            door.check((), &requests[0]).await,
            door.check((), &requests[1]).await,
        );
        assert_eq!(a, b, "round {round}");
        assert!(
            a == LET_IN || a == EntryAnswer::Refused,
            "round {round}: {a:?}"
        );
    }
}

#[tokio::test]
async fn a_request_that_nobody_answers_ends() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let request = door.ask((), "参加者E").await;
    let earlier = async |column: &str, minutes: u32| {
        let change =
            format!("update entry_requests set {column} = {column} - interval '{minutes} minutes'");
        server.sql(&change).await;
    };
    // A sign of life every now and then keeps it, but only for an hour.
    for _ in 0..3 {
        earlier("seen_at", 1).await;
        assert_eq!(waiting(&server, &room).await.len(), 1);
        assert_eq!(door.check((), &request).await, EntryAnswer::Waiting);
    }
    earlier("asked_at", 59).await;
    assert_eq!(door.check((), &request).await, EntryAnswer::Waiting);
    earlier("asked_at", 1).await;
    assert_eq!(waiting(&server, &room).await, []);
    assert_eq!(door.check((), &request).await, EntryAnswer::Ended);

    let silent = door.ask((), "参加者E").await;
    let ids = [waiting(&server, &room).await.remove(0).id];
    earlier("seen_at", 2).await;
    assert_eq!(waiting(&server, &room).await, []);
    // Answering it now changes nothing, and neither does a late sign of life.
    answer(&server, &room, &room.host, &ids, true).await;
    assert_eq!(door.check((), &silent).await, EntryAnswer::Ended);
    assert_eq!(door.check((), &silent).await, EntryAnswer::Ended);

    // Let in, but they do not come.
    for (minutes, expected) in [(9, LET_IN), (10, EntryAnswer::Ended)] {
        let request = door.ask((), "参加者E").await;
        answer_all(&server, &room, true).await;
        earlier("decided_at", minutes).await;
        assert_eq!(door.check((), &request).await, expected);
        let answer = door.join((), Some(&request)).await;
        let expected = if minutes == 9 { (200, "") } else { MUST_ASK };
        assert_eq!(why(&answer), expected);
    }
}

#[tokio::test]
async fn opening_the_meeting_lets_everybody_in_who_waits() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let requests = [door.ask((), "参加者E").await, door.ask((), "参加者F").await];
    server.set_guest_entry(&room, "open").await;
    assert_eq!(waiting(&server, &room).await, []);
    server.set_guest_entry(&room, "ask").await;
    for request in &requests {
        assert_eq!(door.check((), request).await, LET_IN);
        joined(door.join((), Some(request)).await);
    }
    assert_eq!(why(&door.join((), None).await), MUST_ASK);
}

#[tokio::test]
async fn a_request_that_is_taken_back_at_this_moment_is_not_let_in() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let given_up = "update entry_requests set state = 'taken_back', decided_at = now()";
    for opens in [true, false] {
        let request = door.ask((), "参加者E").await;
        let ids = [waiting(&server, &room).await.remove(0).id];
        let let_in = async {
            if opens {
                server.set_guest_entry(&room, "open").await;
            } else {
                answer(&server, &room, &room.host, &ids, true).await;
            }
        };
        let row = ("entry_requests", &*ids[0].0);
        server.overtake(row, given_up, let_in).await;
        server.set_guest_entry(&room, "ask").await;
        assert_eq!(door.check((), &request).await, EntryAnswer::Ended);
        assert_eq!(why(&door.join((), Some(&request)).await), MUST_ASK);
    }
}

#[tokio::test]
async fn closing_the_meeting_ends_all_requests() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let let_in = door.ask((), "参加者E").await;
    answer_all(&server, &room, true).await;
    let waits = door.ask((), "参加者F").await;
    server.set_guest_entry(&room, "closed").await;
    for request in [&let_in, &waits] {
        assert_eq!(door.check((), request).await, EntryAnswer::Closed);
        assert_eq!(why(&door.join((), Some(request)).await), ENTRY_CLOSED);
    }
    server.set_guest_entry(&room, "ask").await;
    for request in [&let_in, &waits] {
        assert_eq!(door.check((), request).await, EntryAnswer::Ended);
        assert_eq!(why(&door.join((), Some(request)).await), MUST_ASK);
    }
}

#[tokio::test]
async fn closing_at_the_moment_at_which_somebody_joins() {
    let server = server().await;
    let room = server.room().await;
    let door = Door::of(&server, &room);
    let count = async || server.count("select count(*) from participants").await;
    let (mut inside, mut outside) = (0, 0);
    for n in 0..40 {
        server.set_guest_entry(&room, "open").await;
        let before = count().await;
        let two = async { tokio::join!(door.join((), None), door.join((), None)) };
        let close = server.set_guest_entry(&room, "closed");
        let ((first, second), ()) = at_the_same_moment(n, two, close).await;
        let mut new = 0;
        for answer in [first, second] {
            match why(&answer) {
                (200, _) => new += 1,
                ENTRY_CLOSED => outside += 1,
                other => panic!("{other:?}"),
            }
        }
        // Whoever was refused is not a participant either.
        assert_eq!(count().await, before + new, "round {n}");
        assert_eq!(why(&door.join((), None).await), ENTRY_CLOSED);
        inside += new;
    }
    assert!(
        inside > 0 && outside > 0,
        "{inside} came in, {outside} did not"
    );
}

#[tokio::test]
async fn joining_is_decided_when_it_happens() {
    let server = server().await;
    let room = server.room().await;
    let door = Door::of(&server, &room);
    let (row, invited) = (
        ("rooms", &*room.id.0),
        room.invited.account.as_ref().unwrap(),
    );
    let people = "select count(*) from participants";
    let before = server.count(people).await;
    for (guest_entry, expected) in [("ask", MUST_ASK), ("closed", ENTRY_CLOSED)] {
        let change = format!("update rooms set guest_entry = '{guest_entry}'");
        let answer = server.overtake(row, &change, door.join((), None)).await;
        assert_eq!(why(&answer), expected);
        server.set_guest_entry(&room, "open").await;
    }
    server.set_guest_entry(&room, "ask").await;
    let request = door.ask((), "参加者E").await;
    answer_all(&server, &room, true).await;
    let change = "update entry_requests set state = 'taken_back'";
    let join = door.join((), Some(&request));
    assert_eq!(why(&server.overtake(row, change, join).await), MUST_ASK);
    let join = door.join(invited, None);
    let answer = server.overtake(row, "delete from invited", join).await;
    assert_eq!(why(&answer), MUST_ASK);
    server.set_guest_entry(&room, "open").await;
    let change = "update rooms set invite = 'another'";
    let answer = server.overtake(row, change, door.join((), None)).await;
    assert_eq!(why(&answer), NOT_FOUND);
    assert_eq!(server.count(people).await, before);
}

#[tokio::test]
async fn nobody_who_is_inside_is_touched() {
    let server = server().await;
    let room = server.room().await;
    for guest_entry in ["closed", "ask", "open", "closed"] {
        let body = json!({ "guest_entry": guest_entry });
        let path = room.path("guest-entry");
        // The co-host may do this too.
        let meeting: Meeting = server
            .ask(Method::PUT, &path, &room.co_host, Some(body))
            .await;
        let control = meeting.control.unwrap();
        assert_eq!(json!(control.guest_entry), json!(guest_entry));
        server.some_rounds().await;
        for who in room.everybody() {
            assert!(server.media.is_there(who));
            let back = joined(server.rejoin(who, &room.id).await);
            assert_eq!(
                (back.role, back.participant_id),
                (who.role, who.participant_id.clone())
            );
        }
    }
    assert_eq!(server.media.removed.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn a_guest_who_was_away_for_long_is_somebody_new() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    server.set_guest_entry(&room, "open").await;
    server.allow(&room.host, RecordingAccess::Everyone).await;
    let never_connected = server.join(&room.invite, ()).await;
    server.set_guest_entry(&room, "ask").await;
    let request = door.ask((), "参加者E").await;
    answer_all(&server, &room, true).await;
    let was_let_in = joined(door.join((), Some(&request)).await);
    server.media.connect(&was_let_in);
    let guests = [&room.guest.joined, &never_connected, &was_let_in];
    server.media.everybody_leaves();

    let away = async |minutes: u32| {
        let change =
            format!("update participants set seen_at = now() - interval '{minutes} minutes'");
        server.sql(&change).await;
    };
    let with_login = "select count(*) from participants where login is not null";
    let stranger = server.account().await;
    away(9).await;
    for guest in guests {
        joined(server.rejoin(guest, &room.id).await);
    }
    away(11).await;
    for (guest_entry, expected) in [("ask", MUST_ASK), ("closed", ENTRY_CLOSED)] {
        server.set_guest_entry(&room, guest_entry).await;
        let calls = server.media.calls();
        for guest in guests {
            for _ in 0..3 {
                assert_eq!(why(&server.rejoin(guest, &room.id).await), expected);
            }
            let known = Caller {
                login: Some(stranger.login.clone()),
                ..guest.into()
            };
            assert_eq!(why(&server.rejoin(known, &room.id).await), expected);
            assert_eq!(server.count(with_login).await, 3);
            // It took nothing away either.
            let list = server
                .call(Method::GET, &room.path("recordings"), guest, None)
                .await;
            assert_eq!(list.0, StatusCode::OK);
        }
        assert_eq!(server.media.calls(), calls);
    }

    // Everybody else comes back with their login after a day, and without it they are at the door too.
    away(20 * 60).await;
    for who in [&room.host, &room.co_host, &room.invited] {
        assert_eq!(
            why(&server.rejoin(who.session(), &room.id).await),
            ENTRY_CLOSED
        );
        assert_eq!(server.count(with_login).await, 3);
        assert_eq!(joined(server.rejoin(who, &room.id).await).role, who.role);
    }
    server.set_guest_entry(&room, "open").await;
    away(11).await;
    for guest in guests {
        joined(server.rejoin(guest, &room.id).await);
    }
}

#[tokio::test]
async fn whoever_is_in_the_call_is_never_away() {
    let server = server().await;
    let room = server.room().await;
    server.set_guest_entry(&room, "closed").await;
    let fresh = "select count(*) from participants where seen_at > now() - interval '30 seconds'";
    for before in ["61 seconds", "1 hour"] {
        let change = format!("update participants set seen_at = now() - interval '{before}'");
        server.sql(&change).await;
        server
            .until("seen again", async || server.count(fresh).await == 4)
            .await;
        joined(server.rejoin(&room.guest, &room.id).await);
    }
    // It is written at most once a minute.
    server
        .sql("update participants set seen_at = now() - interval '40 seconds'")
        .await;
    server.some_rounds().await;
    assert_eq!(server.count(fresh).await, 0);
}

#[tokio::test]
async fn closing_at_the_moment_at_which_somebody_comes_back() {
    let server = server().await;
    let room = server.room().await;
    server.media.everybody_leaves();
    let (mut inside, mut outside) = (0, 0);
    for n in 0..40 {
        server.set_guest_entry(&room, "open").await;
        server
            .sql("update participants set seen_at = now() - interval '1 hour'")
            .await;
        let back = server.rejoin(&room.guest, &room.id);
        let close = server.set_guest_entry(&room, "closed");
        let (back, ()) = at_the_same_moment(n, back, close).await;
        match why(&back) {
            (200, _) => inside += 1,
            ENTRY_CLOSED => outside += 1,
            other => panic!("{other:?}"),
        }
    }
    assert!(
        inside > 0 && outside > 0,
        "{inside} came back, {outside} did not"
    );
}

async fn new_link(server: &Server, room: &Room) -> InviteToken {
    let meeting: Meeting = (server.ask(Method::POST, &room.path("invite"), &room.host, None)).await;
    InviteToken::from_link(&meeting.url).unwrap()
}

#[tokio::test]
async fn a_new_link_ends_all_requests() {
    let (server, room) = asking().await;
    let old = Door::of(&server, &room);
    let let_in = old.ask((), "参加者E").await;
    answer_all(&server, &room, true).await;
    let waits = old.ask((), "参加者F").await;
    let new = Door {
        invite: new_link(&server, &room).await,
        ..old
    };
    assert_eq!(waiting(&server, &room).await, []);
    let old = Door::of(&server, &room);
    for request in [&let_in, &waits] {
        let body = json!({ "request": request });
        for rest in ["requests/check", "requests/withdraw"] {
            assert_eq!(why(&old.call(rest, (), body.clone()).await), NOT_FOUND);
        }
        assert_eq!(why(&old.join((), Some(request)).await), NOT_FOUND);
        assert_eq!(new.check((), request).await, EntryAnswer::Ended);
        assert_eq!(why(&new.join((), Some(request)).await), MUST_ASK);
    }

    // Asking at the moment of the change.
    let mut room = room;
    room.invite = new.invite;
    for n in 0..40 {
        let door = Door::of(&server, &room);
        let ask = async {
            tokio::join!(
                door.try_to_ask((), "参加者A"),
                door.try_to_ask((), "参加者B"),
                door.try_to_ask((), "参加者C"),
            )
        };
        let (asked, invite) = at_the_same_moment(n, ask, new_link(&server, &room)).await;
        for answer in [&asked.0, &asked.1, &asked.2] {
            assert!([(200, ""), NOT_FOUND].contains(&why(answer)), "{answer:?}");
        }
        assert_eq!(
            server.count("select count(*) from entry_requests").await,
            0,
            "round {n}"
        );
        room.invite = invite;
    }
}

#[tokio::test]
async fn somebody_who_waits_is_invited() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    // Put on the list while they wait.
    let somebody = server.account().await;
    let request = door.ask(&somebody, "参加者E").await;
    let entry = waiting(&server, &room).await.remove(0);
    assert_eq!(
        entry.account_name.as_ref(),
        Some(&somebody.account.display_name)
    );
    let email = &somebody.account.email;
    let answer = server.invite(&room.host, &room.id, email, false).await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    assert_eq!(waiting(&server, &room).await, []);
    assert_eq!(door.check(&somebody, &request).await, LET_IN);
    let arrived = joined(door.join(&somebody, Some(&request)).await);
    assert_eq!(arrived.role, Role::Invited);

    // Asked without the login, and logged in while waiting.
    let request = door.ask((), "参加者B").await;
    assert_eq!(waiting(&server, &room).await.remove(0).account_name, None);
    let co_host = room.co_host.login();
    assert_eq!(door.check(&co_host, &request).await, LET_IN);
    assert_eq!(waiting(&server, &room).await, []);
    assert_eq!(
        joined(door.join(&co_host, Some(&request)).await).role,
        Role::CoHost
    );

    // A login that has no place here gives the name of the account to the request that is there.
    let stranger = server.account().await;
    let request = door.ask((), "参加者C").await;
    assert_eq!(door.check(&stranger, &request).await, EntryAnswer::Waiting);
    let entry = waiting(&server, &room).await.remove(0);
    assert_eq!(entry.account_name, Some(stranger.account.display_name));
}

/// Whoever stands at the door has not been there yet, so the host does not learn who has the address.
#[tokio::test]
async fn the_name_beside_an_address_waits_until_they_are_inside() {
    let server = server().await;
    let room = server.room().await;
    let guest = server.join(&room.invite, ()).await;
    server.set_guest_entry(&room, "ask").await;
    let door = Door::of(&server, &room);
    let somebody = server.account().await;
    // They are invited to another meeting of the same host.
    let list = json!({"invited": [{"email": somebody.account.email, "co_host": false}]});
    let other = server.create(room.host.somebody(), list).await;
    let shown = async || {
        let meeting = server.meeting(&room.host, &other.room_id).await;
        let mut list = meeting.control.unwrap().invited;
        list.remove(0).display_name
    };
    door.info(&somebody).await;
    assert_eq!(why(&door.join(&somebody, None).await), MUST_ASK);
    let request = door.ask(&somebody, "参加者E").await;
    assert_eq!(door.check(&somebody, &request).await, EntryAnswer::Waiting);
    assert_eq!(why(&door.join(&somebody, Some(&request)).await), MUST_ASK);
    // Nor does somebody come back who was away for too long.
    let guest = Caller {
        login: Some(somebody.login.clone()),
        ..Caller::from(&guest)
    };
    server
        .sql("update participants set seen_at = now() - interval '11 minutes'")
        .await;
    assert_eq!(why(&server.rejoin(&guest, &room.id).await), MUST_ASK);
    assert_eq!(shown().await, None);
    answer_all(&server, &room, true).await;
    assert_eq!(shown().await, None);
    joined(door.join(&somebody, Some(&request)).await);
    assert_eq!(shown().await, Some(somebody.account.display_name));
}

#[tokio::test]
async fn only_so_many_can_wait() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let mut requests = Vec::new();
    for _ in 0..20 {
        requests.push(door.ask((), "参加者E").await);
    }
    assert_eq!(why(&door.try_to_ask((), "参加者F").await), FULL);
    // One place is given back, and one is refused. Both are kept for a minute.
    door.withdraw(&requests[0]).await;
    assert_eq!(door.check((), &requests[0]).await, EntryAnswer::Ended);
    assert_eq!(names(&server, &room).await.len(), 19);
    let id = waiting(&server, &room).await.remove(0).id;
    answer(&server, &room, &room.host, &[id], false).await;
    assert_eq!(why(&door.try_to_ask((), "参加者F").await), FULL);
    let later = "update entry_requests set decided_at = now() - interval '1 minute'
        where state in ('refused', 'taken_back')";
    assert_eq!(server.sql(later).await, 2);
    door.ask((), "参加者F").await;
    door.ask((), "参加者F").await;
    assert_eq!(why(&door.try_to_ask((), "参加者F").await), FULL);
    // Letting in makes room at once.
    let id = waiting(&server, &room).await.remove(0).id;
    answer(&server, &room, &room.host, &[id], true).await;
    door.ask((), "参加者F").await;

    // Another meeting is not affected.
    let other = server.room().await;
    server.set_guest_entry(&other, "ask").await;
    Door::of(&server, &other).ask((), "参加者F").await;

    // Many at the same moment.
    server.sql("delete from entry_requests").await;
    let mut all = tokio::task::JoinSet::new();
    let url = format!("{}/api/invites/{}/requests", server.base, room.invite.0);
    for _ in 0..40 {
        let request = server
            .http
            .post(&url)
            .json(&json!({"display_name": "参加者E"}));
        all.spawn(async move { request.send().await.unwrap().status() });
    }
    let answers = all.join_all().await;
    let places = answers.iter().filter(|status| status.is_success()).count();
    assert_eq!(places, 20);
    assert!(
        answers
            .iter()
            .all(|s| s.is_success() || *s == StatusCode::CONFLICT)
    );
    assert_eq!(waiting(&server, &room).await.len(), 20);
}

#[tokio::test]
async fn one_login_has_one_request() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let somebody = server.account().await;
    let first = door.ask(&somebody, "参加者E").await;
    let second = door.ask(&somebody, "参加者F").await;
    assert_eq!(names(&server, &room).await, ["参加者F"]);
    assert_eq!(door.check(&somebody, &first).await, EntryAnswer::Ended);
    assert_eq!(door.check(&somebody, &second).await, EntryAnswer::Waiting);
    // Without a login nobody can tell.
    door.ask((), "参加者A").await;
    door.ask((), "参加者A").await;
    assert_eq!(
        names(&server, &room).await,
        ["参加者F", "参加者A", "参加者A"]
    );

    // If there is no place for a new one, the one that waits stays.
    for _ in 0..16 {
        door.ask((), "参加者B").await;
    }
    assert_eq!(why(&door.try_to_ask(&somebody, "参加者E").await), FULL);
    assert_eq!(door.check(&somebody, &second).await, EntryAnswer::Waiting);
}

#[tokio::test]
async fn a_stranger_learns_as_little_as_possible() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    server.put(&room.host, "audio").await;
    for (guest_entry, entry, recording) in [
        ("open", GuestEntry::Open, Some(true)),
        ("ask", GuestEntry::Ask, None),
        ("closed", GuestEntry::Closed, None),
    ] {
        server.set_guest_entry(&room, guest_entry).await;
        let info = door.info(()).await;
        let expected = InviteInfo {
            room_title: "Radio".into(),
            role: Role::Guest,
            entry,
            recording_active: recording,
            logged_in_as: None,
            text_services: None,
        };
        assert_eq!(info, expected);
        for who in [&room.host, &room.co_host, &room.invited] {
            let info = door.info(who.login()).await;
            let name = who.somebody().account.display_name.clone();
            assert_eq!((info.entry, info.role), (GuestEntry::Open, who.role));
            assert_eq!(
                (info.recording_active, info.logged_in_as),
                (Some(true), Some(name))
            );
        }
    }

    // Whether anybody is there who could answer is nothing to them either.
    server.set_guest_entry(&room, "ask").await;
    let request = door.ask((), "参加者E").await;
    let look = async || {
        (
            door.info(()).await,
            door.check((), &request).await,
            door.join((), None).await,
        )
    };
    let with_host = look().await;
    server.media.everybody_leaves();
    server.some_rounds().await;
    assert_eq!(look().await, with_host);
}

#[tokio::test]
async fn names_are_kept_as_they_were_typed() {
    let (server, room) = asking().await;
    let door = Door::of(&server, &room);
    let long = "あ".repeat(65);
    // The last one has letters, and nobody can see any of them.
    for name in ["", "  ", "a\nb", "a\0b", &long, "\u{200B}\u{3164} \u{2800}"] {
        assert_eq!(why(&door.try_to_ask((), name).await), INVALID, "{name:?}");
    }
    let body = json!({"name": "参加者E"});
    assert_eq!(why(&door.call("requests", (), body).await), INVALID);
    let names = [
        "<b>参加者</b>",
        "\u{202E}参加者",
        "שלום",
        "参加者E（ホスト）",
    ];
    for name in names {
        door.ask((), name).await;
    }
    let list = waiting(&server, &room).await;
    let found: Vec<_> = list.iter().map(|request| &*request.display_name).collect();
    assert_eq!(found, names);
    assert!(list.iter().all(|request| request.account_name.is_none()));
}

#[tokio::test]
async fn a_restart_forgets_no_request() {
    let (server, room) = asking().await;
    let let_in = Door::of(&server, &room).ask((), "参加者E").await;
    answer_all(&server, &room, true).await;
    let waits = Door::of(&server, &room).ask((), "参加者F").await;
    let server = server.restart().await;
    let door = Door::of(&server, &room);
    assert_eq!(door.check((), &waits).await, EntryAnswer::Waiting);
    joined(door.join((), Some(&let_in)).await);
    answer_all(&server, &room, true).await;
    joined(door.join((), Some(&waits)).await);
}

#[tokio::test]
async fn everybody_in_the_call_is_told_of_guest_entry() {
    let server = server().await;
    let room = server.room().await;
    let door = Door::of(&server, &room);
    let shown = || server.media.rooms.lock().unwrap()[&room.id].guest_entry;
    assert_eq!(room.guest.guest_entry, GuestEntry::Open);
    server.set_guest_entry(&room, "ask").await;
    assert_eq!(shown(), GuestEntry::Ask);
    assert_eq!(
        joined(server.rejoin(&room.guest, &room.id).await).guest_entry,
        GuestEntry::Ask
    );

    // The rule counts at once, also if nobody can be told yet.
    server
        .media
        .down
        .store(true, std::sync::atomic::Ordering::SeqCst);
    server.set_guest_entry(&room, "closed").await;
    assert_eq!(why(&door.join((), None).await), ENTRY_CLOSED);
    assert_eq!(shown(), GuestEntry::Ask);
    server
        .media
        .down
        .store(false, std::sync::atomic::Ordering::SeqCst);
    server
        .until("told", async || shown() == GuestEntry::Closed)
        .await;

    // Nor does a media server that never answers keep anybody waiting for long.
    server.media.stuck.lock().unwrap().insert(room.id.clone());
    let change = server.set_guest_entry(&room, "ask");
    let in_time = tokio::time::timeout(Duration::from_secs(3), change).await;
    in_time.expect("still waiting for the media server");
    assert_eq!(why(&door.join((), None).await), MUST_ASK);
}
