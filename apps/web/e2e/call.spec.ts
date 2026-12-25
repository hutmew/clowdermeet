import { expect, createRoom, expectPlaying, join, openPeople, people, test, voiceOf } from "./fixtures";
import { DEAD_PORT, SIGNAL_PROXY_PORT } from "./ports";

test("creating a room gives one link per role and they can be copied", async ({ person }) => {
  const page = await person();
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const links = await createRoom(page);
  expect(new Set(Object.values(links)).size).toBe(3);
  await page.getByRole("button", { name: "ゲストのリンクをコピー" }).click();
  await expect(page.getByText("リンクをコピーしました")).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(links.guest);
  await page.reload();
  await expect(page.getByRole("textbox", { name: "ホスト 司会のリンク" })).toHaveValue(links.host);
});

test("two people see and hear each other, with roles, mute, camera and screen share", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会", true);
  await join(guest, links.guest, "ゲスト太郎", true);

  await expectPlaying(host, "ゲスト太郎の映像");
  await expectPlaying(guest, "司会の映像");
  await expectPlaying(guest, "ゲスト太郎（あなた）の映像");

  for (const page of [host, guest]) await openPeople(page);
  const everybody = people(guest, 2).getByRole("listitem");
  // Exact, because the guest's name contains the word for their role.
  await expect(everybody.filter({ hasText: "司会" }).getByText("ホスト", { exact: true })).toBeVisible();
  await expect(everybody.filter({ hasText: "ゲスト太郎" }).getByText("ゲスト", { exact: true })).toBeVisible();

  // Remote sound arrives: the guest's audio element carries the fake microphone's beeps.
  await expect(host.locator("body > audio")).toHaveCount(1);
  const peak = await host.evaluate(async () => {
    const element = document.querySelector<HTMLAudioElement>("body > audio")!;
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    context.createMediaStreamSource(element.srcObject as MediaStream).connect(analyser);
    const samples = new Float32Array(analyser.fftSize);
    let peak = 0;
    for (let i = 0; i < 30; i++) {
      await new Promise((done) => setTimeout(done, 100));
      analyser.getFloatTimeDomainData(samples);
      peak = Math.max(peak, ...samples.map(Math.abs));
    }
    await context.close();
    return peak;
  });
  expect(peak).toBeGreaterThan(0.01);

  await guest.getByRole("button", { name: "ミュートする" }).click();
  await expect(host.getByRole("listitem").filter({ hasText: "ゲスト太郎" })).toContainText("ミュート中");
  await guest.getByRole("button", { name: "ミュートを解除" }).click();
  await expect(host.getByRole("listitem").filter({ hasText: "ゲスト太郎" })).toContainText("マイクON");

  await guest.getByRole("button", { name: "カメラを切る" }).click();
  await expect(host.getByLabel("ゲスト太郎の映像", { exact: true })).toHaveCount(0);
  await guest.getByRole("button", { name: "カメラを入れる" }).click();
  await expectPlaying(host, "ゲスト太郎の映像");

  await guest.getByRole("button", { name: "画面を共有" }).click();
  await expectPlaying(host, "ゲスト太郎の画面");
  await guest.getByRole("button", { name: "共有を停止" }).click();
  await expect(host.getByLabel("ゲスト太郎の画面", { exact: true })).toHaveCount(0);

  await guest.getByRole("button", { name: "機器の設定" }).click();
  const microphones = guest.getByRole("combobox", { name: "マイク" });
  const usable = microphones.locator("option:not([disabled])");
  await expect(usable).toHaveCount(3);
  const ids = await usable.evaluateAll((options) => options.map((o) => (o as HTMLOptionElement).value));
  await microphones.selectOption(ids.at(-1)!);
  await expect(microphones).toHaveValue(ids.at(-1)!);
  await guest.getByRole("button", { name: "完了" }).click();
  await expect(guest.getByRole("dialog")).toHaveCount(0);

  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByRole("heading", { name: "会議から退出しました" })).toBeFocused();
  await expect(people(host, 1)).toBeVisible();
});

test("devices chosen before joining are the ones used", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await host.goto(links.host);
  await host.getByLabel("表示名").fill("司会");
  await host.getByText("機器の設定").click();
  const pick = async (name: string) => {
    const select = host.getByRole("combobox", { name });
    await expect(select.locator("option:not([disabled])")).toHaveCount(3);
    const id = await select.locator("option:not([disabled])").last().getAttribute("value");
    await select.selectOption(id!);
    return id!;
  };
  const microphone = await pick("マイク");
  const speaker = await pick("スピーカー");
  await host.getByRole("button", { name: "参加する" }).click();
  await join(guest, links.guest, "ゲスト太郎");

  await host.getByRole("button", { name: "機器の設定" }).click();
  await expect(host.getByRole("combobox", { name: "マイク" })).toHaveValue(microphone);
  await expect
    .poll(() => host.locator("body > audio").evaluate((a: HTMLAudioElement) => a.sinkId))
    .toBe(speaker);
});

test("signalling loss shows a reconnect message, and being removed is explained", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  await join(host, links.host, "司会");

  mock.setSignal(false);
  await expect(host.getByText("接続が不安定です。再接続しています。")).toBeVisible();
  mock.setSignal(true);
  await expect(host.getByText("接続が不安定です。再接続しています。")).toBeHidden({ timeout: 30_000 });
  await openPeople(host);
  await expect(people(host, 1)).toBeVisible();

  // It says so again the next time, and can be closed.
  mock.setSignal(false);
  await host.getByTestId("connection-notice").getByRole("button", { name: "閉じる" }).click();
  await expect(host.getByTestId("connection-notice")).toHaveCount(0);
  await expect(host.getByRole("img", { name: "接続が切れています" })).toBeVisible();
  mock.setSignal(true);
  await expect(host.getByRole("img", { name: "接続良好" })).toBeVisible({ timeout: 30_000 });

  await mock.removeParticipant(mock.lastRoomId, "司会");
  await expect(host.getByRole("heading", { name: "ホストにより退出しました" })).toBeVisible();
});

test("a call server that is down is explained", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  mock.livekitUrl = `ws://127.0.0.1:${DEAD_PORT}`;
  await host.goto(links.host);
  await host.getByLabel("表示名").fill("司会");
  await host.getByRole("button", { name: "参加する" }).click();
  await expect(host.getByText("通話サーバーに接続できません。")).toBeVisible({ timeout: 30_000 });
});

test("an API server that is down is explained, and the page recovers", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  const guest = await person();
  await mock.closeApi();
  try {
    await guest.goto(links.guest);
    await expect(guest.getByRole("alert").filter({ hasText: "サーバーに接続できません" })).toBeVisible();
    const creator = await person();
    await creator.goto("/");
    await creator.getByLabel("ミーティング名").fill("a");
    await creator.getByLabel("ホストの名前").fill("b");
    await creator.getByRole("button", { name: "作成してリンクを発行" }).click();
    await expect(creator.getByRole("alert").filter({ hasText: "サーバーに接続できません" })).toBeVisible();
  } finally {
    await mock.listenApi();
  }
  await expect(guest.getByLabel("表示名")).toBeVisible({ timeout: 15_000 });
});

test("an unknown invite is explained", async ({ person }) => {
  const page = await person();
  await page.goto("/join/nothing-here");
  await expect(page.getByRole("heading", { name: "この招待リンクは使えません" })).toBeFocused();
  await expect(page.getByRole("alert")).toHaveText("リンクが正しいか、送ってくれた人に確認してください。");
});

test("a microphone that fails on joining still lets the person in to listen", async ({ person }) => {
  const host = await person();
  const links = await createRoom(host);
  await host.context().addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      throw new DOMException("Permission denied", "NotAllowedError");
    };
  });
  // Device names are already allowed in this browser, so only joining asks for the microphone.
  await host.goto(links.host);
  await host.getByLabel("表示名").fill("司会");
  await host.getByRole("button", { name: "参加する" }).click();
  await expect(host.getByRole("alert").filter({ hasText: "マイクが使えません。" })).toBeVisible();
  await expect(host.getByRole("button", { name: "退出" })).toBeVisible();
  await openPeople(host);
  await expect(voiceOf(host, "（あなた）")).toContainText("音声なし");
});
