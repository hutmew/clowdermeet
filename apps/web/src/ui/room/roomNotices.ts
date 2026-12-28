import type { RecordingState } from "../../generated/protocol";
import { cameraMessage, microphoneMessage, requestText } from "../../logic/messages";
import { isActive, recordingProblem } from "../../logic/recording";
import { needsPerson, type CallSnapshot, type MediaFailure, type MicrophoneProblem } from "../../media";
import type { NoticeAction, RoomNotice } from "./room";

type Known = {
  call: Pick<CallSnapshot, "status" | "audioBlocked" | "micProblem">;
  /** Why the camera did not go on, until somebody closes it or tries again. */
  cameraProblem: MediaFailure | null;
  /** Somebody has read that the connection is bad, and closed it. */
  connectionClosed: boolean;
  recording: RecordingState | null;
  mayList: boolean;
  /** Who waits to be let in. Absent for whoever cannot let them in, and after closing it until somebody new asks. */
  requests?: { count: number; onOpen: () => void; onClose: () => void };
  /** What the person has just tried and did not work. */
  problem: string | null;
  /**
   * Where what is recorded may go. Everybody has to know it who is recorded, also whoever comes in later: the same stood
   * on the page before, but in a small window nobody has to pass it there.
   */
  told?: {
    /** By `toldSentence`. Null if it goes nowhere. */
    text: string | null;
    /** What they have closed since the recording began. */
    closed: string | null;
    onClose: () => void;
  };
  onCloseConnection: () => void;
  onStartAudio: () => void;
  onRetryMicrophone: () => void;
  /** To go on without a microphone. */
  onOnlyListen: () => void;
  onRetryCamera: () => void;
  onCloseCamera: () => void;
  onCloseProblem: () => void;
  onOpenRecords: () => void;
};

/** Everything that somebody in the room has to know right now, in the order in which it is shown. */
export function roomNotices(known: Known): RoomNotice[] {
  const { call, cameraProblem, recording, mayList, requests, problem, told } = known;
  const notices: RoomNotice[] = [];
  if (call.status.kind === "reconnecting" && !known.connectionClosed) {
    notices.push({
      id: "connection",
      text: "接続が不安定です。再接続しています。",
      actions: [{ label: "閉じる", onPress: known.onCloseConnection }],
    });
  }
  if (call.audioBlocked) {
    notices.push({
      id: "audio",
      text: "ブラウザが音声の再生を止めています。",
      actions: [{ label: "音声を再生する", onPress: known.onStartAudio }],
    });
  }
  if (call.micProblem) {
    notices.push({
      id: "microphone",
      text: microphoneMessage[call.micProblem],
      // Whoever believes to be heard and is not must not lose sight of it, so nothing closes it either.
      problem: isFault(call.micProblem),
      actions: microphoneActions(call.micProblem, known),
    });
  }
  if (cameraProblem) {
    notices.push({
      id: "camera",
      text: cameraMessage(cameraProblem),
      problem: isFault(cameraProblem),
      actions: [{ label: "閉じる", onPress: known.onCloseCamera }, again(known.onRetryCamera)],
    });
  }
  const broken = recordingProblem(recording, mayList);
  if (broken) {
    const hasFiles = recording?.status === "failed" && recording.reason !== "could_not_start";
    notices.push({
      id: "recording-problem",
      text: broken,
      problem: true,
      actions: mayList && hasFiles ? [{ label: "録画一覧", onPress: known.onOpenRecords }] : [],
    });
  }
  if (requests && requests.count > 0) {
    notices.push({
      id: "requests",
      text: requestText.line(requests.count),
      calm: true,
      addition: "requests",
      actions: [
        { label: "確認する", onPress: requests.onOpen },
        { label: "閉じる", onPress: requests.onClose },
      ],
    });
  }
  if (problem) {
    notices.push({
      id: "problem",
      text: problem,
      problem: true,
      actions: [{ label: "閉じる", onPress: known.onCloseProblem }],
    });
  }
  // With another service it is another sentence.
  if (told?.text && told.text !== told.closed && recording && isActive(recording)) {
    notices.push({
      id: "told",
      text: told.text,
      calm: true,
      addition: "told",
      actions: [{ label: "閉じる", onPress: told.onClose }],
    });
  }
  return notices;
}

/** Not only a permission or a plug that is missing. */
const isFault = (problem: MicrophoneProblem) => problem === "in_use" || problem === "other";

const again = (onPress: () => void): NoticeAction => ({ label: "もう一度試す", onPress, addition: "try-again" });

function microphoneActions(problem: MicrophoneProblem, known: Known): NoticeAction[] {
  // The app tries again by itself, or the browser is asking.
  if (!needsPerson(problem)) return [];
  const retry = again(known.onRetryMicrophone);
  return problem === "denied" ? [{ label: "閉じる", onPress: known.onOnlyListen }, retry] : [retry];
}
