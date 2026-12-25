import type { Page } from "@playwright/test";
import { expect, createRoom, expectPlaying, join, openPeople, test, voiceOf } from "./fixtures";

type Held = { answerPrompt: () => void; opened: MediaStreamTrack[] };

/** Stands in for a permission prompt that nobody has answered yet. */
async function holdMicrophonePrompt(page: Page) {
  // The page asks once by itself for the device names. That has to be over first.
  await expect(page.getByLabel("マイク", { exact: true }).locator("option:not([disabled])")).toHaveCount(3);
  await page.evaluate(() => {
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    let answer!: () => void;
    const answered = new Promise<void>((done) => (answer = done));
    const held: Held = { answerPrompt: answer, opened: [] };
    Object.assign(window, { held });
    navigator.mediaDevices.getUserMedia = async (constraints) => {
      await answered;
      const stream = await real(constraints);
      held.opened.push(...stream.getTracks());
      return stream;
    };
  });
}

const answerPrompt = (page: Page) => page.evaluate(() => (window as unknown as { held: Held }).held.answerPrompt());

async function pressJoin(page: Page, url: string, camera = false) {
  await page.goto(url);
  await page.getByLabel("表示名").fill("ゲスト太郎");
  if (camera) {
    await page.getByRole("button", { name: "カメラをオン" }).click();
    await expectPlaying(page, "カメラのプレビュー");
  }
  await holdMicrophonePrompt(page);
  await page.getByRole("button", { name: "参加する" }).click();
}

test("an unanswered microphone prompt does not keep the person on the join form", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await pressJoin(guest, links.guest);

  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible();
  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await expect(guest.getByTestId("recording-notice")).toContainText("録音中");

  await answerPrompt(guest);
  await openPeople(guest);
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
});

test("leaving before the prompts are answered leaves nothing open afterwards", async ({ person }) => {
  const guest = await person();
  const links = await createRoom(guest);
  await pressJoin(guest, links.guest, true);
  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByRole("heading", { name: "会議から退出しました" })).toBeVisible();

  await answerPrompt(guest);
  const opened = () =>
    guest.evaluate(() =>
      (window as unknown as { held: Held }).held.opened.map((track) => `${track.kind} ${track.readyState}`),
    );
  await expect.poll(async () => (await opened()).sort()).toEqual(["audio ended", "video ended"]);
  // Long enough for something to be opened once more if it was going to be.
  await guest.waitForTimeout(1000);
  expect(await opened()).toHaveLength(2);
});

test("the address bar does not show the invite", async ({ person }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await expect(host.getByRole("button", { name: "録画を開始" })).toBeVisible();
  expect(new URL(host.url()).pathname).toBe("/join");
});

test("an address that leads nowhere says so and offers to create a meeting", async ({ person }) => {
  const page = await person();
  for (const address of ["/join", "/nothing/here"]) {
    await page.goto(address);
    await expect(page.getByRole("heading", { name: "ページが見つかりません" })).toBeFocused();
    await expect(page.getByText("URL が正しいか確認してください。")).toBeVisible();
  }
  await page.getByRole("link", { name: "ミーティングを作成" }).click();
  await expect(page.getByLabel("ミーティング名")).toBeVisible();
});

test("a pasted invite link leads to its meeting", async ({ person }) => {
  const page = await person();
  const links = await createRoom(await person());
  await page.goto("/");
  await page.getByRole("link", { name: "リンクで参加" }).click();
  const join = page.getByRole("button", { name: "参加する" });
  await expect(join).toBeDisabled();
  await page.getByLabel("招待リンク").fill("https://meet.example/");
  await expect(page.getByRole("alert")).toContainText("招待リンクが無効です。");
  await expect(join).toBeDisabled();
  await page.getByLabel("招待リンク").fill(` ${links.guest} `);
  await join.click();
  await expect(page.getByLabel("表示名")).toBeVisible();
});

test("a damaged link is explained instead of leaving a blank page", async ({ person }) => {
  const page = await person();
  // Vite refuses such an address itself, so it is given the page that our server would.
  await page.route("**/join/abc%ZZ", async (route) => route.fulfill({ response: await route.fetch({ url: "/" }) }));
  await page.goto("/join/abc%ZZ");
  await expect(page.getByRole("heading", { name: "この招待リンクは使えません" })).toBeFocused();
});

test("the pages outside a meeting lead to the source", async ({ person }) => {
  const page = await person();
  const expectLink = async () => {
    // Not pressed: tests stay on this computer.
    const link = page.getByRole("link", { name: "ソースコード" });
    await expect(link).toHaveAttribute("href", "https://github.com/hutmew/clowdermeet");
    await expect(link).toHaveAttribute("target", "_blank");
    await expect(link).toHaveAttribute("rel", /\bnoopener\b/);
  };
  for (const address of ["/", "/?link", "/join"]) {
    await page.goto(address);
    await expectLink();
  }
  const links = await createRoom(page);
  await expectLink();
  await page.goto(links.guest);
  await expect(page.getByLabel("表示名")).toBeVisible();
  await expectLink();
});

test("a name of only spaces is explained", async ({ person }) => {
  const page = await person();
  const links = await createRoom(page);
  await page.goto(links.guest);
  const name = page.getByLabel("表示名");
  await name.fill("　 ");
  await page.getByRole("button", { name: "参加する" }).click();
  expect(await name.evaluate((input: HTMLInputElement) => input.validationMessage)).toBe("入力してください。");
  await expect(name).toBeFocused();
});

const meter = (page: Page) => page.locator(".meter .hot");

test("the microphone can be tried before joining, and is open only for that", async ({ person }) => {
  const page = await person();
  const links = await createRoom(await person());
  await page.addInitScript(() => {
    const opened: MediaStreamTrack[] = [];
    Object.assign(window, { opened });
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (wanted) => {
      const stream = await real(wanted);
      opened.push(...stream.getTracks());
      return stream;
    };
  });
  const open = () =>
    page.evaluate(
      () => (window as unknown as { opened: MediaStreamTrack[] }).opened.filter((t) => t.readyState === "live").length,
    );
  await page.goto(links.guest);
  const settings = page.getByText("機器の設定");
  await expect(settings).toBeVisible();
  expect(await open()).toBe(0);

  await settings.click();
  // The synthetic microphone beeps once a second.
  await expect.poll(() => meter(page).count(), { intervals: [50] }).toBeGreaterThan(5);
  await expect.poll(() => meter(page).count(), { intervals: [50] }).toBeLessThan(3);
  // Named as what they are, before anybody has chosen one.
  const microphone = page.getByRole("combobox", { name: "マイク" });
  await expect(microphone).toHaveValue("default");
  await expect(page.getByRole("combobox", { name: "カメラ" })).not.toHaveValue("");
  await microphone.selectOption({ index: 2 });
  await expect.poll(() => meter(page).count(), { intervals: [50] }).toBeGreaterThan(5);
  await expect.poll(open).toBe(1);

  await page.getByRole("button", { name: "マイクをオフ" }).click();
  await expect.poll(open).toBe(0);
  await expect(meter(page)).toHaveCount(0);
  await page.getByRole("button", { name: "マイクをオン" }).click();
  await expect.poll(open).toBe(1);
  await settings.click();
  await expect.poll(open).toBe(0);
});

test("whoever mutes themselves while it is connecting comes in muted", async ({ person }) => {
  const page = await person();
  const links = await createRoom(page);
  let goOn = () => {};
  const held = new Promise<void>((resume) => (goOn = resume));
  await page.route("**/api/invites/*/join", async (route) => {
    await held;
    await route.continue();
  });
  await page.goto(links.guest);
  await page.getByLabel("表示名").fill("ゲスト太郎");
  await page.getByRole("button", { name: "参加する" }).click();
  await expect(page.getByRole("button", { name: "接続しています…" })).toBeVisible();
  await page.getByRole("button", { name: "マイクをオフ" }).click();
  goOn();
  await expect(page.getByRole("button", { name: "退出" })).toBeVisible();
  expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("clowdermeet:stay")!).stay.microphone)).toBe(false);
});

test("an invite can be checked again", async ({ person }) => {
  const page = await person();
  const links = await createRoom(await person());
  let known = false;
  await page.route("**/api/invites/*", (route) =>
    known ? route.continue() : route.fulfill({ status: 404, json: { code: "not_found", message: "" } }),
  );
  await page.goto(links.guest);
  const unusable = page.getByRole("heading", { name: "この招待リンクは使えません" });
  await expect(unusable).toBeFocused();
  known = true;
  await page.getByRole("button", { name: "招待を再確認" }).click();
  await expect(page.getByRole("heading", { name: "テスト放送" })).toBeFocused();
});

test("a meeting is not created with a name of only spaces", async ({ person }) => {
  const page = await person();
  await page.goto("/");
  await page.getByLabel("ミーティング名").fill("定例");
  const host = page.getByLabel("ホストの名前");
  const complaint = () => host.evaluate((input: HTMLInputElement) => input.validationMessage);
  await host.fill("　 ");
  await page.getByRole("button", { name: "作成してリンクを発行" }).click();
  expect(await complaint()).toBe("入力してください。");
  await expect(host).toBeFocused();
  await host.fill("司会");
  expect(await complaint()).toBe("");
  await page.getByRole("button", { name: "作成してリンクを発行" }).click();
  await expect(page.getByRole("textbox", { name: "ホスト 司会のリンク" })).toBeVisible();
});

test("the form stops at ten co-hosts and says so", async ({ person }) => {
  const page = await person();
  await page.goto("/");
  const add = page.getByRole("button", { name: "共同ホストを追加" });
  for (let i = 0; i < 10; i++) await add.click();
  await expect(page.getByText("共同ホストは10人までです。")).toBeVisible();
  await expect(page.getByRole("textbox", { name: /共同ホスト\d+の名前/ })).toHaveCount(10);
  await expect(add).toHaveCount(0);
  await page.getByRole("button", { name: "共同ホスト3を削除" }).click();
  await expect(page.getByRole("textbox", { name: /共同ホスト\d+の名前/ })).toHaveCount(9);
  await expect(add).toBeVisible();
});
