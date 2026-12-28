import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import type { RecordingTexts, TextServices } from "../../generated/protocol";
import { account } from "../meeting/sample";
import type { Listing } from "./FilesView";
import { RecordsView } from "./RecordsView";
import { recording, sampleFiles, sampleServices } from "./sample";
import { StopQuestion, type Loss } from "./StopQuestion";

const records = (sample: Parameters<typeof sampleFiles>[0] = {}) => (
  <RecordsView title={samples.title} files={sampleFiles(sample)} onBack={nothing} />
);

const before = (days: number, more: Partial<typeof recording>) => {
  const shift = days * 86_400_000;
  const { id, started_at, ended_at } = recording;
  return { ...recording, id: `${id}-${days}`, started_at: started_at - shift, ended_at: ended_at - shift, ...more };
};

const complete = { status: "complete", lines: 132, has_holes: false, may_fill: false, making: null } as const;
const failure = { status: "failed", reason: "service_unavailable", again_at: null } as const;
const holes = { ...complete, has_holes: true, may_fill: true };
const working = { status: "working", percent: 40 } as const;

/** Each state in which a transcript can be, the last recording first. */
const states: Partial<RecordingTexts>[] = [
  { transcript: { status: "none" } },
  { transcript: { status: "waiting" } },
  { transcript: working },
  { transcript: complete },
  { transcript: complete, summary: { status: "complete" } },
  { transcript: { ...complete, lines: 0 } },
  { transcript: { ...holes, lines: 0 } },
  { transcript: { ...complete, making: { whole: true, state: { status: "waiting" } } } },
  { transcript: { ...complete, making: { whole: true, state: working } } },
  { transcript: { ...complete, making: { whole: true, state: failure } } },
  { transcript: { ...holes, making: { whole: false, state: { status: "waiting" } } } },
  { transcript: { ...holes, making: { whole: false, state: working } } },
  { transcript: { ...holes, making: { whole: false, state: failure } } },
  { transcript: failure },
];

/** One recording for each of these. The sound of everybody stands for all its files. */
const listed = (states: Partial<RecordingTexts>[], services: TextServices | null = sampleServices): Listing => ({
  kind: "list",
  services,
  recordings: states.map((texts, i) =>
    before(i, { video: "none", files: recording.files.slice(1, 2), texts: { ...recording.texts, ...texts } }),
  ),
});

const stops = (loss: Loss, state: Partial<RecordingTexts>) => (
  <>
    {records({ listing: listed([state]) })}
    <StopQuestion loss={loss} busy={false} problem={null} onConfirm={nothing} onCancel={nothing} />
  </>
);

export const views: GalleryViews = {
  records: { node: records() },
  "records-empty": { node: records({ listing: { kind: "list", recordings: [], services: null } }) },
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
        services: null,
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
  "records-texts": { node: records({ listing: listed(states) }), addition: true },
  "records-texts-guest": { node: records({ listing: listed(states), texts: { controls: false } }), addition: true },
  "records-texts-stop": { node: stops("first", states[2]!), addition: true },
  "records-texts-stop-again": { node: stops("again", states[8]!), addition: true },
  // It can still show what was made before.
  "records-texts-no-service": {
    node: records({ listing: listed([states[0]!, states[4]!, states[3]!], null) }),
    addition: true,
  },
};
