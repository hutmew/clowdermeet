import { useState } from "react";
import { startRecording, stopRecording, toApiFailure } from "../../api";
import type { JoinResponse, RecordingMode, RecordingState } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { recordingChoices, recordingPhase, type RecordingPhase } from "../../logic/recording";
import { useChange } from "../hooks";
import { useSay } from "../parts/Toast";

const running: RecordingPhase[] = ["starting", "audio", "preparing", "video", "stopping"];

/** Starts and stops the recording. What comes of it reaches everybody, this browser included, through the room. */
export function useRecording(
  { room_id, session_token }: JoinResponse,
  state: RecordingState | null,
  tell: (problem: string | null) => void,
) {
  const say = useSay();
  const [starting, setStarting] = useState(false);
  const [stopping, setStopping] = useState(false);
  const phase = recordingPhase(state);
  const startsAnew = recordingChoices[phase].includes("audio");

  // A recording that ends in any other way has failed. The room does not always get to say "stopping" in between.
  useChange(phase, (now, before) => now === "idle" && running.includes(before) && say("録画を停止しました"));

  async function send(setPending: (pending: boolean) => void, action: () => Promise<unknown>) {
    setPending(true);
    tell(null);
    try {
      await action();
    } catch (e) {
      tell(apiMessage(toApiFailure(e)));
    } finally {
      setPending(false);
    }
  }

  return {
    /** True while there is nothing running that could be stopped. */
    startsAnew,
    // A start that is still waiting must not keep anybody from stopping.
    busy: stopping || (startsAnew && starting),
    start(mode: RecordingMode) {
      if (!starting && !stopping) void send(setStarting, () => startRecording(room_id, session_token, mode));
    },
    stop() {
      if (!stopping) void send(setStopping, () => stopRecording(room_id, session_token));
    },
  };
}
