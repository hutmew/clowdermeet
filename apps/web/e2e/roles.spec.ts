// The own role in a call, which follows the login: logging in and out during it, here and in another tab.
import type { Page } from "@playwright/test";
import { violations } from "./axe";
import {
  accountOf,
  createRoom,
  expect,
  expectPlaying,
  fillLogin,
  join,
  nameOf,
  openPeople,
  passwordOf,
  people,
  recordingMark,
  test,
  voiceOf,
} from "./fixtures";

const button = (page: Page, name: string | RegExp) => page.getByRole("button", { name, exact: true });
const heading = (page: Page, name: string) => page.getByRole("heading", { name, exact: true });
const isIn = (page: Page) => expect(button(page, "退出")).toBeVisible();
const toast = (page: Page, text: string) => expect(page.locator("[aria-live=polite]").getByText(text)).toBeVisible();
const dialog = (page: Page) => page.getByRole("dialog", { name: "ログイン" });
/** Below the own name in the bar, without opening anything. */
const ownRole = (page: Page) => page.locator(".dock .my small");

async function pressLogin(page: Page) {
  await button(page, "その他の操作").click();
  await page.getByRole("menuitem", { name: "ログイン" }).click();
}

/** Makes sure of it afterwards: neither was the page left, nor did the sound or the picture stop. */
async function watchCall(page: Page) {
  await page.evaluate(() => {
    const state = window as unknown as { gone: number; same: true };
    state.same = true;
    state.gone = 0;
    const before = [...document.querySelectorAll("body > audio")];
    setInterval(() => {
      if (before.some((audio) => !audio.isConnected) || document.querySelector("[data-testid=connection-notice]")) state.gone++;
    }, 50);
  });
  return async () => {
    const { gone, same } = await page.evaluate(() => {
      const { gone, same } = window as unknown as { gone: number; same?: true };
      return { gone, same };
    });
    expect(same, "the page is still the same").toBe(true);
    expect(gone, "the call went on").toBe(0);
  };
}

test("a guest logs in during the call and is a co-host, without leaving it", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { coHosts: ["B"] });
  await join(host, link, "司会", true);
  await join(guest, link, "相方", true);
  await expectPlaying(host, "相方の映像");
  await openPeople(host);
  await expect(voiceOf(host, "相方")).toContainText("ゲスト");
  const before = await mock.participants(mock.lastRoomId);
  const goesOn = await watchCall(guest);

  await pressLogin(guest);
  await expect(dialog(guest)).toContainText("通話はつながったままです。");
  expect(await violations(guest)).toEqual([]);
  await dialog(guest).getByLabel("メールアドレス").fill("nobody@example.com");
  await dialog(guest).getByLabel("パスワード", { exact: true }).fill("wrong");
  await dialog(guest).getByLabel("パスワード", { exact: true }).press("Enter");
  await expect(dialog(guest).getByRole("alert")).toHaveText("メールアドレスかパスワードが違います。");
  await fillLogin(guest, "B");
  await toast(guest, "あなたの役割が「共同ホスト」に変わりました。");
  await expect(dialog(guest)).toHaveCount(0);
  await expect(ownRole(guest)).toHaveText("共同ホスト");
  await expect(recordingMark(guest)).toBeVisible();
  await expect(voiceOf(host, "相方")).toContainText("共同ホスト");
  await openPeople(guest);
  await expect(button(guest, "招待リンクをコピー")).toBeVisible();
  await button(guest, "その他の操作").click();
  await expect(guest.getByRole("menuitem", { name: "ログイン" })).toHaveCount(0);
  await expect(guest.getByRole("menuitem").last()).toHaveText("ソースコード");
  await guest.keyboard.press("Escape");
  await expectPlaying(guest, "司会の映像");
  await goesOn();
  // The same person as before, under the same name.
  const identities = (all: { identity: string; name: string }[]) => all.map(({ identity, name }) => `${identity} ${name}`).sort();
  expect(identities(await mock.participants(mock.lastRoomId))).toEqual(identities(before));

  await button(guest, "退出").click();
  await expect(guest.getByRole("link", { name: "ホームに戻る" })).toBeVisible();
});

test("whoever is logged in and not invited reads that instead of the form, and can take another account", async ({ person }) => {
  const host = await person("A");
  const guest = await person("D");
  const link = await createRoom(host, { invited: ["C"] });
  await join(host, link, "司会");
  await join(guest, link, "聞く人");
  const goesOn = await watchCall(guest);
  await pressLogin(guest);
  await expect(dialog(guest)).toContainText(
    `${nameOf("D")}さんは、このミーティングに招待されていません。ホストに招待してもらってください。`,
  );
  await expect(dialog(guest).getByLabel("メールアドレス")).toHaveCount(0);
  expect(await violations(guest)).toEqual([]);
  await dialog(guest).getByRole("button", { name: "閉じる", exact: true }).last().click();
  await expect(dialog(guest)).toHaveCount(0);

  await pressLogin(guest);
  await button(guest, "別のアカウントでログイン").press("Enter");
  await expect(dialog(guest).locator(":focus")).toHaveCount(1);
  // Another stranger is one as well.
  await fillLogin(guest, "E");
  await expect(dialog(guest)).toContainText(`${nameOf("E")}さんは、このミーティングに招待されていません。`);
  await expect(dialog(guest).locator(":focus")).toHaveCount(1);
  await button(guest, "別のアカウントでログイン").click();
  await fillLogin(guest, "C");
  await toast(guest, "あなたの役割が「招待メンバー」に変わりました。");
  await expect(dialog(guest)).toHaveCount(0);
  await goesOn();
});

test("whoever is put on the list during the call has the role without pressing anything", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person("D");
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "聞く人");
  await pressLogin(guest);
  await expect(dialog(guest)).toContainText("招待されていません。");
  const invited = `/api/rooms/${mock.lastRoomId}/invited/${accountOf(mock, "D").id}`;
  expect((await host.request.put(invited, { data: { co_host: false } })).status()).toBe(200);
  await toast(guest, "あなたの役割が「招待メンバー」に変わりました。");
  await expect(dialog(guest)).toHaveCount(0);
});

test("a server that is away is told, and the call goes on", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  const goesOn = await watchCall(guest);
  await mock.closeApi();
  try {
    await pressLogin(guest);
    await expect(guest.getByTestId("problem-notice")).toContainText("サーバーに接続できません。");
    await expect(dialog(guest)).toHaveCount(0);
  } finally {
    await mock.listenApi();
  }
  await pressLogin(guest);
  await expect(dialog(guest)).toBeVisible();
  await expect(guest.getByTestId("problem-notice")).toHaveCount(0);
  await goesOn();
});

test("a login in another tab, and the end of it, is one in the call too", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { coHosts: ["B"] });
  await join(host, link, "司会");
  await join(guest, link, "相方");
  await openPeople(host);
  const goesOn = await watchCall(guest);
  const other = await guest.context().newPage();
  const logOut = async () => {
    await button(other, `アカウント：${nameOf("B")}`).click();
    await other.getByRole("menuitem", { name: "ログアウト" }).click();
    await expect(heading(other, "ログイン")).toBeVisible();
  };
  await other.goto("/");
  await fillLogin(other, "B");
  await toast(guest, "あなたの役割が「共同ホスト」に変わりました。");
  await expect(recordingMark(guest)).toBeVisible();
  await expect(voiceOf(host, "相方")).toContainText("共同ホスト");

  await logOut();
  await toast(guest, "あなたの役割が「ゲスト」に変わりました。");
  await expect(recordingMark(guest)).toHaveCount(0);
  await expect(voiceOf(host, "相方")).toContainText("ゲスト");
  await fillLogin(other, "B");
  await toast(guest, "あなたの役割が「共同ホスト」に変わりました。");
  await goesOn();

  // Reloading after the end of the login brings back a guest, whom nobody asks for anything.
  await logOut();
  await expect(ownRole(guest)).toHaveText("ゲスト");
  await guest.reload();
  await isIn(guest);
  await expect(ownRole(guest)).toHaveText("ゲスト");
  await expect(recordingMark(guest)).toHaveCount(0);
  await expect(people(host, 2)).toBeVisible();
});

test("a password link takes the host's role in the call, and gives it back once it is used in another tab", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  await openPeople(guest);
  const goesOn = await watchCall(host);
  const other = await host.context().newPage();
  await other.goto(`/password#${mock.accounts.passwordLink(accountOf(mock, "A"))}`);
  // All logins of the account have ended with it, also the one with which this participant came in.
  await toast(host, "あなたの役割が「ゲスト」に変わりました。");
  await expect(voiceOf(guest, "司会")).toContainText("ゲスト");
  const next = `${passwordOf("A")} again`;
  await other.getByLabel("新しいパスワード", { exact: true }).fill(next);
  await button(other, "設定してログイン").click();
  await expect(heading(other, "ホーム")).toBeVisible();
  await toast(host, "あなたの役割が「ホスト」に変わりました。");
  // Longer than it takes the server to look again.
  await other.waitForTimeout(2500);
  await expect(ownRole(host)).toHaveText("ホスト");
  await expect(voiceOf(guest, "司会")).toContainText("ホスト");
  await openPeople(host);
  await button(host, "ミーティングの設定").click();
  await expect(host.getByRole("radio", { name: "許可" })).toBeEnabled();
  await goesOn();
});

test("a guest uses a password link in another tab and is what the list says", async ({ person, mock }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host, { invited: ["C"] });
  await join(host, link, "司会");
  await join(guest, link, "出演者");
  const other = await guest.context().newPage();
  await other.goto(`/password#${mock.accounts.passwordLink(accountOf(mock, "C"))}`);
  await other.getByLabel("新しいパスワード", { exact: true }).fill(`${passwordOf("C")} again`);
  await button(other, "設定してログイン").click();
  await toast(guest, "あなたの役割が「招待メンバー」に変わりました。");
});

test("two windows of the host are two people, and neither is thrown out", async ({ person, mock }) => {
  const [first, second] = [await person("A"), await person("A")];
  const guest = await person();
  const link = await createRoom(first);
  await join(first, link, "司会");
  await join(second, link, "司会のスマホ");
  await join(guest, link, "参加者E");
  await openPeople(first);
  await expect(people(first, 3).getByRole("listitem").filter({ hasText: "司会" }).getByText("ホスト", { exact: true })).toHaveCount(2);

  // 24 hours after everybody came in.
  mock.forgetSessions();
  await expect(heading(guest, "会議から退出させられました")).toBeVisible();
  await expect(guest.getByRole("link", { name: "ホームに戻る" })).toHaveCount(0);
  await guest.waitForTimeout(3000);
  await expect(heading(guest, "会議から退出させられました")).toBeVisible();
  for (const page of [first, second]) await isIn(page);
  await expect(people(first, 2)).toBeVisible();
  await guest.reload();
  await expect(guest.getByLabel("表示名")).toBeVisible();
});
