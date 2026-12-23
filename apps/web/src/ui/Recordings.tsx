import { useState } from "react";
import { listRecordings, recordingFileUrl, toApiFailure } from "../api";
import type {
  RecordedVideo,
  RecordingFile,
  RecordingState,
  RecordingSummary,
  Role,
  SessionToken,
} from "../generated/protocol";
import { apiMessage } from "../logic/messages";
import { formatDuration } from "../logic/recording";
import { usePolling } from "./hooks";

const videoLabel: Record<RecordedVideo, string> = {
  none: "音声のみ",
  finishing: "映像を処理しています",
  complete: "映像あり",
  without_sound: "映像あり（映像ファイルに音声は入っていません。音声は別のファイルにあります）",
  lost: "映像の一部または全部がありません",
};

type Props = {
  roomId: string;
  session: SessionToken;
  role: Role;
  /** Absent once the person has left the room and no longer hears about it. */
  recordingStatus?: RecordingState["status"];
};

export function Recordings({ roomId, session, role, recordingStatus }: Props) {
  const [recordings, setRecordings] = useState<RecordingSummary[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  // A recording gains its files, sometimes the video last of all, as the state moves on.
  usePolling(
    async () => {
      try {
        const list = await listRecordings(roomId, session);
        setRecordings([...list.recordings].sort((a, b) => b.started_at - a.started_at));
        setError(null);
      } catch (e) {
        const failure = toApiFailure(e);
        // A guest is shown nothing at all without permission. Asking goes on, as the host may give it.
        if (role === "guest" && failure.kind === "api" && failure.code === "forbidden") {
          setRecordings(null);
          setError(null);
        } else {
          setError(apiMessage(failure));
        }
      }
    },
    5000,
    recordingStatus,
  );

  if (role === "guest" && recordings === null && !error) return null;

  return (
    <section aria-labelledby="recordings-heading" className="recordings">
      <h2 id="recordings-heading">録画一覧</h2>
      <p role="alert" className="error">
        {error}
      </p>
      {recordings?.length === 0 && <p className="hint">完了した録画はまだありません。</p>}
      {recordings === null && !error && <p className="hint">読み込んでいます</p>}
      <ul>
        {recordings?.map((recording) => (
          <li key={recording.id}>
            <h3>
              {new Date(recording.started_at).toLocaleString("ja-JP")}
              <span className="hint">
                {videoLabel[recording.video]}、
                {formatDuration(recording.ended_at - recording.started_at)}
              </span>
            </h3>
            {recording.interrupted && (
              <p className="hint">この録画は途中で中断されました。中断するまでの分が保存されています。</p>
            )}
            <ul>
              {recording.files.map((file) => (
                <FileRow key={file.name} recordingId={recording.id} file={file} />
              ))}
            </ul>
          </li>
        ))}
      </ul>
    </section>
  );
}

function fileLabel({ kind }: RecordingFile): string {
  switch (kind.type) {
    case "participant_audio":
      return `${kind.display_name}の音声`;
    case "mixed_audio":
      return "全員の音声（ミックス）";
    case "composite_video":
      return "映像（全員）";
    case "manifest":
      return "録画情報（manifest）";
  }
}

function FileRow({ recordingId, file }: { recordingId: string; file: RecordingFile }) {
  const [player, setPlayer] = useState<"closed" | "open" | "failed">("closed");
  const label = fileLabel(file);
  const url = recordingFileUrl(recordingId, file.name);
  const Player = file.kind.type === "composite_video" ? "video" : "audio";

  return (
    <li>
      <div className="row">
        <span className="grow">
          {label} <span className="hint">{formatSize(file.size_bytes)}</span>
        </span>
        {file.kind.type !== "manifest" && (
          <button type="button" aria-label={`${label}を再生`} onClick={() => setPlayer("open")}>
            再生
          </button>
        )}
        <a className="button" aria-label={`${label}を保存`} href={url} download={file.name}>
          保存
        </a>
      </div>
      {player === "failed" && (
        <p role="alert" className="error">
          再生できませんでした。サーバーに接続できないか、見る権限がなくなった可能性があります。
        </p>
      )}
      {player === "open" && (
        <Player controls autoPlay src={url} aria-label={label} onError={() => setPlayer("failed")} />
      )}
    </li>
  );
}

function formatSize(bytes: number): string {
  return bytes < 1_000_000 ? `${Math.ceil(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}
