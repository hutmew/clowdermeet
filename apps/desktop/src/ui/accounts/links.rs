//! The card with the links for registering.

use std::rc::Rc;

use clowdermeet_protocol::{
    ErrorCode, MAX_REGISTRATION_LINKS, RegistrationLinkCreated, RegistrationLinkEntry,
    RegistrationLinkId, WhoMayRegister,
};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, Role, SharedString, TestSupportExt as _,
    Window, div, px,
};

use super::{Accounts, Everything, note};
use crate::api::Failure;
use crate::ui::account::parts::{Enders, end_button, entry, list_card};
use crate::ui::button::{Button, Skin};
use crate::ui::choice::{OnChoice, Segment, helper, part, switch};
use crate::ui::dates::date_and_time;
use crate::ui::field::link_field;
use crate::ui::icon::Icon;
use crate::ui::page::problem;
use crate::ui::space::Space;
use crate::ui::words::LINK_COPIED;
use crate::ui::words::registering::links as words;

/// How many people can register with a link.
pub fn link_uses(chosen: u32, choose: OnChoice<u32>, window: &mut Window, cx: &mut App) -> Div {
    let options = [("uses-1", 1), ("uses-10", 10), ("uses-100", 100)].map(|(id, value)| Segment {
        id,
        name: words::uses(value).into(),
        value,
        enabled: true,
    });
    part(words::MAX_USES).child(switch(
        "link-uses",
        words::MAX_USES,
        options,
        chosen,
        choose,
        window,
        cx,
    ))
}

/// What the card keeps between two pictures of it.
pub(super) struct Links {
    /// For how many people the next one is.
    uses: u32,
    is_making: bool,
    made: Option<Made>,
    /// The server has as many as it takes. Others may have made some that this page does not know yet.
    is_refused: bool,
    problem: Option<SharedString>,
    make: FocusHandle,
    enders: Enders<RegistrationLinkId>,
    /// The place for the keyboard when what had it is gone.
    title: FocusHandle,
}

/// The one that was just made. Nobody can ask for its address again.
struct Made {
    link: RegistrationLinkId,
    max_uses: u32,
    url: Entity<InputState>,
}

impl Links {
    pub fn new(cx: &mut App) -> Self {
        Self {
            uses: 1,
            is_making: false,
            made: None,
            is_refused: false,
            problem: None,
            make: cx.focus_handle(),
            enders: Enders::default(),
            title: cx.focus_handle(),
        }
    }

    /// These stand there from now on.
    pub fn show(&mut self, links: &[RegistrationLinkEntry], window: &mut Window, cx: &mut App) {
        let lines = links.iter().map(|link| (link.id.clone(), true));
        self.enders.show(lines, &self.title, window, cx);
    }
}

impl Accounts {
    fn make_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.links.is_making {
            return;
        }
        let answer = self.shared.backend.make_registration_link(self.links.uses);
        self.links.is_making = true;
        self.links.problem = None;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.links.is_making = false;
                match answer {
                    Ok(created) => this.show_new_link(created, window, cx),
                    Err(Failure::Refused(ErrorCode::Conflict)) => {
                        this.links.is_refused = true;
                        if this.links.make.is_focused(window) {
                            this.links.title.focus(window, cx);
                        }
                        this.refresh(window, cx);
                    }
                    Err(failure) => this.failed_with_link(&failure, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn show_new_link(
        &mut self,
        RegistrationLinkCreated { link, url }: RegistrationLinkCreated,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let url = cx.new(|cx| InputState::new(window, cx).default_value(url));
        // To copy it is what comes next.
        url.update(cx, |url, cx| {
            url.focus(window, cx);
            url.select_all(window, cx);
        });
        self.links.made = Some(Made {
            link: link.id.clone(),
            max_uses: link.max_uses,
            url,
        });
        self.change(|all| all.links.insert(0, link));
        self.show_links(window, cx);
    }

    fn end_link(&mut self, link: RegistrationLinkId, window: &mut Window, cx: &mut Context<Self>) {
        self.links.problem = None;
        let answer = self.shared.backend.end_registration_link(link.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(()) => {
                        this.links.is_refused = false;
                        if this
                            .links
                            .made
                            .as_ref()
                            .is_some_and(|made| made.link == link)
                        {
                            this.links.made = None;
                        }
                        this.change(|all| all.links.retain(|one| one.id != link));
                        this.show_links(window, cx);
                        this.page.say(words::ENDED, cx);
                    }
                    Err(failure) => this.failed_with_link(&failure, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn failed_with_link(&mut self, failure: &Failure, window: &mut Window, cx: &mut Context<Self>) {
        if self.may_go_on(failure, window, cx) {
            self.links.problem = Some(failure.to_string().into());
        }
    }

    fn copy_link(&self, url: &Entity<InputState>, cx: &mut Context<Self>) {
        let url = url.read(cx).value().to_string();
        (self.shared.outside.copy)(url, cx);
        self.page.say(LINK_COPIED, cx);
    }

    /// What there is to do about them, above the lines.
    fn render_making(
        &self,
        everything: &Everything,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let links = &everything.links;
        // Then none of them works.
        let is_closed = everything.registering.who == WhoMayRegister::Nobody;
        let is_full = self.links.is_refused || links.len() >= MAX_REGISTRATION_LINKS;
        let mut parts: Vec<AnyElement> = Vec::new();
        if is_closed {
            parts.push(note("links-closed", words::NOBODY_REGISTERS));
        } else if is_full {
            let text = SharedString::from(words::too_many());
            let full = helper(text.clone())
                .id("links-full")
                .role(Role::Status)
                .aria_label(text)
                .test_support();
            parts.push(full.into_any_element());
        } else {
            let this = cx.entity();
            let choose = Rc::new(move |uses, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.links.uses = uses;
                    cx.notify();
                });
            });
            parts.push(link_uses(self.links.uses, choose, window, cx).into_any_element());
            let is_making = self.links.is_making;
            let word = match is_making {
                true => words::MAKING,
                false => words::MAKE,
            };
            let make = Button::new("make-link", word, Skin::NORMAL)
                .track_focus(&self.links.make)
                .self_start()
                .min_h(px(38.))
                .px(px(15.))
                .busy(is_making)
                .child(word)
                .on_click(cx.listener(|this, _, window, cx| this.make_link(window, cx)));
            parts.push(make.into_any_element());
        }
        if let (Some(made), false) = (&self.links.made, is_closed) {
            let (this, url) = (cx.entity(), made.url.clone());
            let copy = move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.copy_link(&url, cx));
            };
            let shown = div()
                .flex()
                .flex_col()
                .gap(px(9.))
                .child(link_field(
                    "register-link",
                    words::TITLE,
                    &made.url,
                    copy,
                    window,
                    cx,
                ))
                .child(note("send-link", words::send_it(made.max_uses)));
            parts.push(shown.into_any_element());
        }
        if let Some(why) = self.links.problem.clone() {
            parts.push(problem("link-problem", why).into_any_element());
        }
        if links.is_empty() {
            parts.push(note("no-links", words::NONE));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .pt(px(20.))
            .when(!links.is_empty(), |making| making.pb(px(20.)))
            .children(parts)
    }

    fn render_link(
        &self,
        link: &RegistrationLinkEntry,
        space: Space,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let RegistrationLinkEntry {
            id,
            made_by,
            created_at,
            expires_at,
            max_uses,
            uses,
            ending,
        } = link;
        let below = vec![
            words::used(*uses, *max_uses, &date_and_time(*expires_at)),
            words::made(&date_and_time(*created_at), &made_by.display_name),
        ];
        let title = SharedString::from(words::ending_in(ending));
        let line = SharedString::from(format!("link-{id}"));
        // What there is to do stands above the first one.
        let line = entry(line, false, Icon::Link, title, below, space);
        let mut button = Button::new(
            SharedString::from(format!("end-link-{id}")),
            words::end(ending),
            Skin::NORMAL,
        )
        .child(words::END);
        if let Some(ender) = self.links.enders.get(id) {
            button = button.track_focus(ender);
        }
        let id = id.clone();
        let button = button.on_click(cx.listener(move |this, _, window, cx| {
            this.end_link(id.clone(), window, cx);
        }));
        end_button(line, button, space)
    }

    pub(super) fn render_links(
        &self,
        everything: &Everything,
        space: Space,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let making = self
            .render_making(everything, window, cx)
            .into_any_element();
        let links = everything.links.iter();
        let links = links.map(|link| self.render_link(link, space, cx));
        let rows = [making].into_iter().chain(links).collect();
        list_card(
            "link-list",
            words::TITLE,
            &self.links.title,
            None,
            rows,
            space,
            window,
        )
    }
}
