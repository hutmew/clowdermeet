//! What the window does outside of itself: it opens pages in the browser, keeps the login, copies links, comes to the
//! front and changes the icon in the Dock. The window gets these from whoever opens it, so that a run in the background and the
//! tests can do without them.

use std::rc::Rc;

use gpui_kit::{App, ClipboardItem};
use reqwest::Url;

use super::account::{InMemory, Keychain, LoginStore};
use crate::dock;

/// Puts a link where it can be pasted from.
pub type CopyLink = Rc<dyn Fn(String, &mut App)>;

/// Shows a page in the browser. The word says what it is, for `in_background`: `LOGIN_PAGE` or "page".
pub type Browse = Rc<dyn Fn(&'static str, &Url, &mut App)>;

#[derive(Clone)]
pub struct Outside {
    pub logins: Rc<dyn LoginStore>,
    pub browse: Browse,
    pub copy: CopyLink,
    /// For the moment when the browser has done its part.
    pub come_to_front: Rc<dyn Fn(&mut App)>,
    /// Shows how many people ask to come in. 0 takes the number away.
    pub show_requests: Rc<dyn Fn(usize)>,
}

/// Automated runs look for this word, followed by a colon and the address.
pub const LOGIN_PAGE: &str = "login page";

impl Outside {
    /// For somebody who sits in front of the app.
    pub fn of_this_mac(server: &Url) -> Self {
        Self {
            logins: Rc::new(Keychain::new(server)),
            browse: Rc::new(|_, address, cx| cx.open_url(address.as_str())),
            copy: Rc::new(|link, cx| cx.write_to_clipboard(ClipboardItem::new_string(link))),
            come_to_front: Rc::new(|cx| cx.activate(true)),
            show_requests: Rc::new(dock::show_requests),
        }
    }

    /// For `--background`: nothing on this Mac changes. The addresses of pages and what somebody copies go to the
    /// error output.
    pub fn in_background() -> Self {
        Self {
            logins: Rc::new(InMemory::default()),
            browse: Rc::new(|what, address, _| eprintln!("{what}: {address}")),
            copy: Rc::new(|link, _| eprintln!("copied: {link}")),
            come_to_front: Rc::new(|_| {}),
            show_requests: Rc::new(|_| {}),
        }
    }
}
