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
//! | file cookie | set by `join` and `rejoin` | not used | the same guest's rights, for the files of recordings and their transcripts as a file only |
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
//! Whoever proves an address has a [`ProofToken`], in the body of the routes that take one. It is good for one
//! purpose, which is registering, a new password or a new address, and counts for nothing on the routes of the others.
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
//! | `GET /login` | everybody | | [`LoginOptions`] | |
//! | `POST /login` | everybody | [`LoginRequest`] | [`Account`], sets the login cookie and the browser cookie | 401 `login_failed`, 429 `too_many_attempts`, 400 |
//! | `POST /logout` | everybody | | 204, removes the login cookie. Also without a login | |
//! | `GET /account` | logged in | | [`Account`] | 401 L |
//! | `PUT /account` | logged in | [`UpdateOwnAccountRequest`] | [`Account`] | 401 L, 400 |
//! | `POST /account/email` | logged in | [`NewEmailRequest`] | 202 [`ProofStarted`], for the new address | 401 L, 400 also without a password for another address than the own, 401 `login_failed`, 429 `too_many_attempts`, 429 `too_often`, 503 `mail_unavailable` |
//! | `PUT /account/email` | logged in, with the proof of this account | [`FinishNewEmailRequest`] | [`Account`] | 401 L, 400 `code_wrong`, 404, 409 `address_taken`, 410 `code_over` |
//! | `PUT /account/password` | logged in, in a browser | [`ChangePasswordRequest`] | [`Account`], sets a new login cookie. All other logins end | 401 L, 401 `login_failed`, 400 `weak_password`, 400 for the length, 429 `too_many_attempts` |
//! | `GET /account/logins` | logged in | | [`LoginList`] | 401 L |
//! | `DELETE /account/logins/{login_id}` | logged in | | 204 | 401 L, 404 also for the login of another account |
//! | `DELETE /account/logins` | logged in | | 204, ends all others of the account | 401 L |
//! | `POST /password-links/read` | who has the link | [`PasswordLinkRequest`] | [`PasswordLinkInfo`] | 404 |
//! | `POST /password-links/use` | who has the link | [`SetPasswordRequest`] | [`Account`], sets the same two cookies as `POST /login`. All other logins end | 404, 400 `weak_password`, 400 for the length, 429 `too_many_attempts` if the server is busy |
//! | `POST /registration-links/read` | who has the link | [`RegistrationLinkRequest`] | 204 | 404, 403 `registering_closed` |
//! | `POST /registrations` | everybody | [`RegistrationRequest`] | 202 [`ProofStarted`] | 400, 403 `registering_closed`, 403 `link_needed`, 403 `address_not_allowed`, 404 for a link that does not work, 429 `too_often`, 503 `mail_unavailable` |
//! | `POST /registrations/finish` | who has the proof | [`FinishRegistrationRequest`] | [`Account`], sets the same two cookies as `POST /login` | 400, 400 `weak_password`, 403 `registering_closed`, 403 `link_needed` also if the link does not work any more, 403 `address_not_allowed`, 404, 409 `address_taken`, 429 `too_many_attempts` if the server is busy |
//! | `POST /password-resets` | everybody | [`PasswordResetRequest`] | 202 [`ProofStarted`] | 400, 429 `too_often`, 503 `mail_unavailable` also on a server without mail |
//! | `POST /password-resets/finish` | who has the proof | [`FinishPasswordResetRequest`] | [`Account`], sets the same two cookies as `POST /login`. All other logins end | 400, 400 `weak_password`, 404, 429 `too_many_attempts` if the server is busy |
//! | `POST /proofs/code` | who has the proof, for registering or a new password | [`CodeRequest`] | 204, also a second time with the same code | 400 `code_wrong`, 404, 410 `code_over` |
//! | `POST /proofs/mail` | who has the proof, for all three | [`ProofRequest`] | 204, a new code is on its way | 404, 409 `conflict` if the address is proven already, 429 `too_often`, 503 `mail_unavailable` |
//! | `GET /registering` | administrator | | [`RegisteringSettings`] | 401 L, 403 |
//! | `PUT /registering` | administrator | [`RegisteringChange`] | [`RegisteringSettings`] | 401 L, 403, 400, also for `domains` and `anybody` on a server without mail, and for `domains` with an empty list |
//! | `GET /registration-links` | administrator | | [`RegistrationLinkList`] | 401 L, 403 |
//! | `POST /registration-links` | administrator | [`NewRegistrationLink`] | [`RegistrationLinkCreated`] | 401 L, 403, 400, 409 if there are [`MAX_REGISTRATION_LINKS`] |
//! | `DELETE /registration-links/{id}` | administrator | | 204, also if it is gone | 401 L, 403 |
//! | `GET /accounts` | administrator | | [`AccountList`] | 401 L, 403 |
//! | `PUT /accounts/{account_id}` | administrator | [`UpdateAccountRequest`] | [`ManagedAccount`]. Only what is sent is changed | 401 L, 403, 400 also for `is_admin: true` without the password of whoever asks, 401 `login_failed` and 429 `too_many_attempts` for that password, 404, 409 for stopping oneself and for giving the own role away |
//! | `GET /account/text-services` | logged in | | [`ServiceSettings`], what counts for the own meetings | 401 L |
//! | `PUT /account/text-services/speech` | logged in | [`SpeechChange`] | [`ServiceSettings`] | 401 L, 400, 400 `key_of_another`, 401 `login_failed` and 429 `too_many_attempts` for the password, 409 for a new one while speech is set for the whole server, 503 `secret_unreadable` |
//! | `PUT /account/text-services/summary` | logged in | [`SummaryChange`] | [`ServiceSettings`] | the same |
//! | `POST /account/text-services/speech/test` | logged in | | [`KeyTest`] of the key that is saved | 401 L, 404 if none is saved that can be opened, 429 `too_often` |
//! | `POST /account/text-services/summary/test` | logged in | | the same | the same |
//! | `GET /text-services` | administrator | | [`ServiceSettings`], what counts for the whole server | 401 L, 403 |
//! | `PUT /text-services/speech` | administrator | [`SpeechChange`] | [`ServiceSettings`] | 403, and the same as for the own ones. 409 while `.env` sets speech |
//! | `PUT /text-services/summary` | administrator | [`SummaryChange`] | [`ServiceSettings`] | the same |
//! | `POST /text-services/speech/test` | administrator | | [`KeyTest`] of the key that is saved | 403, and the same as for the own ones |
//! | `POST /text-services/summary/test` | administrator | | the same | the same |
//! | `GET /web-address` | everybody | | [`WebAddress`] | |
//! | `POST /app-logins` | logged in, in a browser | [`AppLoginRequest`] | [`AppLoginApproval`] | 401 L, 400 |
//! | `POST /app-logins/token` | who has code and verifier | [`AppLoginTokenRequest`] | [`AppLoginResponse`], no cookie | 404 |
//! | `POST /app-logins/password` | everybody, but not with a login cookie | [`AppPasswordLoginRequest`] | [`AppLoginResponse`], no cookie | 401 `login_failed`, 429 `too_many_attempts`, 400, 401 L with a login cookie |
//! | `POST /app-logins/registration` | who has the proof, but not with a login cookie | [`AppFinishRegistrationRequest`] | [`AppLoginResponse`], no cookie | the same as `POST /registrations/finish`, 401 L with a login cookie |
//! | `POST /app-logins/password-reset` | who has the proof, but not with a login cookie | [`AppFinishPasswordResetRequest`] | [`AppLoginResponse`], no cookie. All other logins end | the same as `POST /password-resets/finish`, 401 L with a login cookie |
//! | `PUT /app-logins/password` | logged in, in the app | [`AppChangePasswordRequest`] | [`AppLoginResponse`] with a new login, no cookie. All other logins end | 401 L, 401 `login_failed`, 400 `weak_password`, 400 for the length, 429 `too_many_attempts` |
//! | `GET /people` | logged in | | [`PeopleList`], only those whom the asker has invited. On a server without mail only those who have an account | 401 L |
//! | `GET /rooms` | logged in | `?count=`, 20 without it, at most 500 | [`MeetingList`] | 401 L, 400 |
//! | `POST /rooms` | logged in | [`CreateRoomRequest`] | [`Meeting`] | 401 L, 400. On a server without mail also 404 `address_unknown` with the first address that nobody has, and 429 `too_often`. No meeting is made then |
//! | `GET /rooms/{room_id}` | host, co-hosts, invited people | | [`Meeting`] | 401 L, 403 |
//! | `POST /rooms/{room_id}/invited` | host | [`InvitedAddress`] | [`Meeting`]. An address that is there keeps its mark | 401 L, 403, 400 also for the own address, 409 if the list or the co-hosts are full. On a server without mail also 404 `address_unknown` and 429 `too_often` |
//! | `PUT /rooms/{room_id}/invited/{invited_id}` | host | [`InvitedSetting`] | [`Meeting`] | 401 L, 403, 400, 404 if it is not on the list, 409 if the co-hosts are full |
//! | `DELETE /rooms/{room_id}/invited/{invited_id}` | host | | [`Meeting`] | 401 L, 403, 404 if it is not on the list |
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
//! | `POST /rooms/{room_id}/rejoin` | every room session of the room. A login is optional | [`RejoinRequest`], can be missing | [`JoinResponse`], sets the file cookie | 400, 401 `unauthorized`, 403, for a guest who was away for more than 10 minutes also 403 `must_ask` and 403 `entry_closed`, 503 |
//! | `PUT /rooms/{room_id}/recording` | host, co-hosts | [`StartRecordingRequest`] | [`RecordingState`] | 401 `unauthorized`, 403, 400, 409, 503 |
//! | `DELETE /rooms/{room_id}/recording` | host, co-hosts | | [`RecordingState`] | 401 `unauthorized`, 403 |
//! | `GET /rooms/{room_id}/recordings` | host, co-hosts, and everybody else of the room if [`RecordingAccess`] says so | | [`RecordingList`] | 401 `unauthorized`, 403 |
//! | `GET /recordings/{id}/files/{name}` | the same, see [`RecordingFile`] | | the file, or the part of it that `Range` asks for | 401 `unauthorized`, 403, 404, 416 without a body if the file has no such part |
//! | `GET /rooms/{room_id}/recordings/{recording_id}/transcript` | host, co-hosts, and everybody else of the room if [`RecordingAccess`] says so | | [`Transcript`], also if there is none yet | 401 `unauthorized`, 403, 404 |
//! | `POST /rooms/{room_id}/recordings/{recording_id}/transcript` | host, co-hosts | [`MakeTranscriptRequest`] | 202 [`RecordingTexts`] | 401 `unauthorized`, 403, 404, 400, 409 `conflict` if `shown` is not what the server has today, for a summary without a summary service, if one is waiting or being made, new or missing parts, and without `replace` if one is there, also one that has failed. 429 `too_often` |
//! | `POST /rooms/{room_id}/recordings/{recording_id}/transcript/retry` | host, co-hosts | [`TextOrder`] | 202 [`RecordingTexts`] | 401 `unauthorized`, 403, 404, 400, 409 `conflict` if `shown` is not what the server has today, if nothing has failed and nothing is missing, or if it was begun with another service. 429 `too_often` |
//! | `DELETE /rooms/{room_id}/recordings/{recording_id}/transcript/making` | host, co-hosts | | 204. Ends what is being made and throws away what has failed. A first one is gone then, a new one goes and the one from before stays, missing parts stay missing. Also if there is nothing of the kind | 401 `unauthorized`, 403, 404 |
//! | `DELETE /rooms/{room_id}/recordings/{recording_id}/transcript` | host, co-hosts | | 204, with its summary and with whatever is being made. Also if there is none | 401 `unauthorized`, 403, 404 |
//! | `PUT /rooms/{room_id}/recordings/{recording_id}/transcript/lines` | host, co-hosts | [`CorrectionRequest`] | [`Corrected`]. A line with an empty text is gone from then on. What somebody else has changed in the meantime is left as it is and named | 401 `unauthorized`, 403, 404, 400, 409 `conflict` if there is no transcript to read, or a whole new one waits or is made |
//! | `POST /rooms/{room_id}/recordings/{recording_id}/summary` | host, co-hosts | [`TextOrder`] | 202 [`RecordingTexts`] | 401 `unauthorized`, 403, 404, 400, 409 `conflict` if `shown` is not what the server has today, without a summary service, without a transcript to read, for one without lines, if one is being made, or a whole new transcript is. 429 `too_often` |
//! | `DELETE /rooms/{room_id}/recordings/{recording_id}/summary/making` | host, co-hosts | | 204. Ends the one that is being made or throws away that it has failed. The older one stays | 401 `unauthorized`, 403, 404 |
//! | `DELETE /rooms/{room_id}/recordings/{recording_id}/summary` | host, co-hosts | | 204, also if there is none | 401 `unauthorized`, 403, 404 |
//! | `GET /recordings/{recording_id}/transcript.txt` | the same as for reading it, also with the file cookie | `?utc_offset=` minutes that the clock of whoever reads it is ahead of UTC, 0 without it, from -840 to 840 | the transcript as `text/plain; charset=utf-8`, with a file name | 401 `unauthorized`, 403, 404 also if there is none to read, 400 |
//! | `POST /livekit/webhook` | the media server, with its signature | | | 401 `unauthorized` |
//! | `POST /egress/clock` | the page that Egress records, with its token for the media server | | [`RecordingClock`] | 401 `unauthorized`, 404 if nothing is recorded |
//!
//! - Whoever may register with or without a link follows from [`RegisteringSettings`]. The server looks at it when
//!   somebody starts and again when they finish. It is about registering and nothing else.
//! - The answer to a start is the same for every address, whether somebody has it or not, and so are the answers to
//!   codes and to asking for another mail, whatever happens to the account meanwhile. Only the mail differs. A code has
//!   8 digits, is good for 30 minutes and for five tries, and after it the person has 30 minutes to finish. The fifth
//!   wrong one gets `code_over` already.
//! - 404 on a route with a [`ProofToken`] always means that the proof is over: begin again. Any other refusal at the end
//!   leaves the proof and the link as they were.
//! - A server without mail needs no code: [`ProofStarted`] says so, and the proof can finish at once. Registering
//!   always needs a link there, a new address the password. It tells whoever has a link, changes their address or
//!   invites somebody whether an address has an account, because nothing else can.
//! - An address counts as proven once a code from a mail to it was right. Only then a new password can go there by
//!   mail, and only then the account gets the invitations that wait for this address.
//! - Everything about a transcript and its summary is asked for with the room in the address. 404 means there that the room
//!   has no such recording, or that it is not over. The one exception is the file for saving: it stands below
//!   `/api/recordings`, where the file cookie is sent.
//! - Whoever orders a text sends along in `shown` which services they were told of. The server sends nothing to a service
//!   under another name: if they are not those of today, it is 409. After a 409 a client loads the list of the recordings
//!   again and finds there what has happened.
//! - An order for a text can be 429 `too_often`: an account has 30 in an hour, all three kinds together. How much is sent
//!   to the services in a day has a limit of its own, and what reaches it stops with [`TextFailure::DailyLimit`].
//! - Which services make the texts of a meeting is asked anew each time: what is set for the whole server, or else what
//!   the host of the meeting has set, whoever presses the button. A meeting whose host lacks one of the two kinds has no
//!   texts. [`Meeting`], [`InviteInfo`], [`RoomMetadata`], [`RecordingList`] and [`Transcript`] say what counts there at
//!   this moment. The limits of a day hold for what is set for the whole server, and never for an own key.
//! - `names_services` in [`JoinRequest`] and [`RejoinRequest`] is the word of a client that it shows people to whom their
//!   audio and what they say may go. A client from before does not send it, and then a recording with this person in it
//!   counts as not announced. The body of `rejoin` can be missing for the same reason.
//! - `too_often` always has `wait_seconds`, and `address_unknown` has `email`.
//! - The two steps that end with a login have two routes each. `POST /registrations/finish` and
//!   `POST /password-resets/finish` are for browsers and answer with cookies, those below `/app-logins` are for the
//!   desktop app and have the login in the answer.
//! - "A login is optional": one that no longer works is treated like none, and never makes joining or asking
//!   fail.
//! - The browser cookie marks a browser in which somebody has logged in to an account before, so that wrong
//!   passwords from elsewhere do not hold it up. It gives no right, and logging out leaves it. The desktop app has a
//!   [`DeviceMark`] for the same, which it gets with every login and sends in the body. One that the server does not
//!   know counts as none.
//! - An account knows the 20 browsers and apps in which somebody has logged in to it last. A new password leaves only
//!   the one in which it was set, and making a link that sets one leaves none, so nobody can guess the new password with
//!   marks that they got with the old one. The others are known again after their next login.
//! - Whoever logs in while they are logged in gets one login in place of the other: calls and requests to come in
//!   go over to the new one, and the old one ends. In the app the header says which one that is, on all
//!   routes that give it a login. A login that never arrived, because the answer with it got lost, goes the same way:
//!   the server gave it to the same mark, and nobody has used it.
//! - Logging in with a password and logging out end the proofs with which somebody would set a new password for this
//!   account by mail. So nobody finds one half used at a computer that several people share.
//! - Stopping an account shuts everybody out of it: its password, its logins, the devices that it knows, its proofs and
//!   its links end, those for registering that it has made among them, and so does its role as an administrator. None of
//!   that comes back when it is started again. The ways in are then a new password by mail to a proven address, and the
//!   command `password-link` on the server. Clients ask before they do it. Nobody can stop themselves or give the own
//!   role away, so there is always an administrator.
//! - The links for registering that an account has made end with a new password too, however it was set. Somebody else who
//!   knew the one before may have made them.
//! - Nobody can change the name, the address or the password of somebody else. The commands of `clowdermeet-server`
//!   are there for whoever has lost an account.
//! - Neither the invite nor a request to come in is worth anything as `Bearer`.
//! - Titles have 1 to 200 characters, names 1 to 64, passwords 15 to 128, and addresses at most 254. These are
//!   code points of Unicode, and white space at the ends of titles, names and addresses does not count. A title or a
//!   name in which nothing can be seen is 400. The name of an account is 400 too if a character in it changes the
//!   direction of the text.
//! - An address is the same in every spelling: in capital letters, in full width, with its domain in Japanese letters. The
//!   answers have it in the one form in which it is stored. Only for the host who has typed it, in [`InvitedPerson`],
//!   [`KnownPerson`] and with `address_unknown`, a Japanese domain is in its letters. Whoever registers or changes
//!   their address needs a dot in the domain, or it is 400, and so are the domains in [`RegisteringSettings`].
//! - Names of accounts do not have to differ. Wherever somebody decides about an account the address stands beside it.
//! - A meeting has up to [`MAX_INVITED`] invited people, up to [`MAX_CO_HOSTS`] of them co-hosts. What is no address or
//!   the host's own is 400, and in `POST /rooms` so are too many and one that is there twice. An address that no mail
//!   reaches is not refused, because somebody from before may have it. A stopped account can be on the list and gives
//!   nothing while it is stopped.
//! - Inviting an address means the account that has it now. If nobody has it, it means whoever the same host has invited
//!   with it before, and otherwise the entry waits until somebody proves the address. The answer never says which it
//!   was. An entry that still waits is looked at again when its address is invited again. Once it means an account it
//!   goes on meaning it, also if the account changes its address.

mod account;
mod entry;
mod error;
mod ids;
mod manifest;
mod recording;
mod registering;
mod room;
mod services;
mod transcript;
pub mod typescript;
pub mod unseen;

pub use account::{
    Account, AccountList, AppChangePasswordRequest, AppLoginApproval, AppLoginRequest,
    AppLoginResponse, AppLoginTokenRequest, AppPasswordLoginRequest, ChangePasswordRequest,
    KnownPerson, LOGIN_HEADER, LoginEntry, LoginKind, LoginList, LoginRequest, ManagedAccount,
    PasswordLinkInfo, PasswordLinkRequest, PeopleList, Person, SetPasswordRequest,
    UpdateAccountRequest, UpdateOwnAccountRequest, WebAddress,
};
pub use entry::{
    EntryAnswer, EntryDecision, EntryRequest, EntryRequestCreated, EntryRequestForm,
    EntryRequestList, EntryRequestProof,
};
pub use error::{ApiError, ErrorCode};
pub use ids::{
    AccountId, AppLoginCode, AppLoginVerifier, DeviceMark, EntryRequestId, InviteToken, InvitedId,
    LineId, LivekitToken, LoginId, LoginToken, MailCode, ParticipantId, Password,
    PasswordLinkToken, ProofToken, RecordingId, RegistrationLinkId, RegistrationLinkToken,
    RequestToken, RoomId, ServiceKey, SessionToken, UnixMillis,
};
pub use manifest::{AudioTrack, CompositeVideo, Gap, RecordingManifest};
pub use recording::{
    FailureReason, RecordedVideo, RecordingClock, RecordingFile, RecordingFileKind, RecordingList,
    RecordingMode, RecordingState, RecordingSummary, StartRecordingRequest,
};
pub use registering::{
    AppFinishPasswordResetRequest, AppFinishRegistrationRequest, CodeRequest,
    FinishNewEmailRequest, FinishPasswordResetRequest, FinishRegistrationRequest, LoginOptions,
    MAX_DOMAINS, MAX_REGISTRATION_LINKS, NewEmailRequest, NewRegistrationLink,
    PasswordResetRequest, ProofRequest, ProofStarted, RegisteringChange, RegisteringOffer,
    RegisteringSettings, RegistrationLinkCreated, RegistrationLinkEntry, RegistrationLinkList,
    RegistrationLinkRequest, RegistrationRequest, WhoMayRegister,
};
pub use room::{
    CreateRoomRequest, GuestEntry, GuestEntrySetting, InviteInfo, InvitedAddress, InvitedPerson,
    InvitedSetting, JoinRequest, JoinResponse, LinkReplaced, MAX_CO_HOSTS, MAX_INVITED, Meeting,
    MeetingControl, MeetingList, ParticipantAttributes, RecordingAccess, RecordingAccessSetting,
    RejoinRequest, RemovalRequest, Role, RoomMetadata,
};
pub use services::{
    Ending, FixedSpeech, FixedSummary, HOURS_PER_DAY, KEY_LENGTH, KeyTest, KeyTestResult,
    MAX_HOURS_PER_DAY, MAX_MODEL_LENGTH, MAX_TOKENS_PER_DAY, MIN_TOKENS_PER_DAY, NewSpeech,
    NewSummary, SavedSpeech, SavedSummary, ServiceSettings, SpeechChange, SpeechService,
    SpeechSetting, SummaryChange, SummaryService, SummarySetting, TOKENS_PER_DAY, is_key, is_model,
    is_resource,
};
pub use transcript::{
    Corrected, Correction, CorrectionRequest, Decision, Hole, MAX_CORRECTIONS, MAX_LINE_LENGTH,
    MAX_TERM_LENGTH, MAX_TERM_WORDS, MAX_TERMS, MakeTranscriptRequest, Making, MakingState,
    Mention, NextAction, RecordingTexts, Speaker, Summary, SummaryState, TermsProblem, TextFailure,
    TextOrder, TextService, TextServices, Topic, Transcript, TranscriptLine, TranscriptState,
    clean_terms,
};
