//! The command line.

use anyhow::{Context as _, bail};
use reqwest::Url;

use crate::call::AudioMode;

pub const USAGE: &str = "\
usage: clowdermeet-desktop [INVITE_LINK] [options]

Without INVITE_LINK somebody who is logged in starts on the dashboard.

  --server URL               our server (default http://127.0.0.1:8787)
  --name NAME                fills in the display name
  --join                     joins at once, needs INVITE_LINK and --name. If guests have to ask, it asks
                             and waits until somebody lets them in
  --audio devices|synthetic  the real microphone and speakers with echo cancellation (default), or a
                             test tone that opens no device and plays nothing
  --background               for automated runs: the window is opened but never shown, and the app
                             never becomes active. Nothing is drawn, remote video included, except
                             for the frames that the cargo feature `driver` asks for. No browser is
                             opened: the address goes to the error output, as `login page: ADDRESS`.
                             What somebody copies goes there too, as `copied: LINK`.
                             A login is not kept in the Keychain and ends with the app";

#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub invite: Option<String>,
    pub server: Url,
    pub name: Option<String>,
    pub join: bool,
    pub audio: AudioMode,
    pub background: bool,
}

impl Options {
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> anyhow::Result<Self> {
        let mut options = Self {
            invite: None,
            server: Url::parse("http://127.0.0.1:8787")?,
            name: None,
            join: false,
            audio: AudioMode::Devices,
            background: false,
        };
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .with_context(|| format!("{argument} needs a value"))
            };
            match argument.as_str() {
                "--server" => {
                    options.server = Url::parse(&value()?).context("--server is not a URL")?;
                    if options.server.cannot_be_a_base() {
                        bail!("--server needs an address such as http://127.0.0.1:8787");
                    }
                }
                "--name" => options.name = Some(value()?),
                "--join" => options.join = true,
                "--background" => options.background = true,
                "--audio" => {
                    options.audio = match value()?.as_str() {
                        "devices" => AudioMode::Devices,
                        "synthetic" => AudioMode::Synthetic,
                        other => bail!("--audio is devices or synthetic, not {other}"),
                    }
                }
                flag if flag.starts_with('-') => bail!("unknown option {flag}"),
                _ => options.invite = Some(argument),
            }
        }
        if options.join && (options.invite.is_none() || options.name.is_none()) {
            bail!("--join needs an invite link and --name");
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> anyhow::Result<Options> {
        Options::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn real_devices_are_the_default() {
        let options = parse("").unwrap();
        assert_eq!(options.audio, AudioMode::Devices);
        assert_eq!(options.server.as_str(), "http://127.0.0.1:8787/");
        assert!(!options.background);
    }

    #[test]
    fn everything_can_be_given_at_once() {
        let options =
            parse("http://h/join/abc --name 参加者A --audio synthetic --join --background")
                .unwrap();
        assert_eq!(options.invite.as_deref(), Some("http://h/join/abc"));
        assert_eq!(options.name.as_deref(), Some("参加者A"));
        assert_eq!(options.audio, AudioMode::Synthetic);
        assert!(options.join);
        assert!(options.background);
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse("--audio loud").is_err());
        assert!(parse("--name").is_err());
        assert!(parse("--join").is_err());
        assert!(parse("--volume 3").is_err());
        assert!(parse("--server mailto:a@b").is_err());
    }
}
