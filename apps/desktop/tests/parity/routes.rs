//! Which routes of the server the two clients call.

use std::collections::BTreeSet;

use super::clients;
use super::text::{Token, shape};

const TABLE: &str = include_str!("../../../../crates/protocol/src/lib.rs");
const WEB: &str = include_str!("../../../web/src/api.ts");
const APP: &str = include_str!("../../src/api.rs");

/// As the table of the protocol names them, such as `GET /rooms/{room_id}`.
pub type Routes = BTreeSet<String>;

pub fn of_the_web() -> Routes {
    // What the functions there are made of. Each of them has the address from whoever calls it.
    let parts = ["send", "json", "done", "admitted", "room", "invited"];
    let is_part = |function: &str| {
        let words = function.split(|letter: char| !letter.is_ascii_alphanumeric());
        let mut words = words.skip_while(|word| !["const", "function"].contains(word));
        parts.contains(&words.nth(1).unwrap_or_default())
    };
    let functions = functions_of_the_web().into_iter();
    let reaching = functions.filter(|function| !is_part(function) && reaches_the_server(function));
    reaching.map(|function| web_call(&function)).collect()
}

/// Everything that begins at the edge of the file, up to the next.
fn functions_of_the_web() -> Vec<String> {
    let mut functions = Vec::<String>::new();
    let lines = WEB
        .lines()
        .filter(|line| !line.trim_start().starts_with(['/', '*']));
    for line in lines {
        if line.starts_with(|letter: char| letter.is_ascii_alphabetic()) {
            functions.push(String::new());
        }
        if let Some(function) = functions.last_mut() {
            function.push_str(line);
            function.push('\n');
        }
    }
    functions
}

/// By its address, or by one of the functions that ask.
fn reaches_the_server(function: &str) -> bool {
    let signs = [
        "/api",
        "room(",
        "invited(",
        "send(",
        "json<",
        "done(",
        "admitted(",
        "fetch(",
    ];
    signs.iter().any(|sign| function.contains(sign))
}

/// All that asks the server has to stand in `api.ts`. Otherwise it would be missing here.
#[test]
fn nothing_else_on_the_web_asks_the_server() {
    let ways = ["fetch", "XMLHttpRequest", "sendBeacon", "EventSource"];
    let mut others = Vec::new();
    for (path, tokens) in &clients::WEB.files {
        // The page that is recorded asks for the time.
        if path == "api.ts" || path.starts_with("egress/") {
            continue;
        }
        let asks = |token: &Token| match token {
            Token::Name(name) => ways.contains(&name.rsplit('.').next().unwrap_or_default()),
            Token::Text(text) => shape(text).starts_with("/api/"),
            Token::Sign(_) => false,
        };
        if tokens.iter().any(asks) {
            others.push(path);
        }
    }
    assert!(others.is_empty(), "they do not use api.ts: {others:?}");
}

pub fn of_the_app() -> Routes {
    let functions = APP.split("\n    }\n");
    let reaching = functions.filter(|function| {
        let is_part = ["fn request(", "fn url(", "fn texts("]
            .iter()
            .any(|part| function.contains(part));
        !is_part
            && ["self.request(", "self.url(", "self.texts("]
                .iter()
                .any(|call| function.contains(call))
    });
    reaching.map(app_call).collect()
}

/// `json<Meeting>(room(roomId, "/invite"), post())` is `POST /rooms/{room_id}/invite`.
fn web_call(function: &str) -> String {
    let addresses = ["/api", "room(", "invited("];
    let addresses: usize = addresses
        .map(|sign| function.matches(sign).count())
        .iter()
        .sum();
    assert_eq!(addresses, 1, "one address for each function: {function}");
    let path = if let Some((_, rest)) = function.split_once("/api") {
        rest.split(['"', '`', '?']).next().unwrap().to_owned()
    } else {
        let (base, rest) = match function.split_once("room(") {
            Some((_, rest)) => ("/rooms/{}", rest),
            None => {
                let (_, rest) = function.split_once("invited(").expect(function);
                ("/invites/{}", rest)
            }
        };
        // After the id comes what belongs to it, if anything does.
        let (id, rest) = rest.split_at(rest.find([',', ')']).expect(function));
        let is_name = |letter: char| letter.is_ascii_alphanumeric();
        assert!(id.chars().all(is_name), "not an id: {function}");
        let rest = match rest.strip_prefix(", ") {
            Some(rest) => rest[1..].split(['"', '`']).next().unwrap(),
            None => "",
        };
        format!("{base}{rest}")
    };
    let is = |method: &str| {
        let call = format!(" {}(", method.to_lowercase());
        let word = format!("method: \"{method}\"");
        [call, word].iter().any(|sign| function.contains(sign))
    };
    let method = ["POST", "PUT", "DELETE"]
        .into_iter()
        .find(|method| is(method));
    named(method.unwrap_or("GET"), &path)
}

/// `self.request(Method::POST, &["rooms", &room.0, "invite"])` is the same. `self.texts(Method::POST, of, &["summary"])`
/// begins at the recording.
fn app_call(function: &str) -> String {
    let method = ["POST", "PUT", "DELETE"].into_iter().find(|method| {
        let own = format!("self.http.{}(", method.to_lowercase());
        function.contains(&format!("Method::{method}")) || function.contains(&own)
    });
    let list = function
        .match_indices('[')
        .map(|(at, _)| &function[at + 1..])
        .find(|list| list.starts_with('"'))
        .expect(function);
    let parts = list.split(']').next().unwrap().split(',');
    let rest: String = parts
        .map(|part| match part.trim().strip_prefix('"') {
            Some(word) => format!("/{}", word.trim_end_matches('"')),
            None => "/{}".to_owned(),
        })
        .collect();
    let of_a_recording = match function.contains("self.texts(") {
        true => "/rooms/{}/recordings/{}",
        false => "",
    };
    named(method.unwrap_or("GET"), &format!("{of_a_recording}{rest}"))
}

/// Finds it in the table, whatever is filled in. So nothing that was read wrongly goes on from here.
fn named(method: &str, path: &str) -> String {
    let shape = |path: &str| -> Vec<String> {
        let parts = path.split('/').map(|part| match part.contains('{') {
            true => "{}".to_owned(),
            false => part.to_owned(),
        });
        parts.collect()
    };
    let known = TABLE
        .lines()
        .filter_map(|line| line.strip_prefix("//! | `")?.split('`').next());
    known
        .filter_map(|route| route.split_once(' '))
        .find(|(its_method, its_path)| *its_method == method && shape(its_path) == shape(path))
        .map(|(method, path)| format!("{method} {path}"))
        .unwrap_or_else(|| panic!("the protocol has no {method} {path}"))
}
