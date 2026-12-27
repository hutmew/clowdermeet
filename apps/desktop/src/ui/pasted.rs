//! What somebody pastes to join a meeting.

use std::future::Future;

use clowdermeet_protocol::InviteToken;
use gpui_kit::SharedString;
use reqwest::Url;

use super::words::NO_LINK;
use crate::backend::Backend;

/// None if it cannot be a link into a meeting of any server. The web client has the same rule.
pub fn read(text: &str) -> Option<Url> {
    let text = text.trim();
    // Otherwise some of it would be left out in silence.
    if text.contains(char::is_whitespace) {
        return None;
    }
    let link = Url::parse(text).ok()?;
    let mut parts = link.path_segments()?;
    let is_join = parts.next()?.eq_ignore_ascii_case("join");
    let is_token = InviteToken::from_link(parts.next()?).is_some();
    let is_over = parts.next().is_none_or(str::is_empty) && parts.next().is_none();
    let is_link = matches!(link.scheme(), "http" | "https") && is_join && is_token && is_over;
    is_link.then_some(link)
}

/// Finds out whether it is a link into a meeting of our server, and says what is wrong if it is not. The token in the
/// link of another server is a secret that ours must not get to know. So this comes before any question with it.
/// Whether there is a meeting behind it is for the page before joining to find out.
pub fn check(
    text: &str,
    backend: &dyn Backend,
) -> impl Future<Output = Result<(), SharedString>> + use<> {
    let link = read(text);
    let ours = link.is_some().then(|| backend.web_address());
    async move {
        let (Some(link), Some(ours)) = (link, ours) else {
            return Err(NO_LINK.into());
        };
        match ours.await {
            Ok(ours) if ours.origin() == link.origin() => Ok(()),
            Ok(_) => Err(NO_LINK.into()),
            Err(failure) => Err(failure.to_string().into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_link_into_a_meeting_is_one() {
        let new = "0123456789abcdef".repeat(4);
        // Of a meeting from before there were accounts.
        for token in [&*new, &new[..32]] {
            for link in [
                format!("https://meet.example.com/join/{token}"),
                format!(" http://127.0.0.1:5183/join/{token}/?x=1#y\n"),
                format!("HTTPS://Meet.Example.com/Join/{token}#"),
            ] {
                assert!(read(&link).is_some(), "{link}");
            }
            for other in [
                token.to_owned(),
                format!("/join/{token}"),
                format!("明日の会議/{token}"),
                format!("meet.example.com/join/{token}"),
                format!("ftp://meet.example.com/join/{token}"),
                format!("https://meet.example.com/{token}"),
                format!("https://meet.example.com/password#{token}"),
                format!("https://meet.example.com/a/join/{token}"),
                format!("https://meet.example.com/join/{token}/a"),
                format!("https://meet.example.com/join/{token}//"),
                format!("https://meet.example.com/join/{token}0"),
                format!("https://meet.example.com/join/{token} よろしくお願いします"),
                format!("https://meet.example.com/join/{}", token.to_uppercase()),
            ] {
                assert_eq!(read(&other), None, "{other}");
            }
        }
    }
}
