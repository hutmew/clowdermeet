import { useCallback, useEffect, useRef, useState } from "react";
import { listRecordings, recordingFileUrl, toApiFailure } from "../../api";
import type {
  RecordingAccess,
  RecordingFileKind,
  RecordingState,
  RecordingSummary,
  Role,
  SessionToken,
} from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { canSeeRecordings, isHostOrCoHost } from "../../logic/recording";
import { usePolling } from "../hooks";
import { FilesView, type FilesProps, type Listing, type Player } from "./FilesView";

type Props = {
  roomId: string;
  /** Absent for somebody who sees them by their login. */
  session?: SessionToken;
  role: Role;
  access: RecordingAccess;
  /** Absent once the person has left the room and no longer hears about it. */
  recordingStatus?: RecordingState["status"];
  /** For a page that can do something about it. Elsewhere the list says why it is no longer there. */
  onUnauthorized?: () => void;
};

/** The list inside the side panel, which has the heading. Nothing at all for somebody who may not see it. */
export function Recordings(props: Props) {
  const listing = useRecordings(props);
  return listing && <Files listing={listing} />;
}

/** The list with a player that works. */
export function Files(props: Omit<FilesProps, "player" | "fileUrl">) {
  return <FilesView {...props} player={usePlayer()} fileUrl={recordingFileUrl} />;
}

/** The recordings as the server lists them now. Null while there is nothing that this person may know of. */
export function useRecordings(props: Props): Listing | null {
  const { roomId, session, role, access, recordingStatus, onUnauthorized } = props;
  const [listing, setListing] = useState<Listing | null>(canSeeRecordings(role, access) ? { kind: "loading" } : null);
  const [attempt, setAttempt] = useState(0);

  function reload() {
    setListing({ kind: "loading" });
    setAttempt((n) => n + 1);
  }

  // A recording gains its files, sometimes the video last of all, as the state moves on.
  usePolling(
    async () => {
      try {
        const { recordings } = await listRecordings(roomId, session);
        setListing({ kind: "list", recordings: recordings.map(inOrder).sort((a, b) => b.started_at - a.started_at) });
      } catch (e) {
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

  return listing;
}

const order: RecordingFileKind["type"][] = ["composite_video", "mixed_audio", "participant_audio", "manifest"];

const inOrder = (recording: RecordingSummary): RecordingSummary => ({
  ...recording,
  files: recording.files.toSorted((a, b) => order.indexOf(a.kind.type) - order.indexOf(b.kind.type)),
});

function usePlayer(): Player {
  const element = useRef<HTMLVideoElement>(null);
  const [open, setOpen] = useState<Player["open"]>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [full, setFull] = useState(false);
  const url = open?.url;

  const change = useCallback(
    (part: Partial<NonNullable<Player["open"]>>) => setOpen((open) => open && { ...open, ...part }),
    [],
  );

  useEffect(() => {
    const media = element.current;
    // A file that fails says so itself. This is for a browser that waits for another click.
    media?.play().catch(() => media === element.current && change({ playing: !media.paused }));
  }, [url, change]);

  useEffect(() => {
    const follow = () => setFull(document.fullscreenElement !== null && document.fullscreenElement === element.current);
    document.addEventListener("fullscreenchange", follow);
    return () => document.removeEventListener("fullscreenchange", follow);
  }, []);

  return {
    open,
    failed,
    media: {
      ref: element,
      playsInline: true,
      // Alone on the screen it has nothing else to be stopped with.
      controls: full,
      onPlay: () => change({ playing: true }),
      onPause: () => change({ playing: false }),
      onEnded: () => change({ playing: false }),
      onTimeUpdate: ({ currentTarget }) => change({ seconds: currentTarget.currentTime }),
      onDurationChange: ({ currentTarget: { duration } }) => Number.isFinite(duration) && change({ length: duration }),
      onError: () => {
        setOpen(null);
        setFailed(url ?? null);
      },
    },
    onToggle(next, { started_at, ended_at }) {
      const media = element.current;
      if (next === url && media) {
        // The button does not wait for the element, which tells of it a little later.
        change({ playing: media.paused });
        if (media.paused) media.play().catch(() => media === element.current && change({ playing: false }));
        else media.pause();
        return;
      }
      setFailed(null);
      // The file tells its own length once its beginning has arrived.
      setOpen({ url: next, playing: true, seconds: 0, length: (ended_at - started_at) / 1000 });
    },
    onSeek(seconds) {
      if (element.current) element.current.currentTime = seconds;
      change({ seconds });
    },
    onFullscreen: document.fullscreenEnabled ? () => void element.current?.requestFullscreen().catch(() => {}) : undefined,
  };
}
