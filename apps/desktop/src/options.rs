//! The command line.

use std::path::PathBuf;

use anyhow::{Context as _, bail};
use reqwest::Url;

use crate::call::{Colour, Equipment};

pub const USAGE: &str = "\
usage: clowdermeet-desktop [INVITE_LINK] [options]

Without INVITE_LINK somebody who is logged in starts on the dashboard, and everybody else where they can log in.

  --server URL               our server (default http://127.0.0.1:8787)
  --name NAME                fills in the display name
  --join                     joins at once, needs INVITE_LINK and --name. If guests have to ask, it asks
                             and waits until somebody lets them in
  --devices real|synthetic   the microphone, camera, screen and speakers of this Mac, with echo
                             cancellation (default), or a test tone and drawn pictures: nothing is
                             opened, macOS asks for no permission, and nothing is heard
  --colour red|blue|green|yellow
                             of the frame around the drawn pictures (default red)
  --save-to DIRECTORY        saves files there without asking. It replaces none: the second `mixed.wav`
                             becomes `mixed 2.wav`
  --background               for automated runs: the window is opened but never shown, and the app
                             never becomes active. Nothing is drawn, remote video included, except
                             for the frames that the cargo feature `driver` asks for. No browser is
                             opened: the address goes to the error output, as `login page: ADDRESS`.
                             What somebody copies goes there too, as `copied: LINK`.
                             Recordings play without sound, and files can only be saved with --save-to.
                             A login is not kept in the Keychain and ends with the app";

#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub invite: Option<String>,
    pub server: Url,
    pub name: Option<String>,
    pub join: bool,
    pub equipment: Equipment,
    pub save_to: Option<PathBuf>,
    pub background: bool,
}

impl Options {
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> anyhow::Result<Self> {
        let mut options = Self {
            invite: None,
            server: Url::parse("http://127.0.0.1:8787")?,
            name: None,
            join: false,
            equipment: Equipment::Real,
            save_to: None,
            background: false,
        };
        let mut is_synthetic = false;
        let mut colour = Colour::default();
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
                "--devices" => {
                    is_synthetic = match value()?.as_str() {
                        "real" => false,
                        "synthetic" => true,
                        other => bail!("--devices is real or synthetic, not {other}"),
                    }
                }
                "--colour" => {
                    colour = match value()?.as_str() {
                        "red" => Colour::Red,
                        "blue" => Colour::Blue,
                        "green" => Colour::Green,
                        "yellow" => Colour::Yellow,
                        other => bail!("--colour is red, blue, green or yellow, not {other}"),
                    }
                }
                "--save-to" => options.save_to = Some(value()?.into()),
                flag if flag.starts_with('-') => bail!("unknown option {flag}"),
                _ => options.invite = Some(argument),
            }
        }
        if is_synthetic {
            options.equipment = Equipment::Synthetic(colour);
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
        assert_eq!(options.equipment, Equipment::Real);
        assert_eq!(options.save_to, None);
        assert_eq!(options.server.as_str(), "http://127.0.0.1:8787/");
        assert!(!options.background);
    }

    #[test]
    fn everything_can_be_given_at_once() {
        let options = parse(
            "http://h/join/abc --name 参加者A --devices synthetic --colour blue --save-to /files \
             --join --background",
        )
        .unwrap();
        assert_eq!(options.invite.as_deref(), Some("http://h/join/abc"));
        assert_eq!(options.name.as_deref(), Some("参加者A"));
        assert_eq!(options.equipment, Equipment::Synthetic(Colour::Blue));
        assert_eq!(options.save_to, Some("/files".into()));
        assert!(options.join);
        assert!(options.background);
    }

    #[test]
    fn synthetic_devices_are_red_unless_somebody_says_otherwise() {
        let red = Equipment::Synthetic(Colour::Red);
        assert_eq!(parse("--devices synthetic").unwrap().equipment, red);
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse("--devices loud").is_err());
        assert!(parse("--devices synthetic --colour pink").is_err());
        assert!(parse("--name").is_err());
        assert!(parse("--join").is_err());
        assert!(parse("--volume 3").is_err());
        assert!(parse("--server mailto:a@b").is_err());
    }
}
