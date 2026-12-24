import type { RecordingAccess, RecordingState, Role, RoomMetadata } from "../generated/protocol";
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

/** The room's metadata says it from the moment the host changes it; `atJoin` covers the time before. */
export function recordingAccess(metadata: string, atJoin: RecordingAccess): RecordingAccess {
  try {
    const access = (JSON.parse(metadata) as RoomMetadata | null)?.recording_access;
    return access === "hosts" || access === "everyone" ? access : atJoin;
  } catch {
    return atJoin;
  }
}

/** Only decides what is shown. The server is what refuses the others. */
export const canSeeRecordings = (role: Role, access: RecordingAccess) => role !== "guest" || access === "everyone";

export type RecordingControls =
  | { kind: "none" }
  | { kind: "start" }
  | { kind: "stop"; startedAt: number | null; canAddVideo: boolean }
  | { kind: "stopping" };

export function recordingControls(state: RecordingState | null, role: Role): RecordingControls {
  if (role === "guest" || state === null) return { kind: "none" };
  switch (state.status) {
    case "idle":
    case "failed":
      return { kind: "start" };
    case "starting":
      return { kind: "stop", startedAt: null, canAddVideo: false };
    case "recording":
      return { kind: "stop", startedAt: state.started_at, canAddVideo: state.mode === "audio" };
    case "stopping":
      return { kind: "stopping" };
  }
}

/** What everyone in the room is told. `startedAt` is set while a clock should run. */
export type RecordingNotice = { tone: "on" | "problem"; text: string; startedAt: number | null };

export function recordingNotice(state: RecordingState | null, mayList: boolean): RecordingNotice | null {
  if (state === null) {
    return { tone: "problem", text: "録画の状態を確認できません", startedAt: null };
  }
  switch (state.status) {
    case "idle":
      return null;
    case "starting":
      return { tone: "on", text: "録画を開始しています", startedAt: null };
    case "recording": {
      let text = "このミーティングは録音中です（音声のみ）";
      if (state.mode === "video") {
        text =
          state.video_started_at === null
            ? "このミーティングは録音中です（映像の録画を準備しています）"
            : "このミーティングは録画中です（映像と音声）";
      }
      if (state.video_lost) text += "。失われた映像があります。音声の録音は続いています";
      return { tone: "on", text, startedAt: state.started_at };
    }
    case "stopping":
      return { tone: "on", text: "録画を停止しています", startedAt: null };
    case "failed": {
      const { text, inList } = failureMessage[state.reason];
      return { tone: "problem", text: mayList ? text + inList : text, startedAt: null };
    }
  }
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
