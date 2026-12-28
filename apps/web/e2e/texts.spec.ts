// What the mock server says about transcripts and summaries, so that the tests of the pages can rely on it. It has the
// rules of the real one: see crates/protocol/src/lib.rs. Most of this needs no page and asks the server itself.
import type { Page } from "@playwright/test";
import type {
  Corrected,
  JoinResponse,
  LoginOptions,
  MakeTranscriptRequest,
  RecordingList,
  RecordingTexts,
  TextFailure,
  Transcript,
} from "../src/generated/protocol";
import { chooseRecording, createRoom, expect, fillLogin, join, openRecords, recordOnce, test } from "./fixtures";
import { services, summaryOfTalk, talk } from "./mock-texts";

const shown = services;
const make: MakeTranscriptRequest = { terms: [], summary: true, replace: false, shown };

/** Asks for something about the last recording of this meeting. A guest has the session instead of a login. */
class Asker {
  constructor(
    private readonly page: Page,
    private readonly room: string,
    private readonly recording: string,
    private readonly session?: string,
  ) {}

  async ask(route: string, data?: object) {
    const [method, path] = route.split(" ") as [string, string];
    const headers = this.session === undefined ? undefined : { authorization: `Bearer ${this.session}` };
    const address = `/api/rooms/${this.room}/recordings/${this.recording}/${path}`;
    return this.page.request.fetch(address, { method, data, headers });
  }

  async status(route: string, data?: object): Promise<number> {
    return (await this.ask(route, data)).status();
  }

  async read(): Promise<Transcript> {
    return (await (await this.ask("GET transcript")).json()) as Transcript;
  }

  async texts(): Promise<RecordingTexts> {
    return (await this.read()).recording.texts;
  }
}

/** Without a page for it. Returns the session. */
async function joinAsGuest(page: Page, link: string, more: object = {}): Promise<string> {
  const invite = link.split("/").at(-1);
  const answer = await page.request.post(`/api/invites/${invite}/join`, {
    data: { display_name: "参加者E", request: null, ...more },
  });
  expect(answer.status()).toBe(200);
  return ((await answer.json()) as JoinResponse).session_token;
}

test("a server without services makes nothing, and one that has old transcripts still shows them", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host);
  const id = await recordOnce(host, mock.lastRoomId);
  const asker = new Asker(host, mock.lastRoomId, id);
  const options = async () => (await (await host.request.get("/api/login")).json()) as LoginOptions;

  expect((await options()).texts).toBe(false);
  expect(await asker.read()).toMatchObject({ text_services: null, lines: [], summary: null });
  expect(await asker.status("POST transcript", make)).toBe(409);
  mock.texts.put({ summary: summaryOfTalk });
  expect((await options()).texts).toBe(true);
  expect(await asker.read()).toMatchObject({ text_services: null, summary: { outdated: false } });
  expect((await asker.read()).lines).toHaveLength(talk.length);
  expect(mock.texts.orders).toEqual([]);
});

test("a transcript waits, is made and is there, and a new one stands beside it until it is done", async ({ person, mock }) => {
  const [host, guest] = [await person("A"), await person()];
  const link = await createRoom(host, { access: "everyone" });
  await mock.useServices(services);
  const id = await recordOnce(host, mock.lastRoomId);
  const asker = new Asker(host, mock.lastRoomId, id);
  const other = new Asker(guest, mock.lastRoomId, id, await joinAsGuest(guest, link));
  const states = async () => [(await asker.texts()).transcript, (await other.texts()).transcript];

  expect(await states()).toEqual([{ status: "none" }, { status: "none" }]);
  const answer = await asker.ask("POST transcript", { ...make, terms: [" 配色ノート ", "", "配色ノート"] });
  expect([answer.status(), ((await answer.json()) as RecordingTexts).transcript]).toEqual([202, { status: "waiting" }]);
  expect(await asker.status("POST transcript", make)).toBe(409);
  mock.texts.work(40);
  expect(await states()).toEqual(Array(2).fill({ status: "working", percent: 40 }));
  mock.texts.finish();
  const first = await asker.read();
  expect(first.lines.map(({ text }) => text)).toEqual(talk.map(([, , text]) => text));
  expect(first.speakers.map(({ display_name }) => display_name)).toEqual(["司会", "参加者C"]);
  expect([first.terms, (await other.read()).terms]).toEqual([["配色ノート"], []]);
  // The summary that was ordered with it comes by itself.
  expect(first.recording.texts.summary).toEqual({ status: "working" });
  mock.texts.finishSummary();
  expect((await other.read()).summary).toMatchObject({ ...summaryOfTalk, outdated: false });

  expect(await asker.status("POST transcript", make)).toBe(409);
  expect(await asker.status("POST transcript", { ...make, summary: false, replace: true })).toBe(202);
  mock.texts.work(70);
  const there = { status: "complete", lines: talk.length, has_holes: false, may_fill: false, making: null };
  const making = { whole: true, state: { status: "working", percent: 70 } };
  expect(await states()).toEqual([{ ...there, making }, there]);
  expect((await asker.read()).lines).toEqual(first.lines);
  const before = (await asker.texts()).version;
  // Nobody corrects what is about to go.
  expect(await asker.status("PUT transcript/lines", { lines: [{ id: 1, text: "x", was: talk[0]![2] }] })).toBe(409);
  expect(await asker.status("POST summary", { shown })).toBe(409);
  expect(await asker.status("DELETE transcript/making")).toBe(204);
  expect(await states()).toEqual([there, there]);
  expect((await asker.texts()).version).toBe(before);

  expect(await asker.status("POST transcript", { ...make, summary: false, replace: true })).toBe(202);
  mock.texts.finish({ said: [["参加者D", 2, "別の話です。"]], missing: [["司会", 10, 50]] });
  const second = await asker.read();
  expect(second.lines.map(({ text }) => text)).toEqual(["別の話です。"]);
  expect(second.recording.texts).toMatchObject({ transcript: { has_holes: true, may_fill: true }, summary: { status: "none" } });
  expect((await other.texts()).transcript).toMatchObject({ has_holes: true, may_fill: false });
  expect(second.recording.texts.version).not.toBe(before);

  expect(await asker.status("POST transcript/retry", { shown })).toBe(202);
  expect((await asker.texts()).transcript).toMatchObject({ making: { whole: false, state: { status: "waiting" } } });
  mock.texts.finish({ said: [["司会", 10, "抜けていた部分です。"]] });
  expect((await asker.read()).lines.map(({ text }) => text)).toEqual(["別の話です。", "抜けていた部分です。"]);
  expect((await asker.read()).holes).toEqual([]);
  expect(await asker.status("POST transcript/retry", { shown })).toBe(409);

  expect(await asker.status("DELETE transcript")).toBe(204);
  expect(await asker.texts()).toMatchObject({ transcript: { status: "none" }, version: "" });
  expect(mock.texts.orders.map(({ what }) => what)).toEqual(["transcript", "transcript", "transcript", "again"]);
});

test("everything can fail for each reason, and only the host and the co-hosts hear of it", async ({ person, mock }) => {
  const [host, guest] = [await person("A"), await person()];
  const link = await createRoom(host, { access: "everyone" });
  await mock.useServices(services);
  const id = await recordOnce(host, mock.lastRoomId);
  const asker = new Asker(host, mock.lastRoomId, id);
  const other = new Asker(guest, mock.lastRoomId, id, await joinAsGuest(guest, link));
  const reasons: TextFailure[] = [
    "service_refused",
    "service_limit",
    "service_unavailable",
    "daily_limit",
    "files_missing",
    "too_long",
    "declined",
    "internal",
  ];
  expect(await asker.status("POST transcript", make)).toBe(202);
  const again_at = Date.now() + 3_600_000;
  for (const reason of reasons) {
    mock.texts.fail(reason, { again_at });
    const seen = { status: "failed", reason, again_at: reason === "daily_limit" ? again_at : null };
    expect((await asker.texts()).transcript).toEqual(seen);
    expect((await other.texts()).transcript).toEqual({ status: "none" });
    expect(await asker.status("POST transcript/retry", { shown })).toBe(202);
  }
  mock.texts.finish();
  for (const reason of reasons) {
    mock.texts.failSummary(reason, { again_at });
    const seen = { status: "failed", reason, again_at: reason === "daily_limit" ? again_at : null };
    expect((await asker.texts()).summary).toEqual(seen);
    expect((await other.texts()).summary).toEqual({ status: "none" });
    expect(await asker.status("POST summary", { shown })).toBe(202);
  }
  mock.texts.finishSummary();
  expect(await asker.status("POST summary", { shown })).toBe(202);
  // Only who can end it hears that it is made anew. The others have the older one.
  expect((await asker.texts()).summary).toEqual({ status: "working" });
  expect((await other.texts()).summary).toEqual({ status: "complete" });
  mock.texts.failSummary("declined");
  // The older one stays for everybody.
  expect((await asker.read()).summary).toMatchObject(summaryOfTalk);
  expect((await other.texts()).summary).toEqual({ status: "complete" });
  expect(await asker.status("DELETE summary/making")).toBe(204);
  expect((await asker.texts()).summary).toEqual({ status: "complete" });

  // The reason is the one of today. The service that was asked goes on with it, and no other one.
  expect(await asker.status("POST transcript", { ...make, replace: true })).toBe(202);
  const others = { ...services, speech: { name: "Microsoft Azure", outside: true } };
  await mock.useServices(others);
  const state = async () => (await asker.texts()).transcript;
  expect(await state()).toMatchObject({ making: { state: { reason: "service_changed" } } });
  expect(await asker.status("POST transcript/retry", { shown: others })).toBe(409);
  await mock.useServices(null);
  expect(await state()).toMatchObject({ making: { state: { reason: "no_service" } } });
  await mock.useServices(services);
  expect(await state()).toMatchObject({ making: { state: { reason: "service_unavailable" } } });
  expect(await asker.status("POST transcript/retry", { shown })).toBe(202);
});

test("only the host and the co-hosts make, correct and delete, and others read if they may", async ({ person, mock }) => {
  const [host, coHost, invited, stranger, guest, nobody] = [
    await person("A"),
    await person("B"),
    await person("C"),
    await person("D"),
    await person(),
    await person(),
  ];
  const link = await createRoom(host, { invited: ["C"] });
  await mock.useServices(services);
  const room = mock.lastRoomId;
  const id = await recordOnce(host, room);
  const session = await joinAsGuest(guest, link);
  mock.texts.put({ summary: summaryOfTalk });
  const routes = [
    "POST transcript",
    "POST transcript/retry",
    "DELETE transcript/making",
    "DELETE transcript",
    "PUT transcript/lines",
    "POST summary",
    "DELETE summary/making",
    "DELETE summary",
  ];
  const file = async (page: Page, query = "") =>
    (await page.request.get(`/api/recordings/${id}/transcript.txt${query}`)).status();
  const whoMayNot = [
    [new Asker(invited, room, id), 403, invited],
    [new Asker(stranger, room, id), 403, stranger],
    [new Asker(guest, room, id, session), 403, guest],
    [new Asker(nobody, room, id), 401, nobody],
  ] as const;
  for (const [asker, status, page] of whoMayNot) {
    for (const route of [...routes, "GET transcript"]) expect(await asker.status(route, {}), route).toBe(status);
    expect(await file(page)).toBe(status);
  }
  expect(mock.texts.orders).toEqual([]);

  const answer = await host.request.put(`/api/rooms/${room}/recording-access`, { data: { recording_access: "everyone" } });
  expect(answer.status()).toBe(200);
  for (const [asker, , page] of [whoMayNot[0], whoMayNot[2]]) {
    expect(await asker.status("GET transcript")).toBe(200);
    expect(await file(page)).toBe(200);
    for (const route of routes) expect(await asker.status(route, {}), route).toBe(403);
  }

  // A recording of another meeting is not there, and neither is one that nobody knows.
  await createRoom(host);
  const elsewhere = new Asker(host, mock.lastRoomId, id);
  for (const route of [...routes, "GET transcript"]) expect(await elsewhere.status(route, {}), route).toBe(404);
  expect(await new Asker(coHost, room, "unknown").status("GET transcript")).toBe(404);

  const asker = new Asker(coHost, room, id);
  expect(await asker.status("POST summary", { shown })).toBe(202);
  expect(await file(coHost, "?utc_offset=900")).toBe(400);
  expect(await asker.status("DELETE transcript")).toBe(204);
  expect(await file(coHost)).toBe(404);
});

test("nothing is ordered with wrong terms, too often, or under another name than the one of today", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host);
  await mock.useServices(services);
  const asker = new Asker(host, mock.lastRoomId, await recordOnce(host, mock.lastRoomId));

  for (const terms of [Array.from({ length: 81 }, (_, i) => `言葉${i}`), ["あ".repeat(51)], ["a b c d e f"], ["<図鑑>"]]) {
    expect(await asker.status("POST transcript", { ...make, terms })).toBe(400);
  }
  mock.texts.tooOften = 90;
  const refused = await asker.ask("POST transcript", make);
  expect([refused.status(), await refused.json()]).toEqual([429, expect.objectContaining({ wait_seconds: 90 })]);
  mock.texts.tooOften = null;

  const other = { name: "Microsoft Azure", outside: true };
  const inside = { ...services.speech, outside: false };
  for (const speech of [other, inside]) {
    expect(await asker.status("POST transcript", { ...make, shown: { ...shown, speech } })).toBe(409);
  }
  const without = { ...shown, summary: null };
  expect(await asker.status("POST transcript", { ...make, shown: without })).toBe(409);
  expect(mock.texts.orders).toEqual([]);
  // Whoever wants no summary needs to know nothing about its service.
  expect(await asker.status("POST transcript", { ...make, summary: false, shown: without })).toBe(202);
  mock.texts.finish();
  expect(await asker.status("POST summary", { shown: without })).toBe(409);
  await mock.useServices(without);
  expect(await asker.status("POST summary", { shown: without })).toBe(409);
});

test("a line is corrected once, and what somebody else has changed meanwhile stays", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host);
  const asker = new Asker(host, mock.lastRoomId, await recordOnce(host, mock.lastRoomId));
  mock.texts.put({ summary: summaryOfTalk });
  const { lines, recording } = await asker.read();
  const [first, second, third] = lines as [typeof lines[0], typeof lines[0], typeof lines[0]];
  const correct = async (...corrections: object[]) => {
    const answer = await asker.ask("PUT transcript/lines", { lines: corrections });
    return [answer.status(), (await answer.json()) as Corrected] as const;
  };

  const [status, answer] = await correct(
    { id: first.id, was: first.text, text: " こんにちは。\nデザイン定例です。 " },
    { id: second.id, was: "ほかの人が読んだ文章", text: "遅い" },
    { id: third.id, was: third.text, text: " " },
    { id: 999, was: "x", text: "y" },
  );
  expect(status).toBe(200);
  expect(answer.late).toEqual([second.id, 999]);
  expect(answer.lines).toEqual([{ ...first, text: "こんにちは。 デザイン定例です。", corrected: true }, second]);
  const after = await asker.read();
  expect(after.lines).toHaveLength(lines.length - 1);
  expect(after.recording.texts.version).not.toBe(recording.texts.version);
  expect(after.summary).toMatchObject({ outdated: true });

  // The same text is neither late nor a change.
  await correct({ id: second.id, was: second.text, text: second.text });
  expect((await asker.texts()).version).toBe(after.recording.texts.version);
  const one = { id: second.id, was: second.text, text: "あ".repeat(501) };
  for (const wrong of [[], [one], [{ ...one, text: "a" }, { ...one, text: "b" }]]) expect((await correct(...wrong))[0]).toBe(400);
});

test("a recording is only announced if the client of everybody in it could say so, and ours always does", async ({ person, mock }) => {
  const [host, guest, app] = [await person("A"), await person(), await person()];
  const link = await createRoom(host);
  await mock.useServices(services);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  const texts = async () => {
    const { recordings } = (await (await host.request.get(`/api/rooms/${mock.lastRoomId}/recordings`)).json()) as RecordingList;
    return recordings.at(-1)!.texts;
  };
  await recordOnce(host, mock.lastRoomId);
  expect(await texts()).toMatchObject({ told_speech: true, told_summary: true });
  // Coming back says it again.
  await guest.reload();
  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible();
  await recordOnce(host, mock.lastRoomId);
  expect(await texts()).toMatchObject({ told_speech: true, told_summary: true });

  // It is about the service of then, and about each of the two.
  await mock.useServices({ ...services, summary: { name: "Another", outside: true } });
  expect(await texts()).toMatchObject({ told_speech: true, told_summary: false });
  await mock.useServices({ speech: { name: "Here", outside: false }, summary: null });
  expect(await texts()).toMatchObject({ told_speech: true, told_summary: false });

  await mock.useServices(services);
  await chooseRecording(host, "音声のみ");
  await joinAsGuest(app, link);
  await chooseRecording(host, "録画を停止");
  await expect.poll(texts).toMatchObject({ told_speech: false, told_summary: false });
  // For the tests of the pages, which need no call for it.
  mock.texts.tell(services);
  expect(await texts()).toMatchObject({ told_speech: true, told_summary: true });
});

test("the file for saving has the time of whoever saves it in its name", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host, { title: "プロダクトデザイン定例" });
  const id = await recordOnce(host, mock.lastRoomId);
  mock.texts.put();
  const started = (await (await host.request.get(`/api/rooms/${mock.lastRoomId}/recordings`)).json()) as RecordingList;
  const inJapan = new Date(started.recordings[0]!.started_at + 9 * 3_600_000).toISOString();
  const answer = await host.request.get(`/api/recordings/${id}/transcript.txt?utc_offset=540`);
  const [day, clock] = [inJapan.slice(0, 10).replaceAll("-", ""), inJapan.slice(11, 16).replace(":", "")];
  expect(answer.headers()["content-disposition"]).toBe(`attachment; filename="transcript-${day}-${clock}.txt"`);
  expect(answer.headers()["cache-control"]).toBe("private, no-store");
  expect(await answer.text()).toContain(`■ 発言録\n[00:01] 司会：${talk[0]![2]}\n`);
});

test("whoever lets everybody watch reads that they can read too, where there is something to read", async ({ person, mock }) => {
  const host = await person("A");
  const recordings = "参加した人は、このミーティングのすべての録画を見たり保存したりできます。";
  const texts = "発言録と要約があれば、それも読めます。";
  const everyone = host.getByRole("radio", { name: "参加者全員" });
  const places = {
    create: () => host.goto("/new"),
    meeting: () => host.goto(`/meetings/${mock.lastRoomId}`),
    call: async (link: string) => {
      await join(host, link, "司会");
      await openRecords(host);
    },
  };
  for (const [hint, makes] of [[recordings, null], [recordings + texts, services]] as const) {
    await mock.useServices(makes);
    const link = await createRoom(host);
    for (const [name, go] of Object.entries(places)) {
      await go(link);
      await everyone.check();
      await expect(host.getByText(recordings), name).toHaveText(hint);
      await host.getByRole("radio", { name: "ホストと共同ホストのみ" }).check();
      await expect(host.getByText(recordings)).toHaveCount(0);
    }
  }
});

test("a transcript has an address of its own, for whoever may see the recordings", async ({ person, mock }) => {
  const [host, coHost, invited, late] = [await person("A"), await person("B"), await person("C"), await person()];
  await createRoom(host, { title: "プロダクトデザイン定例", invited: ["C"] });
  const recordings = `/meetings/${mock.lastRoomId}/recordings`;
  const address = `${recordings}/${await recordOnce(host, mock.lastRoomId)}`;
  const heading = (page: Page, name: string) => expect(page.getByRole("heading", { level: 1, name, exact: true })).toBeVisible();

  await coHost.goto(address);
  await heading(coHost, "発言録");
  await expect(coHost.getByText("プロダクトデザイン定例", { exact: true })).toBeVisible();
  await coHost.getByRole("button", { name: "録画一覧に戻る" }).click();
  await heading(coHost, "録画一覧");
  expect(new URL(coHost.url()).pathname).toBe(recordings);
  await coHost.goBack();
  await heading(coHost, "発言録");

  await late.goto(address);
  await heading(late, "ログイン");
  await fillLogin(late, "A");
  await heading(late, "発言録");
  await invited.goto(address);
  await heading(invited, "このページは表示できません");
  await host.goto(`${recordings}/unknown`);
  await heading(host, "ページが見つかりません");

  // Whoever may not see it any more loses it within seconds, also while it is open.
  const access = `/api/rooms/${mock.lastRoomId}/recording-access`;
  await host.request.put(access, { data: { recording_access: "everyone" } });
  await invited.reload();
  await heading(invited, "発言録");
  await host.request.put(access, { data: { recording_access: "hosts" } });
  await heading(invited, "このページは表示できません");
});
