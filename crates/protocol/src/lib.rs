//! Types shared by the server, the recorder, the desktop app and the web client.
//!
//! Rust is the source. `cargo run -p clowdermeet-protocol --bin generate-ts` writes the TypeScript
//! version to `apps/web/src/generated/protocol.ts`.
//!
//! # Who asks
//!
//! Every address begins with `/api`, and all bodies are JSON. A request can carry these:
//!
//! | What | Browser | Desktop app | Good for |
//! |---|---|---|---|
//! | login | a cookie that scripts cannot read | the [`LoginToken`] in the header [`LOGIN_HEADER`] | all rights of the account, but see below |
//! | room session | the [`SessionToken`] as `Authorization: Bearer` | the same | being this participant, and a guest's rights in this one room |
//! | file cookie | set by `join` and `rejoin` | not used | the same guest's rights, for the files of recordings only |
//! | request to come in | a [`RequestToken`] in the body of three routes | the same | learning its outcome, taking it back, and joining with it once |
//!
//! With the header the server does not look at the login cookie, also if the login in the header does not work.
//!
//! Two kinds of routes take only one [`LoginKind`], in the way in which it is meant to be sent. Everything else is 401
//! `login_required` there, also a login of the right kind that is sent the other way.
//!
//! - "In a browser": a login of a browser, as the cookie and without the header. So nobody who has stolen the login
//!   of an app can let in another app with it.
//! - "In the app": a login of an app, in the header and without a login cookie. The answer has the new login in its
//!   body, where the scripts of a page could read it.
//!
//! The [`Role`] of a caller in a room is worked out for every request:
//!
//! 1. The login works, and its account made the meeting: host.
//! 2. The login works, and its account is on the meeting's list: co-host with the mark, invited without it.
//! 3. The room session works and belongs to this room: guest.
//! 4. A login or a session works, but gives nothing here: 403 `forbidden`. A room that does not exist gets the
//!    same answer, so that nobody can try out ids.
//! 5. Nothing works: 401 `unauthorized`.
//!
//! On the routes where only a login helps, a room session counts for nothing: without a login that works the
//! answer is 401 `login_required`.
//!
//! What each role may do is in the functions of [`Role`].
//!
//! # Routes
//!
//! Whoever is refused gets an [`ApiError`]. Some errors are not in the table, because every route can have them:
//! 500 `internal`, 503 `unavailable` if the database is away, 405 `invalid_request` for a method that the
//! address does not have, 400 `invalid_request` if an id in the address is no text, and for every POST, PUT and
//! DELETE 403 `forbidden` if a foreign web page asks. "401 L" is `login_required`.
//!
//! | Route | Who may use it | Request | Answer | Errors |
//! |---|---|---|---|---|
//! | `POST /login` | everybody | [`LoginRequest`] | [`Account`], sets the login cookie and the browser cookie | 401 `login_failed`, 429 `too_many_attempts`, 400 |
//! | `POST /logout` | everybody | | 204, removes the login cookie. Also without a login | |
//! | `GET /account` | logged in | | [`Account`] | 401 L |
//! | `PUT /account` | logged in | [`UpdateOwnAccountRequest`] | [`Account`] | 401 L, 400, 409 if the name is taken |
//! | `PUT /account/password` | logged in, in a browser | [`ChangePasswordRequest`] | [`Account`], sets a new login cookie. All other logins end | 401 L, 401 `login_failed`, 400 `weak_password`, 400 for the length, 429 `too_many_attempts` |
//! | `GET /account/logins` | logged in | | [`LoginList`] | 401 L |
//! | `DELETE /account/logins/{login_id}` | logged in | | 204 | 401 L, 404 also for the login of another account |
//! | `DELETE /account/logins` | logged in | | 204, ends all others of the account | 401 L |
//! | `POST /password-links/read` | who has the link | [`PasswordLinkRequest`] | [`PasswordLinkInfo`] | 404 |
//! | `POST /password-links/use` | who has the link | [`SetPasswordRequest`] | [`Account`], sets the same two cookies as `POST /login`. All other logins end | 404, 400 `weak_password`, 400 for the length, 429 `too_many_attempts` if the server is busy |
//! | `GET /accounts` | administrator | | [`AccountList`] | 401 L, 403 |
//! | `POST /accounts` | administrator | [`CreateAccountRequest`] | [`CreateAccountResponse`] | 401 L, 403, 400, 409 if the address or the name is taken |
//! | `PUT /accounts/{account_id}` | administrator | [`UpdateAccountRequest`] | [`ManagedAccount`] | 401 L, 403, 400, 404, 409 if the address or the name is taken, and for stopping oneself |
//! | `POST /accounts/{account_id}/password-link` | administrator | | [`PasswordLink`]. The password of the account and all its logins end | 401 L, 403, 404, 409 if the account is stopped, and for the own account |
//! | `GET /web-address` | everybody | | [`WebAddress`] | |
//! | `POST /app-logins` | logged in, in a browser | [`AppLoginRequest`] | [`AppLoginApproval`] | 401 L, 400 |
//! | `POST /app-logins/token` | who has code and verifier | [`AppLoginTokenRequest`] | [`AppLoginResponse`], no cookie | 404 |
//! | `POST /app-logins/password` | everybody, but not with a login cookie | [`AppPasswordLoginRequest`] | [`AppLoginResponse`], no cookie | 401 `login_failed`, 429 `too_many_attempts`, 400, 401 L with a login cookie |
//! | `PUT /app-logins/password` | logged in, in the app | [`AppChangePasswordRequest`] | [`AppLoginResponse`] with a new login, no cookie. All other logins end | 401 L, 401 `login_failed`, 400 `weak_password`, 400 for the length, 429 `too_many_attempts` |
//! | `GET /people` | logged in | | [`PeopleList`] | 401 L |
//! | `GET /rooms` | logged in | `?count=`, 20 without it, at most 500 | [`MeetingList`] | 401 L, 400 |
//! | `POST /rooms` | logged in | [`CreateRoomRequest`] | [`Meeting`] | 401 L, 400 |
//! | `GET /rooms/{room_id}` | host, co-hosts, invited people | | [`Meeting`] | 401 L, 403 |
//! | `PUT /rooms/{room_id}/invited/{account_id}` | host | [`InvitedSetting`] | [`Meeting`] | 401 L, 403, 400, 409 if the list or the co-hosts are full |
//! | `DELETE /rooms/{room_id}/invited/{account_id}` | host | | [`Meeting`]. Also if they are not on the list | 401 L, 403 |
//! | `PUT /rooms/{room_id}/guest-entry` | host, co-hosts | [`GuestEntrySetting`] | [`Meeting`], also if the media server is away. The room hears of it later then | 401 L, 403, 400 |
//! | `POST /rooms/{room_id}/invite` | host, co-hosts | | [`Meeting`] with a new link. The old one stops at once, and so do the requests to come in and the sessions of all who are not in the call | 401 L, 403, 503 if the media server is away, and nothing was changed |
//! | `GET /rooms/{room_id}/requests` | host, co-hosts | | [`EntryRequestList`] | 401 L, 403 |
//! | `POST /rooms/{room_id}/requests/answer` | host, co-hosts | [`EntryDecision`] | [`EntryRequestList`], as it is then | 401 L, 403, 400 |
//! | `POST /rooms/{room_id}/removals` | host for everybody but the host, co-hosts for guests | [`RemovalRequest`] | [`Meeting`], as it is then | 401 L, 403, 404 if nobody with this id has come into this meeting, 400 |
//! | `PUT /rooms/{room_id}/recording-access` | host | [`RecordingAccessSetting`] | [`RecordingAccessSetting`], also if the media server is away. The room hears of it later then | 401 L, 403, 400 |
//! | `GET /invites/{invite}` | who has the link. A login is optional | | [`InviteInfo`] | 404 |
//! | `POST /invites/{invite}/requests` | who has the link. A login is optional | [`EntryRequestForm`] | [`EntryRequestCreated`] | 404, 400, 403 `entry_closed`, 409 `waiting_full`, 409 `conflict` if the caller does not have to ask |
//! | `POST /invites/{invite}/requests/check` | who has link and request. A login is optional | [`EntryRequestProof`] | [`EntryAnswer`] | 404 |
//! | `POST /invites/{invite}/requests/withdraw` | who has link and request | [`EntryRequestProof`] | 204, also if there is no such request | 404 |
//! | `POST /invites/{invite}/join` | who has the link. A login is optional | [`JoinRequest`] | [`JoinResponse`], sets the file cookie. Always a new participant | 404, 400, 403 `must_ask`, 403 `entry_closed`, 503 |
//! | `POST /rooms/{room_id}/rejoin` | every room session of the room. A login is optional | | [`JoinResponse`], sets the file cookie | 401 `unauthorized`, 403, for a guest who was away for more than 10 minutes also 403 `must_ask` and 403 `entry_closed`, 503 |
//! | `PUT /rooms/{room_id}/recording` | host, co-hosts | [`StartRecordingRequest`] | [`RecordingState`] | 401 `unauthorized`, 403, 400, 409, 503 |
//! | `DELETE /rooms/{room_id}/recording` | host, co-hosts | | [`RecordingState`] | 401 `unauthorized`, 403 |
//! | `GET /rooms/{room_id}/recordings` | host, co-hosts, and everybody else of the room if [`RecordingAccess`] says so | | [`RecordingList`] | 401 `unauthorized`, 403 |
//! | `GET /recordings/{id}/files/{name}` | the same, see [`RecordingFile`] | | the file, or the part of it that `Range` asks for | 401 `unauthorized`, 403, 404, 416 without a body if the file has no such part |
//! | `POST /livekit/webhook` | the media server, with its signature | | | 401 `unauthorized` |
//! | `POST /egress/clock` | the page that Egress records, with its token for the media server | | [`RecordingClock`] | 401 `unauthorized`, 404 if nothing is recorded |
//!
//! - "A login is optional": one that no longer works is treated like none, and never makes joining or asking
//!   fail.
//! - The browser cookie marks a browser in which somebody has logged in to an account before, so that wrong
//!   passwords from elsewhere do not hold it up. It gives no right, and logging out leaves it. The desktop app has a
//!   [`DeviceMark`] for the same, which it gets with every login and sends in the body. One that the server does not
//!   know counts as none.
//! - An account knows the 20 browsers and apps in which somebody has logged in to it last. A new password leaves only
//!   the one in which it was set, and a link that sets one leaves none, so nobody can guess the new password with marks
//!   that they got with the old one. The others are known again after their next login.
//! - Whoever logs in while they are logged in gets one login in place of the other: calls and requests to come in
//!   go over to the new one, and the old one ends. In the app the header says which one that is, on all three
//!   routes that give it a login. A login that never arrived, because the answer with it got lost, goes the same way:
//!   the server gave it to the same mark, and nobody has used it.
//! - Making a link for an account that has a password removes that password and ends all logins of the account at
//!   once. From then on the link is the only way in, for whoever has forgotten the password and for whoever has lost
//!   the account to somebody else. Clients ask before they do it. Administrators cannot do this to their own
//!   account: `clowdermeet-server admin-link` is there for that.
//! - Neither the invite nor a request to come in is worth anything as `Bearer`.
//! - Titles have 1 to 200 characters, names 1 to 64, passwords 15 to 128, and addresses at most 254. These are
//!   code points of Unicode, and white space at the ends of titles, names and addresses does not count. The name
//!   of an account is 400 too if a character in it changes the direction of the text.
//! - A meeting has up to [`MAX_INVITED`] invited people, up to [`MAX_CO_HOSTS`] of them co-hosts. An id
//!   that is unknown or the host's own is 400, and in `POST /rooms` so are too many and one that is there
//!   twice. A stopped account can be on the list and gives nothing while it is stopped.

mod account;
mod entry;
mod error;
mod ids;
mod manifest;
mod recording;
mod room;
pub mod typescript;

pub use account::{
    Account, AccountList, AppChangePasswordRequest, AppLoginApproval, AppLoginRequest,
    AppLoginResponse, AppLoginTokenRequest, AppPasswordLoginRequest, ChangePasswordRequest,
    CreateAccountRequest, CreateAccountResponse, LOGIN_HEADER, LoginEntry, LoginKind, LoginList,
    LoginRequest, ManagedAccount, PasswordLink, PasswordLinkInfo, PasswordLinkRequest, PeopleList,
    Person, SetPasswordRequest, UpdateAccountRequest, UpdateOwnAccountRequest, WebAddress,
};
pub use entry::{
    EntryAnswer, EntryDecision, EntryRequest, EntryRequestCreated, EntryRequestForm,
    EntryRequestList, EntryRequestProof,
};
pub use error::{ApiError, ErrorCode};
pub use ids::{
    AccountId, AppLoginCode, AppLoginVerifier, DeviceMark, EntryRequestId, InviteToken,
    LivekitToken, LoginId, LoginToken, ParticipantId, Password, PasswordLinkToken, RecordingId,
    RequestToken, RoomId, SessionToken, UnixMillis,
};
pub use manifest::{AudioTrack, CompositeVideo, Gap, RecordingManifest};
pub use recording::{
    FailureReason, RecordedVideo, RecordingClock, RecordingFile, RecordingFileKind, RecordingList,
    RecordingMode, RecordingState, RecordingSummary, StartRecordingRequest,
};
pub use room::{
    CreateRoomRequest, GuestEntry, GuestEntrySetting, InviteInfo, InvitedAccount, InvitedPerson,
    InvitedSetting, JoinRequest, JoinResponse, LinkReplaced, MAX_CO_HOSTS, MAX_INVITED, Meeting,
    MeetingControl, MeetingList, ParticipantAttributes, RecordingAccess, RecordingAccessSetting,
    RemovalRequest, Role, RoomMetadata,
};
