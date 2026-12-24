//! The video of a room, recorded by LiveKit Egress.

use std::time::Duration;

use async_trait::async_trait;
use clowdermeet_protocol::{RecordingId, RoomId, UnixMillis};
use livekit_api::services::ServerErrorCode;
use livekit_api::services::egress::{EgressClient, EgressListFilter, EgressListOptions};
use livekit_protocol as proto;

use super::backends::{VideoRecorder, VideoStatus, pieces_of};
use super::livekit::has_code;

/// If Egress crashes, up to twice this much of a video is lost. There is a key picture as often as this,
/// so it is also how far apart the places are to which a player can jump at once.
const PIECE_SECONDS: u32 = 4;
/// A job that works answers within milliseconds.
const ANSWER: Duration = Duration::from_secs(1);
/// The lowest rows are for the time, see apps/web/src/egress/strip.ts. They are cut off afterwards.
const SIZE: (i32, i32) = (1280, 720 + 16);

pub struct Egress {
    client: EgressClient,
    /// The recordings folder as the egress container sees it.
    recordings_dir: String,
    /// Our own page for the browser of Egress, as the egress container reaches it.
    page_url: String,
}

impl Egress {
    pub fn new(
        url: &str,
        api_key: &str,
        api_secret: &str,
        recordings_dir: &str,
        page_url: &str,
    ) -> Self {
        Self {
            client: EgressClient::with_api_key(url, api_key, api_secret),
            recordings_dir: recordings_dir.trim_end_matches('/').to_owned(),
            page_url: page_url.to_owned(),
        }
    }
}

fn video_status(info: &proto::EgressInfo) -> VideoStatus {
    use proto::EgressStatus;
    // In nanoseconds. The start of the job as a whole includes its preparation.
    let of_file = info.file_results.first().map(|file| file.started_at);
    let started_at = match of_file.filter(|&at| at > 0).unwrap_or(info.started_at) {
        nanos @ 1.. => UnixMillis(nanos as u64 / 1_000_000),
        _ => std::time::SystemTime::now().into(),
    };
    match info.status() {
        EgressStatus::EgressStarting => VideoStatus::Starting,
        EgressStatus::EgressActive => VideoStatus::Active { started_at },
        EgressStatus::EgressEnding => VideoStatus::Ending,
        EgressStatus::EgressComplete | EgressStatus::EgressLimitReached => VideoStatus::Complete,
        EgressStatus::EgressFailed => VideoStatus::Failed {
            reason: info.error.clone(),
        },
        EgressStatus::EgressAborted => VideoStatus::Aborted,
    }
}

#[async_trait]
impl VideoRecorder for Egress {
    async fn start(
        &self,
        room: &RoomId,
        recording: &RecordingId,
        file: &str,
    ) -> anyhow::Result<String> {
        let path = format!("{}/{recording}/{file}", self.recordings_dir);
        // Egress keeps the file in its own container until it is finished.
        let video = proto::FileOutput {
            file_type: proto::EncodedFileType::Mp4 as i32,
            // Egress's own JSON file beside the video. manifest.json is the recorder's.
            disable_manifest: true,
            filepath: path.clone(),
        };
        let pieces = proto::SegmentedFileOutput {
            filename_prefix: format!("{}/piece", pieces_of(&path)),
            segment_duration: PIECE_SECONDS,
            disable_manifest: true,
            ..Default::default()
        };
        let outputs = [
            proto::output::Config::File(video),
            proto::output::Config::Segments(pieces),
        ];
        let request = proto::StartEgressRequest {
            room_name: room.0.clone(),
            source: Some(proto::start_egress_request::Source::Template(
                proto::TemplateSource {
                    custom_base_url: self.page_url.clone(),
                    // Its sound would begin with holes. The finished video gets that of the audio files.
                    video_only: true,
                    ..Default::default()
                },
            )),
            encoding: Some(proto::start_egress_request::Encoding::Advanced(
                proto::EncodingOptions {
                    width: SIZE.0,
                    height: SIZE.1,
                    framerate: 30,
                    video_codec: proto::VideoCodec::H264Main as i32,
                    video_bitrate: 3000,
                    ..Default::default()
                },
            )),
            outputs: outputs
                .map(|output| proto::Output {
                    config: Some(output),
                    storage: None,
                })
                .into(),
            ..Default::default()
        };
        Ok(self.client.start_egress(request).await?.egress_id)
    }

    async fn status(&self, job: &str) -> anyhow::Result<VideoStatus> {
        let options = EgressListOptions {
            filter: EgressListFilter::Egress(job.to_owned()),
            ..Default::default()
        };
        match self.client.list_egress(options).await {
            Ok(jobs) => Ok(jobs.first().map_or(VideoStatus::Forgotten, video_status)),
            Err(error) if has_code(&error, ServerErrorCode::NOT_FOUND) => {
                Ok(VideoStatus::Forgotten)
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn answers(&self, job: &str) -> bool {
        // Every job refuses this request, because it has no stream to update, but only one that is alive
        // can do so.
        let asked = self.client.update_stream(job, vec![], vec![]);
        match tokio::time::timeout(ANSWER, asked).await {
            Ok(Err(error)) => !has_code(&error, ServerErrorCode::UNAVAILABLE),
            Ok(Ok(_)) => true,
            Err(_) => false,
        }
    }

    async fn stop(&self, job: &str) -> anyhow::Result<()> {
        self.client.stop_egress(job).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_starts_with_its_file_and_not_with_its_job() {
        let ms = 1_000_000;
        let info = proto::EgressInfo {
            status: proto::EgressStatus::EgressActive as i32,
            started_at: 1_000 * ms,
            file_results: vec![proto::FileInfo {
                started_at: 4_000 * ms,
                ..Default::default()
            }],
            ..Default::default()
        };
        let started_at = UnixMillis(4_000);
        assert_eq!(video_status(&info), VideoStatus::Active { started_at });
    }
}
