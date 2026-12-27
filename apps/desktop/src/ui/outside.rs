//! What the app does outside of its windows: it opens pages in the browser, keeps the login, copies links, saves files,
//! plays recordings, uses the devices, comes to the front and changes the icon in the Dock. The app gets all of this from
//! whoever starts it, so that a run in the background and the tests can do without.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::SystemTime;

use gpui_kit::{App, ClipboardItem, Task, Window};
use reqwest::Url;

use super::account::{InMemory, Keychain, LoginStore};
use super::secret::Secrets;
use crate::call::{Devices, Equipment, devices};
use crate::dock;
use crate::playback::{MakePlayer, system};
use crate::saving::{self, Place};

/// Puts a link where it can be pasted from.
pub type CopyLink = Rc<dyn Fn(String, &mut App)>;

/// Shows a page in the browser. The word says what it is, for `in_background`: `LOGIN_PAGE` or "page".
pub type Browse = Rc<dyn Fn(&'static str, &Url, &mut App)>;

/// Asks where to save a file of this name. None if the person does not want it after all.
pub type ChooseFile =
    Rc<dyn Fn(&str, &mut Window, &mut App) -> Task<anyhow::Result<Option<Place>>>>;

/// Makes a window fill the screen, or not any more.
pub type FillScreen = Rc<dyn Fn(bool, &mut Window)>;

#[derive(Clone)]
pub struct Outside {
    pub logins: Rc<dyn LoginStore>,
    /// How passwords are typed.
    pub secrets: Secrets,
    pub browse: Browse,
    pub copy: CopyLink,
    pub choose_file: ChooseFile,
    pub players: MakePlayer,
    /// Whether recordings may be heard on the speakers. If not, every player is mute, in a call and outside.
    pub aloud: bool,
    pub devices: Rc<dyn Devices>,
    pub fill_screen: FillScreen,
    /// The clock on the wall. It goes on while the Mac sleeps, and every other clock stands still then.
    pub now: Rc<dyn Fn() -> SystemTime>,
    /// For the moment when the browser has done its part.
    pub come_to_front: Rc<dyn Fn(&mut App)>,
    /// Shows how many people ask to come in. 0 takes the number away.
    pub show_requests: Rc<dyn Fn(usize)>,
    /// False if nobody may see the windows.
    pub in_sight: bool,
}

/// Automated runs look for this word, followed by a colon and the address.
pub const LOGIN_PAGE: &str = "login page";

/// `Secrets::InTheBrowser` would take every password field out of the app and leave logging in to the browser.
const SECRETS: Secrets = Secrets::System;

impl Outside {
    /// For somebody who sits in front of the app. The parts that automated runs can replace are given: the devices, and
    /// the folder of `--save-to`.
    pub fn of_this_mac(server: &Url, equipment: Equipment, save_to: Option<PathBuf>) -> Self {
        Self {
            logins: Rc::new(Keychain::new(server)),
            secrets: SECRETS,
            browse: Rc::new(|_, address, cx| cx.open_url(address.as_str())),
            copy: Rc::new(|link, cx| cx.write_to_clipboard(ClipboardItem::new_string(link))),
            choose_file: match save_to {
                Some(folder) => saving::into(folder),
                None => saving::panel(),
            },
            players: system::players(),
            aloud: equipment == Equipment::Real,
            devices: devices_of(equipment),
            fill_screen: Rc::new(|fill, window| {
                if window.is_fullscreen() != fill {
                    window.toggle_fullscreen();
                }
            }),
            now: Rc::new(SystemTime::now),
            come_to_front: Rc::new(|cx| cx.activate(true)),
            show_requests: Rc::new(dock::show_requests),
            in_sight: true,
        }
    }

    /// For `--background`: nothing on this Mac changes, and nothing is heard. The addresses of pages, what somebody
    /// copies and where a file was saved go to the error output.
    pub fn in_background(equipment: Equipment, save_to: Option<PathBuf>) -> Self {
        Self {
            logins: Rc::new(InMemory::default()),
            secrets: Secrets::Drawn,
            browse: Rc::new(|what, address, _| eprintln!("{what}: {address}")),
            copy: Rc::new(|link, _| eprintln!("copied: {link}")),
            choose_file: match save_to {
                Some(folder) => saving::into(folder),
                None => saving::nowhere(),
            },
            players: system::players(),
            aloud: false,
            devices: devices_of(equipment),
            fill_screen: Rc::new(|_, _| {}),
            now: Rc::new(SystemTime::now),
            come_to_front: Rc::new(|_| {}),
            show_requests: Rc::new(|_| {}),
            in_sight: false,
        }
    }
}

impl Outside {
    /// The licence lets everybody who uses the app over a network have its source.
    pub fn show_source(&self, cx: &mut App) {
        let address = Url::parse(env!("CARGO_PKG_REPOSITORY")).expect("it is an address");
        (self.browse)("page", &address, cx);
    }
}

fn devices_of(equipment: Equipment) -> Rc<dyn Devices> {
    match equipment {
        Equipment::Real => devices::of_this_mac(),
        Equipment::Synthetic(colour) => devices::synthetic(colour),
    }
}
