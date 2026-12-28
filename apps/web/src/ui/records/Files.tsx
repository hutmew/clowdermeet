import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { recordingFileUrl, stopTranscript, toApiFailure, transcriptTextUrl } from "../../api";
import type { RecordingId, Role, RoomId, SessionToken, TextServices } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { isHostOrCoHost } from "../../logic/recording";
import { rowButtons, utcOffset } from "../../logic/transcript";
import { Ask } from "../transcript/Ask";
import { FilesView, type Listing } from "./FilesView";
import { usePlayer } from "./Player";
import { lossByStopping, StopQuestion } from "./StopQuestion";
import type { TextActions } from "./TextsRow";

/** Whose recordings these are, and as whom somebody looks at them. */
export type Whose = {
  roomId: RoomId;
  /** Absent for somebody who sees them by their login. */
  session?: SessionToken;
  /** At this moment. */
  role: Role;
};

type Props = Whose & {
  listing: Listing;
  titled?: boolean;
  /** Opens the transcript of a recording in place of the list. */
  onOpen: (recording: RecordingId) => void;
  cameFrom?: TextActions["cameFrom"];
  /** Something was begun or stopped here, and the list does not know it yet. */
  onChanged: () => void;
};

type Dialog = { recording: RecordingId } & (
  | { kind: "make"; services: TextServices }
  | { kind: "stop"; busy: boolean; problem: string | null }
);

/** The list with a player that works, and with what can be done about transcripts there. */
export function Files({ roomId, session, role, listing, titled, onOpen, cameFrom, onChanged }: Props) {
  const player = usePlayer();
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [problem, setProblem] = useState<TextActions["problem"]>(null);
  const controls = isHostOrCoHost(role);
  const list = listing.kind === "list" ? listing : null;
  const find = (wanted?: RecordingId) => list?.recordings.find(({ id }) => id === wanted);
  const recording = find(dialog?.recording);
  const loss = recording ? lossByStopping(recording.texts) : null;

  // A dialog goes with the right to it, and a question with what it is about: it may be done meanwhile, or somebody
  // else has stopped it. Neither comes back by itself.
  const isOver = dialog !== null && (!controls || !recording || (dialog.kind === "stop" && !loss));
  useEffect(() => {
    if (isOver) setDialog(null);
  }, [isOver]);
  // Nor does a word about the last try, once there is nothing more to stop.
  const tried = find(problem?.recording);
  const canStop = tried && rowButtons(tried.texts, { controls, hasService: true }).includes("stop");
  const isDone = problem !== null && !canStop;
  useEffect(() => {
    if (isDone) setProblem(null);
  }, [isDone]);

  async function stop(recording: RecordingId, tell: (problem: string) => void) {
    try {
      await stopTranscript(roomId, recording, session);
      setDialog(null);
    } catch (e) {
      tell(apiMessage(toApiFailure(e)));
    }
    onChanged();
  }

  const texts: TextActions = {
    controls,
    url: ({ id, started_at }) => transcriptTextUrl(id, utcOffset(started_at)),
    onMake: (recording) => {
      if (list?.services) setDialog({ kind: "make", recording, services: list.services });
    },
    onStop: (recording) => {
      setProblem(null);
      const asked = find(recording);
      if (asked && lossByStopping(asked.texts)) {
        setDialog({ kind: "stop", recording, busy: false, problem: null });
      } else {
        void stop(recording, (text) => setProblem({ recording, text }));
      }
    },
    onOpen,
    problem,
    cameFrom,
  };

  return (
    <>
      <FilesView listing={listing} player={player} fileUrl={recordingFileUrl} texts={texts} titled={titled} />
      {/* Outside the side panel of a call, whose rules would reach into them. */}
      {dialog &&
        recording &&
        !isOver &&
        createPortal(
          <>
            {dialog.kind === "make" && (
              <Ask
                roomId={roomId}
                session={session}
                recording={recording}
                services={dialog.services}
                onClose={(begun) => {
                  setDialog(null);
                  if (begun) onChanged();
                }}
              />
            )}
            {dialog.kind === "stop" && loss && (
              <StopQuestion
                loss={loss}
                busy={dialog.busy}
                problem={dialog.problem}
                onConfirm={() => {
                  setDialog({ ...dialog, busy: true, problem: null });
                  void stop(dialog.recording, (problem) =>
                    setDialog((open) => (open?.kind === "stop" ? { ...open, busy: false, problem } : open)),
                  );
                }}
                onCancel={() => setDialog(null)}
              />
            )}
          </>,
          document.body,
        )}
    </>
  );
}
