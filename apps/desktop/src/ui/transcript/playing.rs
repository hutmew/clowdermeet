//! The player above the lines, and which line is heard.

use clowdermeet_protocol::{LineId, RecordingFile, RecordingFileKind};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, Role as Aria, SharedString, Subscription, TestSupportExt as _, Window,
    div, px,
};

use super::{BETWEEN, Reading, Text, recorded};
use crate::backend::FileOf;
use crate::ui::page::problem;
use crate::ui::player::{Failed, HasPlayer, Moved, PlayerView, Source, stop_others};
use crate::ui::theme::{self, Typed as _};
use crate::ui::words::records::{NOT_PLAYED, file};

/// So much earlier than its line a recording is played, or the first word would be cut. In seconds.
const LEAD: f64 = 0.5;

/// The player, from the first press on a time on.
pub(super) struct Open {
    player: Entity<PlayerView>,
    label: SharedString,
    _subscriptions: [Subscription; 2],
}

/// What is heard.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Played {
    /// None before the first one.
    pub(super) line: Option<LineId>,
    /// It is not standing still.
    pub(super) runs: bool,
}

impl HasPlayer for Reading {
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.close_player();
        cx.notify();
    }
}

impl Reading {
    /// The file with everybody's voice. If it was lost, nothing can be played.
    pub(super) fn mix(&self) -> Option<&RecordingFile> {
        let mut files = self.recording.as_ref()?.files.iter();
        files.find(|file| file.kind == RecordingFileKind::MixedAudio)
    }

    /// Nothing plays any more.
    pub fn close_player(&mut self) {
        self.open = None;
        self.played = None;
        self.stuck.clear();
    }

    /// From where something was said then.
    pub(super) fn play_from(&mut self, ms: u64, window: &mut Window, cx: &mut Context<Self>) {
        let second = (ms as f64 / 1000. - LEAD).max(0.);
        if let Some(open) = &self.open {
            open.player.update(cx, |player, cx| {
                player.go_to(second, cx);
                player.play(cx);
            });
            return cx.notify();
        }
        let (Some(mix), Some(recording)) = (self.mix().cloned(), self.recording.clone()) else {
            return;
        };
        self.not_played = false;
        stop_others(cx);
        let label = SharedString::from(file(&mix.kind));
        let source = Source {
            of: FileOf {
                recording: recording.id.clone(),
                name: mix.name.clone(),
                session: self.of.session.clone(),
            },
            file: mix,
            label: label.clone(),
            seconds: recorded(&recording).as_secs_f64(),
        };
        let (opener, shared) = (self.focus.clone(), self.shared.clone());
        let player = cx.new(|cx| PlayerView::new(source, second, opener, shared, window, cx));
        let subscriptions = [
            cx.subscribe(&player, |this, _, Failed, cx| {
                this.close_player();
                this.not_played = true;
                cx.notify();
            }),
            cx.subscribe(&player, |this, _, Moved, cx| {
                if this.follow_player(cx) {
                    cx.notify();
                }
            }),
        ];
        self.open = Some(Open {
            player,
            label,
            _subscriptions: subscriptions,
        });
        self.follow_player(cx);
        cx.notify();
    }

    /// True if something else is heard than before.
    pub(super) fn follow_player(&mut self, cx: &App) -> bool {
        let played = self.open.as_ref().map(|open| {
            let player = open.player.read(cx);
            Played {
                line: self.line_at(player.second()),
                runs: player.runs(),
            }
        });
        std::mem::replace(&mut self.played, played) != played
    }

    /// The last line that has begun at this second, which stays it in the silence after it. One that was just pressed is
    /// it at once, although the player is still before it.
    fn line_at(&self, second: f64) -> Option<LineId> {
        let Text::Here(text) = &self.text else {
            return None;
        };
        // Seconds are not exact, and the player tells them only a few times in each.
        let ms = ((second + LEAD) * 1000.).round() as u64;
        let begun = text.lines.partition_point(|line| line.start_ms <= ms);
        Some(text.lines[begun.checked_sub(1)?].id)
    }

    /// Where the player belongs, or why there is none.
    pub(super) fn render_player_room(&self) -> Option<impl IntoElement + use<>> {
        if self.not_played {
            let problem = problem("not-played", NOT_PLAYED);
            return Some(div().mt(BETWEEN).child(problem));
        }
        self.open.as_ref()?;
        Some(div().mt(BETWEEN).child(self.stuck.room()))
    }

    /// The player. It stays in sight, and lines pass below it, so nothing may shine through.
    pub(super) fn render_player(&self) -> Option<impl IntoElement + use<>> {
        let Open { player, label, .. } = self.open.as_ref()?;
        let small = div()
            .typed(theme::SMALL)
            .text_color(theme::QUIET)
            .child(label.clone());
        let player = div()
            .id("transcript-player")
            .role(Aria::Group)
            .aria_label(label.clone())
            .test_support()
            .tab_group()
            .tab_index(1)
            .tab_stop(false)
            // What it covers gets no press, and scrolls on.
            .block_mouse_except_scroll()
            .px(BLEEDS)
            .pt(px(10.))
            .pb(px(8.))
            .bg(theme::PAPER)
            .child(small)
            // It keeps a distance to what stands below it in the list.
            .child(div().mt(px(5.)).mb(px(-12.)).child(player.clone()));
        Some(self.stuck.show(player.into_any_element(), BLEEDS))
    }
}

/// So far lines and player reach over the edge, for what is around something that has the keyboard.
pub(super) const BLEEDS: gpui_kit::Pixels = px(8.);
