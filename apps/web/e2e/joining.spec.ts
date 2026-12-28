import type { Page } from "@playwright/test";
import {
  accountOf,
  createMeeting,
  createRoom,
  expect,
  expectPlaying,
  fillLogin,
  join,
  nameOf,
  openPeople,
  test,
  voiceOf,
} from "./fixtures";
import type { MockServer } from "./mock-server";
import { services } from "./mock-texts";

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
  await page.getByLabel("表示名").fill("参加者E");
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
    ["/register", "アカウントを作る"],
    ["/forgot", "パスワードの再設定"],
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
  await page.getByLabel("表示名").fill("参加者E");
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

const loginDialog = (page: Page) => page.getByRole("dialog", { name: "ログイン" });

/** Presses a link of the login dialog on this page, and does in the new tab what it is for. */
async function registerInNewTab(page: Page, mock: MockServer, email: string, name: string): Promise<Page> {
  await loginDialog(page).getByLabel("メールアドレス").fill("typed@example.com");
  const opened = page.context().waitForEvent("page");
  await loginDialog(page).getByRole("link", { name: "アカウントを作る" }).click();
  const tab = await opened;
  await expect(tab.getByRole("heading", { level: 1, name: "アカウントを作る" })).toBeVisible();
  // It could only have come in the address, where others would see it.
  expect(new URL(tab.url()).pathname + new URL(tab.url()).search + new URL(tab.url()).hash).toBe("/register");
  await expect(tab.getByLabel("メールアドレス")).toHaveValue("");
  expect(await tab.evaluate(() => window.opener)).toBeNull();
  await tab.getByLabel("メールアドレス").fill(email);
  await tab.getByRole("button", { name: "確認コードを送る" }).click();
  await tab.getByLabel("確認コード").fill(mock.registering.codeFor(email));
  await tab.getByRole("button", { name: "次へ" }).click();
  await tab.getByLabel("名前", { exact: true }).fill(name);
  await tab.getByLabel("パスワード", { exact: true }).fill(`seven quiet lanterns ${name}`);
  await tab.getByRole("button", { name: "登録してログイン" }).click();
  await expect(tab.getByRole("heading", { level: 1, name: "ホーム" })).toBeVisible();
  return tab;
}

test("whoever makes an account from the login dialog before a call finds it on that page", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const link = await createMeeting(await person("A"), { invited: ["g@example.com"], guestEntry: "closed" });
  const page = await person();
  await page.goto(link);
  await page.getByRole("button", { name: "ログイン" }).click();
  await expect(loginDialog(page).getByRole("link", { name: "パスワードを忘れた方はこちら" })).toHaveAttribute("href", "/forgot");
  await registerInNewTab(page, mock, "g@example.com", "参加者G");
  await expect(loginDialog(page)).toHaveCount(0);
  await expect(page.getByText("参加者Gさんでログイン中")).toBeVisible();
  await expect(page.getByLabel("表示名")).toHaveValue("参加者G");
  await page.getByRole("button", { name: "参加する" }).click();
  await expect(page.getByRole("button", { name: "退出" })).toBeVisible();
});

test("the login dialog before a call stays when another tab logs out", async ({ person }) => {
  const link = await createRoom(await person("A"), { guestEntry: "closed", invited: ["C"] });
  const page = await person("D");
  const other = await page.context().newPage();
  await other.goto("/");
  await page.goto(link);
  await page.getByRole("button", { name: "別のアカウントでログイン" }).click();
  await loginDialog(page).getByLabel("メールアドレス").fill("c@example.com");
  await other.getByRole("button", { name: `アカウント：${nameOf("D")}` }).click();
  await other.getByRole("menuitem", { name: "ログアウト" }).click();
  await expect(page.getByText("ホストが、ゲストの参加を受け付けていません。")).toBeVisible();
  await expect(loginDialog(page).getByLabel("メールアドレス")).toHaveValue("c@example.com");
  await fillLogin(page, "C");
  await expect(page.getByText(`${nameOf("C")}さんでログイン中`)).toBeVisible();
});

test("whoever makes an account during a call has it there, and never leaves the call", async ({ person, mock }) => {
  mock.registering.who = "anybody";
  const host = await person("A");
  const guests = [await person(), await person()] as const;
  const link = await createMeeting(host, { invited: ["g@example.com"] });
  await join(host, link, "司会");
  await openPeople(host);
  for (const [i, guest] of guests.entries()) {
    await join(guest, link, `ゲスト${i}`);
    await guest.evaluate(() => Object.assign(window, { same: true }));
    await guest.getByRole("button", { name: "その他の操作" }).click();
    await guest.getByRole("menuitem", { name: "ログイン" }).click();
    await expect(loginDialog(guest).getByText("通話はつながったままです。")).toBeVisible();
  }
  const [invited, stranger] = guests;
  await registerInNewTab(invited, mock, "g@example.com", "参加者G");
  await expect(loginDialog(invited)).toHaveCount(0);
  await expect(voiceOf(host, "ゲスト0")).toContainText("招待メンバー");

  // An account that this meeting does not know. The dialog says so.
  await registerInNewTab(stranger, mock, "h@example.com", "参加者H");
  await expect(loginDialog(stranger)).toContainText("参加者Hさんは、このミーティングに招待されていません。");
  for (const guest of guests) {
    await expect(guest.getByRole("button", { name: "退出" })).toHaveCount(1);
    expect(await guest.evaluate(() => (window as unknown as { same?: true }).same)).toBe(true);
  }
});

test("whoever joins a recorded call reads first where it may go, and once more in the call until they close it", async ({ person, mock }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await join(host, link, "司会");
  const sentence = (page: Page) => page.getByText(/外部のサービス（ElevenLabs、Anthropic）へ送られることがあります。/);
  const isRecorded = (page: Page) => expect(page.getByTestId("recording-notice")).toContainText("録音中");

  // Nothing goes anywhere as long as nothing is recorded.
  await mock.useServices(services);
  const early = await person();
  await early.goto(link);
  await expect(early.getByRole("button", { name: "参加する", exact: true })).toBeVisible();
  await expect(sentence(early)).toHaveCount(0);

  // Nobody is told of services that are not there.
  await mock.useServices(null);
  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await isRecorded(host);
  const recorded = "この会議は録画中です。参加すると、あなたの音声と映像も記録されます。";
  await expect(early.locator(".notice").filter({ hasText: "録画中" })).toHaveText(recorded);

  await mock.useServices(services);
  await expect(sentence(early)).toHaveText(new RegExp(`^${recorded}録画した音声、`));
  await expect(sentence(host)).toBeVisible();
  await early.getByLabel("表示名").fill("参加者E");
  await early.getByRole("button", { name: "録画中の会議に参加" }).click();
  await isRecorded(early);
  await openPeople(early);
  await expect(voiceOf(early, "（あなた）")).toBeVisible();
  const again = early.getByTestId("told-notice");
  await expect(again).toContainText(/^録画した音声、.*へ送られることがあります。/);
  await again.getByRole("button", { name: "閉じる" }).click();
  await expect(sentence(early)).toHaveCount(0);
});

test("whoever joins by the keyboard, with the words about the services out of sight, reads them in the call", async ({ person, mock }) => {
  const host = await person("A");
  await mock.useServices(services);
  const link = await createRoom(host);
  await join(host, link, "司会");
  await host.getByRole("button", { name: "録画を開始" }).click();
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await expect(host.getByTestId("recording-notice")).toContainText("録音中");

  // A small phone. The words stand below the field for the name, and Return in it does not wait for them.
  const guest = await person();
  await guest.setViewportSize({ width: 320, height: 568 });
  await guest.goto(link);
  const before = guest.locator(".notice").filter({ hasText: "録画中" });
  await expect(before).toContainText("へ送られることがあります。");
  await guest.getByLabel("表示名").fill("参加者E");
  await expect(before).not.toBeInViewport();
  await guest.getByLabel("表示名").press("Enter");
  await expect(guest.getByTestId("told-notice")).toContainText("へ送られることがあります。");
  await expect(guest.getByTestId("told-notice")).toBeInViewport({ ratio: 1 });
});
