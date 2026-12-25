// Who may see the recordings, the guest link, and the files themselves.
import type { Page } from "@playwright/test";
import {
  chooseRecording,
  createRoom,
  expect,
  join,
  openPeople,
  openRecords,
  people,
  recordingMark,
  test,
} from "./fixtures";

const listButton = (page: Page) => page.getByRole("button", { name: "録画一覧" });
const list = (page: Page) => page.getByRole("region", { name: "録画一覧" });
const everyone = (page: Page) => page.getByRole("radio", { name: "参加者全員" });
const hostsOnly = (page: Page) => page.getByRole("radio", { name: "ホストと共同ホストのみ" });

async function recordAudio(host: Page) {
  await chooseRecording(host, "音声のみ");
  await chooseRecording(host, "録画を停止");
  await expect(recordingMark(host)).toHaveAccessibleName("録画を開始");
}

test("only the host decides whether guests see the recordings, and it shows at once", async ({ person }) => {
  const host = await person();
  const coHost = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(coHost, links.coHost, "相方");
  await join(guest, links.guest, "ゲスト太郎");

  await openRecords(host);
  await expect(hostsOnly(host)).toBeChecked();
  await openPeople(guest);
  await expect(people(guest, 3)).toBeVisible();
  await expect(listButton(guest)).toHaveCount(0);
  // A co-host reads the setting and has nothing to change it with.
  await openRecords(coHost);
  const shown = coHost.getByRole("complementary", { name: "サイドパネル" });
  await expect(shown).toContainText("録画を見たり保存したりできる人: ホストと共同ホストのみ");
  await expect(shown).toContainText("変更できるのはホストだけです");
  await expect(coHost.getByRole("radio")).toHaveCount(0);
  await expect(guest.getByText("録画を見たり保存したりできる人")).toHaveCount(0);

  // By keyboard: the arrow keys move between the two choices.
  await hostsOnly(host).focus();
  await host.keyboard.press("ArrowDown");
  await expect(everyone(host)).toBeChecked();
  await expect(listButton(guest)).toBeVisible({ timeout: 2000 });
  await expect(shown).toContainText("録画を見たり保存したりできる人: 参加者全員");

  await recordAudio(host);
  await listButton(guest).click();
  await list(guest).getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  await expect(list(guest).locator("audio")).toHaveCount(1);

  // The refused list would close itself. Without an answer to the guest only the room's word can do it.
  await guest.route("**/recordings", () => {});
  await hostsOnly(host).check();
  await expect(listButton(guest)).toHaveCount(0, { timeout: 2000 });
  await expect(list(guest)).toHaveCount(0);
  await expect(guest.locator(".player")).toHaveCount(0);
  await guest.unroute("**/recordings");

  await everyone(host).check();
  await guest.getByRole("button", { name: "その他の操作" }).click();
  await expect(guest.getByRole("menuitem", { name: "録画一覧" })).toBeVisible({ timeout: 2000 });
  // It does not open by itself.
  await expect(list(guest)).toHaveCount(0);
});

test("a meeting created for everybody has the list for guests from the start", async ({ person }) => {
  const host = await person();
  const guest = await person();
  await host.goto("/");
  await expect(hostsOnly(host)).toBeChecked();
  await host.getByLabel("ミーティング名").fill("公開放送");
  await host.getByLabel("ホストの名前").fill("司会");
  await everyone(host).check();
  await host.getByRole("button", { name: "作成してリンクを発行" }).click();
  const link = await host.getByRole("textbox", { name: "ゲストのリンク" }).inputValue();
  await join(guest, link, "ゲスト太郎");
  await openPeople(guest);
  await expect(listButton(guest)).toBeVisible();
});

test("a guest who has left sees the list only while the host allows it", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  await recordAudio(host);
  const refused = guest.waitForResponse((r) => r.url().endsWith("/recordings") && r.status() === 403);
  await guest.getByRole("button", { name: "退出" }).click();
  await refused;
  await expect(guest.getByRole("heading", { name: "会議から退出しました" })).toBeVisible();
  await expect(list(guest)).toHaveCount(0);
  await expect(guest.getByRole("alert")).toHaveCount(0);

  await openRecords(host);
  await everyone(host).check();
  await expect(list(guest).getByText("音声のみ")).toBeVisible();
  await hostsOnly(host).check();
  await expect(list(guest)).toHaveCount(0);
});

test("files are played and saved from their own address, with seeking", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await recordAudio(host);
  await openRecords(host);
  expect(mock.fileRequests).toEqual([]);

  await list(host).getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  const audio = list(host).locator("audio");
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => a.currentTime)).toBeGreaterThan(0.2);
  expect(await audio.getAttribute("src")).toMatch(/^\/api\/recordings\/[^/]+\/files\/mixed\.wav$/);
  await audio.evaluate((a: HTMLAudioElement) => {
    a.currentTime = 45;
  });
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => (a.seeking ? 0 : a.currentTime))).toBeGreaterThan(45.2);
  expect(mock.fileRequests.every((request) => request.cookie)).toBe(true);
  expect(mock.fileRequests[0]!.range).toBe("bytes=0-");

  // Saving is the browser's own download of that address, by keyboard too.
  const save = list(host).getByRole("link", { name: "司会の音声を保存" });
  await expect(save).toHaveAttribute("href", /\/files\/host\.wav$/);
  await save.focus();
  const download = host.waitForEvent("download");
  await host.keyboard.press("Enter");
  expect((await download).suggestedFilename()).toBe("host.wav");
  // Saving is not leaving the page, which would end the call.
  await expect(host.getByRole("button", { name: "退出" })).toBeVisible();
  await openPeople(host);
  await expect(people(host, 1)).toBeVisible();
});

test("a recording that broke off says so, and a file that cannot be played is explained", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await recordAudio(host);
  mock.interruptNext = true;
  await recordAudio(host);
  await openRecords(host);
  const items = list(host).locator("li:has(h3)");
  await expect(items).toHaveCount(2);
  // The newest is on top.
  await expect(items.first()).toContainText("この録画は途中で中断されました");
  await expect(items.last()).not.toContainText("中断");

  mock.forgetSessions();
  await items.first().getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  await expect(items.first().getByRole("alert")).toContainText("ファイルを開けませんでした");
});

test("the host and co-hosts copy a guest link during the call", async ({ person }) => {
  const host = await person();
  const coHost = await person();
  const guest = await person();
  await host.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(coHost, links.coHost, "相方");
  for (const page of [host, coHost]) await openPeople(page);
  const copy = (page: Page) => page.getByRole("button", { name: "ゲストの招待リンクをコピー" });
  const clipboard = () => host.evaluate(() => navigator.clipboard.readText());

  await copy(host).press("Enter");
  await expect(host.getByText("コピーしました")).toBeVisible();
  const link = await clipboard();
  expect(link).toMatch(/\/join\/[\w-]+$/);
  expect(Object.values(links)).not.toContain(link);
  // Pressing again does not make yet another link.
  await copy(host).click();
  expect(await clipboard()).toBe(link);

  await join(guest, link, "ゲスト太郎");
  await expect(guest.locator("footer").getByText("ゲスト", { exact: true })).toBeVisible();
  await openPeople(guest);
  await expect(people(guest, 3)).toBeVisible();
  await expect(copy(guest)).toHaveCount(0);

  // Without the clipboard the link is there to copy by hand.
  await coHost.evaluate(() => {
    navigator.clipboard.writeText = () => Promise.reject(new DOMException("no", "NotAllowedError"));
  });
  await copy(coHost).click();
  await expect(coHost.getByRole("textbox", { name: "ゲストの招待リンク" })).toHaveValue(/\/join\/[\w-]+$/);
  await expect(coHost.getByRole("textbox", { name: "ゲストの招待リンク" })).toBeFocused();
});
