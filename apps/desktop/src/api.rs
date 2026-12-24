//! The HTTP calls to our own server.

use std::time::{Duration, SystemTime};

use clowdermeet_protocol::{
    ApiError, ErrorCode, InviteInfo, InviteToken, JoinRequest, JoinResponse, RecordingMode,
    RecordingState, RoomId, SessionToken, StartRecordingRequest, UnixMillis,
};
use reqwest::header::{DATE, HeaderMap};
use reqwest::{RequestBuilder, Response, Url};
use serde_json::from_slice;

use crate::call::CallError;

/// The server holds its answer to a stop while the files are written, for up to two minutes.
const RECORDING_PATIENCE: Duration = Duration::from_secs(150);

/// Why something the person asked for did not happen. The text is shown to them.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    #[error("{}", refusal(*.0))]
    Refused(ErrorCode),
    #[error("サーバーに接続できません。サーバーが起動しているか確認して、もう一度お試しください。")]
    Unreachable,
    #[error("サーバーの応答を読み取れません。")]
    UnreadableAnswer,
    #[error(transparent)]
    NoCall(#[from] CallError),
}

fn refusal(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::InvalidRequest => "入力内容を確認してください。",
        ErrorCode::Unauthorized => {
            "参加の有効期限が切れています。招待リンクから参加し直してください。"
        }
        ErrorCode::Forbidden => "この操作は許可されていません。",
        ErrorCode::NotFound => "見つかりません。リンクが正しいか確認してください。",
        ErrorCode::Conflict => "今はこの操作ができません。少し待ってからもう一度お試しください。",
        ErrorCode::Internal => "サーバーでエラーが起きました。もう一度お試しください。",
        ErrorCode::Unavailable => {
            "通話または録画の仕組みが応答していません。少し待ってからもう一度お試しください。"
        }
    }
}

/// The clock that the start times of recordings are on. This Mac's may not match it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerClock {
    pub ahead_ms: i64,
}

impl ServerClock {
    /// `headers` are those of an answer that has just arrived.
    fn read(headers: &HeaderMap) -> Option<Self> {
        let sent_at = httpdate::parse_http_date(headers.get(DATE)?.to_str().ok()?).ok()?;
        let ms = |time| UnixMillis::from(time).0 as i64;
        // The header is cut to whole seconds, so the middle of that second is the best guess.
        let ahead_ms = ms(sent_at) + 500 - ms(SystemTime::now());
        Some(Self { ahead_ms })
    }

    pub fn now(self) -> UnixMillis {
        let here = UnixMillis::from(SystemTime::now()).0;
        UnixMillis(here.saturating_add_signed(self.ahead_ms))
    }
}

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    server: Url,
}

impl Api {
    pub fn new(server: Url) -> reqwest::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self { http, server })
    }

    pub async fn invite(&self, invite: &InviteToken) -> Result<InviteInfo, Failure> {
        let url = self.url(&["invites", &invite.0]);
        answer(self.http.get(url)).await
    }

    pub async fn join(
        &self,
        invite: &InviteToken,
        display_name: String,
    ) -> Result<(JoinResponse, ServerClock), Failure> {
        let url = self.url(&["invites", &invite.0, "join"]);
        admission(self.http.post(url).json(&JoinRequest { display_name })).await
    }

    /// Comes back as the participant to whom the session belongs.
    pub async fn rejoin(
        &self,
        room: &RoomId,
        session: &SessionToken,
    ) -> Result<(JoinResponse, ServerClock), Failure> {
        let url = self.url(&["rooms", &room.0, "rejoin"]);
        admission(self.http.post(url).bearer_auth(&session.0)).await
    }

    pub async fn start_recording(
        &self,
        room: &RoomId,
        session: &SessionToken,
        mode: RecordingMode,
    ) -> Result<RecordingState, Failure> {
        let request = self.http.put(self.recording_url(room));
        answer(
            request
                .timeout(RECORDING_PATIENCE)
                .bearer_auth(&session.0)
                .json(&StartRecordingRequest { mode }),
        )
        .await
    }

    pub async fn stop_recording(
        &self,
        room: &RoomId,
        session: &SessionToken,
    ) -> Result<RecordingState, Failure> {
        let request = self.http.delete(self.recording_url(room));
        answer(request.timeout(RECORDING_PATIENCE).bearer_auth(&session.0)).await
    }

    fn recording_url(&self, room: &RoomId) -> Url {
        self.url(&["rooms", &room.0, "recording"])
    }

    /// The parts are escaped, because an invite is whatever somebody pasted.
    fn url(&self, parts: &[&str]) -> Url {
        let mut url = self.server.clone();
        url.path_segments_mut()
            .expect("the server address is checked when the app starts")
            .pop_if_empty()
            .push("api")
            .extend(parts);
        url
    }
}

async fn admission(request: RequestBuilder) -> Result<(JoinResponse, ServerClock), Failure> {
    let response = send(request).await?;
    let clock = ServerClock::read(response.headers()).unwrap_or_default();
    Ok((read(response).await?, clock))
}

async fn answer<T: serde::de::DeserializeOwned>(request: RequestBuilder) -> Result<T, Failure> {
    read(send(request).await?).await
}

fn unreachable(error: reqwest::Error) -> Failure {
    // The address holds the invite, which works like a password.
    tracing::warn!(error = %error.without_url(), "the server did not answer");
    Failure::Unreachable
}

async fn send(request: RequestBuilder) -> Result<Response, Failure> {
    request.send().await.map_err(unreachable)
}

async fn read<T: serde::de::DeserializeOwned>(response: Response) -> Result<T, Failure> {
    let succeeded = response.status().is_success();
    let body = response.bytes().await.map_err(unreachable)?;
    if succeeded {
        return from_slice(&body).map_err(|_| Failure::UnreadableAnswer);
    }
    match from_slice::<ApiError>(&body) {
        Ok(error) => {
            tracing::warn!(code = ?error.code, message = error.message, "the server refused");
            Err(Failure::Refused(error.code))
        }
        Err(_) => Err(Failure::UnreadableAnswer),
    }
}
