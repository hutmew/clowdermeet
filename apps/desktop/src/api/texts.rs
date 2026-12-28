//! What was said in a recording, as a text.

use clowdermeet_protocol::{RecordingId, RoomId, SessionToken};
use reqwest::Response;
use reqwest::header::{CONTENT_DISPOSITION, HeaderMap};

use super::{Failure, unreachable, unreadable};

/// The transcript and the summary of one recording, and who asks for them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextsOf {
    pub room: RoomId,
    pub recording: RecordingId,
    /// The same as in `RecordingsOf`.
    pub session: Option<SessionToken>,
}

/// A text to be saved, all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFile {
    /// The server chooses it.
    pub name: String,
    pub bytes: Vec<u8>,
}

impl TextFile {
    pub(super) async fn read(response: Response) -> Result<Self, Failure> {
        let name = name_in(response.headers()).ok_or_else(unreadable)?;
        let bytes = response.bytes().await.map_err(unreachable)?;
        let bytes = bytes.to_vec();
        Ok(Self { name, bytes })
    }
}

/// Of `attachment; filename="transcript-20261228-2105.txt"`. None if a file cannot be called that without going
/// anywhere else.
fn name_in(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(CONTENT_DISPOSITION)?.to_str().ok()?;
    let (_, rest) = value.split_once("filename=")?;
    let name = match rest.strip_prefix('"') {
        Some(rest) => rest.split_once('"')?.0,
        None => rest.split(';').next()?.trim(),
    };
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let is_name = !name.is_empty() && !name.starts_with('.') && name.chars().all(is_plain);
    is_name.then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_file_leads_nowhere_else() {
        let name = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_DISPOSITION, value.parse().unwrap());
            name_in(&headers)
        };
        let right = Some("transcript-20261228-2105.txt".to_owned());
        assert_eq!(
            name(r#"attachment; filename="transcript-20261228-2105.txt""#),
            right
        );
        assert_eq!(
            name("attachment; filename=transcript-20261228-2105.txt; size=5"),
            right
        );
        for wrong in [
            "attachment",
            r#"attachment; filename="""#,
            r#"attachment; filename="a.txt"#,
            r#"attachment; filename="../a.txt""#,
            r#"attachment; filename="/etc/a.txt""#,
            r#"attachment; filename=".a.txt""#,
            r#"attachment; filename="a:b.txt""#,
            r#"attachment; filename="a b.txt""#,
        ] {
            assert_eq!(name(wrong), None, "{wrong}");
        }
        assert_eq!(name_in(&HeaderMap::new()), None);
    }
}
