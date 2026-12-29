import type {
  Correction,
  Hole,
  RecordingTexts,
  RoomMetadata,
  Speaker,
  TextFailure,
  TextService,
  TextServices,
  TranscriptLine,
  UnixMillis,
} from "../generated/protocol";
import { summaryText, textFailureMessage, toldText, transcriptText } from "./messages";
import { formatDuration } from "./recording";
import { dateAndTime } from "./when";

// Everything about transcripts that can be said without a screen. The desktop app has the same functions, and its tests
// the same cases.

// As in crates/protocol/src/transcript.rs.
const maxTerms = 80;
const maxTermLetters = 50;
const maxTermWords = 5;
/**
 * What the field for them holds: twice what all of them need, each on a line of its own. The browser cuts a longer paste.
 * Whoever has too many of them is told so, and a text of any length would hold up the page.
 */
export const maxTermsLetters = 2 * maxTerms * (maxTermLetters + 1);
const maxCorrections = 200;
/** Of a line. */
export const maxLineLetters = 500;

/** As the server counts them: not in the units of a JavaScript string, where some letters are two. */
const letters = (text: string) => [...text].length;

// Names and special words

// As in crates/protocol/src/unseen.rs, where it says why.
const uselessSigns = /[\p{Bidi_Control}\u{AD}\u{200B}\u{2060}-\u{206F}\u{FEFF}\u{E0000}-\u{E007F}]/gu;
const unseen = /^[\p{White_Space}\p{Default_Ignorable_Code_Point}\u{2800}]*$/u;

/**
 * What the server makes of a field with one term in each line: without spare spaces and signs that nobody can see, without
 * empty lines, and each once.
 */
export function termsIn(field: string): string[] {
  const lines = field.replace(uselessSigns, "").split("\n");
  const terms = lines.map((line) => line.split(/\p{White_Space}+/u).filter(Boolean).join(" "));
  return [...new Set(terms.filter((term) => !unseen.test(term)))];
}

const wrongSigns = /[<>{}[\]\\\p{Cc}]/u;

/** Why the server would refuse them. The first problem counts, as there. */
export function termsProblem(field: string): string | null {
  const terms = termsIn(field);
  const { tooMany, tooLong, tooManyWords, wrongSign } = transcriptText.terms;
  if (terms.length > maxTerms) return tooMany;
  if (terms.some((term) => letters(term) > maxTermLetters)) return tooLong;
  if (terms.some((term) => term.split(" ").length > maxTermWords)) return tooManyWords;
  if (terms.some((term) => wrongSigns.test(term))) return wrongSign;
  return null;
}

// Searching, and replacing what was found

/** A place in a text, for `slice`. */
export type Match = { from: number; to: number };

/**
 * A letter with the marks that belong to it, such as the two dots of a ガ in half width, and how it is compared: the
 * width, capital letters and spaces make no difference.
 */
const units = (text: string) =>
  [...text.matchAll(/[^][\p{M}ﾞﾟ]*/gu)].map(({ 0: unit, index }) => ({
    from: index,
    to: index + unit.length,
    plain: unit.normalize("NFKC").toLowerCase().replace(/\p{White_Space}/gu, ""),
  }));

/** Where `wanted` stands in `text`, from left to right and never over each other. None for an empty one. */
export function matches(text: string, wanted: string): Match[] {
  const looked = units(wanted).map(({ plain }) => plain).join("");
  if (!looked) return [];
  const parts = units(text);
  /** For each letter that is compared the part that it comes from. One part can give several, as ㍻ does. */
  const origin = parts.flatMap(({ plain }, i) => Array<number>(plain.length).fill(i));
  const plain = parts.map((part) => part.plain).join("");
  const found: Match[] = [];
  let at = plain.indexOf(looked);
  while (at >= 0) {
    const last = origin[at + looked.length - 1]!;
    found.push({ from: parts[origin[at]!]!.from, to: parts[last]!.to });
    // Not from within a part that is marked already.
    const next = origin.findIndex((part) => part > last);
    at = next < 0 ? -1 : plain.indexOf(looked, next);
  }
  return found;
}

/** The text with exactly what `matches` finds replaced. */
export function replaced(text: string, wanted: string, by: string): string {
  let result = "";
  let end = 0;
  for (const { from, to } of matches(text, wanted)) {
    result += text.slice(end, from) + by;
    end = to;
  }
  return result + text.slice(end);
}

/**
 * The corrections that replace a word in all lines that have it. They come in parts, because the server takes only so
 * many at once. `tooLong` lines would get more letters than a line can have, and are left out.
 */
export function replacements(
  lines: Pick<TranscriptLine, "id" | "text">[],
  wanted: string,
  by: string,
): { parts: Correction[][]; tooLong: number } {
  const all = lines
    .map(({ id, text }): Correction => ({ id, was: text, text: replaced(text, wanted, by) }))
    .filter(({ text, was }) => text !== was);
  const fit = all.filter(({ text }) => letters(text) <= maxLineLetters);
  const parts = Array.from({ length: Math.ceil(fit.length / maxCorrections) }, (_, i) =>
    fit.slice(i * maxCorrections, (i + 1) * maxCorrections),
  );
  return { parts, tooLong: all.length - fit.length };
}

// The lines

/** For each line whether name and picture stand at it: where another person begins, and again after a minute. */
export function beginsTurn(lines: Pick<TranscriptLine, "participant_id" | "start_ms">[]): boolean[] {
  let shown: Pick<TranscriptLine, "participant_id" | "start_ms"> | null = null;
  return lines.map((line) => {
    const goesOn = shown?.participant_id === line.participant_id && line.start_ms - shown.start_ms < 60_000;
    if (!goesOn) shown = line;
    return !goesOn;
  });
}

/** What could not be made into text, or null if nothing is missing. */
export function holesText(holes: Hole[], speakers: Speaker[]): string | null {
  if (holes.length === 0) return null;
  const nameOf = (id: string) => speakers.find((speaker) => speaker.participant_id === id)?.display_name ?? "";
  const each = holes.map(({ participant_id, start_ms, end_ms }) =>
    transcriptText.hole(nameOf(participant_id), formatDuration(start_ms), formatDuration(end_ms)),
  );
  return transcriptText.holes(each.join("、"));
}

// The row in the list of recordings

type Reader = {
  /** The host or a co-host. */
  controls: boolean;
  /** Whether this server makes transcripts. */
  hasService: boolean;
};

type RowOf = Pick<RecordingTexts, "transcript" | "summary">;

/** What the row says. Null if there is none for this person. */
export function rowText({ transcript, summary }: RowOf, { controls, hasService }: Reader): string | null {
  const { row } = transcriptText;
  switch (transcript.status) {
    case "none":
      return controls && hasService ? row.notMade : null;
    case "waiting":
      return row.waiting;
    case "working":
      return row.working(transcript.percent);
    case "failed":
      return controls ? row.failed : null;
  }
  const { lines, has_holes, making } = transcript;
  if (controls && making) {
    const { whole, state } = making;
    if (state.status === "waiting") return whole ? row.againWaiting : row.waiting;
    if (state.status === "working") return whole ? row.againWorking(state.percent) : row.partsWorking(state.percent);
    if (whole) return row.againFailed;
  }
  if (lines === 0) return has_holes ? row.nothingWritten : row.silent;
  return summary.status === "complete" ? row.linesAndSummary(lines) : row.lines(lines);
}

export type RowButton = "make" | "stop" | "open" | "save";

/** What can be pressed in the row, from left to right. Lines that are there can be saved, whatever is made beside them. */
export function rowButtons({ transcript }: Pick<RowOf, "transcript">, { controls, hasService }: Reader): RowButton[] {
  switch (transcript.status) {
    case "none":
      return controls && hasService ? ["make"] : [];
    case "waiting":
    case "working":
      return controls ? ["stop"] : [];
    case "failed":
      return controls ? ["open"] : [];
  }
  const { lines, making } = transcript;
  const canStop = controls && making !== null && making.state.status !== "failed";
  return ["open", ...(canStop ? ["stop" as const] : []), ...(lines > 0 ? ["save" as const] : [])];
}

// Why something has failed

type Failed = { reason: TextFailure; again_at: UnixMillis | null };

/** Whether each service of today is one that the host has set. */
type ByHost = Pick<RecordingTexts, "speech_by_host" | "summary_by_host">;

/** Why, with the name of the service that it is about, and with who can do something about it. */
export function reasonText(
  { reason, again_at }: Failed,
  about: "transcript" | "summary",
  services: TextServices | null,
  { speech_by_host, summary_by_host }: ByHost,
  now = Date.now(),
): string {
  const text = textFailureMessage;
  const service = about === "summary" ? services?.summary : services?.speech;
  const byHost = about === "summary" ? summary_by_host : speech_by_host;
  if (!service || reason === "no_service") {
    return about === "summary" ? text.no_summary_service : text.no_speech_service;
  }
  switch (reason) {
    case "service_refused":
      return text[byHost ? "host_refused" : reason](service.name);
    case "service_limit":
      return text[byHost ? "host_limit" : reason](service.name);
    case "service_changed":
      return text[byHost ? "host_changed" : reason];
    case "service_unavailable":
    case "declined":
      return text[reason](service.name);
    case "daily_limit":
      return again_at !== null && again_at > now ? text.daily_limit(dateAndTime(again_at, now)) : text.daily_limit_over;
    default:
      return text[reason];
  }
}

/**
 * What leads on from there: the same again, a new one with the dialog or the sentence before it, or nothing. For a new
 * transcript beside one that is there, "anew" stands in the menu of the view already.
 */
export const wayOn: Record<TextFailure, "again" | "anew" | null> = {
  service_refused: "again",
  service_limit: "again",
  service_unavailable: "again",
  service_changed: "anew",
  no_service: null,
  daily_limit: "again",
  files_missing: null,
  too_long: null,
  declined: "again",
  internal: "again",
};

// What goes to whom. Somebody who is not told of it cannot say no.

/** The name of a service that belongs to somebody else. */
const outside = (service: TextService | null | undefined) => (service?.outside ? service.name : null);

/** Out of the metadata of the media room, which says it before anything is recorded. Null if it names none. */
export function textServices(metadata: string): TextServices | null {
  try {
    const services = (JSON.parse(metadata) as Partial<RoomMetadata> | null)?.text_services;
    return typeof services?.speech?.name === "string" ? services : null;
  } catch {
    return null;
  }
}

/** What everybody is told who is recorded, or is about to be. Null if nothing leaves this server. */
export function toldSentence(services: TextServices | null): string | null {
  const speech = outside(services?.speech);
  const summary = outside(services?.summary);
  if (speech && summary) return toldText.both(speech, summary);
  if (speech) return toldText.onlySpeech(speech);
  return summary && toldText.onlySummary(summary);
}

/** Where the audio goes if a transcript is made. */
export const speechUse = ({ speech }: TextServices) =>
  speech.outside ? transcriptText.ask.sends(speech.name) : transcriptText.ask.staysHere;

/** Where the lines go if a summary is made. Null on a server that makes none. */
export const summaryUse = ({ summary }: TextServices) =>
  summary && (summary.outside ? summaryText.sends(summary.name) : summaryText.staysHere);

type Told = Pick<RecordingTexts, "told_speech" | "told_summary">;

/** What to know before the audio of this recording goes out, if not everybody in it was told. */
export const speechUntold = ({ told_speech }: Told, { speech }: TextServices) =>
  speech.outside && !told_speech ? transcriptText.ask.untold : null;

/** The same before its lines go out. */
export const linesUntold = ({ told_summary }: Told, { summary }: TextServices) =>
  summary?.outside && !told_summary ? summaryText.untold : null;

/** How far the clock here was ahead of UTC at that moment, in minutes: for the times in the file that is saved. */
export const utcOffset = (moment: UnixMillis) => 0 - Math.round(new Date(moment).getTimezoneOffset());
