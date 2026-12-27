//! Writes the TypeScript version of the shared types.

use std::fs;
use std::path::Path;

use ts_rs::{Config, ExportError, TS};

use crate::{
    Account, AccountList, ApiError, AppChangePasswordRequest, AppLoginApproval, AppLoginRequest,
    AppLoginResponse, AppLoginTokenRequest, AppPasswordLoginRequest, ChangePasswordRequest,
    CreateAccountRequest, CreateAccountResponse, CreateRoomRequest, EntryAnswer, EntryDecision,
    EntryRequestCreated, EntryRequestForm, EntryRequestList, EntryRequestProof, GuestEntrySetting,
    InviteInfo, InvitedSetting, JoinRequest, JoinResponse, LoginList, LoginRequest, MeetingList,
    ParticipantAttributes, PasswordLinkInfo, PasswordLinkRequest, PeopleList,
    RecordingAccessSetting, RecordingClock, RecordingList, RecordingManifest, RemovalRequest,
    RoomMetadata, SetPasswordRequest, StartRecordingRequest, UpdateAccountRequest,
    UpdateOwnAccountRequest, WebAddress,
};

/// Creates `protocol.ts` in `directory` with the types below and all types they use.
pub fn export(directory: &Path) -> Result<(), ExportError> {
    // JSON.parse gives numbers, and every count and time here is far below 2^53.
    let config = Config::new()
        .with_large_int("number")
        .with_out_dir(directory);
    ApiError::export_all(&config)?;
    LoginRequest::export_all(&config)?;
    Account::export_all(&config)?;
    UpdateOwnAccountRequest::export_all(&config)?;
    ChangePasswordRequest::export_all(&config)?;
    LoginList::export_all(&config)?;
    PasswordLinkRequest::export_all(&config)?;
    PasswordLinkInfo::export_all(&config)?;
    SetPasswordRequest::export_all(&config)?;
    AccountList::export_all(&config)?;
    CreateAccountRequest::export_all(&config)?;
    CreateAccountResponse::export_all(&config)?;
    UpdateAccountRequest::export_all(&config)?;
    PeopleList::export_all(&config)?;
    WebAddress::export_all(&config)?;
    AppLoginRequest::export_all(&config)?;
    AppLoginApproval::export_all(&config)?;
    AppLoginTokenRequest::export_all(&config)?;
    AppPasswordLoginRequest::export_all(&config)?;
    AppChangePasswordRequest::export_all(&config)?;
    AppLoginResponse::export_all(&config)?;
    CreateRoomRequest::export_all(&config)?;
    MeetingList::export_all(&config)?;
    InvitedSetting::export_all(&config)?;
    GuestEntrySetting::export_all(&config)?;
    RemovalRequest::export_all(&config)?;
    InviteInfo::export_all(&config)?;
    EntryRequestForm::export_all(&config)?;
    EntryRequestCreated::export_all(&config)?;
    EntryRequestProof::export_all(&config)?;
    EntryAnswer::export_all(&config)?;
    EntryRequestList::export_all(&config)?;
    EntryDecision::export_all(&config)?;
    JoinRequest::export_all(&config)?;
    JoinResponse::export_all(&config)?;
    ParticipantAttributes::export_all(&config)?;
    RoomMetadata::export_all(&config)?;
    RecordingAccessSetting::export_all(&config)?;
    StartRecordingRequest::export_all(&config)?;
    RecordingClock::export_all(&config)?;
    RecordingList::export_all(&config)?;
    RecordingManifest::export_all(&config)?;

    // ts-rs leaves spaces at the ends of lines, which git takes for mistakes.
    let file = directory.join("protocol.ts");
    let lines = fs::read_to_string(&file)?;
    let lines: Vec<&str> = lines.lines().map(str::trim_end).collect();
    Ok(fs::write(file, lines.join("\n") + "\n")?)
}
