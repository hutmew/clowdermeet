// What was said in a recording, on its page and in the side panel of a call: every state, what the host and the
// co-hosts can do about it, and who gets to see what. The ways that lead there are in recording.spec.ts and
// ended.spec.ts. The mock server asks no service for anything.
import type { Locator, Page } from "@playwright/test";
import type { RecordingAccess, RecordingId, RoomId, TextFailure, TextServices } from "../src/generated/protocol";
import { summaryText, textFailureMessage, tooOftenNoMail, transcriptText } from "../src/logic/messages";
import { maxTermsLetters } from "../src/logic/transcript";
import { violations } from "./axe";
import { createRoom, expect, join, openRecords, recordOnce, test } from "./fixtures";
import type { MockServer } from "./mock-server";
import { services, summaryOfTalk, talk, type Said } from "./mock-texts";

const { lines: ofLines, replace, ask, again, parts, stopFirst, stopAgain } = transcriptText;

/** None that a test has told anybody of. */
const others: TextServices = {
  speech: { name: "Microsoft Azure", outside: true },
  summary: { name: "Google", outside: true },
};

const button = (where: Page | Locator, name: string) => where.getByRole("button", { name, exact: true });
const press = (where: Page | Locator, name: string) => button(where, name).click();
/** All lines, or those that have this text. */
const lines = (page: Page, text?: string) => page.locator("[data-line]").filter({ hasText: text });
const search = (page: Page) => page.getByRole("searchbox", { name: ofLines.search });
const field = (page: Page) => page.getByRole("textbox", { name: ofLines.correct });
const dialog = (page: Page, name: string) => page.getByRole("dialog", { name, exact: true });
const summary = (page: Page) => page.locator(".summary");
/** There is another one of this name for the call. */
const more = (page: Page) => button(page.locator(".transcript"), transcriptText.more);
const toast = (page: Page) => page.locator("#toast");

type Recorded = { room: RoomId; recording: RecordingId; address: string; link: string };

/** A meeting of whoever is on this page, with a recording that is over. */
async function record(host: Page, mock: MockServer, access?: RecordingAccess): Promise<Recorded> {
  await mock.useServices(services);
  const link = await createRoom(host, { access, invited: ["C"] });
  const room = mock.lastRoomId;
  const recording = await recordOnce(host, room);
  return { room, recording, link, address: `/meetings/${room}/recordings/${recording}` };
}

/** The page of the transcript, with a clock that can be put forward. */
async function open(page: Page, { address }: Recorded) {
  await page.clock.install();
  await page.goto(address);
  await expect(page.getByRole("heading", { level: 1, name: transcriptText.title })).toBeVisible();
}

/** What the page does every few seconds, now: it asks how everything stands. */
async function look(page: Page) {
  const answer = page.waitForResponse((response) => response.url().endsWith("/recordings"));
  await page.clock.fastForward(5_000);
  await answer;
}

/** With whatever the dialog begins with. */
async function make(page: Page) {
  await press(page, transcriptText.make);
  await press(dialog(page, transcriptText.make), transcriptText.makeIt);
  await expect(dialog(page, transcriptText.make)).toHaveCount(0);
}

async function choose(page: Page, entry: string) {
  await more(page).click();
  await page.getByRole("menuitem", { name: entry }).click();
}

// How far it is

test("a transcript is waited for, made, stopped and there, and each state says so", async ({ person, mock }) => {
  const host = await person("A");
  const main = host.getByRole("main");
  await open(host, await record(host, mock));
  await expect(main).toContainText(transcriptText.none);
  // There is nothing to save, to delete or to correct.
  await expect(more(host)).toHaveCount(0);
  await expect(host.getByRole("link", { name: transcriptText.saveThis })).toHaveCount(0);

  await make(host);
  await expect(main).toContainText(transcriptText.waiting + transcriptText.goesOn);
  mock.texts.work(40);
  await look(host);
  await expect(main).toContainText(transcriptText.working(40) + transcriptText.goesOn);

  await press(host, transcriptText.stop);
  await expect(dialog(host, stopFirst.question)).toContainText(stopFirst.text);
  await press(dialog(host, stopFirst.question), transcriptText.cancel);
  await expect(button(host, transcriptText.stop)).toBeFocused();
  await look(host);
  await expect(main).toContainText(transcriptText.working(40));
  await press(host, transcriptText.stop);
  await press(host, stopFirst.confirm);
  await expect(main).toContainText(transcriptText.none);
  // The button that had the focus is gone, and this one is in its place.
  await expect(button(host, transcriptText.make)).toBeFocused();

  await make(host);
  mock.texts.finish();
  await look(host);
  await expect(lines(host)).toHaveCount(talk.length);
  await expect(main).toContainText(transcriptText.byAi);
  await expect(host.getByRole("link", { name: transcriptText.saveThis })).toHaveAttribute(
    "href",
    /^\/api\/recordings\/[^/]+\/transcript\.txt\?utc_offset=-?\d+$/,
  );
  await expect(summary(host)).toContainText(summaryText.working);
  mock.texts.finishSummary();
  await look(host);
  await expect(summary(host)).toContainText(summaryOfTalk.overview);

  // Nobody has spoken.
  await choose(host, transcriptText.delete.open);
  await press(host, transcriptText.delete.confirm);
  await expect(toast(host)).toHaveText(transcriptText.delete.done);
  await press(host, transcriptText.make);
  await press(dialog(host, transcriptText.make), transcriptText.makeIt);
  mock.texts.finish({ said: [] });
  await look(host);
  await press(host, transcriptText.openThis);
  await expect(main).toContainText(transcriptText.silent);
  await expect(main).not.toContainText(transcriptText.byAi);
  await expect(search(host)).toHaveCount(0);
  await expect(host.getByRole("link", { name: transcriptText.saveThis })).toHaveCount(0);
  await more(host).click();
  await expect(host.getByRole("menuitem")).toHaveText([transcriptText.makeAgain, transcriptText.delete.open]);
});

test("a transcript that failed says why, and offers what leads on from there", async ({ person, mock }) => {
  const host = await person("A");
  const main = host.getByRole("main");
  await open(host, await record(host, mock));
  const { speech } = services;
  const text = textFailureMessage;
  const cases: [TextFailure, string | RegExp][] = [
    ["service_refused", text.service_refused(speech.name)],
    ["service_limit", text.service_limit(speech.name)],
    ["service_unavailable", text.service_unavailable(speech.name)],
    ["internal", text.internal],
    ["daily_limit", /このサーバーで1日に作れる量に達しました。(\d+年)?\d+月\d+日　\d+:\d\dを過ぎてから、もう一度お試しください。/],
  ];
  await make(host);
  for (const [reason, said] of cases) {
    mock.texts.fail(reason, { again_at: Date.now() + 3_600_000 });
    await look(host);
    await expect(main.getByRole("alert")).toHaveText(said);
    await expect(button(host, transcriptText.delete.open)).toBeVisible();
    await press(host, transcriptText.tryAgain);
    await expect(main).toContainText(transcriptText.waiting);
  }
  // With a key of the host it is the host who has to look at it. Nobody else could do anything there.
  mock.texts.byHost = true;
  mock.texts.fail("service_refused");
  await look(host);
  await expect(main.getByRole("alert")).toHaveText(text.host_refused(speech.name));
  await press(host, transcriptText.tryAgain);
  await expect(main).toContainText(transcriptText.waiting);
  mock.texts.byHost = false;
  mock.texts.fail("files_missing");
  await look(host);
  await expect(main.getByRole("alert")).toHaveText(text.files_missing);
  await expect(button(host, transcriptText.tryAgain)).toHaveCount(0);
  await expect(button(host, transcriptText.make)).toHaveCount(0);

  // Another service begins anew, after the dialog has named it. Nothing that anybody could read is lost by that.
  await mock.useServices(others);
  await look(host);
  await expect(main.getByRole("alert")).toHaveText(text.service_changed);
  await expect(button(host, transcriptText.tryAgain)).toHaveCount(0);
  await press(host, transcriptText.make);
  await expect(dialog(host, transcriptText.make)).toContainText("Microsoft Azureへ送ります。");
  await expect(dialog(host, transcriptText.make)).not.toContainText(ask.replaces);
  await press(dialog(host, transcriptText.make), transcriptText.makeIt);
  await expect(main).toContainText(transcriptText.waiting);
  expect(mock.texts.orders.at(-1)!.asked).toMatchObject({ replace: true, shown: others });

  // A server without one can only take away what is there.
  await mock.useServices(null);
  await look(host);
  await expect(main.getByRole("alert")).toHaveText(text.no_speech_service);
  await expect(main.getByRole("button")).toHaveText([transcriptText.back, transcriptText.delete.open]);
  await press(host, transcriptText.delete.open);
  await expect(host.getByRole("dialog").locator(".said")).toHaveText(transcriptText.delete.text);
  await press(host, transcriptText.delete.confirm);
  await expect(host.getByRole("heading", { level: 1, name: "録画一覧" })).toBeVisible();
});

test("a text that cannot be loaded says so, comes by itself later, and can be asked for at once", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  mock.texts.put();
  const text = "**/transcript";
  await host.route(text, (route) => route.abort());
  await open(host, recorded);
  await expect(host.getByRole("alert")).toHaveText(transcriptText.loadFailed);
  await press(host, transcriptText.reload);
  await expect(host.getByRole("alert")).toHaveText(transcriptText.loadFailed);
  await host.unroute(text);
  await press(host, transcriptText.reload);
  await expect(lines(host)).toHaveCount(talk.length);

  await host.route(text, (route) => route.abort());
  await host.reload();
  await expect(host.getByRole("alert")).toHaveText(transcriptText.loadFailed);
  await host.unroute(text);
  await look(host);
  await expect(lines(host)).toHaveCount(talk.length);
  // What is there stays there if the next one does not come.
  await host.route(text, (route) => route.abort());
  mock.texts.correct(recorded.recording, { lines: [{ id: 1, was: talk[0]![2], text: "別の始まりです。" }] });
  await look(host);
  await expect(lines(host)).toHaveCount(talk.length);
  await host.unroute(text);
  await look(host);
  await expect(lines(host).first()).toContainText("別の始まりです。");
});

// The dialog

test("the dialog refuses each wrong term, keeps the right ones for the meeting, and sends what it shows", async ({ person, mock }) => {
  const host = await person("A");
  await open(host, await record(host, mock));
  await press(host, transcriptText.make);
  const form = dialog(host, transcriptText.make);
  const terms = form.getByRole("textbox", { name: ask.terms });
  await expect(form).toContainText(ask.about + ask.sends("ElevenLabs"));
  await expect(form).toContainText(transcriptText.goesOn);
  // Everybody was told of both.
  await expect(form).not.toContainText(ask.untold);
  await expect(form).not.toContainText(summaryText.untold);

  const wrong: [string, string][] = [
    [Array.from({ length: 81 }, (_, i) => `言葉${i}`).join("\n"), transcriptText.terms.tooMany],
    ["あ".repeat(51), transcriptText.terms.tooLong],
    ["one two three four five six", transcriptText.terms.tooManyWords],
    ["<b>", transcriptText.terms.wrongSign],
  ];
  for (const [typed, problem] of wrong) {
    await terms.fill(typed);
    await press(form, transcriptText.makeIt);
    await expect(form.getByRole("alert")).toHaveText(problem);
    await expect(terms).toBeFocused();
  }
  // A paste of any length would hold up the page. What is left of this one is still too much for the server.
  await terms.fill("配色ノート\n".repeat(20_000));
  expect((await terms.inputValue()).length).toBeLessThanOrEqual(maxTermsLetters);
  await terms.fill(Array.from({ length: 20_000 }, (_, i) => `言葉${i}`).join("\n"));
  expect((await terms.inputValue()).length).toBe(maxTermsLetters);
  await press(form, transcriptText.makeIt);
  await expect(form.getByRole("alert")).toHaveText(transcriptText.terms.tooMany);
  // It is taken back as soon as it is right.
  await terms.fill("  配色ノート \n\n見本");
  await expect(form.getByRole("alert")).toHaveCount(0);
  expect(mock.texts.orders).toEqual([]);

  const tick = form.getByRole("checkbox", { name: ask.summaryToo });
  await expect(tick).toBeChecked();
  await expect(tick).toHaveAccessibleDescription(summaryText.sends("Anthropic"));
  await tick.uncheck();
  await press(form, transcriptText.makeIt);
  await expect(form).toHaveCount(0);
  expect(mock.texts.orders.map(({ asked }) => asked)).toEqual([
    { terms: ["配色ノート", "見本"], summary: false, replace: false, shown: services },
  ]);

  // The next one of this meeting begins with them, and with the tick again.
  mock.texts.finish();
  await look(host);
  await choose(host, transcriptText.makeAgain);
  const next = dialog(host, transcriptText.makeAgain);
  await expect(next.getByRole("textbox", { name: ask.terms })).toHaveValue("配色ノート\n見本");
  await expect(next.getByRole("checkbox")).toBeChecked();
  await expect(next).toContainText(ask.replaces);
  // A press beside it loses nothing.
  await host.mouse.click(5, 5);
  await expect(next).toBeVisible();
  await press(next, transcriptText.makeAgainIt);
  await expect(host.getByRole("main")).toContainText(again.waiting + again.keeps);
  expect(mock.texts.orders.at(-1)!.asked).toMatchObject({ summary: true, replace: true });
});

test("whoever was not told is asked for first, and what stays on this server needs no word", async ({ person, mock }) => {
  const host = await person("A");
  await open(host, await record(host, mock));
  const form = dialog(host, transcriptText.make);
  const reopen = async () => {
    await look(host);
    await press(host, transcriptText.make);
  };
  mock.texts.tell(null);
  await reopen();
  await expect(form.getByRole("status")).toHaveText([ask.untold]);
  await press(form, transcriptText.cancel);

  // They knew where the audio goes, but not where the lines go.
  mock.texts.tell({ ...services, summary: null });
  await reopen();
  await expect(form.getByRole("status")).toHaveText([summaryText.untold]);
  await form.getByRole("checkbox").uncheck();
  await expect(form.getByRole("status")).toHaveCount(0);
  await press(form, transcriptText.cancel);

  await mock.useServices({ speech: { name: "whisper", outside: false }, summary: null });
  await reopen();
  await expect(form).toContainText(ask.about + ask.staysHere);
  await expect(form).not.toContainText("whisper");
  await expect(form.getByRole("status")).toHaveCount(0);
  await expect(form.getByRole("checkbox")).toHaveCount(0);
  await press(form, transcriptText.makeIt);
  await expect(form).toHaveCount(0);
  expect(mock.texts.orders.at(-1)!.asked).toMatchObject({ summary: false });
});

test("in a low window nobody comes to the button before what is sent, and to whom", async ({ person, mock }) => {
  const host = await person("A");
  await host.setViewportSize({ width: 320, height: 640 });
  await open(host, await record(host, mock));
  await press(host, transcriptText.make);
  const form = dialog(host, transcriptText.make);
  const send = button(form, transcriptText.makeIt);
  await expect(form.getByRole("textbox")).toBeEnabled();
  await expect(form.getByText(ask.about)).toBeInViewport({ ratio: 1 });
  await expect(send).not.toBeInViewport();
  await send.scrollIntoViewIfNeeded();
  await expect(send).toBeInViewport({ ratio: 1 });
  await expect(form.getByText(summaryText.sends("Anthropic"))).toBeInViewport({ ratio: 1 });
});

test("nothing goes to a service that the dialog has not named, also if it changes while it is open", async ({ person, mock }) => {
  const host = await person("A");
  await open(host, await record(host, mock));
  await press(host, transcriptText.make);
  const form = dialog(host, transcriptText.make);
  await form.getByRole("textbox", { name: ask.terms }).fill("配色ノート");
  await mock.useServices(others);
  // The page knows of it by now. The dialog does not change below the hand of whoever reads it.
  await look(host);
  await expect(form).toContainText(ask.sends("ElevenLabs"));
  await press(form, transcriptText.makeIt);
  await expect(form.getByRole("alert")).toHaveText(ask.otherServices);
  expect(mock.texts.orders).toEqual([]);
  await expect(form).toContainText(ask.sends("Microsoft Azure"));
  await expect(form.getByRole("checkbox")).toHaveAccessibleDescription(summaryText.sends("Google"));
  // Nobody in the recording has heard of the new one.
  await expect(form.getByRole("status")).toHaveText([ask.untold]);
  await expect(form.getByRole("textbox", { name: ask.terms })).toHaveValue("配色ノート");
  await press(form, transcriptText.makeIt);
  await expect(form).toHaveCount(0);
  expect(mock.texts.orders.map(({ asked }) => asked)).toEqual([
    { terms: ["配色ノート"], summary: true, replace: false, shown: others },
  ]);

  // The same where no dialog stands before it.
  mock.texts.fail("service_unavailable");
  await look(host);
  await mock.useServices({ ...others, summary: services.summary });
  await press(host, transcriptText.tryAgain);
  await expect(host.getByRole("main").getByRole("alert").last()).toHaveText(ask.otherServices);
  expect(mock.texts.orders).toHaveLength(1);
});

test("the dialog says when somebody else was quicker, when it is too often, and when nothing answers", async ({ person, mock }) => {
  const host = await person("A");
  const { room, recording, ...recorded } = await record(host, mock);
  mock.texts.make(room, recording, { terms: ["配色ノート"], summary: false, replace: false, shown: services });
  mock.texts.remove(recording);
  const text = "**/transcript";
  await host.route(text, (route) => route.abort());
  await open(host, { room, recording, ...recorded });
  await press(host, transcriptText.make);
  const form = dialog(host, transcriptText.make);
  const terms = form.getByRole("textbox", { name: ask.terms });
  // An empty field would take from the meeting what it has kept.
  await expect(form.getByRole("alert")).toHaveText(/^サーバーに接続できません。/);
  await expect(terms).toBeDisabled();
  await host.unroute(text);
  await press(form, transcriptText.makeIt);
  await expect(terms).toHaveValue("配色ノート");
  await expect(form.getByRole("alert")).toHaveCount(0);
  expect(mock.texts.orders).toHaveLength(1);

  mock.texts.tooOften = 1800;
  await press(form, transcriptText.makeIt);
  await expect(form.getByRole("alert")).toHaveText(tooOftenNoMail.hour);
  mock.texts.tooOften = null;
  mock.texts.make(room, recording, { terms: [], summary: false, replace: false, shown: services });
  await press(form, transcriptText.makeIt);
  await expect(form.getByRole("alert")).toHaveText(ask.others);
  await expect(button(form, transcriptText.makeIt)).toHaveAttribute("aria-disabled", "true");
  await press(form, transcriptText.cancel);
  await expect(host.getByRole("main")).toContainText(transcriptText.waiting);
  expect(mock.texts.orders).toHaveLength(2);
});

// The lines

test("a line is corrected, given up, emptied, and not written over by accident", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  mock.texts.put();
  const sent: string[] = [];
  host.on("request", (request) => request.method() === "PUT" && sent.push(request.url()));
  await open(host, recorded);
  const [, second, third] = talk.map(([, , text]) => text) as [string, string, string];
  const pen = (text: string) => button(lines(host, text), ofLines.correct);

  await pen(third).click();
  await expect(field(host)).toBeFocused();
  await expect(field(host)).toHaveValue(third);
  await expect(field(host)).toHaveAccessibleDescription(ofLines.emptyHint);
  // Nothing was changed, so there is nothing to save.
  await field(host).press("Enter");
  await expect(field(host)).toHaveCount(0);
  await expect(pen(third)).toBeFocused();
  expect(sent).toEqual([]);

  await pen(third).press("Enter");
  await field(host).fill("別の話です。");
  // Another pen does not take away what somebody has typed.
  await pen(second).click();
  await expect(field(host)).toHaveValue("別の話です。");
  await expect(field(host)).toBeFocused();
  await press(host, transcriptText.cancel);
  await expect(pen(third)).toBeFocused();
  await pen(third).press("Enter");
  await field(host).fill("別の話です。");
  await field(host).press("Escape");
  await expect(lines(host, third)).toHaveCount(1);
  expect(sent).toEqual([]);

  await pen(third).press("Enter");
  await field(host).fill("  今日は配色について話します。 ");
  await press(host, ofLines.save);
  await expect(lines(host, "今日は配色について話します。")).toContainText(ofLines.corrected);
  await expect(pen("今日は配色について話します。")).toBeFocused();
  // Only this one.
  await expect(host.locator(".corrected")).toHaveCount(1);

  // Without a text it goes, and the focus to the next one.
  await pen(second).click();
  await field(host).fill("");
  await field(host).press("Enter");
  await expect(lines(host, second)).toHaveCount(0);
  await expect(lines(host)).toHaveCount(talk.length - 1);
  await expect(pen("今日は配色について話します。")).toBeFocused();
  await look(host);
  await expect(lines(host)).toHaveCount(talk.length - 1);

  // It may not work. Then nothing of it is lost.
  await host.route("**/transcript/lines", (route) => route.abort());
  await pen("今日は配色について話します。").click();
  await field(host).fill("もう一度直します。");
  await field(host).press("Enter");
  await expect(lines(host).getByRole("alert")).toHaveText(/^サーバーに接続できません。/);
  await expect(field(host)).toHaveValue("もう一度直します。");
  await expect(field(host)).toBeFocused();
  await host.unroute("**/transcript/lines");
  await field(host).press("Enter");
  await expect(lines(host, "もう一度直します。")).toHaveCount(1);
  await expect(field(host)).toHaveCount(0);
});

test("whoever is late with a line reads what stands there now, and can still write over it", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  mock.texts.put();
  await open(host, recorded);
  const third = talk[2]![2];
  const change = (was: string, text: string) => mock.texts.correct(recorded.recording, { lines: [{ id: 3, was, text }] });

  await button(lines(host, third), ofLines.correct).click();
  await field(host).fill("わたしの文です。");
  change(third, "ほかの人の文です。");
  await press(host, ofLines.save);
  const late = lines(host).getByRole("alert");
  await expect(late).toHaveText(ofLines.late("ほかの人の文です。"));
  await expect(field(host)).toHaveValue("わたしの文です。");
  await expect(field(host)).toBeFocused();

  // Once more, and this time the list is the first to know. Nothing moves below the hand of whoever types.
  await field(host).evaluate((area: HTMLTextAreaElement) => area.setSelectionRange(0, 0));
  change("ほかの人の文です。", "三つ目の文です。");
  await look(host);
  await expect(late).toHaveText(ofLines.late("三つ目の文です。"));
  await host.keyboard.type("やはり");
  await expect(field(host)).toHaveValue("やはりわたしの文です。");
  await field(host).press("Enter");
  await expect(field(host)).toHaveCount(0);
  await expect(lines(host, "やはりわたしの文です。")).toHaveCount(1);

  // One that somebody has emptied takes the field with it.
  await button(lines(host, "やはりわたしの文です。"), ofLines.correct).click();
  change("やはりわたしの文です。", "");
  await look(host);
  await expect(field(host)).toHaveCount(0);
  await expect(lines(host)).toHaveCount(talk.length - 1);
  await expect(button(lines(host).nth(2), ofLines.correct)).toBeFocused();
});

test("a word is looked for, seen among the other lines, and replaced wherever it was found", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  const long = `ノート${"あ".repeat(497)}`;
  const said: Said[] = [
    ["司会", 1, "配色ノートを持ってきました。"],
    ["参加者C", 5, "ﾉｰﾄは、ここにあります。"],
    ["参加者C", 8, "色は三つです。"],
    ["司会", 12, "では、ノートの最初から見ましょう。"],
    ["参加者C", 20, long],
    ["司会", 25, "ここまでにします。"],
  ];
  mock.texts.put({ said });
  await open(host, recorded);
  const status = host.getByRole("main").getByRole("status");
  await search(host).fill("色 は");
  await expect(status).toHaveText(ofLines.found(1));
  await search(host).fill("そら");
  await expect(status).toHaveText(ofLines.notFound);
  await expect(lines(host)).toHaveCount(0);
  await expect(button(host, replace.open)).toHaveCount(0);

  await search(host).fill("ノート");
  await expect(status).toHaveText(ofLines.found(4));
  await expect(host.locator("mark")).toHaveText(["ノート", "ﾉｰﾄ", "ノート", "ノート"]);
  // Each of them has its name, whoever has spoken before.
  await expect(lines(host).locator("b")).toHaveText(["司会", "参加者C", "司会", "参加者C"]);
  // A line that is open stays there, whatever is looked for.
  await button(lines(host, "では、"), ofLines.correct).click();
  await search(host).fill("ここまで");
  await expect(lines(host)).toHaveCount(2);
  await search(host).press("Escape");
  await expect(field(host)).toHaveCount(0);
  await search(host).fill("ノート");

  await button(lines(host, "では、"), ofLines.around).click();
  await expect(search(host)).toHaveValue("");
  await expect(lines(host)).toHaveCount(said.length);
  await expect(lines(host, "では、")).toBeFocused();
  await expect(lines(host, "では、")).toBeInViewport();

  await search(host).fill("ノート");
  await press(host, replace.open);
  const by = host.getByRole("textbox", { name: replace.field });
  await expect(by).toBeFocused();
  await expect(by).toHaveAccessibleDescription(replace.hint);
  await expect(button(host, replace.confirm(4))).toBeDisabled();
  await by.fill("スケッチブック");
  // Somebody else is quicker with one of them, and another one would get too long.
  mock.texts.correct(recorded.recording, { lines: [{ id: 4, was: said[3]![2], text: "ノートを見ましょう。" }] });
  await press(host, replace.confirm(4));
  await expect(toast(host)).toHaveText(replace.done(2) + replace.notDone(2));
  await expect(by).toHaveCount(0);
  await expect(search(host)).toBeFocused();
  // What is left is still found.
  await expect(status).toHaveText(ofLines.found(2));
  await expect(lines(host).locator("p")).toHaveText(["ノートを見ましょう。 修正済み", long]);
  await search(host).fill("");
  await expect(lines(host).locator("p").nth(0)).toHaveText("配色スケッチブックを持ってきました。 修正済み");
  await expect(lines(host).locator("p").nth(1)).toHaveText("スケッチブックは、ここにあります。 修正済み");
});

test("Escape does one thing after the other, and the panel of a call closes last", async ({ person, mock }) => {
  const host = await person("A");
  const { link } = await record(host, mock);
  mock.texts.put({ summary: summaryOfTalk });
  await join(host, link, "司会");
  await openRecords(host);
  await press(host, transcriptText.openThis);
  const panel = host.getByRole("region", { name: transcriptText.title });
  const escape = () => host.keyboard.press("Escape");
  await expect(panel.getByRole("heading", { name: transcriptText.title })).toBeFocused();

  // 2 is a layout of the call outside a field.
  await search(host).fill("では");
  await search(host).pressSequentially("2");
  await expect(search(host)).toHaveValue("では2");
  await expect(host.locator(".view-grid")).toHaveCount(1);
  await search(host).fill("配色");
  // While a word is composed the key belongs to that.
  const keys = await host.context().newCDPSession(host);
  await keys.send("Input.imeSetComposition", { text: "の", selectionStart: 1, selectionEnd: 1 });
  await keys.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Escape", code: "Escape" });
  await expect(search(host)).toHaveValue("配色の");
  await keys.send("Input.imeSetComposition", { text: "", selectionStart: 0, selectionEnd: 0 });
  await expect(search(host)).toHaveValue("配色");

  await press(host, replace.open);
  await more(host).click();
  await escape();
  await expect(host.getByRole("menu")).toHaveCount(0);
  await expect(host.getByRole("textbox", { name: replace.field })).toBeVisible();
  await press(host, summaryText.delete.open);
  await escape();
  await expect(host.getByRole("dialog")).toHaveCount(0);
  await host.getByRole("textbox", { name: replace.field }).focus();
  await escape();
  await expect(host.getByRole("textbox", { name: replace.field })).toHaveCount(0);
  await expect(search(host)).toHaveValue("配色");
  await expect(search(host)).toBeFocused();

  await press(host, ofLines.correct);
  await field(host).fill("書きかけの文です。");
  // Safari tells of a key that belongs to the word that is being composed with this number and nothing else.
  const composed = { key: "Escape", keyCode: 229, bubbles: true, cancelable: true };
  for (const where of [field(host), search(host)]) {
    await where.dispatchEvent("keydown", composed);
    // It would be gone by the next picture.
    await host.evaluate(() => new Promise((next) => requestAnimationFrame(next)));
    await expect(panel).toBeVisible();
    await expect(field(host)).toHaveValue("書きかけの文です。");
    await expect(search(host)).toHaveValue("配色");
  }
  // Also when the focus is on something else.
  await button(host, ofLines.save).focus();
  await escape();
  await expect(field(host)).toHaveCount(0);
  await expect(search(host)).toHaveValue("配色");
  await escape();
  await expect(search(host)).toHaveValue("");
  await expect(panel).toBeVisible();
  await escape();
  await expect(panel).toHaveCount(0);
});

test("thousands of lines are searched, and one far down is brought into view", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  const said = Array.from({ length: 3000 }, (_, i): Said => [
    i % 5 < 3 ? "司会" : "参加者C",
    i / 50,
    `${i}番目の発言です。${"長い話もあります。".repeat(i % 4)}`,
  ]);
  mock.texts.put({ said });
  await open(host, recorded);
  await expect(lines(host)).toHaveCount(3000);
  await search(host).pressSequentially("1712番目");
  await expect(lines(host)).toHaveCount(1);
  await press(host, ofLines.around);
  const line = lines(host, "1712番目");
  await expect(lines(host)).toHaveCount(3000);
  await expect(line).toBeFocused();
  await expect(line).toBeInViewport({ ratio: 1 });
  const middle = await line.evaluate((element) => {
    const { top, bottom } = element.getBoundingClientRect();
    return (top + bottom) / 2 / innerHeight;
  });
  expect(middle).toBeGreaterThan(0.25);
  expect(middle).toBeLessThan(0.75);
  // It stays there, also when the next list comes.
  await look(host);
  await expect(line).toBeInViewport({ ratio: 1 });
});

// Playing

test("a press on a time plays the mix from there, and the line that is heard is marked", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  const said = Array.from({ length: 50 }, (_, i): Said => [i % 7 < 4 ? "司会" : "参加者C", 1 + i, `${i + 1}秒の発言です。`]);
  mock.texts.put({ said, summary: { ...summaryOfTalk, topics: [{ title: "色", text: "", start_ms: 21_000 }] } });
  await host.goto(recorded.address);
  const audio = host.locator("audio");
  const played = host.locator("[data-played]");
  const second = () => audio.evaluate(({ currentTime, paused }: HTMLAudioElement) => (paused ? -1 : currentTime));
  await expect(lines(host)).toHaveCount(50);
  await expect(audio).toHaveCount(0);

  // Far down, and before anything else was played.
  await press(lines(host, "46秒の発言"), ofLines.playFrom("46秒"));
  await expect(played).toContainText("46秒の発言です。");
  await expect(played.locator(".sound")).toHaveCount(1);
  await expect.poll(second).toBeGreaterThan(45.6);
  expect(await second()).toBeLessThan(50);
  const player = host.getByRole("group", { name: "全員の音声（ミックス）" });
  await expect(player).toBeInViewport({ ratio: 1 });
  // It goes on with what is heard.
  await expect(played).toContainText("47秒の発言です。");

  await press(player, "再生を一時停止");
  await expect(played.locator(".sound")).toHaveCount(0);
  await expect(played).toHaveCount(1);
  // From the summary too, and with the same player.
  await button(summary(host), ofLines.playFrom("21秒")).first().click();
  await expect(played).toContainText("21秒の発言です。");
  await expect.poll(second).toBeGreaterThan(20.6);
  expect(await second()).toBeLessThan(25);
  await expect(audio).toHaveCount(1);
  await expect(player).toBeInViewport({ ratio: 1 });
});

test("without the mix the times are plain text", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  mock.texts.put({ summary: summaryOfTalk });
  await host.route("**/recordings", async (route) => {
    const answer = await route.fetch();
    const list = (await answer.json()) as { recordings: { files: { kind: { type: string } }[] }[] };
    for (const one of list.recordings) one.files = one.files.filter(({ kind }) => kind.type !== "mixed_audio");
    await route.fulfill({ response: answer, json: list });
  });
  await open(host, recorded);
  await expect(lines(host)).toHaveCount(talk.length);
  await expect(lines(host).locator("time")).toHaveText(["0:01", "0:04", "0:08", "0:14", "0:21"]);
  await expect(summary(host)).toContainText("0:14");
  await expect(host.getByRole("button", { name: /から再生$/ })).toHaveCount(0);
});

// Another one beside it

test("a new one is made beside the old one, which people go on reading", async ({ person, mock }) => {
  const [host, reader] = [await person("A"), await person("C")];
  const recorded = await record(host, mock, "everyone");
  mock.texts.put({ summary: summaryOfTalk });
  for (const page of [host, reader]) await open(page, recorded);
  const main = host.getByRole("main");
  const pens = button(host, ofLines.correct);
  await expect(pens).toHaveCount(talk.length);
  await button(lines(host, talk[2]![2]), ofLines.correct).click();
  await field(host).fill("直しかけの文です。");
  await search(reader).fill("配色");

  await choose(host, transcriptText.makeAgain);
  await press(dialog(host, transcriptText.makeAgain), transcriptText.makeAgainIt);
  await expect(main).toContainText(again.waiting + again.keeps);
  // All of this would be gone a minute later. What somebody has typed stays as long as its line does.
  await expect(pens).toHaveCount(0);
  await expect(button(host, summaryText.makeAgain)).toHaveCount(0);
  await expect(field(host)).toHaveValue("直しかけの文です。");
  await field(host).press("Enter");
  await expect(lines(host).getByRole("alert")).toHaveText(/^今はこの操作ができません。/);
  await search(host).fill("配色");
  await expect(button(host, replace.open)).toHaveCount(0);
  await search(host).fill("");
  await more(host).click();
  await expect(host.getByRole("menuitem")).toHaveText([transcriptText.delete.open]);
  await host.keyboard.press("Escape");

  mock.texts.work(40);
  for (const page of [host, reader]) await look(page);
  await expect(main).toContainText(again.working(40) + again.keeps);
  await expect(reader.getByRole("main")).not.toContainText("作り直し");
  await expect(lines(reader)).toHaveCount(1);

  mock.texts.fail("service_limit");
  await look(host);
  await expect(main.getByRole("alert").first()).toHaveText(again.failed + textFailureMessage.service_limit("ElevenLabs"));
  await expect(pens).toHaveCount(talk.length - 1);
  await press(host, transcriptText.tryAgain);
  await expect(main).toContainText(again.waiting);
  await press(host, transcriptText.stop);
  await expect(dialog(host, stopAgain.question)).toContainText(stopFirst.text + stopAgain.text);
  await press(host, stopAgain.confirm);
  await expect(main).not.toContainText(again.waiting);
  await expect(lines(host)).toHaveCount(talk.length);

  await choose(host, transcriptText.makeAgain);
  await press(dialog(host, transcriptText.makeAgain), transcriptText.makeAgainIt);
  mock.texts.fail("internal");
  await look(host);
  await press(host, again.keep);
  await expect(main).not.toContainText(again.failed);

  // The new one takes its place while somebody reads.
  await choose(host, transcriptText.makeAgain);
  await press(dialog(host, transcriptText.makeAgain), transcriptText.makeAgainIt);
  // The line that somebody has opened has a namesake there, which is another one.
  const said: Said[] = [["参加者C", 3, "新しい配色の話です。"], ["司会", 9, "そうですね。"], ["司会", 15, "では、始めます。"]];
  mock.texts.finish({ said });
  await search(reader).focus();
  for (const page of [host, reader]) await look(page);
  await expect(lines(reader)).toHaveCount(1);
  await expect(lines(reader)).toContainText("新しい配色の話です。");
  await expect(search(reader)).toBeFocused();
  await expect(lines(host)).toHaveCount(said.length);
  await expect(field(host)).toHaveCount(0);
  // The summary was of the old one, and the next is on its way.
  await expect(summary(host)).toContainText(summaryText.working);
  await expect(summary(host)).not.toContainText(summaryOfTalk.overview);
});

test("what is missing is said, tried again, and stopped without a question", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  const main = host.getByRole("main");
  mock.texts.put({ missing: [["司会", 30, 41], ["参加者C", 50, 58]] });
  await open(host, recorded);
  const holes = transcriptText.holes("司会 0:30〜0:41、参加者C 0:50〜0:58");
  await expect(main).toContainText(holes);
  await press(host, transcriptText.tryAgain);
  await expect(main).toContainText(parts.waiting);
  // Everything that is there stays, so correcting goes on.
  await expect(button(host, ofLines.correct)).toHaveCount(talk.length);
  await expect(button(host, transcriptText.tryAgain)).toHaveCount(0);
  await expect(main).toContainText(holes);
  mock.texts.work(70);
  await look(host);
  await expect(main).toContainText(parts.working(70));
  await press(host, transcriptText.stop);
  await expect(main).not.toContainText(parts.working(70));
  await expect(host.getByRole("dialog")).toHaveCount(0);

  await press(host, transcriptText.tryAgain);
  mock.texts.fail("service_unavailable");
  await look(host);
  const { service_unavailable: away } = textFailureMessage;
  await expect(main.getByRole("alert")).toHaveText(parts.failed + away("ElevenLabs"));
  // The one that is about it.
  await expect(button(host, transcriptText.tryAgain)).toHaveCount(1);
  await press(host, transcriptText.close);
  await expect(main.getByRole("alert")).toHaveCount(0);
  await press(host, transcriptText.tryAgain);
  mock.texts.finish({ said: [["司会", 30, "ここが抜けていました。"]] });
  await look(host);
  await expect(lines(host)).toHaveCount(talk.length + 1);
  await expect(main).not.toContainText("文章にできませんでした");

  // Another service cannot go on with it. A whole new one is the way then.
  mock.texts.put({ said: [], missing: [["司会", 30, 41]] });
  await mock.useServices(others);
  await look(host);
  await expect(main).toContainText(transcriptText.holes("司会 0:30〜0:41"));
  await expect(main).not.toContainText(transcriptText.silent);
  await expect(button(host, transcriptText.tryAgain)).toHaveCount(0);
});

test("a button waits for its own answer, however often the page asks meanwhile", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  const main = host.getByRole("main");
  mock.texts.put({ missing: [["司会", 30, 41]] });
  await open(host, recorded);
  const cases: [name: string, address: string, state: string][] = [
    [transcriptText.tryAgain, "**/transcript/retry", parts.waiting],
    [summaryText.make, "**/summary", summaryText.working],
  ];
  for (const [i, [name, address, state]] of cases.entries()) {
    let goOn = () => {};
    const held = new Promise<void>((resume) => (goOn = resume));
    let asked = 0;
    await host.route(address, async (route) => {
      asked++;
      await held;
      await route.continue();
    });
    await press(host, name);
    await look(host);
    await look(host);
    // The page has had two newer lists by now, in which nothing has begun.
    await expect(button(host, name)).toHaveAttribute("aria-disabled", "true");
    await button(host, name).press("Enter");
    expect(asked).toBe(1);
    goOn();
    await expect(main).toContainText(state);
    expect(mock.texts.orders).toHaveLength(i + 1);
    // As if somebody else had done it.
    await expect(toast(host).filter({ hasText: ask.others })).toHaveCount(0);
    // What stands there now can be pressed again.
    await expect(button(host, transcriptText.stop).first()).not.toHaveAttribute("aria-disabled", "true");
    if (i === 0) await press(host, transcriptText.stop);
    await expect(main).not.toContainText(parts.waiting);
  }
});

// The summary

test("a summary is made, stopped, made anew and deleted, and says where the lines go", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  mock.texts.put();
  await open(host, recorded);
  const part = summary(host);
  await expect(part).toContainText(summaryText.none);
  await expect(part).toContainText(summaryText.sends("Anthropic"));
  await expect(part).not.toContainText(summaryText.untold);
  mock.texts.tell(null);
  await look(host);
  await expect(part).toContainText(summaryText.untold);

  // Nothing goes to a service that the sentence does not name.
  await mock.useServices({ ...services, summary: others.summary });
  await press(host, summaryText.make);
  await expect(part.getByRole("alert")).toHaveText(ask.otherServices);
  expect(mock.texts.orders).toEqual([]);
  await expect(part).toContainText(summaryText.sends("Google"));
  await mock.useServices(services);
  await look(host);
  await press(host, summaryText.make);
  await expect(part).toContainText(summaryText.working);
  expect(mock.texts.orders.map(({ what, asked }) => [what, asked])).toEqual([["summary", { shown: services }]]);
  await press(part, transcriptText.stop);
  await expect(part).toContainText(summaryText.none);

  await press(host, summaryText.make);
  mock.texts.failSummary("declined");
  await look(host);
  await expect(part.getByRole("alert")).toHaveText(summaryText.failed + textFailureMessage.declined("Anthropic"));
  await expect(part).toContainText(summaryText.sends("Anthropic"));
  await press(part, transcriptText.tryAgain);
  mock.texts.failSummary("too_long");
  await look(host);
  await expect(part.getByRole("alert")).toHaveText(summaryText.failed + textFailureMessage.too_long);
  await expect(button(part, transcriptText.tryAgain)).toHaveCount(0);
  await press(part, transcriptText.close);
  await expect(part).toContainText(summaryText.none);

  await press(host, summaryText.make);
  mock.texts.finishSummary();
  await look(host);
  const { topics, mentions, decisions, actions, overview } = summaryOfTalk;
  for (const { title, text } of topics) await expect(part).toContainText(title + text);
  for (const { name, note } of mentions) await expect(part).toContainText(`${name} ${note}`);
  for (const { text } of decisions) await expect(part).toContainText(text);
  for (const { text, who } of actions) await expect(part).toContainText(`${text} ${who}`);
  await expect(part.locator("h3").first()).toContainText(/要約(\d+年)?\d+月\d+日　\d+:\d\dに作成/);

  // The lines are others now. The question names the service once more.
  await button(lines(host, talk[0]![2]), ofLines.correct).click();
  await field(host).fill("始めます。");
  await field(host).press("Enter");
  await expect(part).toContainText(summaryText.outdated);
  await press(host, summaryText.makeAgain);
  const question = dialog(host, summaryText.again.question);
  await expect(question.locator(".said")).toHaveText(
    summaryText.sends("Anthropic") + summaryText.again.replaces + summaryText.untold,
  );
  await press(question, transcriptText.makeAgainIt);
  await expect(part).toContainText(summaryText.working);
  // The older one stays below, and nobody can delete it meanwhile.
  await expect(part).toContainText(overview);
  await expect(button(host, summaryText.delete.open)).toHaveCount(0);
  await expect(button(host, summaryText.makeAgain)).toHaveCount(0);
  await press(part, transcriptText.stop);
  await expect(part).toContainText(summaryText.outdated);
  await press(host, summaryText.makeAgain);
  await press(question, transcriptText.makeAgainIt);
  mock.texts.finishSummary({ content: { ...summaryOfTalk, overview: "別のまとめです。", mentions: [], decisions: [], actions: [] } });
  await look(host);
  await expect(part).toContainText("別のまとめです。");
  // Only what has something in it.
  await expect(part.locator("h3")).toHaveText([/^要約/, summaryText.topics]);

  await press(host, summaryText.delete.open);
  await expect(dialog(host, summaryText.delete.question).locator(".said")).toHaveText(summaryText.delete.text);
  await press(host, transcriptText.delete.confirm);
  await expect(part).toContainText(summaryText.none);
  await expect(lines(host)).toHaveCount(talk.length);
});

test("the question about another summary names the service that gets the lines, also if it changes meanwhile", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  mock.texts.put({ summary: summaryOfTalk });
  await open(host, recorded);
  await press(host, summaryText.makeAgain);
  const question = dialog(host, summaryText.again.question);
  await mock.useServices({ ...services, summary: others.summary });
  await look(host);
  await expect(question).toContainText(summaryText.sends("Anthropic"));
  await press(question, transcriptText.makeAgainIt);
  await expect(question.getByRole("alert")).toHaveText(ask.otherServices);
  await expect(question).toContainText(summaryText.sends("Google"));
  expect(mock.texts.orders).toEqual([]);
  await press(question, transcriptText.makeAgainIt);
  await expect(summary(host)).toContainText(summaryText.working);
  expect(mock.texts.orders.map(({ asked }) => asked)).toEqual([{ shown: { ...services, summary: others.summary } }]);
});

// Who sees what

test("a guest and an invited person read it, and hear nothing of what the host does about it", async ({ person, mock }) => {
  const [host, invited, guest] = [await person("A"), await person("C"), await person()];
  const recorded = await record(host, mock, "everyone");
  mock.texts.put({ summary: summaryOfTalk, missing: [["司会", 30, 41]] });
  await open(invited, recorded);
  await join(guest, recorded.link, "参加者E");
  await openRecords(guest);
  await press(guest, transcriptText.openThis);
  /** Only what is there for reading, whatever is being made. */
  const expectReadOnly = async () => {
    for (const page of [invited, guest]) {
      await expect(lines(page)).toHaveCount(talk.length);
      await expect(summary(page)).toContainText(summaryOfTalk.overview);
      await expect(page.getByText(/^次の部分は文章にできませんでした/)).toBeVisible();
      await expect(page.getByRole("link", { name: transcriptText.saveThis })).toBeVisible();
      await expect(more(page)).toHaveCount(0);
      const words = [ofLines.correct, transcriptText.tryAgain, transcriptText.stop];
      for (const name of [...words, summaryText.makeAgain, summaryText.delete.open]) {
        await expect(button(page, name)).toHaveCount(0);
      }
      await expect(page.locator(".transcript").getByRole("alert")).toHaveCount(0);
      await expect(page.locator(".transcript .turning")).toHaveCount(0);
    }
  };
  await expectReadOnly();
  await search(guest).fill("配色");
  await expect(lines(guest)).toHaveCount(1);
  await expect(button(guest, replace.open)).toHaveCount(0);
  await search(guest).fill("");

  const { room, recording } = recorded;
  mock.texts.make(room, recording, { terms: [], summary: false, replace: true, shown: services });
  mock.texts.fail("service_limit");
  mock.texts.makeSummary(recording, { shown: services });
  mock.texts.failSummary("declined");
  await look(invited);
  // The page of the call asks by itself, every five seconds.
  await guest.waitForResponse((response) => response.url().endsWith("/recordings"));
  await expectReadOnly();

  // It is deleted while they read. The page of its own stays, and says so.
  mock.texts.remove(recording);
  await look(invited);
  await expect(invited.getByRole("main")).toContainText(transcriptText.none);
  await expect(button(invited, transcriptText.make)).toHaveCount(0);
  await expect(guest.getByRole("region", { name: transcriptText.title })).toContainText(transcriptText.none);
});

test("a transcript that somebody reads goes with the permission, also with a line open", async ({ person, mock }) => {
  const [host, coHost, guest] = [await person("A"), await person("B"), await person()];
  const recorded = await record(host, mock, "everyone");
  mock.texts.put();
  await open(coHost, recorded);
  await join(guest, recorded.link, "参加者E");
  await openRecords(guest);
  await press(guest, transcriptText.openThis);
  await expect(lines(guest)).toHaveCount(talk.length);
  await button(lines(coHost, talk[0]![2]), ofLines.correct).click();
  const answer = await host.request.put(`/api/rooms/${recorded.room}/recording-access`, {
    data: { recording_access: "hosts" },
  });
  expect(answer.ok()).toBe(true);
  await expect(guest.getByRole("region", { name: transcriptText.title })).toHaveCount(0);
  await expect(lines(guest)).toHaveCount(0);
  // The co-host goes on.
  await look(coHost);
  await field(coHost).fill("始めます。");
  await field(coHost).press("Enter");
  await expect(lines(coHost, "始めます。")).toHaveCount(1);
});

test("a server without services shows what it has, and offers nothing that it cannot do", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  mock.texts.put({ summary: summaryOfTalk, missing: [["司会", 30, 41]] });
  await mock.useServices(null);
  await open(host, recorded);
  await expect(lines(host)).toHaveCount(talk.length);
  await expect(summary(host)).toContainText(summaryOfTalk.overview);
  await expect(button(host, summaryText.makeAgain)).toHaveCount(0);
  await expect(button(host, transcriptText.tryAgain)).toHaveCount(0);
  // Correcting needs none.
  await button(lines(host, talk[0]![2]), ofLines.correct).click();
  await field(host).fill("始めます。");
  await field(host).press("Enter");
  await expect(summary(host)).toContainText(summaryText.outdated);
  await expect(button(host, summaryText.makeAgain)).toHaveCount(0);
  await press(host, summaryText.delete.open);
  await press(host, transcriptText.delete.confirm);
  await expect(summary(host)).toHaveCount(0);
  await more(host).click();
  await expect(host.getByRole("menuitem")).toHaveText([transcriptText.delete.open]);
  await host.getByRole("menuitem").click();
  await expect(host.getByRole("dialog").locator(".said")).toHaveText(transcriptText.delete.text);
});

test("deleting asks first, and then the list says that it is gone", async ({ person, mock }) => {
  const host = await person("A");
  const { link, ...recorded } = await record(host, mock);
  mock.texts.put({ summary: summaryOfTalk });
  const { question, text, canMakeAgain, confirm, done } = transcriptText.delete;
  await join(host, link, "司会");
  await openRecords(host);
  await press(host, transcriptText.openThis);
  await choose(host, transcriptText.delete.open);
  await expect(dialog(host, question).locator(".said")).toHaveText(text + canMakeAgain);
  await host.keyboard.press("Escape");
  await expect(lines(host)).toHaveCount(talk.length);
  await expect(more(host)).toBeFocused();

  await host.route("**/transcript", (route) => route.abort());
  await choose(host, transcriptText.delete.open);
  await press(host, confirm);
  await expect(dialog(host, question).getByRole("alert")).toHaveText(/^サーバーに接続できません。/);
  await host.unroute("**/transcript");
  await press(host, confirm);
  await expect(toast(host)).toHaveText(done);
  await expect(host.getByRole("region", { name: "録画一覧" })).toBeVisible();
  await expect(button(host, transcriptText.make)).toBeFocused();

  // And on the page of its own.
  mock.texts.put();
  await open(host, { link, ...recorded });
  await choose(host, transcriptText.delete.open);
  await press(host, confirm);
  await expect(host.getByRole("heading", { level: 1, name: "録画一覧" })).toBeVisible();
  await expect(toast(host)).toHaveText(done);
});

test("the transcript has no detectable accessibility violations, whatever is open in it", async ({ person, mock }) => {
  const host = await person("A");
  const recorded = await record(host, mock);
  await open(host, recorded);
  const check = async (what: string) => expect.soft(await violations(host), what).toEqual([]);
  await check("none");
  await press(host, transcriptText.make);
  await dialog(host, transcriptText.make).getByRole("textbox").fill("<b>");
  await press(host, transcriptText.makeIt);
  await check("the dialog");
  await host.keyboard.press("Escape");
  mock.texts.put({ summary: summaryOfTalk, missing: [["司会", 30, 41]] });
  await look(host);
  await expect(lines(host)).toHaveCount(talk.length);
  await check("all of it");
  await more(host).click();
  await check("the menu");
  await host.keyboard.press("Escape");
  await search(host).fill("配色");
  await press(host, replace.open);
  await check("replacing");
  await host.keyboard.press("Escape");
  await press(host, ofLines.correct);
  await check("correcting");
  await field(host).press("Escape");
  await press(lines(host), ofLines.playFrom("14秒"));
  await expect(host.locator("[data-played]")).toHaveCount(1);
  await check("playing");
  await press(host, summaryText.delete.open);
  await check("a question");
});
