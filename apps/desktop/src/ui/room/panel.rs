//! The panel beside the pictures: who is here, the recordings, and what the AI participant wrote down.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, Pixels, Role, SharedString, TestSupportExt as _, Window, div, px,
};

use super::floor::{full_name, voice_icon};
use super::{Layout, RoomView};
use crate::call::{Member, Voice};
use crate::ui::assistant::{Assistant, Place, card, orb_of};
use crate::ui::button::{Button, Skin};
use crate::ui::choice::{helper, recording_access};
use crate::ui::icon::{self, Icon};
use crate::ui::notes::{Density, answer, notes, question, transcript};
use crate::ui::parts::{tag, wave};
use crate::ui::space::Space;
use crate::ui::text::spaced;
use crate::ui::theme::{self, Type, Typed as _};
use crate::ui::words::{
    COPY_LINK, RECORDINGS, SETTINGS, meeting::HOST_ONLY, role_name, room as words,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    People,
    Records,
    Notes,
    Transcript,
}

/// How much of the window it takes where it stands beside the pictures.
pub(super) fn panel_width(layout: Layout, space: Space) -> Pixels {
    match layout {
        Layout::Grid => space.across(328., 27., 436.),
        Layout::Stage => space.across(324., 26.6, 438.),
    }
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
        let written = assistant.filter(|_| matches!(panel, Panel::Notes | Panel::Transcript));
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
            (Panel::Records, _) => {
                let files = self.files.as_ref().map(|(files, _)| files.clone());
                files
                    .into_iter()
                    .map(IntoElement::into_any_element)
                    .collect()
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
        let foot = match panel {
            _ if !self.role().can_manage_entry() => None,
            Panel::People => Some(self.render_ways_in(space, cx)),
            // It is about the list, and so it goes with that.
            Panel::Records if self.is_reading(cx) => None,
            Panel::Records => Some(self.render_access(window, cx)),
            Panel::Notes | Panel::Transcript => None,
        };
        let foot = foot.map(|foot| {
            let (above, below) = match space.is_low() {
                true => (px(9.), px(9.)),
                false => (px(14.), padding),
            };
            foot.flex_none()
                .px(padding)
                .pt(above)
                .pb(below)
                .border_t_1()
                .border_color(theme::LINE)
        });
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
        let top = match self.has_tabs(panel) {
            false => self.render_heading(panel, cx).px(padding),
            true => self.render_tabs(panel, space, cx).mx(padding),
        };
        let panel = div()
            .id("panel")
            .role(Role::Complementary)
            .aria_label("サイドパネル")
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
                (false, _) => panel.flex_none().w(panel_width(self.layout, space)),
            }
            .into_any_element(),
        )
    }

    /// At its head, and otherwise there is only its title.
    pub(super) fn has_tabs(&self, panel: Panel) -> bool {
        match panel {
            Panel::Notes | Panel::Transcript => true,
            // What somebody writes has tabs, and the rest has them if nobody does.
            Panel::People | Panel::Records => self.assistant.is_none() && self.right().is_given(),
        }
    }

    fn people_title(&self) -> SharedString {
        let people = self.state.members.len().to_string();
        let others = match &self.assistant {
            Some(_) if !self.is_alone() => " ＋ AI 1名",
            _ => "",
        };
        words::people_title(&people, others).into()
    }

    fn render_heading(&self, panel: Panel, cx: &mut Context<Self>) -> Div {
        let (id, title, icon) = match panel {
            Panel::Records => ("records-heading", RECORDINGS.into(), Icon::Folder),
            _ => ("people-heading", self.people_title(), Icon::People),
        };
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
                    .id(id)
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .typed(Type::new(16., 700., 1.4))
                    .child(icon.view(icon::NORMAL, theme::TEXT))
                    .child(spaced(title, px(16. * theme::HEADING_SPACING))),
            )
            .child(self.render_close(cx))
    }

    fn render_close(&self, cx: &mut Context<Self>) -> Button {
        Button::new("close-panel", "パネルを閉じる", Skin::QUIET)
            .track_focus(&self.focus.close_panel)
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
        let tab = |id, panel, name: SharedString, icon: Option<Icon>| {
            let is_chosen = panel == chosen;
            let button = Button::new(id, name.clone(), if is_chosen { CHOSEN } else { TAB })
                .on(is_chosen)
                .track_focus(&self.focus.tabs[panel as usize])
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
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_panel(panel, window, cx);
                }))
        };
        let tabs = match chosen {
            Panel::Notes | Panel::Transcript => [
                tab(
                    "notes-tab",
                    Panel::Notes,
                    "AI ノート".into(),
                    Some(Icon::Sparkle),
                ),
                tab("transcript-tab", Panel::Transcript, "発言録".into(), None),
            ],
            Panel::People | Panel::Records => [
                tab("people-tab", Panel::People, self.people_title(), None),
                tab("records-tab", Panel::Records, RECORDINGS.into(), None),
            ],
        };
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
    fn render_ways_in(&self, space: Space, cx: &mut Context<Self>) -> Div {
        // Over the pictures the panel is wide and may be low. What is above needs the height.
        let beside = space.is_narrow();
        let button = |id: &'static str, icon, name: &'static str| {
            Button::new(id, name, Skin::NORMAL)
                .map(|button| match beside {
                    true => button.flex_1(),
                    false => button.w_full(),
                })
                .min_h(px(38.))
                .px(px(15.))
                .icon(icon, icon::NORMAL)
                .child(name)
        };
        div()
            .flex()
            .when(!beside, |foot| foot.flex_col())
            .gap(px(10.))
            .child(
                button("copy-invite", Icon::Copy, COPY_LINK)
                    .on_click(cx.listener(|this, _, _, cx| this.copy_link(cx))),
            )
            .child(
                button("meeting-settings", Icon::Settings, SETTINGS)
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            )
    }

    /// Who may see and save the recordings. The host changes it, and a co-host reads it.
    fn render_access(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let access = match &self.access_choice {
            Some((chosen, _)) => *chosen,
            None => self.state.recording_access,
        };
        if !self.role().can_change_recording_access() {
            let reads = words::who_may_see(access);
            let said = format!("{reads}　{HOST_ONLY}");
            let lines = div()
                .id("access-of-the-host")
                .role(Role::Label)
                .aria_label(said)
                .test_support()
                .child(helper(reads))
                .child(helper(HOST_ONLY));
            return div().child(lines);
        }
        let room = cx.entity();
        let choose = move |access, _: &mut Window, cx: &mut gpui_kit::App| {
            room.update(cx, |room, cx| room.choose_access(access, cx));
        };
        recording_access(access, self.has_texts, std::rc::Rc::new(choose), window, cx)
    }

    /// Ourselves first, then the others in the order in which they came.
    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let members = self.state.members.iter();
        let people: Vec<_> = members
            .map(|member| self.render_person(member, cx).into_any_element())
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

    fn render_person(&self, member: &Member, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = full_name(member);
        let role = role_name(member.role);
        let voice = words::voice(member.voice);
        // Not the same as muted: nobody hears them, and they may not know it. So it is written out.
        let below = match member.voice {
            Voice::Absent => format!("{role}　{voice}"),
            _ => role.to_owned(),
        };
        let speaks = (member.voice == Voice::Speaking).then(|| {
            let id = SharedString::from(format!("speaks-in-list-{}", member.id));
            wave(id, theme::ACCENT, cx)
        });
        let shown = [name.as_str(), role, voice].join("　");
        line(format!("person-{}", member.id), shown)
            .child(self.render_face("face", member, px(38.), theme::PAPER))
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
                            .child(below),
                    ),
            )
            .children(speaks)
            .child(voice_icon(member.voice).view(px(17.), theme::QUIET))
            .children(self.render_remove(member, cx))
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

fn assistant_line(assistant: &Assistant, cx: &Context<RoomView>) -> impl IntoElement + use<> {
    let how = words::joined_by_voice(assistant.voice.shown());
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
