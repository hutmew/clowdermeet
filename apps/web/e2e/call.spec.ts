import { expect, createRoom, expectPlaying, join, test, voiceOf } from "./fixtures";
import { DEAD_PORT, SIGNAL_PROXY_PORT } from "./ports";

test("creating a room gives one link per role and they can be copied", async ({ person }) => {
  const page = await person();
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const links = await createRoom(page);
  expect(new Set(Object.values(links)).size).toBe(3);
  await page.getByRole("button", { name: "ゲスト（全員共通）のリンクをコピー" }).click();
  await expect(page.getByText("コピーしました")).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(links.guest);
  await page.reload();
  await expect(page.getByRole("textbox", { name: "ホスト: 司会" })).toHaveValue(links.host);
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

  const people = guest.getByRole("region", { name: "参加者（2人）" });
  // Exact, because the guest's name contains the word for their role.
  await expect(people.getByRole("listitem").filter({ hasText: "司会" }).getByText("ホスト", { exact: true })).toBeVisible();
  await expect(people.getByRole("listitem").filter({ hasText: "ゲスト太郎" }).getByText("ゲスト", { exact: true })).toBeVisible();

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
  await guest.getByRole("button", { name: "画面共有を停止" }).click();
  await expect(host.getByLabel("ゲスト太郎の画面", { exact: true })).toHaveCount(0);

  await guest.getByText("機器の設定", { exact: true }).click();
  const microphones = guest.getByRole("combobox", { name: "マイク" });
  const usable = microphones.locator("option:not([disabled])");
  await expect(usable).toHaveCount(3);
  const ids = await usable.evaluateAll((options) => options.map((o) => (o as HTMLOptionElement).value));
  await microphones.selectOption(ids.at(-1)!);
  await expect(microphones).toHaveValue(ids.at(-1)!);

  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByRole("heading", { name: "ミーティングから退出しました。" })).toBeFocused();
  await expect(host.getByRole("region", { name: "参加者（1人）" })).toBeVisible();
});

test("devices chosen before joining are the ones used", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await host.goto(links.host);
  await host.getByLabel("表示名").fill("司会");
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

  await host.getByText("機器の設定", { exact: true }).click();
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
  await expect(host.getByRole("region", { name: "参加者（1人）" })).toBeVisible();

  await mock.removeParticipant(mock.lastRoomId, "司会");
  await expect(host.getByRole("heading", { name: "ミーティングから退出させられました。" })).toBeVisible();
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
  await expect(page.getByRole("alert")).toContainText("この招待リンクは使えません");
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
  await expect(host.getByRole("alert").filter({ hasText: "マイクの使用が許可されていません" })).toBeVisible();
  await expect(host.getByRole("button", { name: "退出" })).toBeVisible();
  await expect(voiceOf(host, "（あなた）")).toContainText("音声なし");
});
