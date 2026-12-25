import type { ComponentProps } from "react";
import type { RecordedVideo, RecordingFile, RecordingSummary } from "../../generated/protocol";
import { fileLabels } from "../../logic/messages";
import { describeDuration, formatDuration } from "../../logic/recording";
import { Button, IconButton } from "../parts/Button";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";

export type Listing =
  | { kind: "loading" }
  /** Without `onReload` where asking again cannot help. */
  | { kind: "failed"; text: string; onReload?: () => void }
  /** With a `problem` it is the list from before, because the last request for it failed. */
  | { kind: "list"; recordings: RecordingSummary[]; problem?: string };

/** One file at a time. */
export type Player = {
  open: { url: string; playing: boolean; seconds: number; length: number } | null;
  /** The address of the file that could not be played. */
  failed: string | null;
  /** What the element that plays needs besides its address. */
  media: ComponentProps<"video">;
  onToggle: (url: string, recording: RecordingSummary) => void;
  onSeek: (seconds: number) => void;
  /** Absent where the browser cannot do it. */
  onFullscreen?: () => void;
};

export type FilesProps = {
  listing: Listing;
  player: Player;
  /** The address of a file, for playing and for saving. */
  fileUrl: (recordingId: string, name: string) => string;
  /** With a heading of its own. Elsewhere the page or the panel says what this is. */
  titled?: boolean;
};

/** The recordings of a meeting. It stands on the two pages after a call, and in the side panel during one. */
export function FilesView({ titled, ...rest }: FilesProps) {
  return (
    <section className="files" aria-label="録画一覧">
      {titled && <h2>録画一覧</h2>}
      <Content level={titled ? 3 : 2} {...rest} />
    </section>
  );
}

function Content({ listing, player, fileUrl, level }: Omit<FilesProps, "titled"> & { level: number }) {
  if (listing.kind === "loading") {
    return (
      <div className="empty" role="status">
        <Icon name="folder" />
        録画を読み込んでいます…
      </div>
    );
  }
  if (listing.kind === "failed") {
    return (
      <div className="empty" role="alert">
        <Icon name="info" />
        {listing.text}
        {listing.onReload && <Button onClick={listing.onReload}>再読み込み</Button>}
      </div>
    );
  }
  const { recordings, problem } = listing;
  return (
    <>
      {problem && <Notice problem>{problem}</Notice>}
      {recordings.length === 0 ? (
        <div className="empty" role="status">
          <Icon name="folder" />
          完了した録画はまだありません。
        </div>
      ) : (
        <ul>
          {recordings.map((recording) => {
            const labels = fileLabels(recording.files);
            return (
              <li key={recording.id}>
                <Head recording={recording} level={level} />
                <ul>
                  {recording.files.map((file, i) => {
                    const url = fileUrl(recording.id, file.name);
                    const label = labels[i]!;
                    return <File key={url} {...{ url, file, label, recording, player }} />;
                  })}
                </ul>
              </li>
            );
          })}
        </ul>
      )}
    </>
  );
}

/** The tag says it in short, the note what there is to know about it. */
const videoNote: Record<RecordedVideo, { tag: string; note?: string }> = {
  none: { tag: "音声のみ" },
  finishing: { tag: "映像を処理中" },
  complete: { tag: "映像あり" },
  without_sound: {
    tag: "映像あり",
    note: "映像ファイルに音声は入っていません。音声は別のファイルにあります。",
  },
  lost: { tag: "映像に欠けあり", note: "映像の一部または全部がありません。" },
};

function Head({ recording, level }: { recording: RecordingSummary; level: number }) {
  const { started_at, ended_at, interrupted, video } = recording;
  const { tag, note = "" } = videoNote[video];
  const broken = interrupted ? "この録画は途中で中断されました。中断するまでの分が保存されています。" : "";
  return (
    <>
      <div className="spread file-head">
        <h3 aria-level={level}>
          {`${when(started_at)} `}
          <small>{`・ ${describeDuration(ended_at - started_at)}`}</small>
        </h3>
        <span className="tag">{tag}</span>
      </div>
      {(broken || note) && <Notice>{broken + note}</Notice>}
    </>
  );
}

function when(milliseconds: number): string {
  const date = new Date(milliseconds);
  const day = date.toLocaleDateString("ja-JP", { month: "long", day: "numeric" });
  return `${day}　${date.toLocaleTimeString("ja-JP", { hour: "numeric", minute: "2-digit" })}`;
}

type FileProps = { url: string; file: RecordingFile; label: string; recording: RecordingSummary; player: Player };

function File({ url, file, label, recording, player }: FileProps) {
  const { kind, name, size_bytes } = file;
  const open = player.open?.url === url ? player.open : null;
  const toggle = () => player.onToggle(url, recording);
  const save = `${label}を保存`;
  return (
    <li>
      <div className="file">
        <div className="type">
          <Icon name={kind.type === "composite_video" ? "cam" : kind.type === "manifest" ? "file" : "wave"} />
        </div>
        <div className="grow">
          <div className="ellipsis">{label}</div>
          <small>{formatSize(size_bytes)}</small>
        </div>
        {kind.type !== "manifest" && (
          <IconButton
            icon={open?.playing ? "pause" : "play"}
            label={open?.playing ? "一時停止" : `${label}を再生`}
            className="ico sm"
            onClick={toggle}
          />
        )}
        <a className="ico sm" href={url} download={name} aria-label={save} title={save}>
          <Icon name="download" />
        </a>
      </div>
      {open && (
        <PlayerView player={player} open={open} label={label} video={kind.type === "composite_video"} onToggle={toggle} />
      )}
      {player.failed === url && <Notice problem>ファイルを開けませんでした。もう一度再生してください。</Notice>}
    </li>
  );
}

type PlayerProps = {
  player: Player;
  open: NonNullable<Player["open"]>;
  label: string;
  video: boolean;
  onToggle: () => void;
};

function PlayerView({ player, open, label, video, onToggle }: PlayerProps) {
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

function formatSize(bytes: number): string {
  return bytes < 1_000_000 ? `${Math.ceil(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}
