import { useCallback, useEffect, useRef, useState, type ComponentProps } from "react";
import type { RecordingSummary } from "../../generated/protocol";
import { formatDuration } from "../../logic/recording";
import { IconButton } from "../parts/Button";
import { Notice } from "../parts/Notice";

/** One file at a time. A file is named by its address. */
export type Player = {
  open: { url: string; playing: boolean; seconds: number; length: number } | null;
  /** The address of the file that could not be played. */
  failed: string | null;
  /** What the element that plays needs besides its address. */
  media: ComponentProps<"video">;
  /** Plays a file from its beginning, or stops and goes on with the one that is open. */
  onToggle: (url: string, recording: RecordingSummary) => void;
  /** Plays it from this second on, whether it is open already or not. */
  openAt: (url: string, recording: RecordingSummary, seconds: number) => void;
  onSeek: (seconds: number) => void;
  /** Absent where the browser cannot do it. */
  onFullscreen?: () => void;
};

/** A player that works. Its `PlayerView` has to be on the page as long as something is open. */
export function usePlayer(): Player {
  const element = useRef<HTMLVideoElement>(null);
  const [open, setOpen] = useState<Player["open"]>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [full, setFull] = useState(false);
  /** Where to begin. An element can only be moved once it knows its file, and this waits for that. */
  const begin = useRef<number | null>(null);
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

  function goOn(media: HTMLVideoElement) {
    // The button does not wait for the element, which tells of it a little later.
    change({ playing: true });
    media.play().catch(() => media === element.current && change({ playing: false }));
  }

  function moveTo(seconds: number) {
    const media = element.current;
    if (media && media.readyState >= media.HAVE_METADATA) media.currentTime = seconds;
    else begin.current = seconds;
    change({ seconds });
  }

  function openFile(next: string, { started_at, ended_at }: RecordingSummary, seconds: number) {
    setFailed(null);
    begin.current = seconds || null;
    // The file tells its own length once its beginning has arrived.
    setOpen({ url: next, playing: true, seconds, length: (ended_at - started_at) / 1000 });
  }

  return {
    open,
    failed,
    media: {
      ref: element,
      playsInline: true,
      // Alone on the screen it has nothing else to be stopped with.
      controls: full,
      onLoadedMetadata: ({ currentTarget }) => {
        if (begin.current !== null) currentTarget.currentTime = begin.current;
        begin.current = null;
      },
      onPlay: () => change({ playing: true }),
      onPause: () => change({ playing: false }),
      onEnded: () => change({ playing: false }),
      onTimeUpdate: ({ currentTarget }) => begin.current === null && change({ seconds: currentTarget.currentTime }),
      onDurationChange: ({ currentTarget: { duration } }) => Number.isFinite(duration) && change({ length: duration }),
      onError: () => {
        setOpen(null);
        setFailed(url ?? null);
      },
    },
    onToggle(next, recording) {
      const media = element.current;
      if (next !== url || !media) return openFile(next, recording, 0);
      if (media.paused) return goOn(media);
      change({ playing: false });
      media.pause();
    },
    openAt(next, recording, seconds) {
      const media = element.current;
      if (next !== url || !media) return openFile(next, recording, seconds);
      moveTo(seconds);
      goOn(media);
    },
    onSeek: moveTo,
    onFullscreen: document.fullscreenEnabled ? () => void element.current?.requestFullscreen().catch(() => {}) : undefined,
  };
}

type Props = {
  player: Player;
  open: NonNullable<Player["open"]>;
  label: string;
  video: boolean;
  onToggle: () => void;
};

export function PlayerView({ player, open, label, video, onToggle }: Props) {
  const { url, playing, seconds, length } = open;
  // Both take the same. Without `controls` a browser shows nothing for sound.
  const Media = (video ? "video" : "audio") as "video";
  const [at, end] = [formatDuration(seconds * 1000), formatDuration(length * 1000)];
  return (
    <div className="player">
      <Media {...player.media} key={url} src={url} aria-label={video ? label : undefined} />
      <div className="flex">
        <IconButton
          icon={playing ? "pause" : "play"}
          label={playing ? "再生を一時停止" : "再生を再開"}
          className="ico sm"
          onClick={onToggle}
        />
        <input
          type="range"
          min={0}
          // Whole seconds, like the time beside it, so that both arrive at the end together.
          max={Math.floor(length)}
          value={Math.floor(seconds)}
          aria-label="再生位置"
          aria-valuetext={`${at} / ${end}`}
          onChange={(e) => player.onSeek(e.target.valueAsNumber)}
        />
        <span className="time">
          <span>{at}</span>
          {` / ${end}`}
        </span>
        {video && player.onFullscreen && (
          <IconButton
            icon="full"
            label="全画面表示"
            className="ico sm"
            data-addition="player-fullscreen"
            onClick={player.onFullscreen}
          />
        )}
      </div>
    </div>
  );
}

/** In place of `PlayerView` for the file that is `player.failed`. */
export const NotPlayed = () => <Notice problem>ファイルを開けませんでした。もう一度再生してください。</Notice>;
