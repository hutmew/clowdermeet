import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type { MakeTranscriptRequest, RecordingAccess, RecordingId, RoomId } from "../src/generated/protocol";
import { transcriptText } from "../src/logic/messages";
import {
  chooseRecording,
  createRoom,
  expect,
  join,
  openRecords,
  recordCanvas,
  recordingMark,
  recordingTime,
  recordOnce,
  test,
} from "./fixtures";
import { services, talk, type Missing } from "./mock-texts";

test("keyboard: audio recording, upgrade to video, stop, list and playback", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  // So that the guest may see the list later on.
  await openRecords(host);
  await host.getByRole("radio", { name: "参加者全員" }).check();

  const mark = recordingMark(host);
  await expect(mark).toHaveAccessibleName("録画を開始");
  await mark.focus();
  await host.keyboard.press("Enter");
  await expect(host.getByRole("menuitem", { name: "音声のみ" })).toBeFocused();
  await host.keyboard.press("ArrowDown");
  await expect(host.getByRole("menuitem", { name: "映像あり" })).toBeFocused();
  await host.keyboard.press("Escape");
  await expect(host.getByRole("menu")).toHaveCount(0);
  await expect(mark).toBeFocused();
  await host.keyboard.press("Enter");
  await host.keyboard.press("Enter");

  await expect(mark).toHaveAccessibleName(/^音声のみを録音中0:0\d$/);
  await expect(mark).toBeFocused();
  for (const page of [host, guest]) {
    await expect(page.getByTestId("recording-notice")).toHaveText("音声のみを録音中");
    await expect(recordingTime(page)).toHaveText(/0:0[1-9]/);
  }
  await expect(recordingMark(guest)).toHaveCount(0);

  // A late joiner is told before joining.
  const late = await person("B");
  await late.goto(link);
  await expect(late.getByText("この会議は録画中です。")).toBeVisible();
  await late.getByLabel("表示名").fill("相方");
  await late.getByRole("button", { name: "録画中の会議に参加" }).click();
  await expect(late.getByTestId("recording-notice")).toContainText("録音中");
  await recordingMark(late).click();
  await expect(late.getByRole("menuitem", { name: "録画を停止" })).toBeVisible();

  await host.keyboard.press("Enter");
  await expect(host.getByRole("menuitem", { name: "映像も録画する" })).toBeFocused();
  await host.keyboard.press("Enter");
  await expect(guest.getByTestId("recording-notice")).toHaveText("録音中・映像準備中");
  await expect(guest.getByTestId("recording-notice")).toHaveText("映像と音声を録画中");
  await expect(mark).toBeFocused();

  await host.keyboard.press("Enter");
  await expect(host.getByRole("menuitem")).toHaveText(["録画を停止"]);
  await host.keyboard.press("Enter");
  await expect(mark).toHaveAccessibleName("録画を開始");
  await expect(mark).toBeFocused();
  await expect(host.getByText("録画を停止しました")).toBeVisible();
  for (const page of [host, guest, late]) await expect(page.getByTestId("recording-notice")).toHaveText("");

  await openRecords(guest);
  const list = guest.getByRole("region", { name: "録画一覧" });
  await expect(list.getByText("映像あり")).toBeVisible({ timeout: 10_000 });
  await list.getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  await expect
    .poll(() => list.locator("audio").evaluate((a: HTMLAudioElement) => a.currentTime))
    .toBeGreaterThan(0.2);
  await list.getByRole("button", { name: "映像（全員）を再生" }).click();
  await expect
    .poll(() => list.locator("video").evaluate((v: HTMLVideoElement) => (v.videoWidth === 320 ? v.currentTime : 0)))
    .toBeGreaterThan(0.2);
  const download = guest.waitForEvent("download");
  await list.getByRole("link", { name: "司会の音声を保存" }).click();
  expect((await download).suggestedFilename()).toBe("host.wav");

  // The list is still there after leaving.
  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByRole("region", { name: "録画一覧" }).getByText("映像あり")).toBeVisible();
});

test("an open list gets the video as soon as a stop that was answered early is finished", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  mock.holdVideo = true;
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  await openRecords(host);
  await host.getByRole("radio", { name: "参加者全員" }).check();
  await chooseRecording(host, "映像あり");
  await expect(guest.getByTestId("recording-notice")).toHaveText("映像と音声を録画中");
  await openRecords(guest);
  const list = guest.getByRole("region", { name: "録画一覧" });

  await chooseRecording(host, "録画を停止");
  await expect(guest.getByTestId("recording-notice")).toHaveText("録画停止中");
  await expect(recordingMark(host)).toHaveAccessibleName("録画停止中");
  await expect(recordingMark(host)).toHaveAttribute("aria-disabled", "true");
  await expect(list.getByText("映像を処理中")).toBeVisible();
  const manifest = async () => {
    const download = guest.waitForEvent("download");
    await list.getByRole("link", { name: "録画情報（manifest）を保存" }).click();
    return JSON.parse(await readFile(await (await download).path(), "utf8"));
  };
  expect(await manifest()).toEqual({ videos: [] });

  // Just after one of the regular requests, so that the next one is five seconds away.
  await guest.waitForResponse((r) => r.url().endsWith("/recordings"));
  await mock.finishVideo();
  await expect(list.getByText("映像あり")).toBeVisible({ timeout: 2000 });
  await expect(list.getByRole("button", { name: "映像（全員）を再生" })).toBeVisible();
  await expect(recordingMark(host)).toHaveAccessibleName("録画を開始");
  // Not the copy that was loaded before the video was added.
  expect(await manifest()).toEqual({ videos: ["composite.webm"] });
});

test("lost video is announced while audio goes on, and explained after the stop", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  await chooseRecording(host, "映像あり");
  await expect(guest.getByTestId("recording-notice")).toHaveText("映像と音声を録画中");

  await mock.loseVideo();
  for (const page of [host, guest]) {
    await expect(page.getByTestId("recording-notice")).toHaveText("音声のみを録音中");
    await expect(page.getByRole("alert")).toHaveText("失われた映像があります。音声の録音は続いています。");
    await expect(recordingTime(page)).toBeVisible();
  }
  await recordingMark(host).click();
  await expect(host.getByRole("menuitem", { name: "映像も録画する" })).toBeVisible();

  await host.getByRole("menuitem", { name: "録画を停止" }).click();
  for (const page of [host, guest]) {
    await expect(page.getByTestId("recording-notice")).toHaveText("録画失敗");
    await expect(page.getByRole("alert")).toContainText("音声はすべて保存されています");
  }
  await recordingMark(host).click();
  await expect(host.getByRole("menuitem", { name: "音声のみ" })).toBeVisible();
});

test("the parts of a video that was lost and added again can be told apart", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  await join(host, link, "司会");
  await chooseRecording(host, "映像あり");
  await expect(host.getByTestId("recording-notice")).toHaveText("映像と音声を録画中");
  await mock.loseVideo();
  await chooseRecording(host, "映像も録画する");
  await expect(host.getByTestId("recording-notice")).toHaveText("映像と音声を録画中");
  await chooseRecording(host, "録画を停止");
  // The list, and not one of the notice's own.
  await host.getByRole("alert").getByRole("button", { name: "録画一覧" }).click();
  const list = host.getByRole("region", { name: "録画一覧" });
  await expect(list.getByText("映像に欠けあり")).toBeVisible();
  const parts = ["映像（全員）その1", "映像（全員）その2"];
  await expect(list.getByText(/^映像（全員）/)).toHaveText(parts);
  for (const [i, part] of parts.entries()) {
    await expect(list.getByRole("button", { name: `${part}を再生` })).toBeVisible();
    const download = host.waitForEvent("download");
    await list.getByRole("link", { name: `${part}を保存` }).click();
    expect((await download).suggestedFilename()).toBe(["composite-rescued.webm", "composite-2.webm"][i]);
  }
});

test("the elapsed time does not depend on this computer's clock", async ({ person }) => {
  const host = await person("A");
  const behind = await person("B");
  const ahead = await person();
  for (const [page, shift] of [[behind, -300_000], [ahead, 300_000]] as const) {
    await page.context().addInitScript((ms) => {
      const real = Date.now;
      Date.now = () => real() + ms;
    }, shift);
  }
  const link = await createRoom(host);
  await join(behind, link, "相方");
  await join(ahead, link, "参加者E");

  await chooseRecording(behind, "音声のみ");
  for (const page of [behind, ahead]) {
    for (const time of [recordingTime(page), page.getByRole("timer", { name: "通話時間" })]) {
      await expect(time).toHaveText(/^0:(0[1-9]|[1-5]\d)$/);
    }
  }
});

test("a state that nobody understands does not look like no recording", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  await mock.garble();
  for (const page of [host, guest]) {
    await expect(page.getByTestId("recording-notice")).toHaveText("録画状態不明");
    await expect(page.getByRole("alert")).toHaveText("録画の状態を確認できません。");
    await expect(page.locator("header .rec")).toBeVisible();
    await expect(recordingMark(page)).toHaveCount(0);
  }
});

test("a refusal by the server is shown", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会");
  mock.refuseRecording = true;
  await chooseRecording(host, "映像あり");
  await expect(host.getByRole("alert").filter({ hasText: "この操作は許可されていません" })).toBeVisible();
  await expect(host.getByTestId("recording-notice")).toHaveText("");
});

// What was said in a recording: its row in the list, and the way to it and back. The rest is in transcript.spec.ts.

type Of = { room: RoomId; recording: RecordingId };

/** Without the dialog for it, as somebody else does it. */
async function order(host: Page, { room, recording }: Of, more: Partial<MakeTranscriptRequest> = {}) {
  const data: MakeTranscriptRequest = { terms: [], summary: false, replace: false, shown: services, ...more };
  const answer = await host.request.post(`/api/rooms/${room}/recordings/${recording}/transcript`, { data });
  expect(answer.status()).toBe(202);
}

/** For the parts that are missing. */
async function retry(host: Page, { room, recording }: Of) {
  const address = `/api/rooms/${room}/recordings/${recording}/transcript/retry`;
  expect((await host.request.post(address, { data: { shown: services } })).status()).toBe(202);
}

/** What failed goes with it. */
async function clear(host: Page, { room, recording }: Of) {
  const answer = await host.request.delete(`/api/rooms/${room}/recordings/${recording}/transcript`);
  expect(answer.status()).toBe(204);
}

async function allow(host: Page, room: RoomId, recording_access: RecordingAccess) {
  const answer = await host.request.put(`/api/rooms/${room}/recording-access`, { data: { recording_access } });
  expect(answer.ok()).toBe(true);
}

/** The one of the last recording is the first one. */
const textsRow = (page: Page) => page.locator("li li").filter({ hasText: /^発言録/ });
const list = (page: Page) => page.getByRole("region", { name: "録画一覧" });
const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).click();
const { stopFirst, stopAgain } = transcriptText;
const missing: Missing[] = [["司会", 30, 40]];

/** What the row says, and the names of what can be pressed there. */
async function expectRow(page: Page, state: string, ...buttons: string[]) {
  await expect(textsRow(page).locator("small")).toHaveText(state);
  const names = () =>
    textsRow(page)
      .locator("button, a")
      .evaluateAll((all) => all.map((one) => one.getAttribute("aria-label") ?? one.textContent));
  expect(await names()).toEqual(buttons);
}

/** The list is there, and has no row for a transcript. */
async function expectNoRow(page: Page) {
  await expect(list(page).getByRole("link", { name: "全員の音声（ミックス）を保存" })).toBeVisible();
  await expect(textsRow(page)).toHaveCount(0);
}

test("the list says how far each transcript is, and only the host hears of what went wrong", async ({ person, mock }) => {
  const [host, invited] = [await person("A"), await person("C")];
  await mock.useServices(services);
  await createRoom(host, { access: "everyone", invited: ["C"] });
  const room = mock.lastRoomId;
  const of = { room, recording: await recordOnce(host, room) };
  for (const page of [host, invited]) await page.goto(`/meetings/${room}/recordings`);
  const [make, open, save] = ["発言録を作る", "発言録を開く", "発言録を保存"];
  const both = async (check: (page: Page) => Promise<void>) => {
    for (const page of [host, invited]) {
      await page.reload();
      await check(page);
    }
  };

  await expectRow(host, "まだ作っていません", make);
  await expectNoRow(invited);

  // Nobody has to load the page anew for it.
  await order(host, of);
  await expectRow(host, "順番を待っています", "やめる");
  await expectRow(invited, "順番を待っています");
  mock.texts.work(40);
  await both((page) => expectRow(page, "作っています… 40%", ...(page === host ? ["やめる"] : [])));
  mock.texts.fail("service_unavailable");
  await host.reload();
  await expectRow(host, "作れませんでした", open);
  await invited.reload();
  await expectNoRow(invited);

  await order(host, of, { replace: true, summary: true });
  mock.texts.finish({ missing });
  await both((page) => expectRow(page, "5件の発言", open, save));
  mock.texts.finishSummary();
  await both((page) => expectRow(page, "要約と5件の発言", open, save));

  await retry(host, of);
  mock.texts.work(20);
  await both((page) =>
    page === host
      ? expectRow(page, "抜けている部分を作っています… 20%", open, "やめる", save)
      : expectRow(page, "要約と5件の発言", open, save),
  );
  mock.texts.finish();
  await order(host, of, { replace: true });
  await both((page) =>
    page === host
      ? expectRow(page, "作り直す順番を待っています", open, "やめる", save)
      : expectRow(page, "要約と5件の発言", open, save),
  );
  mock.texts.work(60);
  await host.reload();
  await expectRow(host, "作り直しています… 60%", open, "やめる", save);
  mock.texts.fail("declined");
  await both((page) =>
    page === host ? expectRow(page, "作り直せませんでした", open, save) : expectRow(page, "要約と5件の発言", open, save),
  );

  await clear(host, of);
  mock.texts.put({ said: [] });
  await both((page) => expectRow(page, "話している声が見つかりませんでした", open));
  mock.texts.put({ said: [], missing });
  await both((page) => expectRow(page, "一部を文章にできませんでした", open));
});

test("a transcript is saved from the list, and stands above the files", async ({ person, mock }) => {
  const host = await person("A");
  await mock.useServices(services);
  await createRoom(host);
  await recordOnce(host, mock.lastRoomId);
  mock.texts.put();
  await host.goto(`/meetings/${mock.lastRoomId}/recordings`);
  await expect(host.locator("li li .ellipsis")).toHaveText([
    "発言録", "全員の音声（ミックス）", "司会の音声", "録画情報（manifest）",
  ]);
  const download = host.waitForEvent("download");
  await host.getByRole("link", { name: "発言録を保存" }).click();
  const file = await download;
  // In the time of this computer, as the heading above it.
  const started = await list(host).getByRole("heading", { level: 3 }).textContent();
  const [, hour, minute] = /(\d+):(\d\d)/.exec(started!)!;
  expect(file.suggestedFilename()).toMatch(new RegExp(`^transcript-\\d{8}-${hour!.padStart(2, "0")}${minute}\\.txt$`));
  expect(await readFile(await file.path(), "utf8")).toContain(talk[0]![2]);
});

test("the host is asked before what is written so far goes, and not before missing parts are stopped", async ({ person, mock }) => {
  const host = await person("A");
  await mock.useServices(services);
  await createRoom(host);
  const room = mock.lastRoomId;
  const of = { room, recording: await recordOnce(host, room) };
  const dialog = host.getByRole("dialog");
  const stopButton = textsRow(host).getByRole("button", { name: "やめる" });

  await order(host, of);
  mock.texts.work(40);
  await host.goto(`/meetings/${room}/recordings`);
  await stopButton.click();
  await expect(dialog).toHaveAccessibleName(stopFirst.question);
  await expect(dialog.locator(".said")).toHaveText("ここまでに作った分は消えます。");
  await dialog.getByRole("button", { name: "キャンセル" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(stopButton).toBeFocused();
  // Nothing has been stopped by looking.
  await host.reload();
  await expectRow(host, "作っています… 40%", "やめる");

  // It may not work, and then the question stays.
  const making = "**/transcript/making";
  await host.route(making, (route) => route.fulfill({ status: 500, json: { code: "internal", message: "" } }));
  await stopButton.click();
  await press(host, stopFirst.confirm);
  await expect(dialog.getByRole("alert")).toHaveText("サーバーでエラーが起きました。もう一度お試しください。");
  await host.unroute(making);
  await press(host, stopFirst.confirm);
  await expect(dialog).toHaveCount(0);
  await expectRow(host, "まだ作っていません", "発言録を作る");
  await expect(textsRow(host).getByRole("button", { name: "発言録を作る" })).toBeFocused();

  // Beside one that is there.
  mock.texts.put({ missing });
  await order(host, of, { replace: true });
  await host.reload();
  // The one that is there can be saved meanwhile.
  const download = host.waitForEvent("download");
  await host.getByRole("link", { name: "発言録を保存" }).click();
  expect(await readFile(await (await download).path(), "utf8")).toContain(talk[0]![2]);
  await stopButton.click();
  await expect(dialog).toHaveAccessibleName(stopAgain.question);
  await expect(dialog.locator(".said")).toHaveText("ここまでに作った分は消えます。今の発言録はそのまま残ります。");
  await press(host, stopAgain.confirm);
  await expectRow(host, "5件の発言", "発言録を開く", "発言録を保存");
  await expect(dialog).toHaveCount(0);

  // Everything that is written stays. So there is nothing to ask, but maybe something to say.
  await retry(host, of);
  await host.reload();
  await host.route(making, (route) => route.fulfill({ status: 500, json: { code: "internal", message: "" } }));
  await stopButton.click();
  await expect(textsRow(host).getByRole("alert")).toHaveText("サーバーでエラーが起きました。もう一度お試しください。");
  await host.unroute(making);
  await stopButton.click();
  await expectRow(host, "5件の発言", "発言録を開く", "発言録を保存");
  await expect(textsRow(host).getByRole("alert")).toHaveCount(0);
  await expect(dialog).toHaveCount(0);

  // It is done while somebody still thinks about it.
  await order(host, of, { replace: true });
  await host.reload();
  await stopButton.click();
  await expect(dialog).toBeVisible();
  mock.texts.finish();
  await expect(dialog).toHaveCount(0);
  await expectRow(host, "5件の発言", "発言録を開く", "発言録を保存");
});

test("a transcript is made from the list, after the dialog has said where the audio goes", async ({ person, mock }) => {
  const host = await person("A");
  await mock.useServices(services);
  await createRoom(host);
  const room = mock.lastRoomId;
  const of = { room, recording: await recordOnce(host, room) };
  await host.goto(`/meetings/${room}/recordings`);
  const dialog = host.getByRole("dialog", { name: "発言録を作る" });
  await press(host, "発言録を作る");
  await expect(dialog).toContainText("ElevenLabsへ送ります。");
  await host.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(textsRow(host).getByRole("button", { name: "発言録を作る" })).toBeFocused();
  expect(mock.texts.orders).toEqual([]);

  await press(host, "発言録を作る");
  await dialog.getByLabel("名前や用語（任意）").fill("配色ノート");
  await dialog.getByRole("button", { name: "作る", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expectRow(host, "順番を待っています", "やめる");
  // The button that had the focus is gone, and this one is in its place.
  await expect(textsRow(host).getByRole("button", { name: "やめる" })).toBeFocused();
  const asked = { terms: ["配色ノート"], summary: true, replace: false, shown: services };
  expect(mock.texts.orders).toEqual([{ recording: of.recording, what: "transcript", asked }]);

  // Somebody else has pressed the same button. The list then says so too.
  await clear(host, of);
  await host.reload();
  await expectRow(host, "まだ作っていません", "発言録を作る");
  await host.route("**/recordings", (route) => route.abort());
  await press(host, "発言録を作る");
  await order(host, of);
  await dialog.getByRole("button", { name: "作る", exact: true }).click();
  await expect(dialog).toContainText("ほかの人が先に始めました。");
  await host.unroute("**/recordings");
  await host.keyboard.press("Escape");
  await expectRow(host, "順番を待っています", "やめる");
  expect(mock.texts.orders).toHaveLength(2);
});

test("a server without services offers nothing, and still shows what it has", async ({ person, mock }) => {
  const host = await person("A");
  await createRoom(host);
  const room = mock.lastRoomId;
  await recordOnce(host, room);
  await host.goto(`/meetings/${room}/recordings`);
  await expectNoRow(host);
  mock.texts.put({ said: talk.slice(0, 2) });
  await recordOnce(host, room);
  await host.reload();
  await expectNoRowYet(host);
  await expectRow(host, "2件の発言", "発言録を開く", "発言録を保存");
  await press(host, "発言録を開く");
  await expect(host.getByRole("heading", { level: 1, name: "発言録" })).toBeVisible();
});

/** Two recordings are there, and one of them has none. */
async function expectNoRowYet(page: Page) {
  await expect(page.getByRole("link", { name: "全員の音声（ミックス）を保存" })).toHaveCount(2);
  await expect(textsRow(page)).toHaveCount(1);
}

test("a transcript has an address of its own, with the way back to the list", async ({ person, mock }) => {
  const [host, invited, stranger] = [await person("A"), await person("C"), await person("D")];
  await mock.useServices(services);
  await createRoom(host, { title: "定例会議", access: "everyone", invited: ["C"] });
  const room = mock.lastRoomId;
  const recording = await recordOnce(host, room);
  mock.texts.put();
  const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
  const address = `/meetings/${room}/recordings/${recording}`;

  for (const page of [host, invited]) {
    await page.goto(`/meetings/${room}/recordings`);
    await press(page, "発言録を開く");
    await expect(heading(page, "発言録")).toBeFocused();
    expect(new URL(page.url()).pathname).toBe(address);
    await expect(page.getByText("定例会議")).toBeVisible();
    await press(page, "録画一覧に戻る");
    await expect(heading(page, "録画一覧")).toBeFocused();
    expect(new URL(page.url()).pathname).toBe(`/meetings/${room}/recordings`);
    await page.goBack();
    await expect(heading(page, "発言録")).toBeVisible();
    await page.goForward();
    await expect(heading(page, "録画一覧")).toBeVisible();
    // By a link that somebody has kept.
    await page.goto(address);
    await expect(heading(page, "発言録")).toBeVisible();
  }
  await host.goto(`/meetings/${room}/recordings/unknown`);
  await expect(heading(host, "ページが見つかりません")).toBeVisible();
  await stranger.goto(address);
  await expect(heading(stranger, "このページは表示できません")).toBeVisible();

  // The host takes the permission back while somebody reads.
  await allow(host, room, "hosts");
  await expect(heading(invited, "このページは表示できません")).toBeVisible();
  await invited.reload();
  await expect(heading(invited, "このページは表示できません")).toBeVisible();
});

test("during a call a transcript opens in place of the list, for as long as somebody may see it", async ({ person, mock }) => {
  const [host, guest] = [await person("A"), await person()];
  await mock.useServices(services);
  const link = await createRoom(host, { access: "everyone" });
  const room = mock.lastRoomId;
  await recordOnce(host, room);
  mock.texts.put();
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  const access = host.getByRole("radio", { name: "参加者全員" });
  const transcript = (page: Page) => page.getByRole("region", { name: "発言録" });

  for (const page of [host, guest]) {
    await openRecords(page);
    await press(page, "発言録を開く");
    await expect(transcript(page)).toBeVisible();
    await expect(page.getByRole("button", { name: "全員の音声（ミックス）を再生" })).toHaveCount(0);
  }
  // The panel belongs to it alone.
  await expect(access).toHaveCount(0);
  await press(host, "録画一覧に戻る");
  await expect(access).toBeVisible();
  await expect(host.getByRole("button", { name: "発言録を開く" })).toBeFocused();

  // Whoever asks for the list gets the list.
  await press(host, "発言録を開く");
  await expect(transcript(host)).toBeVisible();
  await press(host, "録画一覧");
  await expect(access).toBeVisible();
  await expect(host.getByRole("button", { name: "録画一覧", exact: true })).toBeFocused();
  await press(host, "発言録を開く");
  await expect(transcript(host)).toBeVisible();
  await press(host, "パネルを閉じる");
  await openRecords(host);
  await expect(access).toBeVisible();

  // What the host takes back goes at once, and does not come back open.
  await access.press("ArrowLeft");
  await expect(transcript(guest)).toHaveCount(0);
  await expect(guest.getByRole("button", { name: "録画一覧" })).toHaveCount(0);
  await access.check();
  await openRecords(guest);
  await expect(guest.getByRole("button", { name: "発言録を開く" })).toBeVisible();
  await expect(transcript(guest)).toHaveCount(0);
});

test("what a co-host has open about a transcript goes with the right to it", async ({ person, mock }) => {
  const [host, coHost] = [await person("A"), await person("B")];
  await mock.useServices(services);
  const link = await createRoom(host, { access: "everyone" });
  await recordOnce(host, mock.lastRoomId);
  await join(host, link, "司会");
  await join(coHost, link, "相方");
  await openRecords(coHost);
  await press(coHost, "発言録を作る");
  await expect(coHost.getByRole("dialog", { name: "発言録を作る" })).toBeVisible();

  await press(host, "その他の操作");
  await host.getByRole("menuitem", { name: "ミーティングの設定" }).click();
  const mark = host.getByRole("checkbox", { name: "参加者Bさん：共同ホスト" });
  await mark.uncheck();
  await expect(coHost.getByRole("dialog")).toHaveCount(0);
  await expectNoRow(coHost);
  await mark.check();
  await expectRow(coHost, "まだ作っていません", "発言録を作る");
  await expect(coHost.getByRole("dialog")).toHaveCount(0);
});

test("an older answer does not bring back what somebody has just stopped", async ({ person, mock }) => {
  const host = await person("A");
  await mock.useServices(services);
  await createRoom(host);
  const room = mock.lastRoomId;
  await order(host, { room, recording: await recordOnce(host, room) });
  await host.goto(`/meetings/${room}/recordings`);
  await expectRow(host, "順番を待っています", "やめる");

  let goOn = () => {};
  const held = new Promise<void>((done) => (goOn = done));
  let isLate = true;
  const isAsked = host.waitForEvent("requestfinished", (request) => request.url().includes("/transcript/making"));
  const late = new Promise<void>((done) => {
    void host.route("**/api/rooms/*/recordings", async (route) => {
      const response = await route.fetch();
      if (!isLate) return route.fulfill({ response });
      isLate = false;
      done();
      await held;
      await route.fulfill({ response });
    });
  });
  await late;
  await press(host, "やめる");
  await press(host, stopFirst.confirm);
  await isAsked;
  await expectRow(host, "まだ作っていません", "発言録を作る");
  const answered = host.waitForEvent("requestfinished", (request) => request.url().endsWith("/recordings"));
  goOn();
  await answered;
  await host.waitForTimeout(300);
  expect(await textsRow(host).locator("small").textContent()).toBe("まだ作っていません");
});

/** Deletes the transcript that is open on this page, which then says so on the list. */
async function deleteTranscript(page: Page) {
  const view = page.getByRole("region", { name: "発言録" }).or(page.getByRole("main").and(page.locator(".transcript")));
  await view.getByRole("button", { name: "その他の操作" }).click();
  await page.getByRole("menuitem", { name: "発言録と要約を削除" }).click();
  await press(page, "削除する");
  await expect(page.locator("#toast")).toHaveText("発言録を削除しました。");
  await expectRow(page, "まだ作っていません", "発言録を作る");
}

test("after a transcript is deleted the list is there and says so, wherever it was opened", async ({ person, mock }) => {
  const host = await person("A");
  await mock.useServices(services);
  const link = await createRoom(host);
  const room = mock.lastRoomId;
  await recordOnce(host, room);

  mock.texts.put();
  await host.goto(`/meetings/${room}/recordings`);
  await press(host, "発言録を開く");
  await deleteTranscript(host);
  await expect(host.getByRole("heading", { level: 1, name: "録画一覧" })).toBeVisible();

  mock.texts.put();
  await join(host, link, "司会");
  await openRecords(host);
  await press(host, "発言録を開く");
  await deleteTranscript(host);
  await expect(host.getByRole("button", { name: "退出" })).toBeVisible();

  mock.texts.put();
  await press(host, "退出");
  await press(host, "発言録を開く");
  await deleteTranscript(host);
  await expect(host.getByRole("heading", { level: 1, name: "録画一覧" })).toBeVisible();
});

const told = (page: Page) => page.getByTestId("told-notice");
const sentence =
  "録画した音声、発言の文章、参加者の名前、ミーティングの名前は、発言録と要約を作るために、外部のサービス（ElevenLabs、Anthropic）へ送られることがあります。";

test("everybody in a call is told where a recording may go, for each recording and until they close it", async ({ person, mock }) => {
  const [host, guest] = [await person("A"), await person()];
  await mock.useServices(services);
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  for (const page of [host, guest]) await expect(told(page)).toHaveCount(0);

  await chooseRecording(host, "音声のみ");
  for (const page of [host, guest]) await expect(told(page)).toContainText(sentence);
  const close = told(guest).getByRole("button", { name: "閉じる" });
  await close.click();
  await expect(told(guest)).toHaveCount(0);
  await expect(told(host)).toBeVisible();

  // Closed for this recording, not for the next one.
  await chooseRecording(host, "映像も録画する");
  await expect(guest.getByTestId("recording-notice")).toHaveText("映像と音声を録画中");
  await expect(told(guest)).toHaveCount(0);
  await chooseRecording(host, "録画を停止");
  await expect(guest.getByTestId("recording-notice")).toHaveText("");
  await expect(told(host)).toHaveCount(0);
  await chooseRecording(host, "音声のみ");
  await expect(told(guest)).toContainText(sentence);

  // Nobody knows whether whoever comes back by a reload has read it.
  await close.click();
  await guest.reload();
  await expect(told(guest)).toContainText(sentence);

  // Closing it was about these services, and not about others.
  await close.click();
  await mock.useServices({ speech: { name: "Microsoft Azure", outside: true }, summary: null });
  await expect(told(guest)).toContainText("Microsoft Azure");
});

test("nobody is told of anything where nothing leaves this server", async ({ person, mock }) => {
  const [host, guest] = [await person("A"), await person()];
  const link = await createRoom(host);
  await join(host, link, "司会");
  await chooseRecording(host, "音声のみ");
  for (const inside of [null, { speech: { name: "社内の音声認識", outside: false }, summary: null }]) {
    await mock.useServices(inside);
    await join(guest, link, "参加者E");
    await expect(guest.getByTestId("recording-notice")).toHaveText("音声のみを録音中");
    for (const page of [host, guest]) await expect(told(page)).toHaveCount(0);
    await guest.getByRole("button", { name: "退出" }).click();
  }
});
