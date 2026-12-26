import { expect, createRoom, expectPlaying, join, nameOf, openPeople, people, test, voiceOf } from "./fixtures";
import { DEAD_PORT, SIGNAL_PROXY_PORT } from "./ports";

test("everybody comes in by the same link, and the login gives the role", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host, { coHosts: ["B"], invited: ["C"] });
  const everybody = [
    { page: host, name: "司会", role: "ホスト", account: nameOf("A") },
    { page: await person("B"), name: "相方", role: "共同ホスト", account: nameOf("B") },
    { page: await person("C"), name: "出演者", role: "招待メンバー", account: nameOf("C") },
    // An account that is not invited, and nobody. The name is only what somebody has typed.
    { page: await person("D"), name: "聞く人", role: "ゲスト", account: nameOf("D") },
    { page: await person(), name: "葵（ホスト）", role: "ゲスト", account: null },
  ];
  for (const { page, name, role, account } of everybody) {
    await page.goto(link);
    await expect(page.locator("form").getByText(role, { exact: true })).toBeVisible();
    const loggedIn = page.getByText(/さんでログイン中$/);
    if (account) await expect(loggedIn).toHaveText(`${account}さんでログイン中`);
    else await expect(loggedIn).toHaveCount(0);
    await join(page, link, name);
  }
  await openPeople(host);
  const list = people(host, everybody.length).getByRole("listitem");
  for (const { name, role } of everybody) {
    await expect(list.filter({ hasText: name }).getByText(role, { exact: true })).toBeVisible();
  }
});

test("two people see and hear each other, with roles, mute, camera and screen share", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会", true);
  await join(guest, link, "ゲスト太郎", true);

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
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await host.goto(link);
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
  await join(guest, link, "ゲスト太郎");

  await host.getByRole("button", { name: "機器の設定" }).click();
  await expect(host.getByRole("combobox", { name: "マイク" })).toHaveValue(microphone);
  await expect
    .poll(() => host.locator("body > audio").evaluate((a: HTMLAudioElement) => a.sinkId))
    .toBe(speaker);
});

test("signalling loss shows a reconnect message, and being removed is explained", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  await join(host, link, "司会");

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
  await expect(host.getByRole("heading", { name: "会議から退出させられました" })).toBeVisible();
});

test("a call server that is down is explained", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  mock.livekitUrl = `ws://127.0.0.1:${DEAD_PORT}`;
  await host.goto(link);
  await host.getByLabel("表示名").fill("司会");
  await host.getByRole("button", { name: "参加する" }).click();
  await expect(host.getByText("通話サーバーに接続できません。")).toBeVisible({ timeout: 30_000 });
});

test("an API server that is down is explained, and the page recovers", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  const guest = await person();
  await host.goto("/new");
  const create = host.getByRole("button", { name: "作成する" });
  await expect(create).toBeVisible();
  await mock.closeApi();
  try {
    await guest.goto(link);
    await expect(guest.getByRole("alert").filter({ hasText: "サーバーに接続できません" })).toBeVisible();
    await create.click();
    await expect(host.getByRole("alert").filter({ hasText: "サーバーに接続できません" })).toBeVisible();
  } finally {
    await mock.listenApi();
  }
  await expect(guest.getByLabel("表示名")).toBeVisible({ timeout: 15_000 });
  await create.click();
  await expect(host.getByRole("textbox", { name: "招待リンク" })).toBeVisible();
});

test("an unknown invite is explained", async ({ person }) => {
  const page = await person();
  await page.goto("/join/nothing-here");
  await expect(page.getByRole("heading", { name: "この招待リンクは使えません" })).toBeFocused();
  await expect(page.getByRole("alert")).toHaveText(
    "リンクが新しくなったか、途中で切れている可能性があります。送ってくれた人に確認してください。",
  );
});

test("a microphone that fails on joining still lets the person in to listen", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await host.context().addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      throw new DOMException("Permission denied", "NotAllowedError");
    };
  });
  // Device names are already allowed in this browser, so only joining asks for the microphone.
  await host.goto(link);
  await host.getByLabel("表示名").fill("司会");
  await host.getByRole("button", { name: "参加する" }).click();
  await expect(host.getByRole("alert").filter({ hasText: "マイクが使えません。" })).toBeVisible();
  await expect(host.getByRole("button", { name: "退出" })).toBeVisible();
  await openPeople(host);
  await expect(voiceOf(host, "（あなた）")).toContainText("音声なし");
});
