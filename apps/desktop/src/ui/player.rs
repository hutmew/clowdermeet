//! What plays a recording: its picture, and the controls below it. They are the same below a row of the list and in full
//! screen. Of all that play something one has a player, see `HasPlayer`.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use clowdermeet_protocol::{RecordingFile, RecordingFileKind};
use gpui_kit::accesskit::ActionData;
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AccessibleAction, AnyElement, App, Context, Div, EntityId, EventEmitter, FocusHandle, Global,
    HitboxBehavior, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, Orientation, Pixels, Point, Rgba, Role, SharedString, Subscription, Task,
    TestSupportExt as _, Window, canvas, div, px, relative, surface,
};

use super::button::{Button, Skin, focus_ring};
use super::icon::{self, Icon};
use super::parts::running_time;
use super::recording::clock;
use super::shared::{Calls, Shared};
use super::space::Space;
use super::theme::{self, Type};
use crate::backend::FileOf;
use crate::call::pixels::PixelBuffer;
use crate::playback::{PlayState, Playback, Player, SoundSink};

/// How long the controls stay in full screen after the last movement.
const REST: Duration = Duration::from_secs(3);

/// How often we look for a picture that comes late, while nothing plays.
const LOOK: Duration = Duration::from_millis(100);

/// A file, and what the list says about it.
#[derive(Clone)]
pub struct Source {
    pub of: FileOf,
    pub file: RecordingFile,
    pub label: SharedString,
    /// How long the recording was. Counts until the file tells its own length.
    pub seconds: f64,
}

/// Whoever opens a player at times. One file plays at a time, in all windows.
pub trait HasPlayer: Sized + 'static {
    /// Something else plays now, so this one drops its player.
    fn let_go(&mut self, cx: &mut Context<Self>);
}

/// Whoever has opened the last player, and how it lets go of that.
#[derive(Default)]
struct Plays(Option<(EntityId, LetGo)>);

type LetGo = Box<dyn Fn(&mut App)>;

impl Global for Plays {}

/// For whoever is about to open a player. If somebody else had one, it is gone after this. Their own one they drop
/// themselves.
pub fn stop_others<Whoever: HasPlayer>(cx: &mut Context<Whoever>) {
    let (id, this) = (cx.entity_id(), cx.weak_entity());
    let let_go = move |cx: &mut App| {
        let _ = this.update(cx, Whoever::let_go);
    };
    let plays = cx.default_global::<Plays>();
    let before = plays.0.replace((id, Box::new(let_go)));
    if let Some((_, let_go)) = before.filter(|(other, _)| *other != id) {
        let_go(cx);
    }
}

/// Plays one file, from the moment when it is made until it is dropped.
pub struct PlayerView {
    source: Source,
    shared: Shared,
    player: Rc<dyn Player>,
    playback: Playback,
    way: Way,
    /// A call has begun or ended since. The sound of this player would go the wrong way.
    is_astray: bool,
    /// The last one that there was.
    picture: Option<PixelBuffer>,
    full: Option<Full>,
    /// Somebody holds the mark on the line.
    drags: bool,
    focus: Focus,
    /// Gets the keyboard when the player goes away.
    opener: FocusHandle,
    _news: Task<()>,
    _late_pictures: Task<()>,
    _subscriptions: [Subscription; 3],
}

/// The file cannot be played, or not to its end.
pub struct Failed;

impl EventEmitter<Failed> for PlayerView {}

/// It is at another place, or it has begun or stopped to play. While it plays it says so ten times a second.
pub struct Moved;

impl EventEmitter<Moved> for PlayerView {}

/// Where a player is heard. It stays like that for its whole life.
struct Way {
    during_call: bool,
    sound: Option<Arc<dyn SoundSink>>,
}

impl Way {
    fn now(calls: &Calls) -> Self {
        Self {
            during_call: calls.is_on(),
            sound: calls.sound(),
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        let same_sound = match (&self.sound, &other.sound) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        self.during_call == other.during_call && same_sound
    }
}

/// While it fills the window.
struct Full {
    /// The window did not fill the screen before, so it does not have to afterwards.
    with_window: bool,
    /// The window has filled the screen since.
    fills_screen: bool,
    /// Nobody has moved for a while, so nothing but the picture is there.
    rests: bool,
    pointer: Option<Point<Pixels>>,
    resting: Task<()>,
}

/// The same below the row and in full screen, so the keyboard stays where it is when that changes.
struct Focus {
    /// Around all of it.
    player: FocusHandle,
    toggle: FocusHandle,
    line: FocusHandle,
    full: FocusHandle,
}

impl Focus {
    /// Somebody uses the player with the keyboard. That is so also when the last frame did not have it any more.
    fn is_here(&self, window: &Window) -> bool {
        let all = [&self.player, &self.toggle, &self.line, &self.full];
        all.iter().any(|one| one.is_focused(window))
    }
}

/// In whole seconds, so that the mark and the time beside it arrive at the end together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    at: u64,
    end: u64,
}

impl PlayerView {
    /// It plays at once, from the second `begin` on. `opener` is what somebody has pressed for that. Call `stop_others`
    /// before.
    pub fn new(
        source: Source,
        begin: f64,
        opener: FocusHandle,
        shared: Shared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release_in(window, |this, window, cx| {
            if this.focus.is_here(window) {
                this.opener.focus(window, cx);
            }
            this.give_screen_back(window);
        })
        .detach();
        let own_window = window.window_handle();
        let subscriptions = [
            cx.observe(&shared.calls, |this, calls, cx| {
                this.is_astray = !this.way.is_same(&Way::now(calls.read(cx)));
                if this.is_astray {
                    this.player.pause();
                    this.read(cx);
                }
            }),
            cx.observe_window_bounds(window, Self::follow_window),
            // Also those that move the keyboard from one control to the next.
            cx.observe_keystrokes(move |this, _, window, cx| {
                if window.window_handle() == own_window {
                    this.stir(cx);
                }
            }),
        ];
        let way = Way::now(shared.calls.read(cx));
        let player = open(&source, begin, &shared, cx);
        let late_pictures = match source.file.kind {
            RecordingFileKind::CompositeVideo => Self::look_for_late_pictures(cx),
            _ => Task::ready(()),
        };
        Self {
            _news: Self::listen(&*player, cx),
            playback: now(&*player),
            source,
            shared,
            player,
            way,
            is_astray: false,
            picture: None,
            full: None,
            drags: false,
            focus: Focus {
                player: cx.focus_handle(),
                toggle: cx.focus_handle(),
                line: cx.focus_handle().tab_stop(true),
                full: cx.focus_handle(),
            },
            opener,
            _late_pictures: late_pictures,
            _subscriptions: subscriptions,
        }
    }

    fn listen(player: &dyn Player, cx: &mut Context<Self>) -> Task<()> {
        let mut news = player.watch();
        cx.spawn(async move |this, cx| {
            while news.changed().await.is_ok() {
                let playback = *news.borrow_and_update();
                let Ok(()) = this.update(cx, |this, cx| this.hear(playback, cx)) else {
                    return;
                };
            }
        })
    }

    fn hear(&mut self, playback: Playback, cx: &mut Context<Self>) {
        let before = (self.playback.state, self.shown());
        self.playback = playback;
        cx.emit(Moved);
        if playback.state == PlayState::Failed {
            cx.emit(Failed);
        }
        // The player tells it ten times a second.
        if before != (playback.state, self.shown()) {
            cx.notify();
        }
    }

    /// Does not wait until the player tells it.
    fn read(&mut self, cx: &mut Context<Self>) {
        let playback = now(&*self.player);
        self.hear(playback, cx);
    }

    /// While something plays, each frame of the window looks for a picture. This is for the one that comes after somebody
    /// has gone to another place, or has just stopped.
    fn look_for_late_pictures(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let looked = this.update(cx, |this, cx| {
                    if !this.runs()
                        && let Some(picture) = this.player.picture()
                    {
                        this.picture = Some(picture);
                        cx.notify();
                    }
                });
                if looked.is_err() {
                    return;
                }
            }
        })
    }

    pub fn of(&self) -> &FileOf {
        &self.source.of
    }

    /// It plays, or it will as soon as it can.
    pub fn runs(&self) -> bool {
        matches!(self.playback.state, PlayState::Opening | PlayState::Playing)
    }

    /// Where it is.
    pub fn second(&self) -> f64 {
        self.playback.at
    }

    fn has_pictures(&self) -> bool {
        self.source.file.kind == RecordingFileKind::CompositeVideo
    }

    fn shown(&self) -> Shown {
        let end = self.playback.length.unwrap_or(self.source.seconds) as u64;
        Shown {
            at: (self.playback.at as u64).min(end),
            end,
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.runs() {
            self.player.pause();
        } else if self.is_astray {
            self.open_again(cx);
        } else {
            self.player.play();
        }
        self.read(cx);
    }

    /// Goes on where it was, with a player whose sound goes the right way.
    fn open_again(&mut self, cx: &mut Context<Self>) {
        let place = match self.playback.state {
            PlayState::Ended => 0.,
            _ => self.playback.at,
        };
        self.way = Way::now(self.shared.calls.read(cx));
        self.is_astray = false;
        self.player = open(&self.source, place, &self.shared, cx);
        self._news = Self::listen(&*self.player, cx);
    }

    /// If it does not play already. After `go_to` it goes on from there.
    pub fn play(&mut self, cx: &mut Context<Self>) {
        if !self.runs() {
            self.toggle(cx);
        }
    }

    /// Exactly there, and it goes on or stands still as before. After its end it stands still.
    pub fn go_to(&mut self, second: f64, cx: &mut Context<Self>) {
        self.player.go_to(second.max(0.));
        self.read(cx);
    }

    /// The mark on the line stands at whole seconds, and it can be there already.
    fn move_mark(&mut self, second: u64, cx: &mut Context<Self>) {
        let Shown { at, end } = self.shown();
        let second = second.min(end);
        if second != at {
            self.go_to(second as f64, cx);
        }
    }

    /// `share` of the whole length.
    fn go_to_share(&mut self, share: f32, cx: &mut Context<Self>) {
        let end = self.shown().end;
        self.move_mark((f64::from(share) * end as f64).round() as u64, cx);
    }

    /// The same keys as for a slider in a browser.
    fn on_line_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let Shown { at, end } = self.shown();
        let far = (end / 10).max(1);
        let second = match event.keystroke.key.as_str() {
            "right" | "up" => at + 1,
            "left" | "down" => at.saturating_sub(1),
            "pageup" => at + far,
            "pagedown" => at.saturating_sub(far),
            "home" => 0,
            "end" => end,
            _ => return,
        };
        self.move_mark(second, cx);
        cx.stop_propagation();
    }

    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fills_screen = window.is_fullscreen();
        self.full = Some(Full {
            with_window: !fills_screen,
            fills_screen,
            rests: false,
            pointer: None,
            resting: Task::ready(()),
        });
        if !fills_screen {
            (self.shared.outside.fill_screen)(true, window);
        }
        // Escape has to reach the player also if somebody came here with the mouse.
        self.focus.full.focus(window, cx);
        self.stir(cx);
        cx.notify();
    }

    fn stop_filling(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.give_screen_back(window);
        self.focus.full.focus(window, cx);
        cx.notify();
    }

    fn give_screen_back(&mut self, window: &mut Window) {
        if self.full.take().is_some_and(|full| full.with_window) {
            (self.shared.outside.fill_screen)(false, window);
        }
    }

    /// macOS has its own ways out of a window that fills the screen, and the player goes along.
    fn follow_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fills_screen = window.is_fullscreen();
        match &mut self.full {
            Some(full) if fills_screen => full.fills_screen = true,
            Some(full) if full.fills_screen => {
                full.with_window = false;
                self.stop_filling(window, cx);
            }
            _ => {}
        }
    }

    /// Somebody moves, so the controls are there for a while.
    fn stir(&mut self, cx: &mut Context<Self>) {
        let Some(full) = &mut self.full else {
            return;
        };
        full.resting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(full) = &mut this.full {
                    full.rests = true;
                    cx.notify();
                }
            });
        });
        if std::mem::replace(&mut full.rests, false) {
            cx.notify();
        }
    }

    fn follow_pointer(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(full) = &mut self.full
            && full.pointer.replace(pointer) != Some(pointer)
        {
            self.stir(cx);
        }
    }

    /// Takes the picture for this frame, and asks for the next frame.
    fn look_for_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_pictures() {
            return;
        }
        if let Some(picture) = self.player.picture() {
            self.picture = Some(picture);
        }
        if self.runs() {
            // Nobody draws a window that is out of sight. That must not keep the player.
            let this = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.notify());
            });
        }
    }

    fn render_picture(&self) -> impl IntoElement {
        div()
            .id("player-picture")
            .role(Role::Video)
            .aria_label(self.source.label.clone())
            .test_support()
            .size_full()
            .overflow_hidden()
            .bg(BLACK)
            .children(self.picture.as_ref().map(|picture| {
                surface(picture.for_drawing())
                    .object_fit(ObjectFit::Contain)
                    .size_full()
            }))
    }

    fn render_controls(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let button = |id, name, icon: Icon, focus| {
            Button::new(id, name, Skin::QUIET)
                .tip()
                .size(CONTROL)
                .icon(icon, icon::SMALL)
                .track_focus(focus)
        };
        let (name, icon) = match self.runs() {
            true => ("再生を一時停止", Icon::Pause),
            false => ("再生を再開", Icon::Play),
        };
        let toggle = button("player-toggle", name, icon, &self.focus.toggle)
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        let full = self.has_pictures().then(|| match self.full {
            None => button(
                "player-full",
                "全画面表示",
                Icon::FullScreen,
                &self.focus.full,
            )
            .on_click(cx.listener(|this, _, window, cx| this.fill(window, cx))),
            Some(_) => button(
                "leave-full",
                "全画面表示を終了",
                Icon::FullScreen,
                &self.focus.full,
            )
            .on_click(cx.listener(|this, _, window, cx| this.stop_filling(window, cx))),
        });
        let time = running_time(self.shown().text(), Type::new(12., 400., 1.6));
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(toggle)
            .child(self.render_line(window, cx))
            .child(time)
            .children(full)
    }

    /// Where it is between the beginning and the end.
    fn render_line(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.shown();
        let Shown { at, end } = shown;
        let share = match end {
            0 => 0.,
            _ => at as f32 / end as f32,
        };
        let focused = self.focus.line.is_focused(window) && window.last_input_was_keyboard();
        let bar = |color| {
            div()
                .absolute()
                .left_0()
                .top((LINE - BAR) / 2.)
                .h(BAR)
                .rounded(BAR / 2.)
                .bg(color)
        };
        // Its middle goes from the one end to the other without leaving the line.
        let mark = div()
            .absolute()
            .top((LINE - MARK) / 2.)
            .left_0()
            .right(MARK)
            .h(MARK)
            .child(
                div()
                    .absolute()
                    .left(relative(share))
                    .size(MARK)
                    .rounded_full()
                    .bg(theme::ACCENT),
            );
        let done = div()
            .absolute()
            .inset_0()
            .right(MARK)
            .child(bar(theme::ACCENT).w(relative(share)));
        // What a screen reader can do with it.
        let act = |act: fn(&mut Self, Option<&ActionData>, &mut Context<Self>)| {
            let this = cx.weak_entity();
            move |data: Option<&ActionData>, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| act(this, data, cx));
            }
        };
        let forward = act(|this, _, cx| this.move_mark(this.shown().at + 1, cx));
        let back = act(|this, _, cx| this.move_mark(this.shown().at.saturating_sub(1), cx));
        let set = act(|this, data, cx| {
            if let Some(ActionData::NumericValue(second)) = data {
                this.move_mark(second.max(0.) as u64, cx);
            }
        });
        div()
            .id("player-line")
            .role(Role::Slider)
            .aria_label("再生位置")
            .aria_value(shown.text())
            .aria_numeric_value(at as f64)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(end as f64)
            .aria_numeric_value_step(1.)
            .aria_orientation(Orientation::Horizontal)
            .test_support()
            .track_focus(&self.focus.line)
            .relative()
            .flex_1()
            .min_w_0()
            .mx(px(2.))
            .h(LINE)
            .cursor_pointer()
            .on_key_down(cx.listener(Self::on_line_key))
            .on_a11y_action(AccessibleAction::Increment, forward)
            .on_a11y_action(AccessibleAction::Decrement, back)
            .on_a11y_action(AccessibleAction::SetValue, set)
            .child(bar(REST_OF_LINE).right_0())
            .child(done)
            .child(mark)
            .child(self.render_grip(cx))
            .when(focused, |line| line.child(focus_ring(px(2.))))
    }

    /// Lies over the line and brings the mark to the pointer, also when that leaves the line while it is held.
    fn render_grip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, grip, window, _| {
                let (left, width) = (bounds.left() + MARK / 2., bounds.size.width - MARK);
                let share = move |pointer: Point<Pixels>| {
                    let share = (pointer.x - left) / width.max(px(1.));
                    share.clamp(0., 1.)
                };
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseDownEvent, phase, window, cx| {
                        let is_ours = event.button == MouseButton::Left && grip.is_hovered(window);
                        if phase.bubble() && is_ours {
                            let _ = this.update(cx, |this, cx| {
                                this.drags = true;
                                this.go_to_share(share(event.position), cx);
                            });
                        }
                    }
                });
                window.on_mouse_event({
                    let this = this.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if !phase.bubble() {
                            return;
                        }
                        let _ = this.update(cx, |this, cx| {
                            // It may have been let go where we do not hear of it.
                            this.drags &= event.pressed_button == Some(MouseButton::Left);
                            if this.drags {
                                this.go_to_share(share(event.position), cx);
                            }
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                    let _ = this.update(cx, |this, _| this.drags = false);
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// It lies over the whole window.
    pub fn is_large(&self) -> bool {
        self.full.is_some()
    }

    /// For when something above the large player had the keyboard and is gone.
    pub fn take_keyboard(&self, window: &mut Window, cx: &mut App) {
        self.focus.full.focus(window, cx);
    }

    /// Over the whole window, if somebody wants it like that. `above` stands above the picture, and the keyboard gets
    /// there too.
    pub fn render_full(
        &mut self,
        above: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let rests = self.full.as_ref()?.rests;
        self.look_for_picture(window, cx);
        let margin = Space::of(window, cx).margin();
        let controls = div()
            .absolute()
            .left(margin)
            .right(margin)
            .bottom(margin)
            .px(px(12.))
            .py(px(6.))
            .rounded(theme::SMALL_RADIUS)
            .bg(theme::CAPTION)
            // They stay there for the keyboard, and for those who do not see them.
            .opacity(if rests { 0. } else { 1. })
            .child(self.render_controls(window, cx));
        let player = div()
            .focus_trap("large-player", &self.focus.player)
            .role(Role::Group)
            .aria_label(self.source.label.clone())
            .absolute()
            .inset_0()
            .bg(BLACK)
            .occlude()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.follow_pointer(event.position, cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.stop_filling(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.render_picture())
            .child(
                div()
                    .absolute()
                    .top(margin)
                    .left_0()
                    .right_0()
                    .children(above),
            )
            .child(controls);
        Some(player.into_any_element())
    }
}

impl Render for PlayerView {
    /// Below the row of the file.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_here = self.full.is_none();
        if is_here {
            self.look_for_picture(window, cx);
        }
        let picture = self.has_pictures().then(|| {
            div()
                .relative()
                .w_full()
                .aspect_ratio(16. / 9.)
                .bg(BLACK)
                .children(is_here.then(|| self.render_picture()))
                .child(corners())
        });
        // In full screen the controls are there, and their place here stays.
        let controls = match is_here {
            true => self.render_controls(window, cx),
            false => div().h(CONTROL),
        };
        div()
            .id("player")
            .test_support()
            .when(is_here, |player| player.track_focus(&self.focus.player))
            .p(px(12.))
            .mb(px(12.))
            .rounded(px(12.))
            .bg(theme::TINT)
            .children(picture)
            .child(controls)
    }
}

impl Shown {
    fn text(self) -> String {
        let clock = |seconds| clock(Duration::from_secs(seconds));
        format!("{} / {}", clock(self.at), clock(self.end))
    }
}

fn now(player: &dyn Player) -> Playback {
    *player.watch().borrow()
}

fn open(
    source: &Source,
    begin: f64,
    shared: &Shared,
    cx: &mut Context<PlayerView>,
) -> Rc<dyn Player> {
    let player = shared.play(source.of.clone(), source.file.clone(), source.seconds, cx);
    if begin > 0. {
        player.go_to(begin);
    }
    player
}

const BLACK: Rgba = theme::hex(0x000000ff);

/// The buttons, and with them the row of the controls.
const CONTROL: Pixels = px(36.);
/// Where the pointer catches the line.
const LINE: Pixels = px(20.);
const BAR: Pixels = px(3.);
const MARK: Pixels = px(15.);
const REST_OF_LINE: Rgba = theme::hex(0xa8b0b8a0);

/// gpui cannot cut a video at its corners, so a frame in the colour of what is around it is painted over them.
fn corners() -> Div {
    const RADIUS: Pixels = px(4.);
    const WIDTH: Pixels = px(2.);
    div()
        .absolute()
        .inset(-WIDTH)
        .rounded(RADIUS + WIDTH)
        .border(WIDTH)
        .border_color(theme::blend(theme::TINT, theme::PAPER, theme::TINT.a))
}
