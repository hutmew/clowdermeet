import { createRef } from "react";
import { nothing } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type {
  RecordingTexts,
  Speaker,
  Summary,
  Transcript,
  TranscriptLine,
  TranscriptState,
} from "../../generated/protocol";
import { recording as recorded, sampleServices } from "../records/sample";
import { TranscriptView, type TranscriptActions, type TranscriptViewProps } from "./TranscriptView";
import type { Correcting, LinesActions } from "./useLines";

// For the gallery only: what was said in the recording of `records/sample.tsx`, and its summary.
const { people, title } = samples;

type Said = [person: keyof typeof people, seconds: number, text: string, corrected?: true];

const said: Said[] = [
  ["A", 3, "それでは始めます。今日は、ホーム画面の新しいデザインを決めたいと思います。"],
  ["C", 9, "よろしくお願いします。"],
  ["B", 9.4, "お願いします。"],
  ["A", 14, "まず、検索バーの位置からお願いします。"],
  ["B", 21, "検索は毎日使うので、スクロールしても見える場所がいいですね。"],
  ["B", 29, "今の案だと、下に進むと消えてしまいます。"],
  ["C", 36, "では、検索バーは画面上部に固定しましょう。", true],
  ["D", 203, "最近使った項目は、3件あれば十分だと思います。"],
  ["D", 211, "それより多いと、かえって探しにくくなります。"],
  ["A", 219, "それで進めましょう。最終デザインはいつ頃共有できそうですか？"],
  ["C", 226, "金曜までに共有します。先行公開はどのくらいの人数で始めますか？"],
  ["B", 512, "先行公開は、社内の20人ほどで始めるのがよさそうです。検索バーの使われ方も、そこで見られます。"],
  ["A", 634, "分かりました。手順は参加者Bさんにまとめてもらって、来週もう一度話しましょう。"],
];

export const speakers: Speaker[] = (["A", "B", "C", "D"] as const).map((letter) => ({
  participant_id: letter,
  display_name: people[letter],
}));

const linesOf = (said: Said[]): TranscriptLine[] =>
  said.map(([participant_id, seconds, text, corrected = false], i) => ({
    id: i + 1,
    participant_id,
    start_ms: seconds * 1000,
    end_ms: seconds * 1000 + 5000,
    text,
    corrected,
  }));

export const lines = linesOf(said);

/** As much as is said in two and a half hours. */
export const longLines = linesOf(
  Array.from({ length: 3000 }, (_, i): Said => {
    const [person, , text] = said[i % said.length]!;
    return [person, 3 + i * 3, text];
  }),
);

export const summary: Summary = {
  made_at: now - 300_000,
  outdated: false,
  overview:
    "ホーム画面の新しいデザインを決めた。検索バーは画面の上部に固定し、最近使った項目は3件まで表示する。先行公開は社内の20人ほどで始める。",
  topics: [
    {
      title: "検索バーの位置",
      text: "毎日使うものなので、スクロールしても見える場所に置くことにした。",
      start_ms: 14_000,
    },
    { title: "最近使った項目", text: "多いと探しにくいという意見があり、3件に絞った。", start_ms: 203_000 },
    { title: "先行公開", text: "人数と手順について話した。詳しくは来週決める。", start_ms: 512_000 },
  ],
  mentions: [{ name: "今の案", note: "下に進むと検索バーが消える、最初のデザイン", start_ms: 29_000 }],
  decisions: [
    { text: "検索バーをホーム画面の上部に固定する", start_ms: 36_000 },
    { text: "最近使った項目を3件まで表示する", start_ms: 203_000 },
  ],
  actions: [
    { text: "最終デザインを金曜までに共有", who: people.C, start_ms: 226_000 },
    { text: "先行公開の手順をまとめる", who: people.B, start_ms: 634_000 },
  ],
};

export const complete = (more: Partial<TranscriptState & { status: "complete" }> = {}): TranscriptState => ({
  status: "complete",
  lines: lines.length,
  has_holes: false,
  may_fill: false,
  making: null,
  ...more,
});

/** Everybody was told of both services, and both have done their work. */
export const texts: RecordingTexts = {
  told_speech: true,
  told_summary: true,
  speech_by_host: false,
  summary_by_host: false,
  transcript: complete(),
  summary: { status: "complete" },
  version: "1",
};

const lineActions: LinesActions = {
  onSearch: nothing,
  onAround: nothing,
  onCorrect: nothing,
  onType: nothing,
  onSave: nothing,
  onGiveUp: nothing,
  onReplace: nothing,
  onReplaceBy: nothing,
  onReplaceAll: nothing,
  onNotReplace: nothing,
};

const actions: TranscriptActions = {
  onMake: nothing,
  onRetry: nothing,
  onStop: nothing,
  onDelete: nothing,
  summary: { onMake: nothing, onMakeAgain: nothing, onStop: nothing, onDelete: nothing },
};

type Sample = Partial<Omit<TranscriptViewProps, "lines" | "recording">> & {
  texts?: Partial<RecordingTexts>;
  /** What is different in the text. */
  text?: Partial<Transcript>;
  lines?: Partial<TranscriptViewProps["lines"]>;
  /** How long the recording is, in seconds. */
  length?: number;
  /** The file that is open, and how far it is. */
  open?: { playing: boolean; seconds: number };
};

/** The transcript as the host sees it, with these differences. */
export function sampleTranscript({ texts: changed, text, lines: look, length = 852, open, ...rest }: Sample = {}) {
  const recording = {
    ...recorded,
    ended_at: recorded.started_at + length * 1000,
    texts: { ...texts, ...changed },
  };
  const all: Transcript = {
    room_title: title,
    recording,
    text_services: sampleServices,
    terms: [],
    speakers,
    lines,
    holes: [],
    summary,
    ...text,
  };
  const url = "#mixed.wav";
  return (
    <TranscriptView
      place={{ kind: "page", title }}
      onBack={nothing}
      heading={createRef()}
      recording={recording}
      services={sampleServices}
      controls
      reading={{ kind: "there", text: all }}
      saveUrl="#transcript.txt"
      mix={{
        url,
        player: {
          open: open ? { url, ...open, length } : null,
          failed: null,
          // Without an address there is nothing to load.
          media: { onError: nothing },
          onToggle: nothing,
          openAt: nothing,
          onSeek: nothing,
        },
        onToggle: nothing,
      }}
      pressed={{ transcript: null, summary: null }}
      actions={actions}
      {...rest}
      lines={{
        played: null,
        onPlay: nothing,
        search: "",
        correcting: null,
        replacing: null,
        near: null,
        actions: lineActions,
        ...look,
      }}
    />
  );
}

/** This line is open, with this in the field. */
export const correcting = (index: number, typed: string, more: Partial<Correcting> = {}): Correcting => {
  const { id, start_ms, participant_id, text } = lines[index]!;
  return { id, start_ms, participant_id, was: text, typed, busy: false, problem: null, ...more };
};
