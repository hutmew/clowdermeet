//! Writes the TypeScript version of the shared types.

use std::fs;
use std::path::Path;

use ts_rs::{Config, ExportError, TS};

use crate::{
    Account, AccountList, ApiError, AppChangePasswordRequest, AppFinishPasswordResetRequest,
    AppFinishRegistrationRequest, AppLoginApproval, AppLoginRequest, AppLoginResponse,
    AppLoginTokenRequest, AppPasswordLoginRequest, ChangePasswordRequest, CodeRequest, Corrected,
    CorrectionRequest, CreateRoomRequest, EntryAnswer, EntryDecision, EntryRequestCreated,
    EntryRequestForm, EntryRequestList, EntryRequestProof, FinishNewEmailRequest,
    FinishPasswordResetRequest, FinishRegistrationRequest, GuestEntrySetting, InviteInfo,
    InvitedSetting, JoinRequest, JoinResponse, KeyTest, LoginList, LoginOptions, LoginRequest,
    MakeTranscriptRequest, MeetingList, NewEmailRequest, NewRegistrationLink,
    ParticipantAttributes, PasswordLinkInfo, PasswordLinkRequest, PasswordResetRequest, PeopleList,
    ProofRequest, ProofStarted, RecordingAccessSetting, RecordingClock, RecordingList,
    RecordingManifest, RegisteringChange, RegisteringSettings, RegistrationLinkCreated,
    RegistrationLinkList, RegistrationLinkRequest, RegistrationRequest, RejoinRequest,
    RemovalRequest, RoomMetadata, ServiceSettings, SetPasswordRequest, SpeechChange,
    StartRecordingRequest, SummaryChange, TextOrder, Transcript, UpdateAccountRequest,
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
    UpdateAccountRequest::export_all(&config)?;
    LoginOptions::export_all(&config)?;
    RegistrationLinkRequest::export_all(&config)?;
    RegistrationRequest::export_all(&config)?;
    PasswordResetRequest::export_all(&config)?;
    ProofStarted::export_all(&config)?;
    CodeRequest::export_all(&config)?;
    ProofRequest::export_all(&config)?;
    FinishRegistrationRequest::export_all(&config)?;
    AppFinishRegistrationRequest::export_all(&config)?;
    FinishPasswordResetRequest::export_all(&config)?;
    AppFinishPasswordResetRequest::export_all(&config)?;
    NewEmailRequest::export_all(&config)?;
    FinishNewEmailRequest::export_all(&config)?;
    RegisteringSettings::export_all(&config)?;
    RegisteringChange::export_all(&config)?;
    NewRegistrationLink::export_all(&config)?;
    RegistrationLinkList::export_all(&config)?;
    RegistrationLinkCreated::export_all(&config)?;
    PeopleList::export_all(&config)?;
    ServiceSettings::export_all(&config)?;
    SpeechChange::export_all(&config)?;
    SummaryChange::export_all(&config)?;
    KeyTest::export_all(&config)?;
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
    RejoinRequest::export_all(&config)?;
    JoinResponse::export_all(&config)?;
    ParticipantAttributes::export_all(&config)?;
    RoomMetadata::export_all(&config)?;
    RecordingAccessSetting::export_all(&config)?;
    StartRecordingRequest::export_all(&config)?;
    RecordingClock::export_all(&config)?;
    RecordingList::export_all(&config)?;
    Transcript::export_all(&config)?;
    MakeTranscriptRequest::export_all(&config)?;
    TextOrder::export_all(&config)?;
    CorrectionRequest::export_all(&config)?;
    Corrected::export_all(&config)?;
    RecordingManifest::export_all(&config)?;

    // ts-rs leaves spaces at the ends of lines, which git takes for mistakes.
    let file = directory.join("protocol.ts");
    let lines = fs::read_to_string(&file)?;
    let lines: Vec<&str> = lines.lines().map(str::trim_end).collect();
    Ok(fs::write(file, lines.join("\n") + "\n")?)
}
