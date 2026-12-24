import type { Page } from "@playwright/test";
import { expect, createRoom, expectPlaying, join, test, voiceOf } from "./fixtures";

type Held = { answerPrompt: () => void; opened: MediaStreamTrack[] };

/** Stands in for a permission prompt that nobody has answered yet. */
async function holdMicrophonePrompt(page: Page) {
  // The page asks once by itself for the device names. That has to be over first.
  await expect(page.getByRole("combobox", { name: "マイク" }).locator("option:not([disabled])")).toHaveCount(3);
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
    await page.getByLabel("カメラをオンにして参加").check();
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
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
});

test("leaving before the prompts are answered leaves nothing open afterwards", async ({ person }) => {
  const guest = await person();
  const links = await createRoom(guest);
  await pressJoin(guest, links.guest, true);
  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByRole("heading", { name: "ミーティングから退出しました。" })).toBeVisible();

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

test("the address without an invite says that the invitation link is needed", async ({ person }) => {
  const page = await person();
  await page.goto("/join");
  await expect(page.getByRole("heading", { name: "招待が含まれていません" })).toBeVisible();
  await expect(page.getByText("このアドレスには招待が含まれていません。")).toContainText("受け取った招待リンクを使ってください");
});

test("a damaged link is explained instead of leaving a blank page", async ({ person }) => {
  const page = await person();
  // Vite refuses such an address itself, so it is given the page that our server would.
  await page.route("**/join/abc%ZZ", async (route) => route.fulfill({ response: await route.fetch({ url: "/" }) }));
  await page.goto("/join/abc%ZZ");
  await expect(page.getByRole("alert")).toContainText("この招待リンクは使えません");
});

test("the pages to create and to join a meeting lead to the source", async ({ person }) => {
  const page = await person();
  const expectLink = async () => {
    // Not pressed: tests stay on this computer.
    const link = page.getByRole("link", { name: "ソースコード" });
    await expect(link).toHaveAttribute("href", "https://github.com/hutmew/clowdermeet");
    await expect(link).toHaveAttribute("target", "_blank");
    await expect(link).toHaveAttribute("rel", /\bnoopener\b/);
  };
  await page.goto("/");
  await expectLink();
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
  await page.getByLabel("表示名").fill("　 ");
  await page.getByRole("button", { name: "参加する" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "表示名を入力してください。" })).toBeVisible();
});

test("the form stops at ten co-hosts and says so", async ({ person }) => {
  const page = await person();
  await page.goto("/");
  const add = page.getByRole("button", { name: "共同ホストを追加" });
  for (let i = 0; i < 10; i++) await add.click();
  await expect(page.getByText("共同ホストは10人までです。")).toBeVisible();
  await expect(add).toHaveAttribute("aria-disabled", "true");
  await add.click({ force: true });
  await expect(page.getByRole("textbox", { name: /共同ホスト\d+の名前/ })).toHaveCount(10);
});
