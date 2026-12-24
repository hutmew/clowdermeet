//! Inside a call: the others' video, who is here, and the controls.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_protocol::{self as protocol, ParticipantId, RecordingState};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Entity, EventEmitter, FontWeight, Role, SharedString, Task, TestSupportExt as _,
    Window, div, px,
};

use super::recording::{Notice, clock, control, notice, recording_control};
use super::video::VideoTile;
use super::{recording_red, role_name};
use crate::api::{Failure, ServerClock};
use crate::backend::{Backend, Joined, LostCall, RecordingRequest, RoomAccess};
use crate::call::{
    CallControl, CallState, Command, Connection, EndReason, Member, Microphone, Voice,
};

pub struct RoomView {
    backend: Rc<dyn Backend>,
    title: SharedString,
    role: protocol::Role,
    access: RoomAccess,
    server_clock: ServerClock,
    control: CallControl,
    state: CallState,
    tiles: HashMap<ParticipantId, (String, Entity<VideoTile>)>,
    request: Request,
    _state_updates: Task<()>,
    _clock: Task<()>,
}

/// The last thing we asked the server about the recording. Its state itself comes with the call.
enum Request {
    None,
    Sent {
        what: RecordingRequest,
        _answer: Task<()>,
    },
    Failed(Failure),
}

pub enum RoomEvent {
    Ended(EndReason),
}

impl EventEmitter<RoomEvent> for RoomView {}

/// None if it needs no explanation.
pub fn explain(reason: EndReason) -> Option<SharedString> {
    let text = match reason {
        EndReason::WeLeft => return None,
        EndReason::JoinedElsewhere => {
            "同じ参加者が別の画面で接続したため、この画面は切断されました。"
        }
        EndReason::Removed => "ミーティングから退出させられました。",
        EndReason::RoomClosed => "ミーティングは終了しました。",
        EndReason::ConnectionLost => "通話サーバーとの接続が切れ、再接続できませんでした。",
    };
    Some(text.into())
}

/// What stands between the others and our voice, if the person can do something about it or it may end soon.
fn microphone_problem(microphone: Microphone) -> Option<&'static str> {
    match microphone {
        Microphone::Refused => Some(
            "マイクの使用が許可されていません。今は聞くことだけができます。システム設定の「プライバシーとセキュリティ」の「マイク」で、このアプリ（ターミナルから起動した場合はそのターミナル）を許可してから、開き直してください。",
        ),
        Microphone::Undecided => Some(
            "マイクの使用がまだ許可されていません。macOS の確認画面で許可するまで、あなたの声は届きません。",
        ),
        Microphone::Unsent { .. } => Some(
            "マイクの音声を送信できていないため、あなたの声は誰にも届いていません。自動でもう一度試します。",
        ),
        Microphone::On | Microphone::Muted | Microphone::Unavailable => None,
    }
}

impl RoomView {
    pub fn new(backend: Rc<dyn Backend>, joined: Joined, cx: &mut Context<Self>) -> Self {
        let mut updates = joined.call.state;
        let state = updates.borrow().clone();
        // Shows the first state here too: the call may be over by now, and nobody can have
        // subscribed to our events before this function returns.
        updates.mark_changed();
        let state_updates = cx.spawn(async move |this, cx| {
            while updates.changed().await.is_ok() {
                let state = updates.borrow_and_update().clone();
                let Ok(()) = this.update(cx, |this, cx| this.show(state, cx)) else {
                    return;
                };
            }
        });
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |this, cx| {
                    if matches!(this.state.recording, Some(RecordingState::Recording { .. })) {
                        cx.notify();
                    }
                }) else {
                    return;
                };
            }
        });
        Self {
            backend,
            title: joined.room_title.into(),
            role: joined.role,
            access: joined.access,
            server_clock: joined.clock,
            control: joined.call.control,
            state,
            tiles: HashMap::new(),
            request: Request::None,
            _state_updates: state_updates,
            _clock: clock,
        }
    }

    /// How to come back if the connection was lost.
    pub fn lost_call(&self) -> LostCall {
        LostCall {
            access: self.access.clone(),
            muted: self.state.microphone.is_muted(),
        }
    }

    fn show(&mut self, state: CallState, cx: &mut Context<Self>) {
        if let Connection::Ended(reason) = state.connection {
            cx.emit(RoomEvent::Ended(reason));
        }
        let tiles = &mut self.tiles;
        tiles.retain(|id, (track, _)| {
            let feed = state.members.iter().find(|member| member.id == *id);
            feed.and_then(|member| member.video.as_ref())
                .is_some_and(|feed| feed.track == *track)
        });
        for member in &state.members {
            if let Some(feed) = &member.video {
                tiles.entry(member.id.clone()).or_insert_with(|| {
                    let tile = cx.new(|cx| VideoTile::new(member.name.clone(), feed.clone(), cx));
                    (feed.track.clone(), tile)
                });
            }
        }
        if state.recording != self.state.recording {
            self.request = Request::None;
        }
        self.state = state;
        cx.notify();
    }

    fn ask(&mut self, request: RecordingRequest, cx: &mut Context<Self>) {
        let answer = self.backend.record(self.access.clone(), request);
        let answer = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.request = match answer {
                    // The new state comes through the room, and `show` ends the waiting then. Until
                    // then the button would offer once more what has just been done.
                    Ok(state) if this.state.recording.as_ref() != Some(&state) => return,
                    Ok(_) => Request::None,
                    Err(failure) => Request::Failed(failure),
                };
                cx.notify();
            });
        });
        self.request = Request::Sent {
            what: request,
            _answer: answer,
        };
        cx.notify();
    }

    fn render_header(&self, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let strip = |color| {
            h_flex()
                .px_4()
                .py_2()
                .gap_2()
                .bg(color)
                .text_color(gpui_kit::white())
        };
        let wrapped = |text: SharedString| div().min_w_0().child(text);
        let recording = notice(self.state.recording.as_ref(), self.server_clock.now());
        v_flex()
            .child(
                div()
                    .px_4()
                    .py_3()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .children(recording.map(|notice| {
                match &notice {
                    Notice::On { text, elapsed } => strip(recording_red())
                        .child(
                            div()
                                .flex_none()
                                .size(px(8.))
                                .rounded_full()
                                .bg(gpui_kit::white()),
                        )
                        .child(wrapped(text.clone().into()))
                        .children(elapsed.map(|elapsed| {
                            div()
                                .flex_none()
                                .child(clock(elapsed))
                                .id("elapsed")
                                .role(Role::Timer)
                                .aria_label(clock(elapsed))
                                .test_support()
                        })),
                    Notice::Problem { text } => strip(theme.warning).child(wrapped((*text).into())),
                }
                .id("recording-notice")
                .role(Role::Status)
                .aria_label(notice.text().to_owned())
                .test_support()
            }))
            .when(self.state.connection == Connection::Reconnecting, |this| {
                this.child(strip(theme.warning).child("接続が不安定です。再接続しています。"))
            })
            .children(microphone_problem(self.state.microphone).map(|text| {
                strip(theme.warning)
                    .child(wrapped(text.into()))
                    .id("microphone-notice")
                    .role(Role::Alert)
                    .aria_label(text)
                    .test_support()
            }))
    }

    fn render_stage(&self, cx: &App) -> impl IntoElement + use<> {
        // In the order of the member list, which does not jump around.
        let tiles: Vec<_> = self
            .state
            .members
            .iter()
            .filter_map(|member| self.tiles.get(&member.id))
            .map(|(_, tile)| tile.clone())
            .collect();
        let columns = (tiles.len() as f32).sqrt().ceil() as usize;
        let empty = tiles.is_empty().then(|| {
            let text = match self.state.members.len() {
                0 | 1 => "ほかの参加者を待っています",
                _ => "映像を送っている人はいません",
            };
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        });
        v_flex().flex_1().h_full().gap_2().children(empty).children(
            tiles.chunks(columns.max(1)).map(|row| {
                h_flex()
                    .flex_1()
                    .w_full()
                    .gap_2()
                    .children(row.iter().map(|tile| {
                        div()
                            .flex_1()
                            .h_full()
                            .rounded(cx.theme().radius)
                            .overflow_hidden()
                            .child(tile.clone())
                    }))
            }),
        )
    }

    fn render_member(member: &Member, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (voice, color) = match member.voice {
            Voice::Absent => ("音声なし", theme.muted_foreground),
            Voice::Muted => ("ミュート中", theme.muted_foreground),
            Voice::Quiet => ("", theme.muted_foreground),
            Voice::Speaking => ("発言中", theme.success),
        };
        let name = match member.is_self {
            true => format!("{}（あなた）", member.name),
            false => member.name.clone(),
        };
        h_flex()
            .py_2()
            .gap_2()
            .justify_between()
            .child(
                v_flex()
                    .min_w_0()
                    .child(div().truncate().child(name))
                    .children(member.role.map(|role| {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(role_name(role))
                    })),
            )
            .child(div().flex_none().text_xs().text_color(color).child(voice))
    }

    fn render_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let microphone = match self.state.microphone {
            Microphone::On | Microphone::Unsent { muted: false } => Button::new("mute")
                .label("ミュートする")
                .on_click(cx.listener(|this, _, _, _| this.control.send(Command::SetMuted(true)))),
            Microphone::Muted | Microphone::Unsent { muted: true } => Button::new("unmute")
                .warning()
                .label("ミュートを解除")
                .on_click(cx.listener(|this, _, _, _| this.control.send(Command::SetMuted(false)))),
            Microphone::Refused | Microphone::Undecided | Microphone::Unavailable => {
                Button::new("no-microphone")
                    .label("マイクを使えません")
                    .disabled(true)
            }
        };
        let asked = match self.request {
            Request::Sent { what, .. } => Some(what),
            Request::None | Request::Failed(_) => None,
        };
        let recording = self.state.recording.as_ref();
        let recording =
            control(self.role, recording, asked, self.server_clock.now()).map(|control| {
                let room = cx.entity();
                let ask = Rc::new(move |request, _: &mut Window, cx: &mut App| {
                    room.update(cx, |room, cx| room.ask(request, cx));
                });
                recording_control(control, ask)
            });
        let problem = match &self.request {
            Request::Failed(failure) => Some(failure.to_string()),
            Request::None | Request::Sent { .. } => None,
        };
        v_flex()
            .p_3()
            .gap_2()
            .items_center()
            .children(problem.map(|text| div().text_sm().text_color(cx.theme().danger).child(text)))
            .child(
                h_flex()
                    .gap_3()
                    .child(microphone)
                    .children(recording)
                    .child(
                        Button::new("leave").outline().label("退出").on_click(
                            cx.listener(|this, _, _, _| this.control.send(Command::Leave)),
                        ),
                    ),
            )
    }
}

impl Render for RoomView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        v_flex()
            .size_full()
            .child(self.render_header(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_4()
                    .pt_2()
                    .gap_4()
                    .child(self.render_stage(cx))
                    .child(
                        v_flex()
                            .id("members")
                            .w(px(240.))
                            .h_full()
                            .overflow_y_scroll()
                            .child(
                                div()
                                    .pb_1()
                                    .text_sm()
                                    .border_b_1()
                                    .border_color(border)
                                    .child(format!("参加者（{}人）", self.state.members.len())),
                            )
                            .children(
                                self.state
                                    .members
                                    .iter()
                                    .map(|member| Self::render_member(member, cx)),
                            ),
                    ),
            )
            .child(self.render_controls(cx))
    }
}
