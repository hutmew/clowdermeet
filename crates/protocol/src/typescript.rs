//! Writes the TypeScript version of the shared types.

use std::path::Path;

use ts_rs::{Config, ExportError, TS};

use crate::{
    ApiError, CreateRoomRequest, CreateRoomResponse, InviteInfo, JoinRequest, JoinResponse,
    ParticipantAttributes, RecordingAccessSetting, RecordingClock, RecordingList,
    RecordingManifest, RoomMetadata, StartRecordingRequest,
};

/// Creates `protocol.ts` in `directory` with the types below and all types they use.
pub fn export(directory: &Path) -> Result<(), ExportError> {
    // JSON.parse gives numbers, and every count and time here is far below 2^53.
    let config = Config::new()
        .with_large_int("number")
        .with_out_dir(directory);
    ApiError::export_all(&config)?;
    CreateRoomRequest::export_all(&config)?;
    CreateRoomResponse::export_all(&config)?;
    InviteInfo::export_all(&config)?;
    JoinRequest::export_all(&config)?;
    JoinResponse::export_all(&config)?;
    ParticipantAttributes::export_all(&config)?;
    RoomMetadata::export_all(&config)?;
    RecordingAccessSetting::export_all(&config)?;
    StartRecordingRequest::export_all(&config)?;
    RecordingClock::export_all(&config)?;
    RecordingList::export_all(&config)?;
    RecordingManifest::export_all(&config)
}
