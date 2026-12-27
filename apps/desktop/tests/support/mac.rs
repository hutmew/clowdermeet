//! What the app does outside of its windows, for the tests. None of it reaches this Mac: whatever would have happened
//! is written down.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use clowdermeet_desktop::saving::Place;
use clowdermeet_desktop::ui::account::{InMemory, Kept, KeptLogin};
use clowdermeet_desktop::ui::outside::Outside;
use clowdermeet_desktop::ui::secret::Secrets;
use clowdermeet_protocol::{DeviceMark, LoginToken};
use gpui_kit::{Task, TestAppContext};

use super::devices::FakeDevices;
use super::fake::{LOGIN, MARK};
use super::player::FakePlayers;

pub struct Mac {
    pub outside: Outside,
    /// The Keychain.
    pub logins: Rc<InMemory>,
    /// Shown in the browser.
    pub pages: Rc<RefCell<Vec<String>>>,
    pub copied: Rc<RefCell<Vec<String>>>,
    pub times_in_front: Rc<Cell<usize>>,
    /// Each number that was shown in the Dock.
    pub dock: Rc<RefCell<Vec<usize>>>,
    /// Where somebody wants to have the next file. None: they do not want it after all.
    pub place: Rc<RefCell<Option<PathBuf>>>,
    /// The names that were suggested for files.
    pub suggested: Rc<RefCell<Vec<String>>>,
    pub players: Rc<FakePlayers>,
    pub devices: Rc<FakeDevices>,
    /// For how long it has slept.
    slept: Rc<Cell<Duration>>,
}

impl Mac {
    /// The clock on its wall goes on with the one of the test.
    pub fn new(cx: &TestAppContext) -> Self {
        let logins = Rc::new(InMemory::default());
        let pages = Rc::new(RefCell::new(Vec::new()));
        let copied = Rc::new(RefCell::new(Vec::new()));
        let times_in_front = Rc::new(Cell::new(0));
        let dock = Rc::new(RefCell::new(Vec::new()));
        let place = Rc::new(RefCell::new(None));
        let suggested = Rc::new(RefCell::new(Vec::new()));
        let players = FakePlayers::new();
        let devices = FakeDevices::new();
        let slept = Rc::new(Cell::new(Duration::ZERO));
        let outside = Outside {
            logins: logins.clone(),
            secrets: Secrets::Drawn,
            browse: Rc::new({
                let pages = pages.clone();
                move |_, page, _| pages.borrow_mut().push(page.to_string())
            }),
            copy: Rc::new({
                let copied = copied.clone();
                move |link, _| copied.borrow_mut().push(link)
            }),
            choose_file: Rc::new({
                let (place, suggested) = (place.clone(), suggested.clone());
                move |name, _, _| {
                    suggested.borrow_mut().push(name.to_owned());
                    Task::ready(Ok(place.borrow().clone().map(Place::chosen)))
                }
            }),
            players: players.make(),
            // The players of a test make no sound anyway.
            aloud: true,
            devices: devices.clone(),
            // The window of a test is on no screen.
            fill_screen: Rc::new(|fill, window| {
                if window.is_fullscreen() != fill {
                    window.toggle_fullscreen();
                }
            }),
            now: Rc::new({
                let (executor, slept) = (cx.executor(), slept.clone());
                let (start, on_the_wall) = (executor.now(), SystemTime::now());
                move || on_the_wall + (executor.now() - start) + slept.get()
            }),
            come_to_front: Rc::new({
                let times = times_in_front.clone();
                move |_| times.set(times.get() + 1)
            }),
            show_requests: Rc::new({
                let dock = dock.clone();
                move |count| dock.borrow_mut().push(count)
            }),
            // A test looks at windows that nobody sees.
            in_sight: false,
        };
        Self {
            outside,
            logins,
            pages,
            copied,
            times_in_front,
            dock,
            place,
            suggested,
            players,
            devices,
            slept,
        }
    }

    /// 参加者A has logged in the last time.
    pub fn with_login(cx: &TestAppContext) -> Self {
        let mac = Self::new(cx);
        let kept = Kept {
            login: Some(KeptLogin {
                token: LoginToken(LOGIN.into()),
                name: "参加者A".into(),
            }),
            mark: Some(DeviceMark(MARK.into())),
        };
        let written = cx.update(|cx| mac.outside.logins.write(&kept, cx));
        written.detach();
        mac
    }

    pub fn keeps_a_login(&self) -> bool {
        self.logins.kept().login.is_some()
    }

    /// Nothing at all happens meanwhile, but the clock on the wall goes on.
    pub fn sleep(&self, time: Duration) {
        self.slept.set(self.slept.get() + time);
    }
}
