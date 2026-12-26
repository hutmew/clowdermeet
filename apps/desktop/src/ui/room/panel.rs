//! The panel beside the pictures: who is here, and what the AI participant wrote down.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, Pixels, Role, SharedString, TestSupportExt as _, Window, div, px,
};

use super::floor::{voice_icon, voice_name};
use super::{Layout, RoomView};
use crate::call::{Member, Voice};
use crate::ui::assistant::{Assistant, Place, card, orb_of};
use crate::ui::button::{Button, Skin};
use crate::ui::icon::{self, Icon};
use crate::ui::notes::{Density, answer, notes, question, transcript};
use crate::ui::parts::{avatar, tag, wave};
use crate::ui::role_name;
use crate::ui::space::Space;
use crate::ui::text::spaced;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::{COPY_LINK, SETTINGS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    People,
    Notes,
    Transcript,
}

impl RoomView {
    pub(super) fn render_panel(
        &self,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let panel = self.panel()?;
        let grid = self.layout == Layout::Grid;
        let padding = match space {
            _ if grid && space.height <= 750. => px(13.),
            _ if grid && space.height <= 850. => px(15.),
            _ if space.is_narrow() => px(16.),
            _ => space.across(16., 1.4, 24.),
        };
        let assistant = self.assistant.as_ref();
        let card = assistant
            .filter(|_| grid && !space.is_narrow() && !self.is_alone())
            .map(|assistant| {
                div().flex_none().mt(padding).mx(padding).child(card(
                    assistant,
                    Place::Panel,
                    space,
                    self.on_ask(),
                    cx,
                ))
            });
        let written = assistant.filter(|_| panel != Panel::People);
        let last_answer = written
            .and_then(|assistant| Some((&assistant.name, assistant.notes.answer.as_ref()?)))
            .map(|(name, (asked, said))| answer(asked, name, said));
        let content: Vec<AnyElement> = match (panel, assistant) {
            (Panel::Notes, Some(assistant)) => {
                let density = match space.height {
                    _ if !grid => Density::Normal,
                    ..=750. => Density::Tighter,
                    ..=850. => Density::Tight,
                    _ => Density::Normal,
                };
                vec![notes(&assistant.notes, density, self.on_ask()).into_any_element()]
            }
            (Panel::Transcript, Some(assistant)) => {
                vec![transcript(&assistant.transcript, &assistant.voice, cx).into_any_element()]
            }
            _ => vec![
                div()
                    .children(self.render_requests(space, cx))
                    .into_any_element(),
                // The place that `open_requests` scrolls to.
                div().into_any_element(),
                div()
                    .when(self.shows_requests(), |list| list.mt(px(14.)))
                    .child(self.render_list(cx))
                    .into_any_element(),
            ],
        };
        let foot = (panel == Panel::People && self.role().can_manage_entry())
            .then(|| self.render_foot(padding, space, cx));
        let field = written
            .zip(self.question.as_ref())
            .map(|(assistant, input)| {
                let tight = grid && space.height <= 750. || space.is_narrow();
                let room = cx.entity();
                let send = move |window: &mut Window, cx: &mut gpui_kit::App| {
                    room.update(cx, |room, cx| room.send_question(window, cx));
                };
                let inner = if tight { 4. } else { 7. };
                question(input, &assistant.name, grid, inner, send, window, cx)
                    .mx(padding)
                    .mb(padding)
            });
        let top = match panel {
            Panel::People => self.render_heading(cx).px(padding),
            _ => self.render_tabs(panel, space, cx).mx(padding),
        };
        let panel = div()
            .id("panel")
            .role(Role::Complementary)
            .test_support()
            .track_focus(&self.focus.panel)
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .rounded(space.radius())
            .border_1()
            .border_color(theme::LINE)
            .bg(theme::PAPER)
            .child(top)
            .children(card)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        div()
                            .id("scroller")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.panel_scroll)
                            .map(|content| match space.is_narrow() {
                                true => content.px(px(16.)).py(px(14.)),
                                false => content.p(padding),
                            })
                            .children(last_answer)
                            .children(content),
                    )
                    // Says that there is more, and moves what Tab leads to into view.
                    .vertical_scrollbar(&self.panel_scroll),
            )
            .children(field)
            .children(foot);
        Some(
            match (space.is_narrow(), grid) {
                (true, _) => panel
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(space.margin())
                    .right(space.margin())
                    .shadow(theme::shadow())
                    .occlude(),
                (false, true) => panel.flex_none().w(space.across(328., 27., 436.)),
                (false, false) => panel.flex_none().w(space.across(324., 26.6, 438.)),
            }
            .into_any_element(),
        )
    }

    fn render_heading(&self, cx: &mut Context<Self>) -> Div {
        let people = self.state.members.len();
        let others = match &self.assistant {
            Some(_) if !self.is_alone() => " ＋ AI 1名",
            _ => "",
        };
        let title = SharedString::from(format!("参加者　{people}人{others}"));
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                div()
                    .id("people-heading")
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .typed(Type::new(16., 700., 1.4))
                    .child(Icon::People.view(icon::NORMAL, theme::TEXT))
                    .child(spaced(title, px(16. * theme::HEADING_SPACING))),
            )
            .child(self.render_close(cx))
    }

    fn render_close(&self, cx: &mut Context<Self>) -> Button {
        Button::new("close-panel", "パネルを閉じる", Skin::QUIET)
            .tip()
            .size(px(36.))
            .mr(px(-6.))
            .icon(Icon::Close, icon::NORMAL)
            .on_click(cx.listener(|this, _, window, cx| this.close_panel(window, cx)))
    }

    fn render_tabs(&self, chosen: Panel, space: Space, cx: &mut Context<Self>) -> Div {
        let grid = self.layout == Layout::Grid;
        let height = match space {
            _ if grid && space.height <= 750. => 42.,
            _ if grid && space.height <= 850. => 48.,
            _ if space.is_narrow() => 44.,
            _ => 53.,
        };
        let tab = |id, panel, name: &'static str, icon: Option<Icon>| {
            let is_chosen = panel == chosen;
            let button = Button::new(id, name, if is_chosen { CHOSEN } else { TAB })
                .on(is_chosen)
                .h_full()
                .pt(px(3.))
                .pb(px(2.));
            icon.into_iter()
                .fold(button, |button, icon| button.icon(icon, px(18.)))
                .child(name)
                .when(is_chosen, |button| {
                    button.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(theme::ACCENT),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| this.open_panel(panel, cx)))
        };
        let tabs = [
            tab("notes-tab", Panel::Notes, "AI ノート", Some(Icon::Sparkle)),
            tab("transcript-tab", Panel::Transcript, "発言録", None),
        ];
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(if grid { 26. } else { 22. }))
            .h(px(height))
            .border_b_1()
            .border_color(theme::LINE)
            .children(tabs)
            .child(self.render_close(cx).ml_auto())
    }

    /// For whoever may let people in.
    fn render_foot(&self, padding: Pixels, space: Space, cx: &mut Context<Self>) -> Div {
        // Over the pictures the panel is wide and may be low. What is above needs the height.
        let beside = space.is_narrow();
        let button = |id: &'static str, icon, name: &'static str| {
            Button::new(id, name, Skin::NORMAL)
                .map(|button| match beside {
                    true => button.flex_1(),
                    false => button.w_full(),
                })
                .min_h(px(if space.is_low() { 38. } else { 44. }))
                .px(px(15.))
                .icon(icon, icon::SMALL)
                .child(name)
        };
        let (above, below) = match space.is_low() {
            true => (px(9.), px(9.)),
            false => (px(14.), padding),
        };
        div()
            .flex()
            .when(!beside, |foot| foot.flex_col())
            .flex_none()
            .gap(px(10.))
            .px(padding)
            .pt(above)
            .pb(below)
            .border_t_1()
            .border_color(theme::LINE)
            .child(
                button("copy-invite", Icon::Copy, COPY_LINK)
                    .on_click(cx.listener(|this, _, _, cx| this.copy_link(cx))),
            )
            .child(
                button("meeting-settings", Icon::Settings, SETTINGS)
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            )
    }

    /// Ourselves first, then the others in the order in which they came.
    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let members = self.state.members.iter();
        let people: Vec<_> = members
            .map(|member| person(member, self.render_remove(member, cx), cx))
            .collect();
        let assistant = self.assistant.as_ref().filter(|_| !self.is_alone());
        div()
            .id("people-list")
            .role(Role::List)
            .aria_label("参加者")
            .test_support()
            .children(people)
            .children(assistant.map(|assistant| assistant_line(assistant, cx)))
    }
}

/// `name` is all that the line shows, for those who do not see it.
fn line(id: impl Into<SharedString>, name: String) -> impl ParentElement + IntoElement {
    div()
        .id(id.into())
        .role(Role::ListItem)
        .aria_label(name)
        .test_support()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .border_b_1()
        .border_color(theme::LINE)
        .typed(Type::new(13., 400., 1.6))
}

/// `end` stands behind everything else.
fn person(
    member: &Member,
    end: Option<AnyElement>,
    cx: &Context<RoomView>,
) -> impl IntoElement + use<> {
    let name = match member.is_self {
        true => format!("{}（あなた）", member.name),
        false => member.name.clone(),
    };
    // Whoever sends no sound has no microphone to show, which is not the same as being muted.
    let sound = match member.voice {
        Voice::Absent => div()
            .flex_none()
            .typed(theme::SMALL)
            .text_color(theme::QUIET)
            .child("音声なし")
            .into_any_element(),
        voice => voice_icon(voice)
            .view(px(17.), theme::QUIET)
            .into_any_element(),
    };
    let speaks = (member.voice == Voice::Speaking).then(|| {
        let id = SharedString::from(format!("speaks-in-list-{}", member.id.0));
        wave(id, theme::ACCENT, cx)
    });
    let role = role_name(member.role);
    let shown = [name.as_str(), role, voice_name(member.voice)].join("　");
    line(format!("person-{}", member.id.0), shown)
        .child(avatar(&member.name, px(38.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .typed(Type::new(13., 600., 1.6))
                        .child(name),
                )
                .child(
                    div()
                        .typed(theme::SMALL)
                        .text_color(theme::QUIET)
                        .child(role),
                ),
        )
        .children(speaks)
        .child(sound)
        .children(end)
}

fn assistant_line(assistant: &Assistant, cx: &Context<RoomView>) -> impl IntoElement + use<> {
    let how = format!("音声で参加　{}", assistant.voice.shown());
    line("assistant-line", format!("{}　AI　{how}", assistant.name))
        .child(orb_of(&assistant.voice, "list-orb", px(38.), cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.5))
                        .typed(Type::new(13., 700., 1.6))
                        .child(assistant.name.clone())
                        .child(tag("AI")),
                )
                .child(
                    div()
                        .typed(theme::SMALL)
                        .text_color(theme::QUIET)
                        .child(how),
                ),
        )
}

const TAB: Skin = Skin {
    ink: theme::QUIET,
    ink_hover: theme::QUIET,
    radius: px(0.),
    ..Skin::BARE
};
const CHOSEN: Skin = Skin {
    ink: theme::ACCENT,
    ink_hover: theme::ACCENT,
    words: Type::new(13., 650., 1.4),
    ..TAB
};
