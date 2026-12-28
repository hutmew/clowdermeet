//! The recordings of a meeting: which there are, playing them, saving them, and the way to what was said in them. The same
//! list stands on the page 録画一覧, on the page after a call, and in the panel of a call.

mod texts;

use std::collections::HashMap;
use std::time::Duration;

use clowdermeet_protocol::{
    ErrorCode, RecordingAccess, RecordingFile, RecordingFileKind, RecordingId, RecordingList,
    RecordingSummary, Role, TextServices,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Pixels, Role as Aria,
    ScrollHandle, SharedString, Subscription, Task, TestSupportExt as _, Window, canvas, div, px,
};

use super::button::{Button, Skin};
use super::dates::date_and_time;
use super::icon::{self, Icon};
use super::page::{hint, problem};
use super::parts::tag;
use super::player::{Failed, HasPlayer, PlayerView, Source, stop_others};
use super::shared::Shared;
use super::space::Space;
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::words::{RECORDINGS, records as words, transcript};
use crate::api::Failure;
use crate::backend::{FileOf, RecordingsOf};
use crate::saving::Saving;
pub use texts::Opens;
use texts::{Over, Reads};

/// A recording gets its files one after the other, and the video last of all.
const ASK_AGAIN: Duration = Duration::from_secs(5);

/// Whoever may not see the list gets ever more seldom asked for, down to this.
const ASK_SELDOM: Duration = Duration::from_secs(60);

/// Whoever shows the list keeps the entity for as long as something may play.
pub struct Files {
    of: RecordingsOf,
    right: Right,
    place: Place,
    /// Of the page or the panel around it.
    scroll: ScrollHandle,
    shared: Shared,
    /// None while there is nothing that this person may know of.
    listing: Option<Listing>,
    /// Belongs to the list and not to the row of its file, so that it plays on when a new answer comes.
    open: Option<Open>,
    /// This one could not be played.
    not_played: Option<FileOf>,
    /// The buttons that play a file. They get the keyboard back when its player goes away.
    openers: HashMap<FileOf, FocusHandle>,
    /// The buttons in the row of what was said in each. Whichever is the first one there has the first of these.
    rows: HashMap<RecordingId, [FocusHandle; 2]>,
    /// See the method of this name.
    heading: FocusHandle,
    /// The row to which somebody has just come back. It may be out of sight.
    sought: Option<RecordingId>,
    /// Stands in place of the list, which goes on being asked for.
    reads: Option<Reads>,
    over: Option<Over>,
    /// This one could not be stopped, and why.
    not_stopped: Option<(RecordingId, SharedString)>,
    asking: Task<()>,
    _saving: Subscription,
}

enum Listing {
    Loading,
    Failed {
        text: SharedString,
        /// False where asking again cannot help.
        can_reload: bool,
    },
    Here {
        recordings: Vec<RecordingSummary>,
        /// What makes texts of them now.
        services: Option<TextServices>,
        /// The last try failed, so these are from before.
        problem: Option<SharedString>,
    },
}

struct Open {
    player: Entity<PlayerView>,
    _subscriptions: [Subscription; 2],
}

/// Decides whether they may see the recordings. During a call both can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Right {
    pub role: Role,
    pub access: RecordingAccess,
}

impl Right {
    pub fn is_given(self) -> bool {
        self.role.can_see_recordings(self.access)
    }
}

/// Where the list stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In a card, on a page that already has the heading.
    Page,
    /// In a card with the heading in it.
    Titled,
    /// Without a card.
    Panel,
}

impl EventEmitter<Opens> for Files {}

impl HasPlayer for Files {
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.close();
        cx.notify();
    }
}

impl Files {
    pub fn new(
        of: RecordingsOf,
        right: Right,
        place: Place,
        scroll: ScrollHandle,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut files = Self {
            _saving: cx.observe(&shared.savings, |_, _, cx| cx.notify()),
            of,
            right,
            place,
            scroll,
            shared,
            listing: right.is_given().then_some(Listing::Loading),
            open: None,
            not_played: None,
            openers: HashMap::new(),
            rows: HashMap::new(),
            heading: cx.focus_handle(),
            sought: None,
            reads: None,
            over: None,
            not_stopped: None,
            asking: Task::ready(()),
        };
        files.look_again(window, cx);
        files
    }

    /// Whoever loses the right stops hearing and seeing whatever is playing, and reading what was said.
    pub fn set_right(&mut self, right: Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.right == right {
            return;
        }
        let was_given = self.right.is_given();
        self.right = right;
        match (was_given, right.is_given()) {
            (true, false) => {
                self.listing = None;
                self.close();
                self.forget_texts(window, cx);
            }
            (false, true) => self.load(window, cx),
            _ => self.follow_texts(window, cx),
        }
        cx.notify();
    }

    /// Asks the server again, now and from then on again and again. For instance a recording has just ended.
    pub fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An answer that is still on its way would bring back what was before.
        self.asking = cx.spawn_in(window, async move |this, cx| {
            let mut wait = ASK_AGAIN;
            loop {
                let Ok(answer) = this.update(cx, |this, _| {
                    this.shared.backend.recordings(this.of.clone())
                }) else {
                    return;
                };
                let answer = answer.await;
                let taken = this.update_in(cx, |this, window, cx| this.take(answer, window, cx));
                let Ok(is_in_vain) = taken else {
                    return;
                };
                if !is_in_vain {
                    wait = ASK_AGAIN;
                }
                cx.background_executor().timer(wait).await;
                wait = (2 * wait).min(ASK_SELDOM);
            }
        });
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.listing = Some(Listing::Loading);
        self.look_again(window, cx);
        cx.notify();
    }

    /// True if this person may not see the list. Asking goes on, because the host may allow it again.
    fn take(
        &mut self,
        answer: Result<RecordingList, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        cx.notify();
        let failure = match answer {
            Ok(list) => {
                self.show(list, window, cx);
                return false;
            }
            Err(failure) => failure,
        };
        let login = self.shared.login.clone();
        login.update(cx, |login, cx| login.heard(&failure, cx));
        let refusal = match failure {
            Failure::Refused(code) => Some(code),
            _ => None,
        };
        // A server that does not answer changes nothing about what plays.
        if let Some(ErrorCode::Forbidden | ErrorCode::Unauthorized | ErrorCode::LoginRequired) =
            refusal
        {
            self.close();
            self.close_player_of_texts(cx);
        }
        let always_may = self.right.role.can_see_recordings(RecordingAccess::Hosts);
        if refusal == Some(ErrorCode::Forbidden) && !always_may {
            self.listing = None;
            self.forget_texts(window, cx);
            return true;
        }
        let is_over = refusal == Some(ErrorCode::Unauthorized);
        if is_over && self.of.session.is_none() {
            // It was the login that counted. Where that has ended, somebody can log in again.
            login.update(cx, |login, cx| login.look_again(cx));
            return false;
        }
        let text = match is_over {
            true => failure.to_string().into(),
            false => words::FAILED.into(),
        };
        match &mut self.listing {
            Some(Listing::Here { problem, .. }) => *problem = Some(text),
            listing => {
                *listing = Some(Listing::Failed {
                    text,
                    can_reload: !is_over,
                });
            }
        }
        false
    }

    fn show(&mut self, list: RecordingList, window: &mut Window, cx: &mut Context<Self>) {
        let RecordingList {
            mut recordings,
            text_services: services,
        } = list;
        recordings.sort_by_key(|recording| std::cmp::Reverse(recording.started_at.0));
        for recording in &mut recordings {
            recording.files.sort_by_key(|file| match file.kind {
                RecordingFileKind::CompositeVideo => 0,
                RecordingFileKind::MixedAudio => 1,
                RecordingFileKind::ParticipantAudio { .. } => 2,
                RecordingFileKind::Manifest => 3,
            });
        }
        let mut known = std::mem::take(&mut self.openers);
        let mut openers = HashMap::new();
        for recording in &recordings {
            for file in &recording.files {
                let of = self.file_of(recording, file);
                let opener = known.remove(&of).unwrap_or_else(|| cx.focus_handle());
                openers.insert(of, opener);
            }
        }
        self.openers = openers;
        let is_there = |open: &Open| self.openers.contains_key(open.player.read(cx).of());
        if !self.open.as_ref().is_none_or(is_there) {
            self.close();
        }
        let before = self.listing.replace(Listing::Here {
            recordings,
            services,
            problem: None,
        });
        self.follow_texts(window, cx);
        self.keep_keyboard(before.as_ref(), window, cx);
    }

    fn file_of(&self, recording: &RecordingSummary, file: &RecordingFile) -> FileOf {
        FileOf {
            recording: recording.id.clone(),
            name: file.name.clone(),
            session: self.of.session.clone(),
        }
    }

    /// Whether there is a list at all. The server can say no as well, so look at this again after each change.
    pub fn may_be_seen(&self) -> bool {
        self.right.is_given() && self.listing.is_some()
    }

    /// The player that lies over the whole window, if there is one.
    pub fn large_player(&self, cx: &App) -> Option<&Entity<PlayerView>> {
        let player = self.open.as_ref().map(|open| &open.player);
        player.filter(|player| player.read(cx).is_large())
    }

    /// The player over the whole window, if somebody wants it like that. Whoever shows the list draws this over
    /// everything else. Only what is urgent stands `above` it.
    pub fn render_full(
        &mut self,
        above: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let player = self.open.as_ref()?.player.clone();
        player.update(cx, |player, cx| player.render_full(above, window, cx))
    }

    fn player(&self, of: &FileOf, cx: &App) -> Option<&Entity<PlayerView>> {
        let player = self.open.as_ref().map(|open| &open.player);
        player.filter(|player| player.read(cx).of() == of)
    }

    /// Nothing is heard, shown or asked for any more.
    fn close(&mut self) {
        self.open = None;
    }

    /// Plays a file, or stops it for a while if it is the one that plays.
    fn toggle(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(player) = self.player(&source.of, cx) {
            player.update(cx, |player, cx| player.toggle(cx));
            return;
        }
        self.not_played = None;
        self.close();
        stop_others(cx);
        let of = source.of.clone();
        let opener = self.openers.entry(of.clone());
        let opener = opener.or_insert_with(|| cx.focus_handle()).clone();
        let shared = self.shared.clone();
        let player = cx.new(|cx| PlayerView::new(source, 0., opener, shared, window, cx));
        let subscriptions = [
            cx.observe(&player, |_, _, cx| cx.notify()),
            cx.subscribe(&player, move |this, _, Failed, cx| {
                this.close();
                this.not_played = Some(of.clone());
                cx.notify();
            }),
        ];
        self.open = Some(Open {
            player,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    fn render_listing(&self, listing: &Listing, space: Space, cx: &mut Context<Self>) -> Div {
        match listing {
            Listing::Loading => empty(
                "files-loading",
                Icon::Folder,
                words::LOADING.into(),
                Aria::Status,
            ),
            Listing::Failed { text, can_reload } => {
                let reload = can_reload.then(|| {
                    Button::new("reload", "再読み込み", Skin::BELOW_QUIET)
                        .min_h(px(38.))
                        .px(px(15.))
                        .child("再読み込み")
                        .on_click(cx.listener(|this, _, window, cx| this.load(window, cx)))
                });
                empty("files-problem", Icon::Info, text.clone(), Aria::Alert).children(reload)
            }
            Listing::Here {
                recordings,
                services,
                problem: old,
            } => {
                let old = old.as_ref().map(|text| {
                    // As far from the top of the card as from its sides.
                    let above = match self.place {
                        Place::Page => padding(space) - ABOVE_LIST,
                        Place::Titled | Place::Panel => px(0.),
                    };
                    div().mt(above).child(problem("files-old", text.clone()))
                });
                let has_problem = old.is_some();
                let list = match recordings.is_empty() {
                    true => empty(
                        "files-empty",
                        Icon::Folder,
                        words::NONE.into(),
                        Aria::Status,
                    ),
                    false => {
                        div().children(recordings.iter().enumerate().map(|(at, recording)| {
                            let is_first = at == 0 && !has_problem;
                            let can_make = services.is_some();
                            self.render_recording(recording, is_first, can_make, space, cx)
                        }))
                    }
                };
                div().children(old).child(list)
            }
        }
    }

    fn render_recording(
        &self,
        recording: &RecordingSummary,
        is_first: bool,
        can_make: bool,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = |part: &str| SharedString::from(format!("{part}-{}", recording.id));
        let when = date_and_time(recording.started_at);
        let time = length(recording);
        let length = words::length(time);
        let video = words::video(recording.video);
        // In the panel nothing is above the first one but the heading of the panel.
        let above = match self.place {
            Place::Panel if is_first => 0.,
            _ => 18.,
        };
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .pt(px(above))
            .pb(px(14.))
            .typed(Type::new(14., 600., 1.6))
            .child(
                div()
                    .id(id("when"))
                    .role(Aria::Heading)
                    .aria_level(if self.place == Place::Titled { 3 } else { 2 })
                    .aria_label(format!("{when} ・ {length}"))
                    .test_support()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .min_w_0()
                    .child(format!("{when} "))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::QUIET)
                            .child(format!("・ {length}")),
                    ),
            )
            .child(
                div()
                    .id(id("video"))
                    .role(Aria::Label)
                    .aria_label(video)
                    .test_support()
                    .flex_none()
                    .child(tag(video)),
            );
        let broken = recording.interrupted.then_some(words::INTERRUPTED);
        let note = [broken, words::video_note(recording.video)];
        let note: String = note.into_iter().flatten().collect();
        let files = names(&recording.files).into_iter().zip(&recording.files);
        div()
            .id(id("recording"))
            .role(Aria::ListItem)
            .test_support()
            .child(head)
            .when(!note.is_empty(), |list| list.child(hint("note", note)))
            .children(self.render_texts(recording, can_make, space, cx))
            .children(files.map(|(name, file)| {
                let source = Source {
                    of: self.file_of(recording, file),
                    file: file.clone(),
                    label: name.into(),
                    seconds: time.as_secs_f64(),
                };
                self.render_file(source, space, cx)
            }))
    }

    fn render_file(
        &self,
        source: Source,
        space: Space,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Source {
            of, file, label, ..
        } = &source;
        let id = |part: &str| SharedString::from(format!("{part}-{}-{}", of.recording, of.name));
        let symbol = match file.kind {
            RecordingFileKind::CompositeVideo => Icon::Camera,
            RecordingFileKind::Manifest => Icon::File,
            _ => Icon::Wave,
        };
        let saving = self.shared.savings.read(cx).of(of);
        let below: String = match saving {
            Some(Saving::Writing(percent)) => words::saving(percent),
            Some(Saving::Saved) => words::SAVED.into(),
            Some(Saving::Failed) | None => size(file.size_bytes),
        };
        let name = Name {
            id: id("name"),
            text: label.clone(),
        };
        let player = self.player(of, cx).cloned();
        let play = (file.kind != RecordingFileKind::Manifest).then(|| {
            let runs = player.as_ref().is_some_and(|open| open.read(cx).runs());
            let button = match runs {
                true => button(id("play"), "一時停止", Icon::Pause),
                false => button(id("play"), words::play(label), Icon::Play),
            };
            let source = source.clone();
            let toggle = cx.listener(move |this: &mut Self, _, window, cx| {
                this.toggle(source.clone(), window, cx);
            });
            let opener = self.openers.get(of);
            button
                .when_some(opener, |button, opener| button.track_focus(opener))
                .on_click(toggle)
        });
        // One button, so that the keyboard stays on it.
        let save = match saving {
            Some(Saving::Writing(_)) => {
                let of = of.clone();
                button(id("save"), words::stop_saving(label), Icon::Close).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let savings = this.shared.savings.clone();
                        savings.update(cx, |savings, cx| savings.stop(&of, cx));
                    },
                ))
            }
            _ => {
                let (of, file) = (of.clone(), file.clone());
                button(id("save"), words::save(label), Icon::Download).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let savings = this.shared.savings.clone();
                        savings.update(cx, |savings, cx| {
                            savings.save(of.clone(), &file, window, cx);
                        });
                    },
                ))
            }
        };
        let row = self
            .render_row(symbol, name, below_name(id("size"), below), space)
            .children(play)
            .child(save);
        let not_played = self.not_played.as_ref() == Some(of);
        div()
            .id(id("file"))
            .role(Aria::Group)
            .aria_label(label.clone())
            .test_support()
            .child(row)
            .children(player)
            .when(not_played, |list| {
                list.child(problem("not-played", words::NOT_PLAYED))
            })
            .when(saving == Some(Saving::Failed), |list| {
                list.child(problem("not-saved", words::NOT_SAVED))
            })
    }
}

impl Files {
    /// The beginning of a row: a symbol, and beside it what it is and what there is to know about it.
    fn render_row(
        &self,
        symbol: Icon,
        name: impl IntoElement,
        below: impl IntoElement,
        space: Space,
    ) -> Div {
        let small = space.is_small();
        let gap = match self.place {
            Place::Panel => 5.,
            _ if small => 6.,
            _ => 9.,
        };
        let symbol = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(if small { 30. } else { 36. }))
            .rounded(px(10.))
            .bg(theme::SOFT)
            .child(symbol.view(px(18.), theme::ACCENT));
        let about = div()
            .flex_1()
            .min_w_0()
            .typed(Type::new(if small { 12. } else { 13. }, 400., 1.6))
            .child(name)
            .child(below);
        div()
            .flex()
            .items_center()
            .gap(px(gap))
            .py(px(10.))
            .border_t_1()
            .border_color(theme::LINE)
            .child(symbol)
            .child(about)
    }
}

impl Render for Files {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let space = Space::of(window, cx);
        let what = match self.reads {
            Some(_) => transcript::TRANSCRIPT,
            None => RECORDINGS,
        };
        let files = div()
            .id("files")
            .role(Aria::Region)
            .aria_label(what)
            .test_support()
            .min_w_0();
        let Some(listing) = self.listing.as_ref().filter(|_| self.right.is_given()) else {
            return files;
        };
        let files = files
            .when(self.place != Place::Panel, |files| {
                files
                    .p(padding(space))
                    .rounded(theme::radius(window))
                    .border_1()
                    .border_color(theme::LINE)
                    .bg(theme::PAPER)
            })
            .when(self.place == Place::Page, |files| files.pt(ABOVE_LIST));
        let is_loading = matches!(listing, Listing::Loading);
        let listing = match &self.reads {
            Some(Reads::Open { view, .. }) => {
                return files
                    .when(self.place == Place::Panel, |files| {
                        files.track_focus(&self.heading)
                    })
                    .child(view.clone());
            }
            // Nobody has to see that the list comes first.
            Some(Reads::Wanted(_)) if is_loading => empty(
                "transcript-loading",
                Icon::Note,
                transcript::LOADING.into(),
                Aria::Status,
            ),
            _ => self.render_listing(listing, space, cx),
        };
        let title = Type::new(17., 700., 1.4);
        let title = (self.place == Place::Titled).then(|| {
            div()
                .id("files-title")
                .role(Aria::Heading)
                .aria_level(2)
                .aria_label(RECORDINGS)
                .pb(px(18.))
                .border_b_1()
                .border_color(theme::LINE)
                .typed(title)
                .child(spaced(RECORDINGS, px(title.size * theme::HEADING_SPACING)))
        });
        files.children(title).child(listing)
    }
}

/// The small text in a row.
fn below_name(id: SharedString, text: impl Into<SharedString>) -> impl IntoElement {
    let text = text.into();
    div()
        .id(id)
        .role(Aria::Label)
        .aria_label(text.clone())
        .test_support()
        .typed(Type::new(11., 400., 1.6))
        .text_color(theme::QUIET)
        .child(text)
}

/// A button at the end of a row.
fn button(id: SharedString, name: impl Into<SharedString>, icon: Icon) -> Button {
    Button::new(id, name, Skin::BARE)
        .tip()
        .size(px(31.))
        .icon(icon, icon::SMALL)
}

/// Above the list on a page that already has the heading.
const ABOVE_LIST: Pixels = px(12.);

/// Of the card.
fn padding(space: Space) -> Pixels {
    match space.is_small() {
        true => px(15.),
        false => space.across(18., 2., 32.),
    }
}

/// Stands for the list as long as there is nothing in it.
fn empty(id: &'static str, icon: Icon, text: SharedString, role: Aria) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .py(px(44.))
        .typed(Type::new(13., 400., 1.6))
        .text_color(theme::QUIET)
        .child(icon.view(px(34.), theme::QUIET))
        .child(
            div()
                .id(id)
                .role(role)
                .aria_label(text.clone())
                .test_support()
                .text_center()
                .child(text),
        )
}

fn length(recording: &RecordingSummary) -> Duration {
    Duration::from_millis(recording.ended_at.0.saturating_sub(recording.started_at.0))
}

/// What the files are called. Those that would have the same name are numbered: the parts of a video that was lost and
/// added again, or two people of the same name.
fn names(files: &[RecordingFile]) -> Vec<String> {
    let names: Vec<_> = files.iter().map(|file| words::file(&file.kind)).collect();
    let number = |(at, name): (usize, &String)| {
        let same = |names: &[String]| names.iter().filter(|other| *other == name).count();
        match same(&names) {
            1 => name.clone(),
            _ => words::numbered(name, same(&names[..=at])),
        }
    };
    names.iter().enumerate().map(number).collect()
}

fn size(bytes: u64) -> String {
    match bytes {
        ..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1_000_000.),
    }
}

/// A name in one line. One that is too long is cut in the middle, because its end says what kind of file it is. The tip
/// then has all of it.
#[derive(IntoElement)]
struct Name {
    id: SharedString,
    text: SharedString,
}

impl RenderOnce for Name {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { id, text } = self;
        let is_cut = window.use_keyed_state(id.clone(), cx, |_, _| false);
        let shows_tip = *is_cut.read(cx);
        let whole = text.clone();
        // Only here it is known how much room there is.
        let look = canvas(
            move |bounds, window, cx| {
                let style = window.text_style();
                let size = style.font_size.to_pixels(window.rem_size());
                let runs = [style.to_run(whole.len())];
                let line = window.text_system().shape_line(whole, size, &runs, None);
                let now = line.width > bounds.size.width + px(0.5);
                if now != *is_cut.read(cx) {
                    cx.defer(move |cx| {
                        is_cut.update(cx, |is_cut, cx| {
                            *is_cut = now;
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        );
        div()
            .id(id)
            .role(Aria::Label)
            .aria_label(text.clone())
            .test_support()
            .relative()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_middle()
            .child(text.clone())
            .child(look.absolute().inset_0())
            .when(shows_tip, |name| {
                name.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use clowdermeet_protocol::ParticipantId;

    use super::*;

    fn file(kind: RecordingFileKind) -> RecordingFile {
        RecordingFile {
            name: "file".into(),
            size_bytes: 1,
            kind,
        }
    }

    #[test]
    fn files_of_the_same_name_are_numbered() {
        let voice = |id: &str, name: &str| {
            file(RecordingFileKind::ParticipantAudio {
                participant_id: ParticipantId(id.into()),
                display_name: name.into(),
            })
        };
        let files = [
            file(RecordingFileKind::CompositeVideo),
            file(RecordingFileKind::CompositeVideo),
            file(RecordingFileKind::MixedAudio),
            voice("1", "参加者B"),
            voice("2", "参加者A"),
            voice("3", "参加者B"),
        ];
        assert_eq!(
            names(&files),
            [
                "映像（全員）その1",
                "映像（全員）その2",
                "全員の音声（ミックス）",
                "参加者Bの音声その1",
                "参加者Aの音声",
                "参加者Bの音声その2",
            ]
        );
    }

    #[test]
    fn a_small_file_never_has_a_size_of_nothing() {
        let sizes = [0, 1, 2_000, 999_999, 1_000_000, 84_200_000].map(size);
        assert_eq!(
            sizes,
            ["0 KB", "1 KB", "2 KB", "1000 KB", "1.0 MB", "84.2 MB"]
        );
    }
}
