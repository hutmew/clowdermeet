import type {
  CreateRoomRequest,
  CreateRoomResponse,
  ErrorCode,
  Invite,
  InviteInfo,
  JoinRequest,
  JoinResponse,
  RecordingAccess,
  RecordingAccessSetting,
  RecordingList,
  RecordingMode,
  RecordingState,
  StartRecordingRequest,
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

async function parse<T>(response: Response): Promise<T> {
  try {
    return (await response.json()) as T;
  } catch {
    throw new ApiRequestError({ kind: "unreachable" });
  }
}

const enc = encodeURIComponent;

// The server holds its answer to a stop while the files are written, for up to two minutes, and
// answers `stopping` if the video takes longer. This has to outlast that.
const recordingTimeoutMs = 150_000;

export const createRoom = (body: CreateRoomRequest) =>
  json<CreateRoomResponse>("/api/rooms", { method: "POST", body });

export const getInvite = (invite: string) => json<InviteInfo>(`/api/invites/${enc(invite)}`);

let serverAheadMs = 0;

/** The server's time. Recording start times are on its clock, which this computer's may not match. */
export const serverNow = () => Date.now() + serverAheadMs;

export const joinRoom = (invite: string, body: JoinRequest) =>
  admitted(send(`/api/invites/${enc(invite)}/join`, { method: "POST", body }));

/** Comes back as the participant that the session belongs to. */
export const rejoinRoom = (roomId: string, session: string) =>
  admitted(send(`/api/rooms/${enc(roomId)}/rejoin`, { method: "POST", session }));

async function admitted(answer: Promise<Response>) {
  const response = await answer;
  serverAheadMs = clockOffset(response.headers.get("date"), Date.now());
  return parse<JoinResponse>(response);
}

export const startRecording = (roomId: string, session: string, mode: RecordingMode) =>
  json<RecordingState>(`/api/rooms/${enc(roomId)}/recording`, {
    method: "PUT",
    body: { mode } satisfies StartRecordingRequest,
    session,
    timeoutMs: recordingTimeoutMs,
  });

export const stopRecording = (roomId: string, session: string) =>
  json<RecordingState>(`/api/rooms/${enc(roomId)}/recording`, {
    method: "DELETE",
    session,
    timeoutMs: recordingTimeoutMs,
  });

export const listRecordings = (roomId: string, session: string) =>
  json<RecordingList>(`/api/rooms/${enc(roomId)}/recordings`, { session });

export const setRecordingAccess = (roomId: string, session: string, access: RecordingAccess) =>
  json<RecordingAccessSetting>(`/api/rooms/${enc(roomId)}/recording-access`, {
    method: "PUT",
    body: { recording_access: access } satisfies RecordingAccessSetting,
    session,
  });

/** One more link for guests. The server keeps no tokens, so it cannot repeat an old one. */
export const createGuestInvite = (roomId: string, session: string) =>
  json<Invite>(`/api/rooms/${enc(roomId)}/guest-invites`, { method: "POST", session });

/** For players and download links as it is. They identify themselves with the cookie that joining set. */
export const recordingFileUrl = (recordingId: string, name: string) =>
  `/api/recordings/${enc(recordingId)}/files/${enc(name)}`;
