import { useEffect, useRef, useState } from "react";
import { listRecordings, toApiFailure } from "../../api";
import type {
  RecordingAccess,
  RecordingFileKind,
  RecordingId,
  RecordingState,
  RecordingSummary,
} from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { canSeeRecordings, isHostOrCoHost } from "../../logic/recording";
import { usePolling } from "../hooks";
import { Transcript } from "../transcript/Transcript";
import { Files, type Whose } from "./Files";
import type { Listing } from "./FilesView";

type Asked = Whose & {
  access: RecordingAccess;
  /** Absent once the person has left the room and no longer hears about it. */
  recordingStatus?: RecordingState["status"];
  /** For a page that can do something about it. Elsewhere the list says why it is no longer there. */
  onUnauthorized?: () => void;
};

type Props = Asked & {
  /** The one whose transcript is open in place of the list. */
  open: RecordingId | null;
  /** Null for the list. */
  onOpen: (recording: RecordingId | null) => void;
};

/** What the side panel has below its heading. Nothing at all for somebody who may not see it. */
export function Recordings({ open, onOpen, ...asked }: Props) {
  const { roomId, session, role } = asked;
  const recorded = useRecordings(asked);
  const [cameFrom, setCameFrom] = useState<RecordingId | null>(null);
  const recording = recorded && findRecording(recorded.listing, open);
  // The list stands there then, and whoever shows it has to know.
  const isGone = open !== null && recorded?.listing.kind === "list" && !recording;
  const latest = useRef(onOpen);
  latest.current = onOpen;
  useEffect(() => {
    if (isGone) latest.current(null);
  }, [isGone]);

  if (!recorded) return null;
  const { listing, services, refresh } = recorded;
  if (recording) {
    return (
      <Transcript
        roomId={roomId}
        session={session}
        role={role}
        recording={recording}
        services={services}
        place={{ kind: "panel" }}
        onBack={() => {
          setCameFrom(recording.id);
          onOpen(null);
        }}
        onChanged={refresh}
      />
    );
  }
  return (
    <Files
      roomId={roomId}
      session={session}
      role={role}
      listing={listing}
      onOpen={(recording) => {
        setCameFrom(null);
        onOpen(recording);
      }}
      cameFrom={cameFrom}
      onChanged={refresh}
    />
  );
}

export const findRecording = (listing: Listing, id: RecordingId | null | undefined) =>
  listing.kind === "list" ? listing.recordings.find((one) => one.id === id) : undefined;

/**
 * The recordings as the server lists them now, and how to ask it at once. Null while there is nothing that this person
 * may know of.
 */
export function useRecordings(asked: Asked) {
  const { roomId, session, role, access, recordingStatus, onUnauthorized } = asked;
  const [listing, setListing] = useState<Listing | null>(canSeeRecordings(role, access) ? { kind: "loading" } : null);
  const [attempt, setAttempt] = useState(0);
  const requests = useRef(0);
  const refresh = () => setAttempt((n) => n + 1);

  function reload() {
    setListing({ kind: "loading" });
    refresh();
  }

  // A recording gains its files, sometimes the video last of all, as the state moves on.
  usePolling(
    async () => {
      const mine = ++requests.current;
      // An answer that was asked for before something changed must not take the place of a newer one.
      const isOld = () => mine !== requests.current;
      try {
        const { recordings, text_services: services } = await listRecordings(roomId, session);
        if (isOld()) return;
        const newestFirst = recordings.map(inOrder).sort((a, b) => b.started_at - a.started_at);
        setListing({ kind: "list", recordings: newestFirst, services });
      } catch (e) {
        if (isOld()) return;
        const failure = toApiFailure(e);
        const code = failure.kind === "api" ? failure.code : null;
        // Whoever is neither host nor co-host is shown nothing at all without permission. Asking goes on, as the host
        // may give it, but ever more seldom, as the browser logs each refusal as an error.
        if (!isHostOrCoHost(role) && code === "forbidden") {
          setListing(null);
          return "in vain";
        }
        const expired = code === "unauthorized";
        if (expired && onUnauthorized) return onUnauthorized();
        const text = expired ? apiMessage(failure) : "録画一覧を取得できませんでした。";
        // A list that is there stays, with whatever is being played from it.
        setListing((old) =>
          old?.kind === "list"
            ? { ...old, problem: text }
            : { kind: "failed", text, onReload: expired ? undefined : reload },
        );
      }
    },
    5000,
    `${recordingStatus} ${attempt}`,
  );

  return listing && { listing, services: listing.kind === "list" ? listing.services : null, refresh };
}

const order: RecordingFileKind["type"][] = ["composite_video", "mixed_audio", "participant_audio", "manifest"];

const inOrder = (recording: RecordingSummary): RecordingSummary => ({
  ...recording,
  files: recording.files.toSorted((a, b) => order.indexOf(a.kind.type) - order.indexOf(b.kind.type)),
});
