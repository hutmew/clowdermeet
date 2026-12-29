// Transcripts and summaries at the mock server. It asks no service for anything: a test says how far something is, when
// it is done and what goes wrong, so nothing has to be waited for. The rules are those of the real server, which are in
// crates/server/src/transcripts/routes.rs and in crates/server/src/store.
import { randomUUID } from "node:crypto";
import type {
  Corrected,
  Correction,
  CorrectionRequest,
  Hole,
  MakeTranscriptRequest,
  MakingState,
  RecordingId,
  RecordingSummary,
  RecordingTexts,
  RoomId,
  Speaker,
  Summary,
  SummaryState,
  TextFailure,
  TextOrder,
  TextService,
  TextServices,
  Transcript,
  TranscriptLine,
  TranscriptState,
  UnixMillis,
} from "../src/generated/protocol";
import { formatDuration } from "../src/logic/recording";
import { maxLineLetters, termsIn, termsProblem } from "../src/logic/transcript";
import { Refusal } from "./mock-accounts";

/** Two that a server can really have. A test gives them, or others, to `MockServer.useServices`. */
export const services: TextServices = {
  speech: { name: "ElevenLabs", outside: true },
  summary: { name: "Anthropic", outside: true },
};

/** Who says something, from which second on, and what. */
export type Said = [name: string, second: number, text: string];
/** Whose voice is missing, and from which second to which. */
export type Missing = [name: string, from: number, to: number];
type Content = Omit<Summary, "made_at" | "outdated">;
/** Which recording a test means. Without one it is the last one that has ended. */
type Which = { recording?: RecordingId };
/** `again_at` only counts for a daily limit. */
type WhyNot = Which & { again_at?: UnixMillis | null };

/** What is heard if a test does not say it. All of it is within the minute that every recording of the mock lasts. */
export const talk: Said[] = [
  ["司会", 1, "こんばんは。プロダクトデザイン定例を始めます。"],
  ["参加者C", 4.5, "よろしくお願いします。"],
  ["司会", 8, "今日は新しい画面の色について話します。"],
  ["参加者C", 14, "配色ノートという本に、よい例がありました。"],
  ["司会", 21, "では、次回までに見本を作ります。"],
];

/** Of `talk`. */
export const summaryOfTalk: Content = {
  overview: "司会と参加者Cが、新しい画面の色について話した。",
  topics: [{ title: "画面の色", text: "本にあった例をもとに、色の組み合わせを考えた。", start_ms: 8_000 }],
  mentions: [{ name: "配色ノート", note: "参加者Cが紹介した本", start_ms: 14_000 }],
  decisions: [{ text: "見本を作ってから色を決める", start_ms: 21_000 }],
  actions: [{ text: "見本を作る", who: "司会", start_ms: 21_000 }],
};

/** Something that a service was asked for. */
type Order = {
  state: "waiting" | "working" | "failed" | "done";
  percent: number;
  failure: TextFailure | null;
  again_at: UnixMillis | null;
  /** The name of the service. No other one goes on with it. */
  service: string;
};

type Written = { speakers: Speaker[]; lines: TranscriptLine[]; holes: Hole[] };

type TranscriptOrder = Order & {
  id: string;
  /** Whether a summary was ordered with it. */
  summary: boolean;
  /** Null until people can read it. */
  written: Written | null;
  /** One more after each change of the lines. */
  revision: number;
};

type SummaryOrder = Order & {
  /** Stays until another one is there. */
  content: Omit<Summary, "outdated"> | null;
  /** That of the lines that it was made of. */
  revision: number;
};

/** Everything about one recording. */
type Texts = {
  /** Everybody with audio in it. */
  speakers: Speaker[];
  /** What all of them were told, or null if one of them was not. */
  told: TextServices | null;
  /** The one that people read, or the first one, which nobody can read yet. */
  main: TranscriptOrder | null;
  /** The one that takes its place when it is done. */
  next: TranscriptOrder | null;
  summary: SummaryOrder | null;
};

const maxCorrections = 200;

const isBeingMade = (order: Order | null) => order?.state === "waiting" || order?.state === "working";

const order = (service: string): Order => ({ state: "waiting", percent: 0, failure: null, again_at: null, service });

const isSame = (one: TextService | null, other: TextService | null) =>
  one?.name === other?.name && one?.outside === other?.outside;

/** Whether everybody in a recording has read this name, or needs to read none. */
const wasTold = (then: TextService | null | undefined, today: TextService | null | undefined) =>
  today != null && (!today.outside || then?.name === today.name);

/** Why something has failed, as it is today: so the button beside it always does something. */
function why({ failure, again_at, service }: Order, today: TextService | null | undefined) {
  // The service that was away, or was another one, is there again.
  const wasAway = failure === "no_service" || failure === "service_changed";
  let reason: TextFailure = wasAway ? "service_unavailable" : (failure ?? "internal");
  if (!today) reason = "no_service";
  else if (today.name !== service) reason = "service_changed";
  return { reason, again_at: reason === "daily_limit" ? again_at : null };
}

/** Null if it is done. */
function making(order: Order, today: TextService | null | undefined): MakingState | null {
  switch (order.state) {
    case "waiting":
      return { status: "waiting" };
    case "working":
      return { status: "working", percent: order.percent };
    case "failed":
      return { status: "failed", ...why(order, today) };
    case "done":
      return null;
  }
}

export class MockTexts {
  /** In seconds: every order is refused with this wait. */
  tooOften: number | null = null;
  /** What a real server would have sent for, the last one at the end. None that was refused is here. */
  readonly orders: { recording: RecordingId; what: "transcript" | "again" | "summary"; asked: object }[] = [];
  /** The two of today are those of the host, and not of the whole server. */
  byHost = false;
  private today: TextServices | null = null;
  private readonly recordings = new Map<RecordingId, Texts>();
  /** What each meeting has kept from the dialog. */
  private readonly terms = new Map<RoomId, string[]>();
  private last: RecordingId = "";

  constructor(private readonly now: () => number) {}

  // What a test does in place of the services

  get services(): TextServices | null {
    return this.today;
  }

  /** As after a restart with other settings: what was begun with another service stops. For `MockServer.useServices`. */
  change(services: TextServices | null) {
    this.today = services;
    for (const { main, next, summary } of this.recordings.values()) {
      for (const row of [main, next, summary]) {
        const service = row === summary ? services?.summary : services?.speech;
        if (!row || !isBeingMade(row) || row.service === service?.name) continue;
        Object.assign(row, { state: "failed", failure: service ? "service_changed" : "no_service" });
      }
    }
  }

  /** A recording is over. `told` are the services that everybody in it knew of. */
  add(recording: RecordingId, speakers: Speaker[], told: TextServices | null) {
    this.recordings.set(recording, { speakers, told, main: null, next: null, summary: null });
    this.last = recording;
  }

  /** One of those that were in the recording was not told, or all of them were told of these. */
  tell(told: TextServices | null, { recording = this.last }: Which = {}) {
    this.find(recording).told = told;
  }

  /** The transcript that is being made has come so far. */
  work(percent: number, { recording = this.last }: Which = {}) {
    Object.assign(this.inWork(recording), { state: "working", percent });
  }

  /** The transcript that is being made is there. For missing parts these lines come to those that are there already. */
  finish({ said, missing = [], recording = this.last }: Which & { said?: Said[]; missing?: Missing[] } = {}) {
    const texts = this.find(recording);
    const row = this.inWork(recording);
    const before = row.written;
    row.written = this.written(texts.speakers, before, said ?? (before ? [] : talk), missing);
    Object.assign(row, { state: "done", revision: row.revision + 1 });
    if (row === texts.next) Object.assign(texts, { main: row, next: null });
    if (!before) texts.summary = null;
    const service = this.today?.summary;
    if (row.summary && service && !texts.summary && row.written.lines.length > 0) {
      texts.summary = { ...order(service.name), content: null, revision: 0 };
    }
  }

  /** The transcript that is being made has failed, or its missing parts have. */
  fail(failure: TextFailure, { again_at = null, recording = this.last }: WhyNot = {}) {
    Object.assign(this.inWork(recording), { state: "failed", failure, again_at });
  }

  /** The summary that is being made is there. */
  finishSummary({ content = summaryOfTalk, recording = this.last }: Which & { content?: Content } = {}) {
    const { main } = this.find(recording);
    const row = this.summaryInWork(recording);
    // One that is no beginning of a line stands there without a time.
    const known = (entries: { start_ms: number | null }[]) =>
      entries.map((entry) => {
        const isLine = main!.written!.lines.some(({ start_ms }) => start_ms === entry.start_ms);
        return isLine ? entry : { ...entry, start_ms: null };
      });
    const { topics, mentions, decisions, actions } = content;
    const all = { topics: known(topics), mentions: known(mentions), decisions: known(decisions), actions: known(actions) };
    const made = { ...content, ...(all as typeof content), made_at: this.now() };
    Object.assign(row, { state: "done", content: made, revision: main!.revision });
  }

  failSummary(failure: TextFailure, { again_at = null, recording = this.last }: WhyNot = {}) {
    Object.assign(this.summaryInWork(recording), { state: "failed", failure, again_at });
  }

  /** One that was made some time ago, whatever this server can do today. */
  put({ recording = this.last, summary, service = services.speech.name, ...content }: Which & {
    said?: Said[];
    missing?: Missing[];
    summary?: Content;
    /** The one that has written it. */
    service?: string;
  } = {}) {
    const texts = this.find(recording);
    texts.main = { ...this.newOrder(service, false), state: "working" };
    this.finish({ recording, ...content });
    if (!summary) return;
    texts.summary = { ...order(services.summary!.name), content: null, revision: 0 };
    this.finishSummary({ content: summary, recording });
  }

  private find(recording: RecordingId): Texts {
    const texts = this.recordings.get(recording);
    if (!texts) throw new Error("there is no such recording");
    return texts;
  }

  private inWork(recording: RecordingId): TranscriptOrder {
    const { main, next } = this.find(recording);
    const row = [next, main].find(isBeingMade);
    if (!row) throw new Error("no transcript is being made");
    return row;
  }

  private summaryInWork(recording: RecordingId): SummaryOrder {
    const { summary } = this.find(recording);
    if (!summary || !isBeingMade(summary)) throw new Error("no summary is being made");
    return summary;
  }

  private newOrder(service: string, summary: boolean): TranscriptOrder {
    return { ...order(service), id: randomUUID(), summary, written: null, revision: 0 };
  }

  private written(known: Speaker[], before: Written | null, said: Said[], missing: Missing[]): Written {
    const names = [...said, ...missing].map(([name]) => name);
    const speakers = [...(before?.speakers ?? known)];
    for (const display_name of names) {
      if (speakers.some((speaker) => speaker.display_name === display_name)) continue;
      speakers.push({ participant_id: `p-${display_name}`, display_name });
    }
    const idOf = (name: string) => speakers.find(({ display_name }) => display_name === name)!.participant_id;
    const ms = (second: number) => Math.round(second * 1000);
    const first = Math.max(0, ...(before?.lines ?? []).map(({ id }) => id)) + 1;
    const lines = said.map(([name, second, text], i): TranscriptLine => ({
      id: first + i,
      participant_id: idOf(name),
      start_ms: ms(second),
      end_ms: ms(second) + 2_000,
      text,
      corrected: false,
    }));
    return {
      speakers,
      lines: [...(before?.lines ?? []), ...lines].sort((a, b) => a.start_ms - b.start_ms || a.id - b.id),
      holes: missing.map(([name, from, to]) => ({ participant_id: idOf(name), start_ms: ms(from), end_ms: ms(to) })),
    };
  }

  // What people see

  /** Whether this server makes transcripts, or has some from before. */
  areThere(): boolean {
    return this.today !== null || [...this.recordings.values()].some(({ main }) => main?.written);
  }

  /** Only the host and the co-hosts hear that something has failed, or is being made anew. */
  of(recording: RecordingId, controls: boolean): RecordingTexts {
    const texts = this.find(recording);
    const { told, main, summary } = texts;
    const { speech, summary: summarizer } = this.today ?? {};
    return {
      told_speech: wasTold(told?.speech, speech),
      told_summary: wasTold(told?.summary, summarizer),
      speech_by_host: controls && speech != null && this.byHost,
      summary_by_host: controls && summarizer != null && this.byHost,
      transcript: this.transcriptState(texts, controls),
      summary: this.summaryState(texts, controls),
      version: main?.written ? `${main.id}-${main.revision}-${summary?.content?.made_at ?? ""}` : "",
    };
  }

  private transcriptState({ main, next }: Texts, controls: boolean): TranscriptState {
    const speech = this.today?.speech;
    if (!main) return { status: "none" };
    if (!main.written) {
      const state = making(main, speech)!;
      return state.status === "failed" && !controls ? { status: "none" } : state;
    }
    const whole = next && making(next, speech);
    const parts = making(main, speech);
    const { lines, holes } = main.written;
    const state = whole ?? parts;
    return {
      status: "complete",
      lines: lines.length,
      has_holes: holes.length > 0,
      may_fill: controls && holes.length > 0 && speech?.name === main.service,
      making: controls && state ? { whole: whole !== null, state } : null,
    };
  }

  private summaryState({ main, summary }: Texts, controls: boolean): SummaryState {
    if (!summary || !main?.written) return { status: "none" };
    // The others read the one from before, and hear nothing of the new one.
    if (!controls && summary.content) return { status: "complete" };
    if (isBeingMade(summary)) return { status: "working" };
    if (summary.state === "failed" && controls) return { status: "failed", ...why(summary, this.today?.summary) };
    return { status: summary.content ? "complete" : "none" };
  }

  read(room: { id: RoomId; title: string }, recording: RecordingSummary, controls: boolean): Transcript {
    const { speakers, main, summary } = this.find(recording.id);
    return {
      room_title: room.title,
      recording,
      text_services: this.today,
      terms: controls ? (this.terms.get(room.id) ?? []) : [],
      ...(main?.written ?? { speakers, lines: [], holes: [] }),
      summary: summary?.content ? { ...summary.content, outdated: summary.revision !== main!.revision } : null,
    };
  }

  /** The file for saving with the same name and the same beginning as the real one. It has the lines and nothing else. */
  file(title: string, { id, started_at }: Pick<RecordingSummary, "id" | "started_at">, utcOffset: number) {
    const { main } = this.find(id);
    if (!main?.written) throw new Refusal("not_found");
    const { speakers, lines } = main.written;
    const nameOf = (id: string) => speakers.find(({ participant_id }) => participant_id === id)!.display_name;
    const [date, clock] = new Date(started_at + utcOffset * 60_000).toISOString().split("T") as [string, string];
    const time = (ms: number) => formatDuration(ms).padStart(5, "0");
    const text = lines.map((line) => `[${time(line.start_ms)}] ${nameOf(line.participant_id)}：${line.text}\n`).join("");
    return {
      name: `transcript-${date.replaceAll("-", "")}-${clock.slice(0, 5).replace(":", "")}.txt`,
      text: `\u{feff}${title}\n\n■ 発言録\n${text}`,
    };
  }

  // What the host and the co-hosts do

  /** Before anything that costs money. */
  private count() {
    if (this.tooOften !== null) throw new Refusal("too_often", { wait_seconds: this.tooOften });
  }

  /** Nothing goes to a service under another name than the one that somebody has read. */
  private requireShown(shown: TextServices, withSummary: boolean): TextServices {
    const { today } = this;
    if (!today || !isSame(today.speech, shown.speech)) throw new Refusal("conflict");
    if (withSummary && !isSame(today.summary, shown.summary)) throw new Refusal("conflict");
    return today;
  }

  make(room: RoomId, recording: RecordingId, asked: MakeTranscriptRequest) {
    const typed = asked.terms.join("\n");
    if (termsProblem(typed)) throw new Refusal("invalid_request");
    this.count();
    const today = this.requireShown(asked.shown, asked.summary);
    const texts = this.find(recording);
    const { main, next } = texts;
    if (asked.summary && !today.summary) throw new Refusal("conflict");
    if (isBeingMade(main) || isBeingMade(next) || (main && !asked.replace)) throw new Refusal("conflict");
    texts[main?.written ? "next" : "main"] = this.newOrder(today.speech.name, asked.summary);
    this.terms.set(room, termsIn(typed));
    this.orders.push({ recording, what: "transcript", asked });
  }

  /** What has failed, or what is missing. */
  again(recording: RecordingId, asked: TextOrder) {
    this.count();
    const { speech } = this.requireShown(asked.shown, true);
    const { main, next } = this.find(recording);
    const row = next ?? main;
    const canGoOn = row && (row.state === "failed" || (row.state === "done" && row.written!.holes.length > 0));
    if (!canGoOn || row.service !== speech.name) throw new Refusal("conflict");
    Object.assign(row, order(row.service));
    this.orders.push({ recording, what: "again", asked });
  }

  /** The one that people read stays, and missing parts stay missing. */
  stop(recording: RecordingId) {
    const texts = this.find(recording);
    texts.next = null;
    if (texts.main?.written) texts.main.state = "done";
    else texts.main = null;
  }

  remove(recording: RecordingId) {
    Object.assign(this.find(recording), { main: null, next: null, summary: null });
  }

  correct(recording: RecordingId, { lines: corrections }: CorrectionRequest): Corrected {
    const isTooLong = ({ text }: Correction) => [...text.trim()].length > maxLineLetters;
    const isOnce = new Set(corrections.map(({ id }) => id)).size === corrections.length;
    const fits = corrections.length > 0 && corrections.length <= maxCorrections;
    if (!fits || !isOnce || corrections.some(isTooLong)) throw new Refusal("invalid_request");
    const { main, next } = this.find(recording);
    if (!main?.written || isBeingMade(next)) throw new Refusal("conflict");

    const { written } = main;
    const late: number[] = [];
    let isChanged = false;
    for (const { id, was, text } of corrections) {
      const line = written.lines.find((line) => line.id === id);
      const now = text.replace(/\s*[\r\n]+\s*/g, " ").trim();
      if (line?.text !== was) late.push(id);
      else if (now !== was) {
        isChanged = true;
        // Whoever has read the lines before keeps them as they were.
        written.lines = now
          ? written.lines.map((one) => (one === line ? { ...line, text: now, corrected: true } : one))
          : written.lines.filter((one) => one !== line);
      }
    }
    if (isChanged) main.revision++;
    return { lines: written.lines.filter(({ id }) => corrections.some((one) => one.id === id)), late };
  }

  makeSummary(recording: RecordingId, asked: TextOrder) {
    this.count();
    const service = this.requireShown(asked.shown, true).summary;
    const texts = this.find(recording);
    const { main, next, summary } = texts;
    const canBe = service && main?.written && main.written.lines.length > 0;
    if (!canBe || isBeingMade(summary) || isBeingMade(next)) throw new Refusal("conflict");
    texts.summary = { content: null, revision: 0, ...summary, ...order(service.name) };
    this.orders.push({ recording, what: "summary", asked });
  }

  /** The older one stays. */
  stopSummary(recording: RecordingId) {
    const texts = this.find(recording);
    if (texts.summary?.content) texts.summary.state = "done";
    else texts.summary = null;
  }

  removeSummary(recording: RecordingId) {
    this.find(recording).summary = null;
  }
}
