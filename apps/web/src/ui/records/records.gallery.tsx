import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { account } from "../meeting/sample";
import { RecordsView } from "./RecordsView";
import { recording, sampleFiles } from "./sample";

const records = (sample: Parameters<typeof sampleFiles>[0] = {}) => (
  <RecordsView title={samples.title} files={sampleFiles(sample)} onBack={nothing} />
);

const before = (days: number, more: Partial<typeof recording>) => {
  const shift = days * 86_400_000;
  const { id, started_at, ended_at } = recording;
  return { ...recording, id: `${id}-${days}`, started_at: started_at - shift, ended_at: ended_at - shift, ...more };
};

export const views: GalleryViews = {
  records: { node: records() },
  "records-empty": { node: records({ listing: { kind: "list", recordings: [] } }) },
  "records-loading": { node: records({ listing: { kind: "loading" } }) },
  "records-error": {
    node: records({ listing: { kind: "failed", text: "録画一覧を取得できませんでした。", onReload: nothing } }),
  },
  "records-player": { node: records({ open: { file: "video.mp4", playing: true, seconds: 203 } }) },
  "records-paused": { node: records({ open: { file: "video.mp4", playing: false, seconds: 203 } }) },
  "records-player-audio": { node: records({ open: { file: "mixed.wav", playing: true, seconds: 0 } }) },
  "records-fileerror": { node: records({ failed: "video.mp4" }) },
  "records-home": {
    node: <RecordsView title={samples.title} files={sampleFiles()} account={account()} />,
    addition: true,
  },
  "records-several": {
    node: records({
      listing: {
        kind: "list",
        problem: "録画一覧を取得できませんでした。",
        recordings: [
          before(0, { video: "finishing", files: recording.files.slice(1) }),
          before(1, {
            video: "lost",
            interrupted: true,
            files: [{ ...recording.files[0]!, name: "video-rescued.mp4", size_bytes: 9_400_000 }, ...recording.files],
          }),
          before(2, { video: "without_sound" }),
          before(3, { video: "none", files: recording.files.slice(1) }),
        ],
      },
    }),
    addition: true,
  },
};
