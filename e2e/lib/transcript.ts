// What was said in a recording, as our server has it and as a page of the web client shows it, against what the synthetic
// people have said.
import assert from "node:assert/strict";
import type * as Playwright from "@playwright/test";
import type { RecordingSummary, Transcript } from "../../apps/web/src/generated/protocol.ts";
import { say } from "./finished.ts";
import { askServer, type Files } from "./meeting.ts";
import type { WebPerson } from "./people.ts";
import { voices } from "./services.ts";
import { until } from "./stack.ts";

/** What everybody is told who is recorded, or is about to be. */
export const toldOf = (speech: string, summary = "Anthropic") =>
  "録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、" +
  `外部のサービス（${speech}、${summary}）へ送られることがあります。`;

/** The names of both services, as people read them. */
type Names = [speech: string, summary: string];

/** What stands below the names of a recording in the list, about its transcript. */
export const stateOf = (row: Playwright.Locator): Promise<string> => row.locator("li .state").innerText();

/** Of a transcript with a summary, in the list. */
export const isWritten = /^要約と\d+件の発言$/;

/** From the list, with a summary. */
export async function makeTranscript(row: Playwright.Locator, services: Names, terms = "") {
  await row.getByRole("button", { name: "発言録を作る", exact: true }).click();
  await answer(row.page(), "発言録を作る", services, terms);
}

/** The same once more, from the page of the one that is there. */
export async function makeTranscriptAgain(page: Playwright.Page, services: Names, terms = "") {
  await page.locator(".transcript").getByRole("button", { name: "その他の操作" }).click();
  await page.getByRole("menuitem", { name: "発言録を作り直す" }).click();
  await answer(page, "発言録を作り直す", services, terms);
}

/** In the dialog, which has to name both services first. Whoever was recorded has been told of them. */
async function answer(page: Playwright.Page, title: string, services: Names, terms: string) {
  const dialog = page.getByRole("dialog", { name: title });
  const text = await dialog.innerText();
  for (const service of services) assert.ok(text.includes(`、${service}へ送ります。`), text);
  assert.doesNotMatch(text, /先に本人たちに確認してください/);
  await dialog.getByRole("textbox").fill(terms);
  await dialog.getByRole("button", { name: title.replace("発言録を", ""), exact: true }).click();
  await dialog.waitFor({ state: "hidden" });
}

/** As the server gives it to this person. */
export async function transcriptOf(person: WebPerson, { id }: RecordingSummary, room?: string): Promise<Transcript> {
  const answer = await askServer(person, "GET", `recordings/${id}/transcript`, undefined, room);
  assert.equal(answer.status(), 200);
  return (await answer.json()) as Transcript;
}

export type Line = { name: string; time: string; text: string };

/** Every line that a page shows, with the name above it and the time beside it. */
export function linesShown(page: Playwright.Page): Promise<Line[]> {
  return page.locator("[data-line]").evaluateAll((lines) => {
    let name = "";
    return lines.map((line) => {
      name = line.querySelector("b")?.textContent ?? name;
      const text = [...line.querySelector("p")!.childNodes].filter((part) => !(part instanceof HTMLElement && part.matches("small")));
      return {
        name,
        time: line.querySelector("time")!.textContent!,
        text: text.map((part) => part.textContent).join("").trim(),
      };
    });
  });
}

/** The same lines as the server has them. */
export function linesIn({ lines, speakers }: Transcript): Line[] {
  return lines.map(({ participant_id, start_ms, text }) => {
    const seconds = Math.floor(start_ms / 1000);
    return {
      name: speakers.find((speaker) => speaker.participant_id === participant_id)!.display_name,
      time: `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`,
      text,
    };
  });
}

type Stretch = [from: number, to: number];

/**
 * When somebody has talked, in seconds of the recording. `unsure` are parts of syllables that are too short for anybody
 * to say whether they are heard.
 */
export type Talk = { name: string; hertz: number; stretches: Stretch[]; unsure?: Stretch[]; within?: number };

/** A part of a syllable that is as long as this is heard, like the shortest whole one. */
const heardFrom = 0.06;

/**
 * From what a browser has sent. Whoever is silent for less than a second goes on talking. A syllable in which a silence
 * or the recording begins or ends is there as far as it is heard.
 */
export function talkOf(
  { name, hertz, said, cut }: Pick<WebPerson, "name" | "hertz" | "said" | "cut">,
  files: Pick<Files, "at" | "mixed">,
): Talk {
  const stretches: Stretch[] = [];
  const unsure: Stretch[] = [];
  const parts = [...said.map((syllable) => ({ ...syllable, isWhole: true })), ...cut.map((part) => ({ ...part, isWhole: false }))];
  for (const part of parts.toSorted((one, other) => one.from - other.from)) {
    const [begins, ends] = [files.at(part.from), files.at(part.to)];
    const [from, to] = [Math.max(0, begins), Math.min(ends, files.mixed.end)];
    if (to <= from) continue;
    const isWhole = part.isWhole && from === begins && to === ends;
    const last = stretches.at(-1);
    if (!isWhole && to - from < heardFrom) unsure.push([from, to]);
    else if (last && from - last[1] < 1) last[1] = to;
    else stretches.push([from, to]);
  }
  return { name, hertz, stretches, unsure };
}

/** Each second in which somebody has talked is there as its word, once, below their name and at its time. */
export function hasWords(transcript: Transcript, { name, hertz, stretches, unsure = [], within = 0.2 }: Talk) {
  const speakers = transcript.speakers.filter(({ display_name }) => display_name === name);
  assert.equal(speakers.length, 1, name);
  const lines = transcript.lines.filter(({ participant_id }) => participant_id === speakers[0]!.participant_id);
  const wordsOf = (some: typeof lines) => some.flatMap(({ text }) => text.match(/[^、。,. ]+/g) ?? []);
  const isNear = (line: (typeof lines)[number], second: number) => Math.abs(line.start_ms / 1000 - second) < within;
  const inside = new Set<number>();
  const alone = new Set(unsure);
  for (const [from, to] of stretches) {
    // What is heard of a short part goes on in the talk that is less than a second away, as in the ears of a service.
    const before = unsure.find((part) => part[1] <= from && from - part[1] < 1);
    const after = unsure.findLast((part) => part[0] >= to && part[0] - to < 1);
    for (const part of [before, after]) if (part) alone.delete(part);
    const [early, late] = [before?.[0] ?? from, after?.[1] ?? to];
    const here = lines.filter(({ start_ms }) => start_ms / 1000 > early - within && start_ms / 1000 < late);
    for (const { start_ms } of here) inside.add(start_ms);
    const words = wordsOf(here);
    say(`${name}, ${from.toFixed(2)} to ${to.toFixed(2)} s: ${words.length} words from ${(here[0]?.start_ms ?? NaN) / 1000} s on`);
    assert.ok(here[0] && (isNear(here[0], from) || isNear(here[0], early)), `the first words of ${name}`);
    assert.deepEqual(words, words.map((_, n) => voices[hertz]![n % 10]), `each word of ${name} once, in its order`);
    const begins = isNear(here[0], from) ? from : early;
    assert.ok(
      words.length > to - begins - 0.5 - within && words.length < late - begins + 0.5 + within,
      `a word of ${name} for each second from ${begins.toFixed(2)} to ${to.toFixed(2)} s, and not ${words.length}`,
    );
  }
  // A short part with nothing near it is a word if it is heard.
  for (const [from, to] of alone) {
    const here = lines.filter(({ start_ms }) => start_ms / 1000 > from - within && start_ms / 1000 < to + within);
    for (const { start_ms } of here) inside.add(start_ms);
    assert.deepEqual(wordsOf(here), here.length > 0 ? [voices[hertz]![0]] : [], `what ${name} began to say`);
  }
  const besides = lines.filter(({ start_ms }) => !inside.has(start_ms)).map(({ start_ms, text }) => `${start_ms / 1000} s: ${text}`);
  assert.deepEqual(besides, [], `${name} has said nothing else`);
}

/** Waits until the list says that transcript and summary are there. */
export async function isMade(row: Playwright.Locator, seconds = 30) {
  let state = "";
  await until("transcript and summary to be there", async () => isWritten.test((state = await stateOf(row))), seconds).catch(
    ({ message }) => assert.fail(`${message}, but it says "${state}"`),
  );
}
