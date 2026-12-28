import type { ReactNode } from "react";
import { nothing, type GalleryView, type GalleryViews } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type { Summary, TextServices } from "../../generated/protocol";
import { sampleServices } from "../records/sample";
import { AskView } from "./AskView";
import { DeleteQuestion, SummaryAgainQuestion, SummaryDeleteQuestion } from "./Questions";
import { complete, correcting, lines, longLines, sampleTranscript, speakers, summary, texts } from "./sample";

const { people } = samples;

const view = (node: ReactNode, after?: () => void): GalleryView => ({ node, after, addition: true });
const transcript = (...sample: Parameters<typeof sampleTranscript>) => view(sampleTranscript(...sample));

/** Without anything to read. */
const without = (state: Parameters<typeof sampleTranscript>[0] & {}) =>
  transcript({ ...state, texts: { summary: { status: "none" }, version: "", ...state.texts } });

const beside = (whole: boolean, percent: number | null) =>
  complete({
    has_holes: !whole,
    may_fill: !whole,
    making: { whole, state: percent === null ? { status: "waiting" } : { status: "working", percent } },
  });
const holes = [
  { participant_id: "A", start_ms: 270_000, end_ms: 425_000 },
  { participant_id: "B", start_ms: 700_000, end_ms: 758_000 },
];

const question = { busy: false, problem: null, onConfirm: nothing, onCancel: nothing };
const onlySpeech: TextServices = { ...sampleServices, summary: null };

/** What a meeting keeps, and what somebody has typed. */
const terms = "ホーム画面\n検索バー\n先行公開";
const dialog = (changes: Partial<Parameters<typeof AskView>[0]> = {}) => (
  <AskView
    services={sampleServices}
    texts={texts}
    replaces={false}
    terms={terms}
    onTerms={nothing}
    wrong={null}
    tried={null}
    summary
    onSummary={nothing}
    busy={false}
    problem={null}
    onSubmit={nothing}
    onClose={nothing}
    {...changes}
  />
);
/** Over the recording as it is before. */
const asked = (...changes: Parameters<typeof dialog>) =>
  without({ texts: { transcript: { status: "none" } }, dialog: dialog(...changes) });

const played = { played: { id: 9, playing: true } };
const line = (id: number) => document.querySelector(`[data-line="${id}"]`);

const late = "では、検索バーは画面の上に固定しましょう。";
const lateLine = lines.map((one, i) => (i === 6 ? { ...one, text: late } : one));

/** As the address of a page can be, which has no place where a line could break. */
const word = `https://example.com/${"homescreen".repeat(24)}`;
/** The longest one that the server takes. */
const longName = "Participant".repeat(6).slice(0, 64);
const longWords: Summary = {
  ...summary,
  overview: word,
  topics: [{ title: word, text: word, start_ms: 14_000 }],
  mentions: [{ name: word, note: word, start_ms: 29_000 }],
  decisions: [{ text: word, start_ms: 36_000 }],
  actions: [{ text: word, who: longName, start_ms: 226_000 }],
};

export const views: GalleryViews = {
  transcript: transcript(),
  "transcript-guest": transcript({ controls: false }),
  "transcript-none": without({ texts: { transcript: { status: "none" } } }),
  "transcript-waiting": without({ texts: { transcript: { status: "waiting" } } }),
  "transcript-working": without({ texts: { transcript: { status: "working", percent: 40 } } }),
  "transcript-silent": transcript({
    texts: { transcript: complete({ lines: 0 }), summary: { status: "none" } },
    text: { lines: [], summary: null },
  }),
  "transcript-failed": without({
    texts: { transcript: { status: "failed", reason: "service_unavailable", again_at: null } },
  }),
  "transcript-failed-limit": without({
    texts: { transcript: { status: "failed", reason: "daily_limit", again_at: now + 66_933_000 } },
  }),
  "transcript-failed-changed": without({
    texts: { transcript: { status: "failed", reason: "service_changed", again_at: null } },
  }),
  "transcript-holes": transcript({
    texts: { transcript: complete({ has_holes: true, may_fill: true }) },
    text: { holes },
  }),
  "transcript-loading": transcript({ reading: { kind: "loading" } }),
  "transcript-load-failed": transcript({ reading: { kind: "failed", onReload: nothing } }),
  "transcript-playing": view(sampleTranscript({ open: { playing: true, seconds: 213 }, lines: played }), () =>
    line(9)?.scrollIntoView({ block: "center" }),
  ),
  "transcript-long": view(
    sampleTranscript({
      length: 9010,
      texts: { transcript: complete({ lines: longLines.length }) },
      text: { lines: longLines },
      open: { playing: false, seconds: 3725 },
      lines: { played: { id: 1241, playing: false } },
    }),
    () => line(1241)?.scrollIntoView({ block: "center" }),
  ),
  "transcript-long-words": transcript({
    texts: { transcript: complete({ has_holes: true, may_fill: true }) },
    text: {
      summary: longWords,
      lines: lines.map((line) => ({ ...line, text: word })),
      speakers: speakers.map((speaker) => ({ ...speaker, display_name: longName })),
      holes,
    },
  }),

  "transcript-again-waiting": transcript({ texts: { transcript: beside(true, null) } }),
  "transcript-again-working": transcript({ texts: { transcript: beside(true, 40) } }),
  "transcript-again-failed": transcript({
    texts: {
      transcript: complete({
        making: { whole: true, state: { status: "failed", reason: "service_limit", again_at: null } },
      }),
    },
  }),
  "transcript-parts-working": transcript({ texts: { transcript: beside(false, 40) }, text: { holes } }),
  "transcript-parts-failed": transcript({
    texts: {
      transcript: complete({
        has_holes: true,
        may_fill: true,
        making: { whole: false, state: { status: "failed", reason: "service_unavailable", again_at: null } },
      }),
    },
    text: { holes },
  }),

  "transcript-lines": transcript({
    texts: { summary: { status: "none" } },
    services: onlySpeech,
    text: { summary: null },
    open: { playing: true, seconds: 213 },
    lines: { ...played, correcting: correcting(5, "今の案だと、下にスクロールすると消えてしまいます。") },
  }),
  "transcript-search": transcript({ lines: { search: "検索バー" } }),
  "transcript-search-none": transcript({ lines: { search: "配色" } }),
  "transcript-replace": transcript({
    lines: { search: "検索バー", replacing: { typed: "検索欄", busy: false, problem: null } },
  }),
  "transcript-correcting": transcript({ lines: { correcting: correcting(6, lines[6]!.text) } }),
  "transcript-correcting-late": transcript({
    text: { lines: lateLine },
    lines: { correcting: correcting(6, "では、検索バーは画面のいちばん上に固定しましょう。") },
  }),

  "transcript-summary-none": transcript({ texts: { summary: { status: "none" } }, text: { summary: null } }),
  "transcript-summary-none-untold": transcript({
    texts: { summary: { status: "none" }, told_summary: false },
    text: { summary: null },
  }),
  "transcript-summary-working": transcript({ texts: { summary: { status: "working" } }, text: { summary: null } }),
  "transcript-summary-working-old": transcript({ texts: { summary: { status: "working" } } }),
  "transcript-summary-old": transcript({ text: { summary: { ...summary, outdated: true } } }),
  "transcript-summary-failed": transcript({
    texts: { summary: { status: "failed", reason: "service_unavailable", again_at: null } },
  }),
  "transcript-summary-short": transcript({
    text: { summary: { ...summary, mentions: [], decisions: [], actions: [] } },
  }),

  "transcript-ask": asked(),
  "transcript-ask-untold": asked({ texts: { told_speech: false, told_summary: false } }),
  "transcript-ask-summary-untold": asked({ texts: { told_speech: true, told_summary: false } }),
  "transcript-ask-no-summary": asked({ services: onlySpeech }),
  "transcript-ask-errors": asked({
    terms: `${terms}\n<${people.A}>`,
    wrong: "名前や用語には < > { } [ ] \\ を使えません。",
    tried: {},
    problem: "サーバーに接続できません。サーバーが起動しているか確認して、もう一度お試しください。",
  }),
  "transcript-ask-changed": asked({
    services: { speech: { name: "Microsoft Azure", outside: true }, summary: { name: "Google", outside: true } },
    problem: "送り先のサービスが変わりました。内容をもう一度確かめてください。",
  }),
  "transcript-ask-again": transcript({ dialog: dialog({ replaces: true }) }),
  "transcript-delete": transcript({ dialog: <DeleteQuestion {...question} canMakeAgain /> }),
  "transcript-summary-again": transcript({
    dialog: <SummaryAgainQuestion {...question} texts={texts} services={sampleServices} />,
  }),
  "transcript-summary-delete": transcript({ dialog: <SummaryDeleteQuestion {...question} /> }),
};
