import type {
  Account,
  AccountId,
  AccountList,
  AppLoginApproval,
  AppLoginRequest,
  ChangePasswordRequest,
  CreateAccountRequest,
  CreateAccountResponse,
  CreateRoomRequest,
  EntryAnswer,
  EntryDecision,
  EntryRequestCreated,
  EntryRequestForm,
  EntryRequestList,
  EntryRequestProof,
  ErrorCode,
  GuestEntry,
  GuestEntrySetting,
  InviteInfo,
  InvitedSetting,
  JoinRequest,
  JoinResponse,
  LoginId,
  LoginList,
  LoginRequest,
  ManagedAccount,
  Meeting,
  MeetingList,
  PasswordLink,
  PasswordLinkInfo,
  PasswordLinkRequest,
  PeopleList,
  RecordingAccess,
  RecordingAccessSetting,
  RecordingList,
  RecordingMode,
  RecordingState,
  RemovalRequest,
  SetPasswordRequest,
  StartRecordingRequest,
  UpdateAccountRequest,
  UpdateOwnAccountRequest,
} from "./generated/protocol";
import { clockOffset } from "./logic/recording";

export type ApiFailure = { kind: "unreachable" } | { kind: "api"; code: ErrorCode };

export class ApiRequestError extends Error {
  constructor(readonly failure: ApiFailure) {
    super(failure.kind === "api" ? failure.code : failure.kind);
  }
}

export function toApiFailure(error: unknown): ApiFailure {
  return error instanceof ApiRequestError ? error.failure : { kind: "api", code: "internal" };
}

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
  const body: unknown = await response.json().catch(() => null);
  if (body && typeof body === "object" && "code" in body && typeof body.code === "string") {
    return { kind: "api", code: body.code as ErrorCode };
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

/** Lets the desktop app in that has sent this. */
export const approveAppLogin = (body: AppLoginRequest) => json<AppLoginApproval>("/api/app-logins", post(body));

// The own account

export const updateOwnAccount = (body: UpdateOwnAccountRequest) => json<Account>("/api/account", put(body));

/** All other logins of the account end. */
export const changePassword = (body: ChangePasswordRequest) => json<Account>("/api/account/password", put(body));

export const listLogins = () => json<LoginList>("/api/account/logins");

export const endLogin = (id: LoginId) => done(`/api/account/logins/${enc(id)}`, { method: "DELETE" });

/** All but the one that asks. */
export const endOtherLogins = () => done("/api/account/logins", { method: "DELETE" });

// Only for administrators

export const listAccounts = () => json<AccountList>("/api/accounts");

export const createAccount = (body: CreateAccountRequest) => json<CreateAccountResponse>("/api/accounts", post(body));

export const updateAccount = (id: AccountId, body: UpdateAccountRequest) =>
  json<ManagedAccount>(`/api/accounts/${enc(id)}`, put(body));

export const createPasswordLink = (id: AccountId) =>
  json<PasswordLink>(`/api/accounts/${enc(id)}/password-link`, post());

// Meetings. These need a login that has a place in the meeting, whatever room session somebody has.

/** Everybody who can be invited. */
export const listPeople = () => json<PeopleList>("/api/people");

/** `count` is 500 at most. */
export const listMeetings = (count: number) => json<MeetingList>(`/api/rooms?count=${count}`);

export const createRoom = (body: CreateRoomRequest) => json<Meeting>("/api/rooms", post(body));

const room = (roomId: string, what = "") => `/api/rooms/${enc(roomId)}${what}`;

export const getMeeting = (roomId: string) => json<Meeting>(room(roomId));

/** Puts somebody on the list, or changes their mark. */
export const setInvited = (roomId: string, person: AccountId, coHost: boolean) =>
  json<Meeting>(room(roomId, `/invited/${enc(person)}`), put({ co_host: coHost } satisfies InvitedSetting));

export const removeInvited = (roomId: string, person: AccountId) =>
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

export const joinRoom = (invite: string, body: JoinRequest) => admitted(send(invited(invite, "/join"), post(body)));

/** Comes back as the participant that the session belongs to, in the role that the login gives now. */
export const rejoinRoom = (roomId: string, session: string) =>
  admitted(send(room(roomId, "/rejoin"), { method: "POST", session }));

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
