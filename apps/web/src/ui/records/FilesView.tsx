import type { RecordedVideo, RecordingFile, RecordingSummary, TextServices } from "../../generated/protocol";
import { fileLabels } from "../../logic/messages";
import { describeDuration } from "../../logic/recording";
import { Button, IconButton } from "../parts/Button";
import { Icon } from "../parts/Icon";
import { Notice } from "../parts/Notice";
import { NotPlayed, PlayerView, type Player } from "./Player";
import { TextsRow, type TextActions } from "./TextsRow";

export type Listing =
  | { kind: "loading" }
  /** Without `onReload` where asking again cannot help. */
  | { kind: "failed"; text: string; onReload?: () => void }
  | {
      kind: "list";
      recordings: RecordingSummary[];
      /** What makes text of them. Null on a server that makes none. */
      services: TextServices | null;
      /** Then it is the list from before, because the last request for it failed. */
      problem?: string;
    };

export type FilesProps = {
  listing: Listing;
  player: Player;
  /** The address of a file, for playing and for saving. */
  fileUrl: (recordingId: string, name: string) => string;
  texts: TextActions;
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

function Content({ listing, player, fileUrl, texts, level }: Omit<FilesProps, "titled"> & { level: number }) {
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
  const { recordings, services, problem } = listing;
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
                  <TextsRow recording={recording} hasService={services !== null} actions={texts} />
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
      {player.failed === url && <NotPlayed />}
    </li>
  );
}

function formatSize(bytes: number): string {
  return bytes < 1_000_000 ? `${Math.ceil(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}
