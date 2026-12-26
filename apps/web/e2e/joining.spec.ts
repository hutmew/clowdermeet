import type { Page } from "@playwright/test";
import { accountOf, expect, createRoom, expectPlaying, join, openPeople, test, voiceOf } from "./fixtures";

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
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await pressJoin(guest, link);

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
  const link = await createRoom(await person("A"));
  await pressJoin(guest, link, true);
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
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会");
  await expect(host.getByRole("button", { name: "録画を開始" })).toBeVisible();
  expect(new URL(host.url()).pathname).toBe("/join");
});

test("an address that leads nowhere says so and leads to the first page", async ({ person }) => {
  const page = await person();
  for (const address of ["/join", "/nothing/here"]) {
    await page.goto(address);
    await expect(page.getByRole("heading", { name: "ページが見つかりません" })).toBeFocused();
    await expect(page.getByText("URL が正しいか確認してください。")).toBeVisible();
  }
  await page.getByRole("link", { name: "ホームに戻る" }).click();
  await expect(page.getByRole("heading", { name: "ログイン" })).toBeFocused();
});

test("a pasted invite link leads to its meeting", async ({ person }) => {
  const page = await person();
  const link = await createRoom(await person("A"));
  await page.goto("/");
  await page.getByRole("link", { name: "リンクで参加" }).click();
  const join = page.getByRole("button", { name: "参加する" });
  await expect(join).toBeDisabled();
  await page.getByLabel("招待リンク").fill("https://meet.example/");
  await expect(page.getByRole("alert")).toContainText("招待リンクが無効です。");
  await expect(join).toBeDisabled();
  await page.getByLabel("招待リンク").fill(` ${link} `);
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

test("the pages outside a meeting lead to the source", async ({ person, mock }) => {
  const page = await person("A");
  const stranger = await person();
  const expectLink = async (page: Page, where: string) => {
    // Not pressed: tests stay on this computer.
    const link = page.getByRole("link", { name: "ソースコード" });
    await expect(link, where).toHaveAttribute("href", "https://github.com/hutmew/clowdermeet");
    await expect(link).toHaveAttribute("target", "_blank");
    await expect(link).toHaveAttribute("rel", /\bnoopener\b/);
  };
  const link = await createRoom(page);
  const meeting = `/meetings/${mock.lastRoomId}`;
  const challenge = "0".repeat(64);
  const password = `/password#${mock.accounts.passwordLink(accountOf(mock, "B"))}`;
  const addresses: [string, string][] = [
    ["/", "ホーム"],
    ["/?link", "ミーティングに参加"],
    ["/join", "ページが見つかりません"],
    ["/new", "ミーティングを作成"],
    [meeting, "テスト放送"],
    [`${meeting}/recordings`, "録画一覧"],
    ["/meetings/unknown", "このページは表示できません"],
    ["/settings", "設定"],
    ["/accounts", "アカウント管理"],
    ["/password", "このリンクは使えません"],
    [password, "パスワードの設定"],
    [`/app-login#port=50000&challenge=${challenge}`, "アプリへのログイン"],
    ["/app-login", "アプリへのログイン"],
    [link, "テスト放送"],
    ["/join/unknown", "この招待リンクは使えません"],
  ];
  // Without a login too, where the login form stands at most of them.
  for (const who of [page, stranger]) {
    for (const [address, title] of addresses) {
      await who.goto(address);
      await expect(who.getByRole("heading", { level: 1, name: who === page ? title : /./ }), address).toBeVisible();
      await expectLink(who, address);
    }
  }
});

test("a name of only spaces is explained", async ({ person }) => {
  const page = await person();
  const link = await createRoom(await person("A"));
  await page.goto(link);
  const name = page.getByLabel("表示名");
  await name.fill("　 ");
  await page.getByRole("button", { name: "参加する" }).click();
  expect(await name.evaluate((input: HTMLInputElement) => input.validationMessage)).toBe("入力してください。");
  await expect(name).toBeFocused();
});

const meter = (page: Page) => page.locator(".meter .hot");

test("the microphone can be tried before joining, and is open only for that", async ({ person }) => {
  const page = await person();
  const link = await createRoom(await person("A"));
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
  await page.goto(link);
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
  const link = await createRoom(await person("A"));
  let goOn = () => {};
  const held = new Promise<void>((resume) => (goOn = resume));
  await page.route("**/api/invites/*/join", async (route) => {
    await held;
    await route.continue();
  });
  await page.goto(link);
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
  const link = await createRoom(await person("A"));
  let known = false;
  await page.route("**/api/invites/*", (route) =>
    known ? route.continue() : route.fulfill({ status: 404, json: { code: "not_found", message: "" } }),
  );
  await page.goto(link);
  const unusable = page.getByRole("heading", { name: "この招待リンクは使えません" });
  await expect(unusable).toBeFocused();
  known = true;
  await page.getByRole("button", { name: "招待を再確認" }).click();
  await expect(page.getByRole("heading", { name: "テスト放送" })).toBeFocused();
});
