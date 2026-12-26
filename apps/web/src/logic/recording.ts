import type { GuestEntry, RecordingAccess, RecordingState, Role, RoomMetadata } from "../generated/protocol";
import { failureMessage } from "./messages";

/** `null` means the state could not be read, which must not look like "not recording". */
export function parseRecordingMetadata(metadata: string): RecordingState | null {
  if (metadata === "") return { status: "idle" };
  let value: unknown;
  try {
    value = JSON.parse(metadata);
  } catch {
    return null;
  }
  const state = (value as RoomMetadata | null)?.recording;
  switch (state?.status) {
    case "idle":
    case "starting":
    case "stopping":
      return state;
    case "recording":
      return (state.mode === "audio" || state.mode === "video") && typeof state.started_at === "number"
        ? state
        : null;
    case "failed":
      return Object.hasOwn(failureMessage, state.reason) ? state : null;
    default:
      return null;
  }
}

/** Whether a recording is going on, or about to begin or to end. The server means the same by `recording_active`. */
export const isActive = ({ status }: RecordingState) => status !== "idle" && status !== "failed";

/** The room's metadata says it from the moment the host changes it; `atJoin` covers the time before. */
export function recordingAccess(metadata: string, atJoin: RecordingAccess): RecordingAccess {
  try {
    const access = (JSON.parse(metadata) as RoomMetadata | null)?.recording_access;
    return access === "hosts" || access === "everyone" ? access : atJoin;
  } catch {
    return atJoin;
  }
}

/** The same for guest entry. Room metadata that does not say it is not understood as an open door. */
export function guestEntry(metadata: string, atJoin: GuestEntry): GuestEntry {
  if (metadata === "") return atJoin;
  try {
    const entry = (JSON.parse(metadata) as RoomMetadata | null)?.guest_entry;
    return entry === "open" || entry === "closed" ? entry : "ask";
  } catch {
    return "ask";
  }
}

/**
 * Who has the buttons for recording, for requests to come in and for the settings of the meeting. Like everything about
 * roles here it only decides what is shown. The server is what refuses the others.
 */
export const isHostOrCoHost = (role: Role | null) => role === "host" || role === "co_host";

export const canSeeRecordings = (role: Role, access: RecordingAccess) => isHostOrCoHost(role) || access === "everyone";

/** How far a recording is. "preparing" already records the sound, and the video not yet. */
export type RecordingPhase = "idle" | "starting" | "audio" | "preparing" | "video" | "stopping" | "failed" | "unknown";

export function recordingPhase(state: RecordingState | null): RecordingPhase {
  if (state === null) return "unknown";
  if (state.status !== "recording") return state.status;
  if (state.mode === "audio") return "audio";
  return state.video_started_at === null ? "preparing" : "video";
}

export type RecordingChoice = "audio" | "video" | "add_video" | "stop";

/** What hosts and co-hosts can do about it. */
export const recordingChoices: Record<RecordingPhase, RecordingChoice[]> = {
  idle: ["audio", "video"],
  failed: ["audio", "video"],
  starting: ["stop"],
  audio: ["add_video", "stop"],
  preparing: ["stop"],
  video: ["stop"],
  stopping: [],
  unknown: [],
};

/** What went wrong with it, for everybody in the room. */
export function recordingProblem(state: RecordingState | null, mayList: boolean): string | null {
  if (state === null) return "録画の状態を確認できません。";
  if (state.status === "recording" && state.video_lost) return "失われた映像があります。音声の録音は続いています。";
  if (state.status !== "failed") return null;
  const { text, inList } = failureMessage[state.reason];
  return mayList ? text + inList : text;
}

/** How far the server's clock is ahead of this one, judged by a response's Date header. */
export function clockOffset(date: string | null, receivedAt: number): number {
  const sentAt = Date.parse(date ?? "");
  // The header is cut to whole seconds, so the middle of that second is the best guess.
  return Number.isNaN(sentAt) ? 0 : sentAt + 500 - receivedAt;
}

export function formatDuration(milliseconds: number): string {
  const total = Math.max(0, Math.floor(milliseconds / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total / 60) % 60;
  const seconds = String(total % 60).padStart(2, "0");
  return hours > 0
    ? `${hours}:${String(minutes).padStart(2, "0")}:${seconds}`
    : `${minutes}:${seconds}`;
}

/** In words, for a length that stands still. */
export function describeDuration(milliseconds: number): string {
  const total = Math.max(0, Math.floor(milliseconds / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total / 60);
  const rest = `${total % 60}秒`;
  if (hours > 0) return `${hours}時間${minutes % 60}分${rest}`;
  return minutes > 0 ? `${minutes}分${rest}` : rest;
}
