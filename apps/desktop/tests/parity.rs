//! Whatever people can do in the web client they can do in this app, in the same words. These tests hold the sources of
//! both against each other, so that nothing comes to one of them alone without somebody saying why.
//!
//! In `tests/parity/`:
//!
//! - `only-web.txt` and `only-app.txt`: what is on purpose in one of them only, below its reason.
//! - `screens.rs`: which files make up a screen in both, so that a sentence has to stand in the same one.
//! - `pairs.rs`, and a file for each part: sentences that both have under a name of their own, side by side, so that
//!   none can take the place of another, and nor can the names that are filled in.
//!
//! A line of a list holds a sentence with `{}` wherever something is filled in. What these tests do not see is a button
//! that has the right word and does nothing, a second one with a word that its screen has already, a sentence that no
//! screen ever shows, and the order in which things stand on a screen. `tests/ui/` and the tests of the whole system in
//! `e2e/` press the buttons.

use std::collections::{BTreeMap, BTreeSet};

#[path = "parity/clients.rs"]
mod clients;
#[path = "parity/pairs.rs"]
mod pairs;
#[path = "parity/routes.rs"]
mod routes;
#[path = "parity/screens.rs"]
mod screens;
#[path = "parity/text.rs"]
mod text;

use clients::{APP, Client, WEB, module_of_words};
use pairs::{Pair, pairs};
use screens::{APP_ELSEWHERE, FAILURES, SCREENS, Screen, WEB_ELSEWHERE};
use text::{fits, is_filled_in, shape};

/// The shapes of sentences, and the files in which they stand.
type Said = BTreeMap<String, Vec<String>>;

/// Of all the files that `paths` name.
fn said(client: &Client, paths: &[&str], skip: &[&str]) -> Said {
    let mut all = Said::new();
    for path in client.files.keys().filter(|path| is_among(path, paths)) {
        for shape in client.said_in(path, skip) {
            all.entry(shape).or_default().push(path.clone());
        }
    }
    all
}

/// A path that ends with a slash is a folder. An empty one is everything.
fn is_among(path: &str, paths: &[&str]) -> bool {
    let is_it = |wanted: &&str| match wanted.is_empty() || wanted.ends_with('/') {
        true => path.starts_with(*wanted),
        false => path == *wanted,
    };
    paths.iter().any(is_it)
}

fn web(paths: &[&str]) -> Said {
    said(&WEB, paths, &FAILURES)
}

/// Those that the app puts together differently have the shape of the web client here.
fn app(paths: &[&str]) -> Said {
    let mut all = Said::new();
    for (own, files) in said(&APP, paths, &[]) {
        let same: Vec<_> = pairs()
            .iter()
            .filter(|pair| fits(&own, &pair.app))
            .map(|pair| shape(&pair.web))
            .collect();
        let shape = match same.first() {
            Some(first) if !same.contains(&own) => first.clone(),
            _ => own,
        };
        all.entry(shape).or_default().extend(files);
    }
    all
}

fn whole_web() -> Said {
    said(&WEB, &[""], &[])
}

/// The web client without the parts for the AI participant, which stand in no screen yet. The app has them too.
fn web_for_people() -> Said {
    let mut all = whole_web();
    all.retain(|_, files| files.iter().any(|file| !file.starts_with("ui/ai/")));
    all
}

/// The lines of a list, without those that give the reason for what follows.
fn list(name: &str) -> BTreeSet<String> {
    let path = format!("{}/tests/parity/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap();
    let mut lines = BTreeSet::new();
    let mut has_reason = false;
    for line in text.lines().filter(|line| !line.is_empty()) {
        if line.starts_with("# ") {
            has_reason = true;
            continue;
        }
        assert!(has_reason, "{name}.txt gives no reason for: {line}");
        assert!(lines.insert(line.to_owned()), "twice in {name}.txt: {line}");
    }
    lines
}

/// Shows everything that is wrong at once.
#[track_caller]
fn assert_nothing(what: &str, wrong: impl IntoIterator<Item = String>) {
    let wrong: Vec<_> = wrong.into_iter().collect();
    assert!(wrong.is_empty(), "{what}:\n  {}", wrong.join("\n  "));
}

/// What the first says and the second does not.
fn only_in<'a>(one: &'a Said, other: &Said) -> impl Iterator<Item = (&'a String, &'a Vec<String>)> {
    one.iter().filter(|(shape, _)| !other.contains_key(*shape))
}

fn with_files((shape, files): (&String, &Vec<String>)) -> String {
    format!("{shape}  ({})", files.join(", "))
}

#[test]
fn whatever_the_web_client_says_the_app_says_too() {
    let (web, app, known) = (web_for_people(), app(&[""]), list("only-web"));
    let missing = only_in(&web, &app).filter(|(shape, _)| !known.contains(*shape));
    assert_nothing("the app does not say", missing.map(with_files));
}

#[test]
fn whatever_the_app_says_the_web_client_says_too() {
    let (web, app, known) = (whole_web(), app(&[""]), list("only-app"));
    let added = only_in(&app, &web).filter(|(shape, _)| !known.contains(*shape));
    assert_nothing("the web client does not say", added.map(with_files));
}

#[test]
fn both_say_it_on_the_same_screen() {
    let (only_web, only_app) = (list("only-web"), list("only-app"));
    let mut wrong = Vec::new();
    for screen in SCREENS {
        let (web, app) = (web(screen.web), app(screen.app));
        let name = screen.name;
        for (who, known, here, one, other) in [
            ("web client", &only_web, screen.only_web, &web, &app),
            ("app", &only_app, screen.only_app, &app, &web),
        ] {
            let mut alone: BTreeMap<_, _> = only_in(one, other).collect();
            alone.retain(|shape, _| !known.contains(*shape));
            for line in here {
                if alone.remove(&(*line).to_owned()).is_none() {
                    wrong.push(format!("{name}: no longer only in the {who}: {line}"));
                }
            }
            let alone = alone.into_iter().map(with_files);
            wrong.extend(alone.map(|line| format!("{name}: only in the {who}: {line}")));
        }
    }
    assert_nothing("the two differ", wrong);
}

#[test]
fn every_text_has_its_screen() {
    let paths = |of: fn(&Screen) -> &'static [&'static str], elsewhere: &'static [&'static str]| {
        let paths: Vec<&str> = SCREENS
            .iter()
            .flat_map(of)
            .chain(elsewhere)
            .copied()
            .collect();
        paths
    };
    let mut wrong = Vec::new();
    for (client, paths) in [
        (&WEB, paths(|screen| screen.web, WEB_ELSEWHERE)),
        (&APP, paths(|screen| screen.app, APP_ELSEWHERE)),
    ] {
        for path in client.files.keys() {
            if !is_among(path, &paths) && !client.said_in(path, &FAILURES).is_empty() {
                wrong.push(format!("{path} belongs to no screen"));
            }
        }
        for path in paths {
            if !client.files.keys().any(|file| is_among(file, &[path])) {
                wrong.push(format!("{path} is not there"));
            }
        }
    }
    assert_nothing("screens.rs", wrong);
}

#[test]
fn both_put_together_the_same_sentences() {
    for Pair { name, web, app } in pairs() {
        assert_eq!(app, web, "{name}");
    }
}

/// A sentence with a name has to be the same one in both, and not only one that stands on the same screen. If something
/// is filled in, it also has to be the right thing at each place.
#[test]
fn every_sentence_that_could_be_mistaken_has_its_pair() {
    let known = list("only-web");
    let paired: BTreeSet<&str> = pairs().iter().map(|pair| pair.web.as_str()).collect();
    let is_known = |text: &str| paired.contains(text) || known.contains(&shape(text));
    let named = WEB.named_texts().filter(|(_, text)| !is_known(text));
    assert_nothing(
        "in messages.ts and in no pair",
        named.map(|(name, text)| format!("{name}: {text}")),
    );

    let is_shown = |path: &str| !path.starts_with("ui/ai/") && !path.starts_with("egress/");
    let shown = WEB.texts().filter(|(path, _)| is_shown(path));
    let filled_in = shown.filter(|(_, text)| is_filled_in(&shape(text)) && !is_known(text));
    assert_nothing(
        "something is filled in, and it is in no pair",
        filled_in.map(|(path, text)| format!("{path}: {text}")),
    );

    // Otherwise a view could put one together by itself, and the pair would say nothing about it.
    let web = web_for_people();
    let in_views = APP
        .texts()
        .filter(|(path, text)| {
            let shape = shape(text);
            module_of_words(path).is_none() && is_filled_in(&shape) && web.contains_key(&shape)
        })
        .map(|(path, text)| format!("{path}: {text}"));
    assert_nothing("a function in ui/words has to say this", in_views);
}

/// One in `ui/words` alone would count as said, although nobody can read it.
#[test]
fn every_sentence_of_the_app_is_on_a_screen() {
    let (words, screens): (Vec<_>, Vec<_>) = APP
        .files
        .keys()
        .map(String::as_str)
        .partition(|path| module_of_words(path).is_some());
    let (words, screens) = (said(&APP, &words, &[]), said(&APP, &screens, &[]));
    assert_nothing("no screen shows", only_in(&words, &screens).map(with_files));
}

#[test]
fn whatever_the_web_client_calls_the_app_calls_too() {
    let (web, app, known) = (routes::of_the_web(), routes::of_the_app(), list("only-web"));
    let missing = web.difference(&app).filter(|route| !known.contains(*route));
    assert_nothing("the app does not call", missing.cloned());
}

#[test]
fn whatever_the_app_calls_the_web_client_calls_too() {
    let (web, app, known) = (routes::of_the_web(), routes::of_the_app(), list("only-app"));
    let added = app.difference(&web).filter(|route| !known.contains(*route));
    assert_nothing("the web client does not call", added.cloned());
}

#[test]
fn nothing_old_stands_in_the_lists() {
    let routes = (routes::of_the_web(), routes::of_the_app());
    let app = app(&[""]);

    let missing: BTreeSet<_> = only_in(&web_for_people(), &app)
        .map(|(shape, _)| shape.clone())
        .chain(routes.0.difference(&routes.1).cloned())
        .collect();
    let old = list("only-web")
        .into_iter()
        .filter(|line| !missing.contains(line));
    assert_nothing("no longer missing in the app", old);

    let added: BTreeSet<_> = only_in(&app, &whole_web())
        .map(|(shape, _)| shape.clone())
        .chain(routes.1.difference(&routes.0).cloned())
        .collect();
    let old = list("only-app")
        .into_iter()
        .filter(|line| !added.contains(line));
    assert_nothing("no longer only in the app", old);
}
