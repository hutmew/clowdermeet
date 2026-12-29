import type {
  Account,
  AccountId,
  AccountList,
  ApiError,
  AppLoginApproval,
  AppLoginRequest,
  ChangePasswordRequest,
  CodeRequest,
  Corrected,
  Correction,
  CorrectionRequest,
  CreateRoomRequest,
  EntryAnswer,
  EntryDecision,
  EntryRequestCreated,
  EntryRequestForm,
  EntryRequestList,
  EntryRequestProof,
  ErrorCode,
  FinishNewEmailRequest,
  FinishPasswordResetRequest,
  FinishRegistrationRequest,
  GuestEntry,
  GuestEntrySetting,
  InviteInfo,
  InvitedAddress,
  InvitedId,
  InvitedSetting,
  JoinRequest,
  JoinResponse,
  KeyTest,
  LoginId,
  LoginList,
  LoginOptions,
  LoginRequest,
  MakeTranscriptRequest,
  ManagedAccount,
  Meeting,
  MeetingList,
  NewEmailRequest,
  NewRegistrationLink,
  PasswordLinkInfo,
  PasswordLinkRequest,
  PasswordResetRequest,
  PeopleList,
  ProofRequest,
  ProofStarted,
  ProofToken,
  RecordingAccess,
  RecordingAccessSetting,
  RecordingId,
  RecordingList,
  RecordingMode,
  RecordingState,
  RecordingTexts,
  RegisteringChange,
  RegisteringSettings,
  RegistrationLinkCreated,
  RegistrationLinkId,
  RegistrationLinkList,
  RegistrationLinkRequest,
  RegistrationRequest,
  RejoinRequest,
  RemovalRequest,
  ServiceSettings,
  SetPasswordRequest,
  SpeechChange,
  StartRecordingRequest,
  SummaryChange,
  TextOrder,
  TextServices,
  Transcript,
  UpdateAccountRequest,
  UpdateOwnAccountRequest,
} from "./generated/protocol";
import { clockOffset } from "./logic/recording";

export type ApiFailure =
  | { kind: "unreachable" }
  | {
      kind: "api";
      code: ErrorCode;
      /** With `too_often`: when it goes on. */
      waitSeconds?: number;
      /** With `address_unknown`: which one. */
      email?: string;
    };

export class ApiRequestError extends Error {
  constructor(readonly failure: ApiFailure) {
    super(failure.kind === "api" ? failure.code : failure.kind);
  }
}

export function toApiFailure(error: unknown): ApiFailure {
  return error instanceof ApiRequestError ? error.failure : { kind: "api", code: "internal" };
}

/** What the server has refused with, if it has answered at all. */
export const codeOf = (failure: ApiFailure): ErrorCode | null => (failure.kind === "api" ? failure.code : null);

type Options = { method?: string; body?: unknown; session?: string; timeoutMs?: number };

async function send(path: string, options: Options = {}): Promise<Response> {
  const { method = "GET", body, session, timeoutMs = 20_000 } = options;
  const headers: Record<string, string> = {};
  if (body !== undefined) headers["content-type"] = "application/json";
  if (session) headers.authorization = `Bearer ${session}`;

  let response: Response;
  try {
    response = await fetch(path, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
  } catch {
    throw new ApiRequestError({ kind: "unreachable" });
  }
  if (response.ok) return response;
  throw new ApiRequestError(await readFailure(response));
}

async function readFailure(response: Response): Promise<ApiFailure> {
  const body = (await response.json().catch(() => null)) as Partial<ApiError> | null;
  if (typeof body?.code === "string") {
    return { kind: "api", code: body.code, waitSeconds: body.wait_seconds, email: body.email };
  }
  // A 5xx without an ApiError body did not come from our server: the dev proxy answers so when
  // nothing is listening behind it.
  return response.status >= 500 ? { kind: "unreachable" } : { kind: "api", code: "internal" };
}

async function json<T>(path: string, options?: Options): Promise<T> {
  return parse<T>(await send(path, options));
}

/** For an answer without a body. */
async function done(path: string, options: Options): Promise<void> {
  await send(path, options);
}

async function parse<T>(response: Response): Promise<T> {
  try {
    return (await response.json()) as T;
  } catch {
    throw new ApiRequestError({ kind: "unreachable" });
  }
}

const enc = encodeURIComponent;
const post = (body?: unknown): Options => ({ method: "POST", body });
const put = (body: unknown): Options => ({ method: "PUT", body });

// Who is logged in. The login is in a cookie that scripts cannot read, and the browser sends it along with every
// request by itself. `account.ts` has what a page needs of these.

export const getAccount = () => json<Account>("/api/account");

export const logIn = (body: LoginRequest) => json<Account>("/api/login", post(body));

/** Also works without a login. */
export const logOut = () => done("/api/logout", post());

export const readPasswordLink = (body: PasswordLinkRequest) => json<PasswordLinkInfo>("/api/password-links/read", post(body));

/** Logs this browser in as well. */
export const setPassword = (body: SetPasswordRequest) => json<Account>("/api/password-links/use", post(body));

/** How people get an account here, and whether this server sends mail. Works without a login, as all that follows. */
export const getLoginOptions = () => json<LoginOptions>("/api/login");

// Registering, and a new password for whoever has forgotten theirs: first a mail to the address, then the code from it,
// and then the end of it, which logs this browser in. `account.ts` has what a page needs of the last two.

/** Whether somebody can register with this link. */
export const readRegistrationLink = (body: RegistrationLinkRequest) => done("/api/registration-links/read", post(body));

export const startRegistering = (body: RegistrationRequest) => json<ProofStarted>("/api/registrations", post(body));

/** The answer is the same whether somebody has this address or not. */
export const startPasswordReset = (email: string) =>
  json<ProofStarted>("/api/password-resets", post({ email, mark: null } satisfies PasswordResetRequest));

/** Not for another address of an account, which `finishNewEmail` takes the code for. */
export const sendCode = (body: CodeRequest) => done("/api/proofs/code", post(body));

/** A new code. The one before no longer counts. */
export const sendCodeAgain = (proof: ProofToken) =>
  done("/api/proofs/mail", post({ proof, mark: null } satisfies ProofRequest));

export const finishRegistration = (body: FinishRegistrationRequest) =>
  json<Account>("/api/registrations/finish", post(body));

export const finishPasswordReset = (body: FinishPasswordResetRequest) =>
  json<Account>("/api/password-resets/finish", post(body));

/** Lets the desktop app in that has sent this. */
export const approveAppLogin = (body: AppLoginRequest) => json<AppLoginApproval>("/api/app-logins", post(body));

// The own account

/** Which of the two services for texts. */
export type ServiceKind = "speech" | "summary";

const keyTimeoutMs = 30_000;

export const updateOwnAccount = (body: UpdateOwnAccountRequest) => json<Account>("/api/account", put(body));

/** All other logins of the account end. */
export const changePassword = (body: ChangePasswordRequest) => json<Account>("/api/account/password", put(body));

/** Another address, or a code for the one that the account has. Only that one goes without the present password. */
export const startNewEmail = (email: string, current_password: string | null) =>
  json<ProofStarted>("/api/account/email", post({ email, current_password, mark: null } satisfies NewEmailRequest));

/** Without a code only if none was needed. */
export const finishNewEmail = (body: FinishNewEmailRequest) => json<Account>("/api/account/email", put(body));

export const listLogins = () => json<LoginList>("/api/account/logins");

export const endLogin = (id: LoginId) => done(`/api/account/logins/${enc(id)}`, { method: "DELETE" });

/** All but the one that asks. */
export const endOtherLogins = () => done("/api/account/logins", { method: "DELETE" });

/** The services for the texts of the own meetings. Every change answers with all of it. */
export const getOwnServices = () => json<ServiceSettings>("/api/account/text-services");

export const setOwnSpeech = (body: SpeechChange) => json<ServiceSettings>("/api/account/text-services/speech", put(body));

export const setOwnSummary = (body: SummaryChange) =>
  json<ServiceSettings>("/api/account/text-services/summary", put(body));

// The key that is saved. The server asks the service, and waits up to 20 seconds for it.

export const tryOwnSpeech = () =>
  json<KeyTest>("/api/account/text-services/speech/test", { method: "POST", timeoutMs: keyTimeoutMs });

export const tryOwnSummary = () =>
  json<KeyTest>("/api/account/text-services/summary/test", { method: "POST", timeoutMs: keyTimeoutMs });

// Only for administrators

export const listAccounts = () => json<AccountList>("/api/accounts");

const unchanged: UpdateAccountRequest = { disabled: null, is_admin: null, current_password: null, mark: null };

/** Changes only what is named. Making somebody an administrator takes the present password of whoever does it. */
export const updateAccount = (id: AccountId, change: Partial<Omit<UpdateAccountRequest, "mark">>) =>
  json<ManagedAccount>(`/api/accounts/${enc(id)}`, put({ ...unchanged, ...change }));

/** Who may register. */
export const getRegistering = () => json<RegisteringSettings>("/api/registering");

export const setRegistering = (body: RegisteringChange) => json<RegisteringSettings>("/api/registering", put(body));

/** The services for the texts of all meetings here. */
export const getServices = () => json<ServiceSettings>("/api/text-services");

export const setSpeech = (body: SpeechChange) => json<ServiceSettings>("/api/text-services/speech", put(body));

export const setSummary = (body: SummaryChange) => json<ServiceSettings>("/api/text-services/summary", put(body));

export const trySpeech = () => json<KeyTest>("/api/text-services/speech/test", { method: "POST", timeoutMs: keyTimeoutMs });

export const trySummary = () => json<KeyTest>("/api/text-services/summary/test", { method: "POST", timeoutMs: keyTimeoutMs });

/** Those that work, the newest first. */
export const listRegistrationLinks = () => json<RegistrationLinkList>("/api/registration-links");

/** The answer has the whole link, which nobody can ask for again. */
export const createRegistrationLink = (body: NewRegistrationLink) =>
  json<RegistrationLinkCreated>("/api/registration-links", post(body));

export const endRegistrationLink = (id: RegistrationLinkId) =>
  done(`/api/registration-links/${enc(id)}`, { method: "DELETE" });

// Meetings. These need a login that has a place in the meeting, whatever room session somebody has.

/** Whom the own account has invited before, the last one first. */
export const listPeople = () => json<PeopleList>("/api/people");

/** `count` is 500 at most. */
export const listMeetings = (count: number) => json<MeetingList>(`/api/rooms?count=${count}`);

export const createRoom = (body: CreateRoomRequest) => json<Meeting>("/api/rooms", post(body));

const room = (roomId: string, what = "") => `/api/rooms/${enc(roomId)}${what}`;

export const getMeeting = (roomId: string) => json<Meeting>(room(roomId));

/** Puts an address on the list. If it is there already, it gets this mark. */
export const invite = (roomId: string, body: InvitedAddress) => json<Meeting>(room(roomId, "/invited"), post(body));

/** Changes the mark of somebody who is on the list. */
export const setInvited = (roomId: string, person: InvitedId, coHost: boolean) =>
  json<Meeting>(room(roomId, `/invited/${enc(person)}`), put({ co_host: coHost } satisfies InvitedSetting));

export const removeInvited = (roomId: string, person: InvitedId) =>
  json<Meeting>(room(roomId, `/invited/${enc(person)}`), { method: "DELETE" });

export const setGuestEntry = (roomId: string, entry: GuestEntry) =>
  json<Meeting>(room(roomId, "/guest-entry"), put({ guest_entry: entry } satisfies GuestEntrySetting));

export const setRecordingAccess = (roomId: string, access: RecordingAccess) =>
  json<RecordingAccessSetting>(
    room(roomId, "/recording-access"),
    put({ recording_access: access } satisfies RecordingAccessSetting),
  );

/** A new link. The old one ends at once. */
export const replaceInvite = (roomId: string) => json<Meeting>(room(roomId, "/invite"), post());

export const listEntryRequests = (roomId: string) => json<EntryRequestList>(room(roomId, "/requests"));

export const answerEntryRequests = (roomId: string, body: EntryDecision) =>
  json<EntryRequestList>(room(roomId, "/requests/answer"), post(body));

/** Takes somebody out of the call. */
export const removePerson = (roomId: string, body: RemovalRequest) => json<Meeting>(room(roomId, "/removals"), post(body));

// Coming in, with a login or without

const invited = (invite: string, what = "") => `/api/invites/${enc(invite)}${what}`;

export const getInvite = (invite: string) => json<InviteInfo>(invited(invite));

export const askToComeIn = (invite: string, body: EntryRequestForm) =>
  json<EntryRequestCreated>(invited(invite, "/requests"), post(body));

/** Also the sign that somebody still waits. */
export const checkEntryRequest = (invite: string, body: EntryRequestProof) =>
  json<EntryAnswer>(invited(invite, "/requests/check"), post(body));

export const withdrawEntryRequest = (invite: string, body: EntryRequestProof) =>
  done(invited(invite, "/requests/withdraw"), post(body));

let serverAheadMs = 0;

/** The server's time. Recording start times are on its clock, which this computer's may not match. */
export const serverNow = () => Date.now() + serverAheadMs;

// Whoever joins or comes back with this client is told where the audio and the words may go, see `toldSentence`. The
// server hears it from the client, and not from the person.

export const joinRoom = (invite: string, body: Omit<JoinRequest, "names_services">) =>
  admitted(send(invited(invite, "/join"), post({ ...body, names_services: true } satisfies JoinRequest)));

/** Comes back as the participant that the session belongs to, in the role that the login gives now. */
export const rejoinRoom = (roomId: string, session: string) =>
  admitted(
    send(room(roomId, "/rejoin"), { method: "POST", body: { names_services: true } satisfies RejoinRequest, session }),
  );

async function admitted(answer: Promise<Response>) {
  const response = await answer;
  serverAheadMs = clockOffset(response.headers.get("date"), Date.now());
  return parse<JoinResponse>(response);
}

// Recordings

// The server holds its answer to a stop while the files are written, for up to two minutes, and
// answers `stopping` if the video takes longer. This has to outlast that.
const recordingTimeoutMs = 150_000;

export const startRecording = (roomId: string, session: string, mode: RecordingMode) =>
  json<RecordingState>(room(roomId, "/recording"), {
    method: "PUT",
    body: { mode } satisfies StartRecordingRequest,
    session,
    timeoutMs: recordingTimeoutMs,
  });

export const stopRecording = (roomId: string, session: string) =>
  json<RecordingState>(room(roomId, "/recording"), {
    method: "DELETE",
    session,
    timeoutMs: recordingTimeoutMs,
  });

/** Without a session it takes a login that has a place in the meeting. */
export const listRecordings = (roomId: string, session?: string) =>
  json<RecordingList>(room(roomId, "/recordings"), { session });

/** For players and download links as it is. They identify themselves with the cookies that this browser has. */
export const recordingFileUrl = (recordingId: string, name: string) =>
  `/api/recordings/${enc(recordingId)}/files/${enc(name)}`;

// What was said in a recording, and the summary of it. As with the list, it takes a login if there is no session.
// `shown` is what stood on the page at the button: the server refuses if its services are others today.

/** Also if there is none yet. */
export const getTranscript = (roomId: string, recording: RecordingId, session?: string) =>
  json<Transcript>(room(roomId, `/recordings/${enc(recording)}/transcript`), { session });

export const makeTranscript = (roomId: string, recording: RecordingId, body: MakeTranscriptRequest, session?: string) =>
  json<RecordingTexts>(room(roomId, `/recordings/${enc(recording)}/transcript`), { method: "POST", body, session });

/** Goes on with what has failed, or with the parts that are missing. */
export const retryTranscript = (roomId: string, recording: RecordingId, shown: TextServices, session?: string) =>
  json<RecordingTexts>(room(roomId, `/recordings/${enc(recording)}/transcript/retry`), {
    method: "POST",
    body: { shown } satisfies TextOrder,
    session,
  });

/** Ends what is being made, or throws away what has failed. One that was there before stays. */
export const stopTranscript = (roomId: string, recording: RecordingId, session?: string) =>
  done(room(roomId, `/recordings/${enc(recording)}/transcript/making`), { method: "DELETE", session });

/** With its summary, and with whatever is being made. */
export const deleteTranscript = (roomId: string, recording: RecordingId, session?: string) =>
  done(room(roomId, `/recordings/${enc(recording)}/transcript`), { method: "DELETE", session });

/** 200 at a time at most, see `replacements`. */
export const correctLines = (roomId: string, recording: RecordingId, lines: Correction[], session?: string) =>
  json<Corrected>(room(roomId, `/recordings/${enc(recording)}/transcript/lines`), {
    method: "PUT",
    body: { lines } satisfies CorrectionRequest,
    session,
  });

/** Also a new one in place of one that is there, and once more after one has failed. */
export const makeSummary = (roomId: string, recording: RecordingId, shown: TextServices, session?: string) =>
  json<RecordingTexts>(room(roomId, `/recordings/${enc(recording)}/summary`), {
    method: "POST",
    body: { shown } satisfies TextOrder,
    session,
  });

/** The one that is being made, or that has failed. An older one stays. */
export const stopSummary = (roomId: string, recording: RecordingId, session?: string) =>
  done(room(roomId, `/recordings/${enc(recording)}/summary/making`), { method: "DELETE", session });

export const deleteSummary = (roomId: string, recording: RecordingId, session?: string) =>
  done(room(roomId, `/recordings/${enc(recording)}/summary`), { method: "DELETE", session });

/** For a link that saves it, as `recordingFileUrl`. `utcOffset` is that of the same name in `logic/transcript.ts`. */
export const transcriptTextUrl = (recording: RecordingId, utcOffset: number) =>
  `/api/recordings/${enc(recording)}/transcript.txt?utc_offset=${utcOffset}`;
