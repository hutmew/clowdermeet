//! The sources of the two clients, and what each of their files says.
//!
//! A file says the texts that stand in it, and those whose names stand in it. Such texts have their place in
//! `logic/messages.ts` on the web and in `ui/words` in the app.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::text::{Token, is_japanese, of_the_app, of_the_web, shape};

pub static WEB: LazyLock<Client> = LazyLock::new(web);
pub static APP: LazyLock<Client> = LazyLock::new(app);

pub struct Client {
    /// By its path below `src`.
    pub files: BTreeMap<String, Vec<Token>>,
    named: Named,
}

impl Client {
    /// Whatever people read in a file, by its shape. `skip` are names that count for nothing.
    pub fn said_in(&self, path: &str, skip: &[&str]) -> BTreeSet<String> {
        let mut said = BTreeSet::new();
        // As if all that they mean were said already.
        let mut seen: BTreeSet<&str> = self.named.below(skip).collect();
        for token in &self.files[path] {
            match token {
                Token::Text(text) => {
                    said.insert(shape(text));
                }
                Token::Name(name) => self.named.meant_by(name, &mut seen, &mut said),
                Token::Sign(_) => {}
            }
        }
        said.retain(|shape| is_japanese(shape));
        said
    }

    /// Every text as it stands there, with its file.
    pub fn texts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files.iter().flat_map(|(path, tokens)| {
            tokens.iter().filter_map(|token| match token {
                Token::Text(text) if is_japanese(&shape(text)) => {
                    Some((path.as_str(), text.as_str()))
                }
                _ => None,
            })
        })
    }

    /// The one text that has this name in `messages.ts`.
    pub fn named(&self, name: &str) -> String {
        let entry = self.named.entries.get(&format!("messages.{name}"));
        let entry = entry.unwrap_or_else(|| panic!("nothing has the name {name}"));
        let own = |entry: &Entry| match entry.texts.as_slice() {
            [text] => Some(text.clone()),
            _ => None,
        };
        // Some stand for another one: `must_ask` of `apiMessage` is `entryText.mustAsk`.
        let text = own(entry).or_else(|| match entry.names.as_slice() {
            [other] => own(self.named.entries.get(other)?),
            _ => None,
        });
        text.unwrap_or_else(|| panic!("{name} is not one text"))
    }

    /// All that have a name, with it.
    pub fn named_texts(&self) -> impl Iterator<Item = (&str, &str)> {
        let entries = self.named.entries.iter();
        entries.flat_map(|(name, entry)| {
            let texts = entry.texts.iter();
            texts.map(move |text| (name.as_str(), text.as_str()))
        })
    }
}

/// Texts that several files share.
struct Named {
    entries: BTreeMap<String, Entry>,
    /// What stands between the parts of a name.
    joint: &'static str,
}

#[derive(Default)]
struct Entry {
    texts: Vec<String>,
    /// Others that it uses.
    names: Vec<String>,
}

/// On the web `roleName` alone means all the texts below it, because which one is wanted shows only when the program runs.
/// In the app that would be a module, which means nothing by itself.
fn is_below(joint: &str, name: &str, key: &str) -> bool {
    let rest = key.strip_prefix(name);
    rest.is_some_and(|rest| rest.is_empty() || joint == "." && rest.starts_with('.'))
}

impl Named {
    fn new(entries: BTreeMap<String, Entry>, joint: &'static str) -> Self {
        let mut named = Self { entries, joint };
        let mut entries = std::mem::take(&mut named.entries);
        let known: BTreeSet<String> = entries.keys().cloned().collect();
        named.entries = known
            .iter()
            .map(|key| (key.clone(), Entry::default()))
            .collect();
        for entry in entries.values_mut() {
            let names = entry.names.iter().filter_map(|name| named.known(name));
            entry.names = names.map(ToOwned::to_owned).collect();
        }
        named.entries = entries;
        named
    }

    /// All that these names mean by themselves.
    fn below(&self, names: &[&str]) -> impl Iterator<Item = &str> {
        let keys = self.entries.keys().map(String::as_str);
        keys.filter(|key| names.iter().any(|name| is_below(self.joint, name, key)))
    }

    /// The longest beginning of it that is a name here: `messages.linkCopied` of `messages.linkCopied.length`. A file
    /// alone is none.
    fn known<'a>(&self, name: &'a str) -> Option<&'a str> {
        let ends = name.rmatch_indices(self.joint).map(|(at, _)| at);
        let parts = [name.len()].into_iter().chain(ends).map(|end| &name[..end]);
        let mut parts = parts.filter(|part| part.contains(self.joint));
        parts.find(|part| self.below(&[*part]).next().is_some())
    }

    /// With all that they lead to.
    fn meant_by<'a>(
        &'a self,
        name: &str,
        seen: &mut BTreeSet<&'a str>,
        said: &mut BTreeSet<String>,
    ) {
        let Some(name) = self.known(name) else {
            return;
        };
        for (key, entry) in &self.entries {
            if is_below(self.joint, name, key) && seen.insert(key) {
                said.extend(entry.texts.iter().map(|text| shape(text)));
                for name in &entry.names {
                    self.meant_by(name, seen, said);
                }
            }
        }
    }
}

/// Without the pictures of the design with their samples, and without the tests.
fn web() -> Client {
    let is_read = |path: &str| {
        let left_out = ["gallery", "generated", ".test.", "sample"];
        (path.ends_with(".ts") || path.ends_with(".tsx"))
            && !left_out.iter().any(|part| path.contains(part))
    };
    let files = read("../web/src", is_read, |source| {
        with_parts(with_imported_names(of_the_web(source)))
    });
    let mut entries = BTreeMap::new();
    for (path, tokens) in &files {
        let module = path
            .strip_prefix("logic/")
            .and_then(|path| path.strip_suffix(".ts"));
        if let Some(module) = module {
            entries.extend(of_logic(module, tokens));
        }
    }
    let known: BTreeSet<String> = entries.keys().cloned().collect();
    for (key, entry) in &mut entries {
        let (module, _) = key.split_once('.').unwrap();
        for name in &mut entry.names {
            let own = format!("{module}.{name}");
            if known.iter().any(|key| is_below(".", &own, key)) {
                *name = own;
            }
        }
    }
    Client {
        files,
        named: Named::new(entries, "."),
    }
}

/// Without the `import` lines. What comes from `logic/` has its file in its name: `messages.homeText.none`.
fn with_imported_names(tokens: Vec<Token>) -> Vec<Token> {
    let mut kept = Vec::new();
    let mut imported = BTreeMap::new();
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        // `import("./page")` is a call.
        let is_import = token == Token::Name("import".into());
        if !is_import || tokens.peek() == Some(&Token::Sign('(')) {
            kept.push(token);
            continue;
        }
        let line: Vec<Token> = tokens
            .by_ref()
            .take_while(|token| *token != Token::Sign(';'))
            .collect();
        let Some(Token::Text(from)) = line.last() else {
            continue;
        };
        let module = match from.rsplit_once('/') {
            Some((folder, module)) if folder == "." || folder.ends_with("logic") => module,
            _ => continue,
        };
        for names in line.split(|token| *token == Token::Sign(',')) {
            let mut names = names.iter().filter_map(|token| match token {
                Token::Name(name) if !["type", "as", "from"].contains(&name.as_str()) => Some(name),
                _ => None,
            });
            if let Some(name) = names.next() {
                let own_name = names.next().unwrap_or(name);
                imported.insert(own_name.clone(), format!("{module}.{name}"));
            }
        }
    }
    for token in &mut kept {
        if let Token::Name(name) = token {
            let first = name.split('.').next().unwrap_or_default();
            if let Some(whole) = imported.get(first) {
                *name = format!("{whole}{}", &name[first.len()..]);
            }
        }
    }
    kept
}

/// `const { none } = homeText;` stands for `homeText.none` alone, and not for all that is below `homeText`.
fn with_parts(tokens: Vec<Token>) -> Vec<Token> {
    let is_plain = |token: &Token| matches!(token, Token::Name(_) | Token::Sign(',' | ':'));
    let mut kept: Vec<Token> = Vec::new();
    for token in tokens {
        let Token::Name(of) = &token else {
            kept.push(token);
            continue;
        };
        let parts = match kept.as_slice() {
            [before @ .., Token::Sign('}'), Token::Sign('=')] => before
                .iter()
                .rposition(|token| *token == Token::Sign('{'))
                .map(|start| (start, &before[start + 1..])),
            _ => None,
        };
        let Some((start, parts)) = parts.filter(|(_, parts)| parts.iter().all(is_plain)) else {
            kept.push(token);
            continue;
        };
        // Behind a name there can be another one for it.
        let parts: Vec<Token> = parts
            .split(|token| *token == Token::Sign(','))
            .filter_map(|part| match part.first() {
                Some(Token::Name(part)) => Some(Token::Name(format!("{of}.{part}"))),
                _ => None,
            })
            .collect();
        kept.truncate(start);
        for part in parts {
            kept.extend([Token::Sign('('), part, Token::Sign(')')]);
        }
    }
    kept
}

/// `messages.homeText.none`, `messages.apiMessage.conflict` and so on, by where a text stands in the file.
fn of_logic(module: &str, tokens: &[Token]) -> BTreeMap<String, Entry> {
    let mut entries = BTreeMap::<String, Entry>::new();
    // The brackets around a place, with the name of what each belongs to.
    let mut around: Vec<(char, Option<&str>)> = Vec::new();
    let mut name = None;
    for (at, token) in tokens.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| &tokens[at]);
        let is_after = |words: &[&str]| matches!(before, Some(Token::Name(word)) if words.contains(&word.as_str()));
        match token {
            Token::Sign(sign @ ('{' | '(' | '[')) => around.push((*sign, name.take())),
            Token::Sign('}' | ')' | ']') => name = around.pop().and_then(|(_, name)| name),
            // Whatever had this name ends here.
            Token::Sign(';') => name = None,
            Token::Sign(_) => {}
            Token::Text(text) if is_after(&["case"]) => name = Some(text),
            Token::Name(word) if is_after(&["const", "function"]) => name = Some(word),
            // A key of an object, and not the type of a parameter.
            Token::Name(word)
                if around.last().is_some_and(|(sign, _)| *sign == '{')
                    && matches!(before, Some(Token::Sign('{' | ',')))
                    && tokens.get(at + 1) == Some(&Token::Sign(':')) =>
            {
                name = Some(word);
            }
            Token::Text(_) | Token::Name(_) => {
                let names = around.iter().map(|(_, name)| *name).chain([name]);
                let path: Vec<&str> = [module].into_iter().chain(names.flatten()).collect();
                let entry = entries.entry(path.join(".")).or_default();
                match token {
                    Token::Text(text) if is_japanese(&shape(text)) => {
                        entry.texts.push(text.clone());
                    }
                    Token::Name(name) => entry.names.push(name.clone()),
                    _ => {}
                }
            }
        }
    }
    entries.remove(module);
    entries
}

fn app() -> Client {
    let files = read(
        "src",
        |path| path.ends_with(".rs"),
        |source| with_whole_names(&of_the_app(source)),
    );
    let mut entries = BTreeMap::new();
    for (path, tokens) in &files {
        if let Some(module) = module_of_words(path) {
            entries.extend(of_words(&module, tokens));
        }
    }
    let known: BTreeSet<String> = entries.keys().cloned().collect();
    for (key, entry) in &mut entries {
        for name in &mut entry.names {
            // One of the same module, or of one around it, needs no path.
            let modules = key.rmatch_indices("::").map(|(at, _)| &key[..at]);
            let mut paths = modules.map(|module| format!("{module}::{name}"));
            if let Some(path) = paths.find(|path| known.contains(path)) {
                *name = path;
            }
        }
    }
    for (path, tokens) in &files {
        for token in tokens {
            if let Token::Name(name) = token
                && name.starts_with("words::")
            {
                // One of an enum has the name of that before its own.
                let of = name.rsplit_once("::").map(|(of, _)| of);
                let is_known = known.contains(name) || of.is_some_and(|of| known.contains(of));
                assert!(is_known, "{path}: there is no {name}");
            }
        }
    }
    Client {
        files,
        named: Named::new(entries, "::"),
    }
}

/// `words::entry` for `ui/words/entry.rs`. None for every other file.
pub fn module_of_words(path: &str) -> Option<String> {
    let module = path.strip_prefix("ui/")?.strip_suffix(".rs")?;
    module
        .starts_with("words")
        .then(|| module.replace('/', "::"))
}

/// Constants and functions, by their paths.
fn of_words(module: &str, tokens: &[Token]) -> BTreeMap<String, Entry> {
    let mut entries = BTreeMap::<String, Entry>::new();
    let mut modules = vec![module];
    // Braces that are open below the last module.
    let mut depth = 0;
    let mut name = None;
    for (at, token) in tokens.iter().enumerate() {
        let before = |distance: usize| match at.checked_sub(distance).map(|at| &tokens[at]) {
            Some(Token::Name(word)) => word.as_str(),
            _ => "",
        };
        match token {
            Token::Sign('{') if before(2) == "mod" => modules.push(before(1)),
            Token::Sign('{') => depth += 1,
            Token::Sign('}') if depth == 0 => {
                modules.pop();
            }
            Token::Sign('}') => depth -= 1,
            Token::Name(word)
                if depth == 0 && ["const", "enum", "fn", "struct"].contains(&before(1)) =>
            {
                name = Some([modules.join("::"), word.clone()].join("::"));
                entries.insert(name.clone().unwrap(), Entry::default());
            }
            _ => {
                let Some(entry) = name.as_ref().and_then(|name| entries.get_mut(name)) else {
                    continue;
                };
                match token {
                    Token::Text(text) => entry.texts.push(text.clone()),
                    Token::Name(name)
                        if stands_for_more(tokens, at) || is_handed_over(tokens, at) =>
                    {
                        let name = name.strip_prefix("self::").unwrap_or(name);
                        entry.names.push(name.to_owned());
                    }
                    _ => {}
                }
            }
        }
    }
    for entry in entries.values_mut() {
        entry.texts.retain(|text| is_japanese(&shape(text)));
    }
    entries
}

/// Without the `use` lines, and with the path that they give to a name. Paths begin at `words`, if it is in them.
fn with_whole_names(tokens: &[Token]) -> Vec<Token> {
    let mut whole = Vec::new();
    let mut opened = BTreeMap::new();
    let mut tokens = tokens.iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            // Not the one of `impl IntoElement + use<>`.
            Token::Name(word) if word == "use" && tokens.peek() != Some(&&Token::Sign('<')) => {
                open(&mut tokens, "", &mut opened);
            }
            _ => whole.push(token.clone()),
        }
    }
    let named = whole.clone().into_iter().enumerate().map(|(at, token)| {
        let Token::Name(name) = &token else {
            return token;
        };
        if !stands_for_more(&whole, at) {
            return token;
        }
        let first = name.split("::").next().unwrap_or_default();
        let path = match opened.get(first) {
            Some(path) => format!("{path}{}", &name[first.len()..]),
            None => name.clone(),
        };
        match path.rfind("words::") {
            Some(at) => Token::Name(path[at..].to_owned()),
            None => token,
        }
    });
    named.collect()
}

/// A constant, a function that is called, or anything with a path. The rest are variables, fields and methods.
fn stands_for_more(tokens: &[Token], at: usize) -> bool {
    let Token::Name(name) = &tokens[at] else {
        return false;
    };
    let before = at.checked_sub(1).map(|at| &tokens[at]);
    let is_method = matches!(before, Some(Token::Sign('.')))
        || matches!(before, Some(Token::Name(word)) if word == "fn");
    let is_called = tokens.get(at + 1) == Some(&Token::Sign('('));
    let is_constant = name.starts_with(|letter: char| letter.is_ascii_uppercase());
    name.contains("::") || is_constant || is_called && !is_method
}

/// `text` in `making.and_then(text)`. Among the words it can be one of their functions.
fn is_handed_over(tokens: &[Token], at: usize) -> bool {
    let before = at.checked_sub(1).map(|at| &tokens[at]);
    before == Some(&Token::Sign('(')) && tokens.get(at + 1) == Some(&Token::Sign(')'))
}

/// `use a::{b, c as d};` makes `b` stand for `a::b`, and `d` for `a::c`.
fn open<'a>(
    tokens: &mut impl Iterator<Item = &'a Token>,
    before: &str,
    opened: &mut BTreeMap<String, String>,
) {
    let mut path = String::new();
    let mut own_name = String::new();
    while let Some(token) = tokens.next() {
        match token {
            Token::Name(word) if word == "as" => {
                if let Some(Token::Name(word)) = tokens.next() {
                    own_name.clone_from(word);
                }
            }
            Token::Name(name) => {
                path = format!("{before}{name}");
                path = path.trim_end_matches("::self").to_owned();
                let last = path.rsplit("::").next().unwrap_or_default();
                last.clone_into(&mut own_name);
            }
            Token::Sign('{') => open(tokens, &std::mem::take(&mut path), opened),
            Token::Sign(',' | '}' | ';') => {
                if !path.is_empty() {
                    opened.insert(std::mem::take(&mut own_name), std::mem::take(&mut path));
                }
                if *token != Token::Sign(',') {
                    return;
                }
            }
            _ => {}
        }
    }
}

/// By the path from the root.
fn read(
    root: &str,
    is_read: impl Fn(&str) -> bool,
    tokens: fn(&str) -> Vec<Token>,
) -> BTreeMap<String, Vec<Token>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(root);
    let mut folders = vec![root.clone()];
    let mut files: Vec<PathBuf> = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => folders.push(path),
                false => files.push(path),
            }
        }
    }
    let named = files.into_iter().map(|path| {
        let name = path.strip_prefix(&root).unwrap().to_str().unwrap();
        (name.to_owned(), path)
    });
    named
        .filter(|(name, _)| is_read(name))
        .map(|(name, path)| (name, tokens(&std::fs::read_to_string(path).unwrap())))
        .collect()
}
