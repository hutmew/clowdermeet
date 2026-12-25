import { readFile } from "node:fs/promises";
import {
  chooseRecording,
  createRoom,
  expect,
  join,
  openRecords,
  recordCanvas,
  recordingMark,
  recordingTime,
  test,
} from "./fixtures";

test("keyboard: audio recording, upgrade to video, stop, list and playback", async ({ person, mock }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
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
  const late = await person();
  await late.goto(links.coHost);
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
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  mock.holdVideo = true;
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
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
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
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
  const host = await person();
  const links = await createRoom(host);
  mock.videoFile = await recordCanvas(host);
  await join(host, links.host, "司会");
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
  const host = await person();
  const behind = await person();
  const ahead = await person();
  for (const [page, shift] of [[behind, -300_000], [ahead, 300_000]] as const) {
    await page.context().addInitScript((ms) => {
      const real = Date.now;
      Date.now = () => real() + ms;
    }, shift);
  }
  const links = await createRoom(host);
  await join(behind, links.host, "司会");
  await join(ahead, links.guest, "ゲスト太郎");

  await chooseRecording(behind, "音声のみ");
  for (const page of [behind, ahead]) {
    for (const time of [recordingTime(page), page.getByRole("timer", { name: "通話時間" })]) {
      await expect(time).toHaveText(/^0:(0[1-9]|[1-5]\d)$/);
    }
  }
});

test("a state that nobody understands does not look like no recording", async ({ person, mock }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  await mock.garble();
  for (const page of [host, guest]) {
    await expect(page.getByTestId("recording-notice")).toHaveText("録画状態不明");
    await expect(page.getByRole("alert")).toHaveText("録画の状態を確認できません。");
    await expect(page.locator("header .rec")).toBeVisible();
    await expect(recordingMark(page)).toHaveCount(0);
  }
});

test("a refusal by the server is shown", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  mock.refuseRecording = true;
  await chooseRecording(host, "映像あり");
  await expect(host.getByRole("alert").filter({ hasText: "この操作は許可されていません" })).toBeVisible();
  await expect(host.getByTestId("recording-notice")).toHaveText("");
});
