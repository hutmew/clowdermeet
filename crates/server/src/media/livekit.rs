//! The rooms of LiveKit: tokens, metadata, who is there, webhooks. `egress.rs` records them.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use clowdermeet_protocol::{
    LivekitToken, ParticipantAttributes, ParticipantId, Role, RoomId, RoomMetadata,
};
use livekit_api::access_token::{AccessToken, TokenVerifier, VideoGrants};
use livekit_api::services::room::{
    CreateRoomOptions, RemoveParticipantOptions, RoomClient, UpdateParticipantOptions,
};
use livekit_api::services::{ServerError, ServerErrorCode, ServiceError};
use livekit_api::webhooks::WebhookReceiver;
use livekit_protocol as proto;

use super::backends::{BadWebhook, MediaServer, Occupants, RoomEvent};

/// Only for getting in. The media server renews the token of whoever is connected. Not longer than 10 minutes:
/// after `remove` the media server refuses the tokens of a participant for 11 minutes and then forgets it.
const TOKEN_TTL: Duration = Duration::from_secs(10 * 60);
/// How long a room and its metadata outlive the last participant.
const DEPARTURE_TIMEOUT_SECONDS: u32 = 60;

pub struct LiveKit {
    rooms: RoomClient,
    webhooks: WebhookReceiver,
    tokens: TokenVerifier,
    api_key: String,
    api_secret: String,
}

impl LiveKit {
    pub fn new(url: &str, api_key: &str, api_secret: &str) -> Self {
        Self {
            rooms: RoomClient::with_api_key(url, api_key, api_secret),
            webhooks: WebhookReceiver::new(TokenVerifier::with_api_key(api_key, api_secret)),
            tokens: TokenVerifier::with_api_key(api_key, api_secret),
            api_key: api_key.to_owned(),
            api_secret: api_secret.to_owned(),
        }
    }

    fn token(
        &self,
        identity: &str,
        name: &str,
        attributes: HashMap<String, String>,
        grants: VideoGrants,
    ) -> anyhow::Result<LivekitToken> {
        let token = AccessToken::with_api_key(&self.api_key, &self.api_secret)
            .with_identity(identity)
            .with_name(name)
            .with_attributes(attributes)
            .with_ttl(TOKEN_TTL)
            .with_grants(grants)
            .to_jwt()?;
        Ok(LivekitToken(token))
    }
}

/// No `room_admin`: clients must not be able to set room metadata. `can_update_own_metadata` also
/// covers the attributes, and with them the role.
fn participant_grants(room: &RoomId) -> VideoGrants {
    VideoGrants {
        room_join: true,
        room: room.0.clone(),
        can_publish: Some(true),
        can_subscribe: Some(true),
        can_publish_data: Some(true),
        can_update_own_metadata: Some(false),
        ..Default::default()
    }
}

/// `recorder` because participants can choose who may subscribe to them, and nobody may hide from the
/// recording that way.
fn recorder_grants(room: &RoomId) -> VideoGrants {
    VideoGrants {
        hidden: true,
        recorder: true,
        can_publish: Some(false),
        can_publish_data: Some(false),
        ..participant_grants(room)
    }
}

pub fn has_code(error: &ServiceError, code: &str) -> bool {
    matches!(error, ServiceError::Twirp(ServerError::Twirp(error)) if error.code == code)
}

fn is_missing(error: &ServiceError) -> bool {
    has_code(error, ServerErrorCode::NOT_FOUND)
}

fn is_person(participant: &proto::ParticipantInfo) -> bool {
    use proto::participant_info::{Kind, State};
    participant.kind == Kind::Standard as i32
        && participant.state != State::Disconnected as i32
        && !participant.permission.as_ref().is_some_and(|p| p.hidden)
}

/// What everybody sees next to a participant. None if there is nothing, or something that we do not know.
fn shown_role(participant: &proto::ParticipantInfo) -> Option<Role> {
    let role = participant.attributes.get("role")?;
    serde_json::from_value(role.as_str().into()).ok()
}

fn to_map(attributes: &ParticipantAttributes) -> serde_json::Result<HashMap<String, String>> {
    serde_json::from_value(serde_json::to_value(attributes)?)
}

/// Egress joins the room it records, with the job id as its identity.
fn is_video_job(participant: &proto::ParticipantInfo) -> bool {
    use proto::participant_info::{Kind, State};
    participant.kind == Kind::Egress as i32 && participant.state != State::Disconnected as i32
}

#[async_trait]
impl MediaServer for LiveKit {
    fn join_token(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        name: &str,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<LivekitToken> {
        let attributes = to_map(attributes)?;
        self.token(&participant.0, name, attributes, participant_grants(room))
    }

    fn recorder_token(&self, room: &RoomId, identity: &str) -> anyhow::Result<LivekitToken> {
        self.token(identity, "Recorder", HashMap::new(), recorder_grants(room))
    }

    async fn open_room(&self, room: &RoomId) -> anyhow::Result<()> {
        let options = CreateRoomOptions {
            departure_timeout: DEPARTURE_TIMEOUT_SECONDS,
            ..Default::default()
        };
        self.rooms.create_room(&room.0, options).await?;
        Ok(())
    }

    async fn rooms(&self) -> anyhow::Result<Vec<(RoomId, RoomMetadata)>> {
        let rooms = self.rooms.list_rooms(Vec::new()).await?;
        let known = |room: proto::Room| {
            let told = RoomMetadata::from_json(&room.metadata).ok()?;
            Some((RoomId(room.name), told))
        };
        Ok(rooms.into_iter().filter_map(known).collect())
    }

    async fn set_metadata(&self, room: &RoomId, metadata: &str) -> anyhow::Result<()> {
        match self.rooms.update_room_metadata(&room.0, metadata).await {
            Err(error) if !is_missing(&error) => Err(error.into()),
            _ => Ok(()),
        }
    }

    async fn occupants(&self, room: &RoomId) -> anyhow::Result<Occupants> {
        match self.rooms.list_participants(&room.0).await {
            Ok(all) => Ok(Occupants {
                people: all
                    .iter()
                    .filter(|p| is_person(p))
                    .map(|p| (ParticipantId(p.identity.clone()), shown_role(p)))
                    .collect(),
                video_jobs: all
                    .into_iter()
                    .filter(is_video_job)
                    .map(|p| p.identity)
                    .collect(),
            }),
            Err(error) if is_missing(&error) => Ok(Occupants::default()),
            Err(error) => Err(error.into()),
        }
    }

    async fn set_attributes(
        &self,
        room: &RoomId,
        participant: &ParticipantId,
        attributes: &ParticipantAttributes,
    ) -> anyhow::Result<()> {
        // Name, metadata and permissions stay as they are if they are empty here.
        let options = UpdateParticipantOptions {
            attributes: to_map(attributes)?,
            ..Default::default()
        };
        let updated = self
            .rooms
            .update_participant(&room.0, &participant.0, options);
        match updated.await {
            Err(error) if !is_missing(&error) => Err(error.into()),
            _ => Ok(()),
        }
    }

    async fn remove(&self, room: &RoomId, participant: &ParticipantId) -> anyhow::Result<()> {
        // In seconds, whatever the crate says about it. One ahead, so that it covers a token from this
        // moment too. It only works if `token_revocation` is switched on in the media server.
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        let options = RemoveParticipantOptions {
            revoke_token_ts: now.as_secs() as i64 + 1,
        };
        let removed = self
            .rooms
            .remove_participant_with_options(&room.0, &participant.0, options);
        match removed.await {
            Err(error) if !is_missing(&error) => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn video_job(&self, token: &LivekitToken) -> Option<(RoomId, String)> {
        let claims = self.tokens.verify(&token.0).ok()?;
        // Egress gives this right to its own page only.
        claims
            .video
            .recorder
            .then_some((RoomId(claims.video.room), claims.sub))
    }

    fn read_webhook(
        &self,
        body: &str,
        authorization: &str,
    ) -> Result<Option<RoomEvent>, BadWebhook> {
        let event = self
            .webhooks
            .receive(body, authorization)
            .map_err(|error| {
                tracing::warn!(%error, "rejected a webhook");
                BadWebhook
            })?;
        let room = event
            .room
            .map(|room| room.name)
            .or_else(|| event.egress_info.map(|egress| egress.room_name))
            .filter(|name| !name.is_empty());
        Ok(room.map(|name| RoomEvent {
            room_id: RoomId(name),
            someone_joined: event.event == "participant_joined",
        }))
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use sha2::{Digest, Sha256};

    use super::*;

    const KEY: &str = "test-key";
    const SECRET: &str = "test-secret-that-is-long-enough-to-sign";

    fn server() -> LiveKit {
        LiveKit::new("ws://127.0.0.1:1", KEY, SECRET)
    }

    fn claims(token: &LivekitToken) -> livekit_api::access_token::Claims {
        TokenVerifier::with_api_key(KEY, SECRET)
            .verify(&token.0)
            .unwrap()
    }

    fn sign(body: &str, secret: &str) -> String {
        let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(body));
        AccessToken::with_api_key(KEY, secret)
            .with_sha256(&hash)
            .to_jwt()
            .unwrap()
    }

    #[test]
    fn a_participant_token_lets_into_one_room_without_admin_rights() {
        let token = server()
            .join_token(
                &RoomId("r1".into()),
                &ParticipantId("p1".into()),
                "参加者A",
                &ParticipantAttributes { role: Role::CoHost },
            )
            .unwrap();
        let claims = claims(&token);
        assert_eq!(
            (claims.sub.as_str(), claims.name.as_str()),
            ("p1", "参加者A")
        );
        assert_eq!(
            claims.attributes,
            HashMap::from([("role".into(), "co_host".into())])
        );
        assert!(claims.video.room_join && claims.video.room == "r1");
        assert!(!claims.video.room_admin && !claims.video.room_create);
        assert!(!claims.video.room_record && !claims.video.hidden);
        assert!(!claims.video.can_update_own_metadata());
        assert!(claims.exp - claims.nbf <= TOKEN_TTL.as_secs() as usize);
    }

    #[test]
    fn a_recorder_token_is_hidden_and_cannot_publish() {
        let token = server()
            .recorder_token(&RoomId("r1".into()), "recorder-x")
            .unwrap();
        let video = claims(&token).video;
        assert!(video.hidden && video.recorder && video.can_subscribe());
        assert!(!video.can_publish() && !video.can_publish_data() && !video.room_admin);
    }

    #[test]
    fn a_webhook_needs_the_right_key_and_the_exact_body() {
        let body = r#"{"event":"participant_left","room":{"name":"r1"}}"#;
        assert_eq!(
            server().read_webhook(body, &sign(body, SECRET)).unwrap(),
            Some(RoomEvent {
                room_id: RoomId("r1".into()),
                someone_joined: false
            })
        );

        let forged = sign(body, "another-secret-that-is-long-enough-too");
        assert!(server().read_webhook(body, &forged).is_err());
        let changed = body.replace("r1", "r2");
        assert!(
            server()
                .read_webhook(&changed, &sign(body, SECRET))
                .is_err()
        );
        assert!(server().read_webhook(body, "").is_err());
    }

    #[test]
    fn only_visible_standard_participants_count_as_people() {
        use proto::participant_info::Kind;
        let person = proto::ParticipantInfo::default();
        let egress = proto::ParticipantInfo {
            kind: Kind::Egress as i32,
            ..Default::default()
        };
        let hidden = proto::ParticipantInfo {
            permission: Some(proto::ParticipantPermission {
                hidden: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(is_person(&person));
        assert!(!is_person(&egress) && !is_person(&hidden));
    }

    #[test]
    fn the_role_is_read_from_the_attributes() {
        let shown = |attributes: &[(&str, &str)]| {
            let pairs = attributes.iter();
            shown_role(&proto::ParticipantInfo {
                attributes: pairs.map(|(k, v)| ((*k).into(), (*v).into())).collect(),
                ..Default::default()
            })
        };
        for role in [Role::Host, Role::CoHost, Role::Invited, Role::Guest] {
            let attributes = to_map(&ParticipantAttributes { role }).unwrap();
            assert_eq!(shown(&[("role", &attributes["role"])]), Some(role));
        }
        assert_eq!(shown(&[]), None);
        assert_eq!(shown(&[("role", "somebody")]), None);
    }
}
