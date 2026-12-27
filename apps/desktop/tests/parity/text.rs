//! Reads the sources of both clients: the texts in them, and the names that may stand for a text.

use std::iter::Peekable;
use std::str::Chars;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// As it stands in the source, with what is filled in: `${name}さん` on the web, `{name}さん` in the app.
    Text(String),
    /// With all that belongs to it, such as `homeText.none` and `words::home::NONE`.
    Name(String),
    Sign(char),
}

/// The same for both clients: whatever is filled in is `{}`.
pub fn shape(text: &str) -> String {
    let mut shape = String::new();
    let mut depth = 0;
    for letter in text.chars() {
        match letter {
            '{' => {
                if depth == 0 {
                    // The mark of the web client before the brace.
                    if shape.ends_with('$') {
                        shape.pop();
                    }
                    shape.push_str("{}");
                }
                depth += 1;
            }
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => shape.push(letter),
            _ => {}
        }
    }
    shape
}

pub fn is_filled_in(shape: &str) -> bool {
    shape.contains("{}")
}

/// Whether the shape becomes this sentence if the right things are filled in.
pub fn fits(shape: &str, sentence: &str) -> bool {
    let mut parts = shape.split("{}");
    let begin = parts.next().unwrap_or_default();
    let Some(mut rest) = sentence.strip_prefix(begin) else {
        return false;
    };
    let mut parts: Vec<_> = parts.collect();
    let Some(end) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let Some((_, after)) = rest.split_once(part) else {
            return false;
        };
        rest = after;
    }
    rest.ends_with(end)
}

/// Signs alone say nothing.
pub fn is_japanese(text: &str) -> bool {
    text.chars()
        .any(|letter| matches!(letter, '\u{3041}'..='\u{30fa}' | '\u{3400}'..='\u{9fff}'))
}

/// How it is divided into lines counts for nothing.
fn in_one_line(text: &str) -> String {
    let words: Vec<_> = text.split_ascii_whitespace().collect();
    words.join(" ")
}

/// What stands between the texts: names and signs. `joint` holds the parts of a name together.
fn code(plain: &mut String, joint: &str, tokens: &mut Vec<Token>) {
    let is_part = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
    let plain = std::mem::take(plain);
    let mut rest = plain.as_str();
    while let Some(letter) = rest.chars().next() {
        if !is_part(letter) {
            rest = &rest[letter.len_utf8()..];
            if !letter.is_whitespace() {
                tokens.push(Token::Sign(letter));
            }
            continue;
        }
        let mut name = String::new();
        loop {
            let end = rest.find(|letter| !is_part(letter)).unwrap_or(rest.len());
            name.push_str(&rest[..end]);
            rest = &rest[end..];
            let Some(after) = rest.strip_prefix(joint) else {
                break;
            };
            name.push_str(joint);
            rest = after;
        }
        tokens.push(Token::Name(name));
    }
}

/// Of TypeScript, and of the text between the tags of TSX.
pub fn of_the_web(source: &str) -> Vec<Token> {
    let mut letters = source.chars().peekable();
    let mut tokens = Vec::new();
    typescript(&mut letters, false, &mut tokens);
    assert!(letters.next().is_none(), "a brace too many");
    tokens
}

/// Up to the brace that closes what is filled in, or to the end.
fn typescript(letters: &mut Peekable<Chars>, is_filled_in: bool, tokens: &mut Vec<Token>) {
    let mut plain = String::new();
    // Where each brace opened that is not closed yet, and the text between tags right before it.
    let mut open = Vec::new();
    // Whether a slash divides here or begins a regular expression.
    let mut before = '(';
    // Whether something is filled in right before the text between two tags.
    let mut follows = false;
    while let Some(letter) = letters.next() {
        match letter {
            '/' if letters.peek() == Some(&'/') => skip_line(letters),
            '/' if letters.peek() == Some(&'*') => skip_comment(letters),
            '/' if "(,=:[!&|?;".contains(before) && letters.peek() != Some(&'>') => {
                skip_pattern(letters);
            }
            '"' | '\'' => {
                code(&mut plain, ".", tokens);
                tokens.push(Token::Text(quoted(letters, letter)));
            }
            '`' => {
                code(&mut plain, ".", tokens);
                template(letters, tokens);
            }
            '<' | '>' | '{' | '}' => {
                let mut text_before = None;
                if is_japanese(&plain) {
                    let text = in_one_line(&std::mem::take(&mut plain));
                    let before = if follows { "${}" } else { "" };
                    text_before = Some(tokens.len());
                    tokens.push(Token::Text(format!("{before}{text}")));
                }
                code(&mut plain, ".", tokens);
                follows = false;
                match letter {
                    '{' => {
                        tokens.push(Token::Sign('{'));
                        open.push((tokens.len(), text_before));
                    }
                    '}' => {
                        let Some((start, text_before)) = open.pop() else {
                            assert!(is_filled_in, "a brace too many");
                            return;
                        };
                        follows = fills_in(&tokens[start..]);
                        if let Some(Token::Text(text)) = text_before.map(|at| &mut tokens[at])
                            && follows
                        {
                            text.push_str("${}");
                        }
                        tokens.push(Token::Sign('}'));
                    }
                    _ => tokens.push(Token::Sign(letter)),
                }
            }
            // `a?.b` is the same name as `a.b`.
            '?' if letters.peek() == Some(&'.') => {}
            _ => plain.push(letter),
        }
        if !letter.is_whitespace() {
            before = letter;
        }
    }
    code(&mut plain, ".", tokens);
    assert!(!is_filled_in && open.is_empty(), "a brace is missing");
}

/// Whether a sentence between two tags goes on with this, as if it were written as a template. It should be one: only as
/// a whole can it be compared. A comment fills in nothing, and a condition stands before an element or a space.
fn fills_in(between_braces: &[Token]) -> bool {
    let is_more = |token: &Token| matches!(token, Token::Sign('&' | '?' | '<'));
    !between_braces.is_empty() && !between_braces.iter().any(is_more)
}

/// What it fills in comes first, and then the whole.
fn template(letters: &mut Peekable<Chars>, tokens: &mut Vec<Token>) {
    let mut text = String::new();
    while let Some(letter) = letters.next() {
        match letter {
            '`' => return tokens.push(Token::Text(text)),
            '\\' => text.extend(letters.next()),
            '$' if letters.peek() == Some(&'{') => {
                letters.next();
                let from = letters.clone();
                typescript(letters, true, tokens);
                let left = letters.clone().count();
                let filled_in: String = from.clone().take(from.count() - left).collect();
                // With the brace that closes it.
                text.push_str("${");
                text.push_str(&filled_in);
            }
            _ => text.push(letter),
        }
    }
    panic!("a template without an end");
}

fn skip_line(letters: &mut Peekable<Chars>) {
    for letter in letters {
        if letter == '\n' {
            return;
        }
    }
}

fn skip_comment(letters: &mut Peekable<Chars>) {
    letters.next();
    let mut before = ' ';
    for letter in letters {
        if before == '*' && letter == '/' {
            return;
        }
        before = letter;
    }
}

fn skip_pattern(letters: &mut Peekable<Chars>) {
    let mut in_class = false;
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => {
                letters.next();
            }
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => return,
            _ => {}
        }
    }
}

/// Up to the same mark. A line break after a backslash is none, as in Rust.
fn quoted(letters: &mut Peekable<Chars>, mark: char) -> String {
    let mut text = String::new();
    while let Some(letter) = letters.next() {
        match letter {
            _ if letter == mark => return text,
            '\\' => match letters.next() {
                Some('n') => text.push('\n'),
                Some('\n') => while letters.next_if(|letter| letter.is_whitespace()).is_some() {},
                Some('u') => {
                    letters.next_if_eq(&'{');
                    let code: String =
                        std::iter::from_fn(|| letters.next_if(char::is_ascii_hexdigit)).collect();
                    letters.next_if_eq(&'}');
                    let code = u32::from_str_radix(&code, 16).unwrap();
                    text.extend(char::from_u32(code));
                }
                other => text.extend(other),
            },
            _ => text.push(letter),
        }
    }
    panic!("a text without an end: {text}");
}

/// Of Rust, without its unit tests.
pub fn of_the_app(source: &str) -> Vec<Token> {
    let source = source.split("\n#[cfg(test)]\nmod ").next().unwrap();
    let mut tokens = Vec::new();
    let mut letters = source.chars().peekable();
    let mut plain = String::new();
    while let Some(letter) = letters.next() {
        match letter {
            '/' if letters.peek() == Some(&'/') => skip_line(&mut letters),
            '/' if letters.peek() == Some(&'*') => skip_comment(&mut letters),
            // A page or a picture, with one mark as everywhere in the app.
            '"' if plain.ends_with('#') => {
                let mut page = String::new();
                while !page.ends_with("\"#") {
                    page.push(letters.next().expect("a raw text has an end"));
                }
                tokens.extend(of_the_web(&page[..page.len() - 2]));
                plain.clear();
            }
            '"' => {
                code(&mut plain, "::", &mut tokens);
                let text = quoted(&mut letters, '"');
                // As on the web, what is filled in comes first. Constants have a meaning elsewhere too.
                let filled_in = text
                    .split('{')
                    .skip(1)
                    .filter_map(|rest| rest.split('}').next());
                let constants =
                    filled_in.filter(|name| name.starts_with(|letter: char| letter.is_uppercase()));
                tokens.extend(constants.map(|name| Token::Name(name.to_owned())));
                tokens.push(Token::Text(text));
            }
            // A letter in quotes, and not the name of a lifetime.
            '\'' => {
                let mut ahead = letters.clone();
                match (ahead.next(), ahead.next()) {
                    (Some('\\'), _) => {
                        quoted(&mut letters, '\'');
                    }
                    (_, Some('\'')) => {
                        letters.nth(1);
                    }
                    _ => {}
                }
            }
            _ => plain.push(letter),
        }
    }
    code(&mut plain, "::", &mut tokens);
    tokens
}

fn texts(tokens: Vec<Token>) -> Vec<String> {
    let texts = tokens.into_iter().filter_map(|token| match token {
        Token::Text(text) if is_japanese(&shape(&text)) => Some(text),
        _ => None,
    });
    texts.collect()
}

#[test]
fn both_languages_are_read() {
    let source = r#"
        // コメント
        const a = "あ\"い"; /* う */ const b = `え${x ? "お" : `か${y}き`}く`;
        const c = /["ア]/.test(a.b?.c) ? 'け' : 1 / 2;
        <p className="card">
          {/* こ */}さ
          し<b>{name}</b> す <i>{count}人{is_long && " "}</i>
        </p>
    "#;
    let found = [
        "あ\"い",
        "お",
        "か${y}き",
        "え${x ? \"お\" : `か${y}き`}く",
        "け",
        "さ し",
        "す",
        "${}人",
    ];
    assert_eq!(texts(of_the_web(source)), found);
    assert!(of_the_web(source).contains(&Token::Name("a.b.c".into())));

    let source = r##"
        // コメント
        fn a<'a>(x: &'a str) -> char { '"' }
        let b = format!("あ{name}い{}", words::home::NONE, "う\
            え");
        let c = r#"<p class="card">お</p>"#;
        #[cfg(test)]
        mod tests { const D: &str = "き"; }
    "##;
    let source = source.replace("\n        ", "\n");
    let tokens = of_the_app(&source);
    assert!(tokens.contains(&Token::Name("words::home::NONE".into())));
    assert_eq!(texts(tokens), ["あ{name}い{}", "うえ", "お"]);
}

#[test]
fn a_sentence_has_the_same_shape_in_both() {
    assert_eq!(shape("${when}に${name(`${a}`)}さん"), "{}に{}さん");
    assert_eq!(shape("{when}に{}さん"), "{}に{}さん");
    assert!(fits("招待は{}人まで。", "招待は100人まで。"));
    assert!(!fits("招待は{}人まで。", "招待は100人まで。以上"));
    assert!(!fits("招待は{}人まで。", "人まで。招待は100"));
    assert!(fits("参加", "参加"));
    assert!(!fits("参加", "参加する"));
}
