import type { Page } from "@playwright/test";
import { violations } from "./axe";
import {
  accountOf,
  answerRequest,
  ask,
  chooseRecording,
  createRoom,
  emailOf,
  expect,
  expectPlaying,
  fillLogin,
  join,
  nameOf,
  openPeople,
  openRecords,
  recordingMark,
  recordOnce,
  setGuestEntry,
  test,
} from "./fixtures";
import { services } from "./mock-texts";

const shots = process.env.SCREENSHOT_DIR;

async function check(page: Page, name: string) {
  if (shots) await page.screenshot({ path: `${shots}/${name}.png` });
  // A colour that is on its way to another one is neither of the two.
  await page.evaluate(async () => {
    const changes = document.getAnimations().filter((one) => one instanceof CSSTransition);
    await Promise.allSettled(changes.map((one) => one.finished));
  });
  expect(await violations(page)).toEqual([]);
}

test("no automatically detectable accessibility violations", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);

  const guest = await person();
  await guest.goto(link);
  await guest.getByRole("button", { name: "カメラをオン" }).click();
  await guest.getByText("機器の設定").click();
  await expectPlaying(guest, "カメラのプレビュー");
  await check(guest, "3-prejoin");

  await join(host, link, "司会", true);
  await join(guest, link, "参加者E", true);
  await recordingMark(host).click();
  await check(host, "4-menu");
  await host.getByRole("menuitem", { name: "音声のみ" }).click();
  await expect(recordingMark(host)).toHaveAccessibleName(/^音声のみを録音中/);
  await openPeople(host);
  await check(host, "5-recording");
  await chooseRecording(host, "録画を停止");
  await openRecords(host);
  await expect(host.getByRole("button", { name: "全員の音声（ミックス）を再生" })).toBeVisible({ timeout: 10_000 });
  await check(host, "6-list");

  await host.setViewportSize({ width: 390, height: 800 });
  await check(host, "7-narrow");
});

test("nor on the pages for somebody with an account, in their menus and their dialogs", async ({ person, mock }) => {
  const [host, coHost, stranger] = [await person("A"), await person("B"), await person()];
  const heading = (page: Page, name: string) =>
    expect(page.getByRole("heading", { level: 1, name, exact: true })).toBeVisible();
  const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).click();
  const choose = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true }).click();

  await stranger.goto("/");
  await heading(stranger, "ログイン");
  await check(stranger, "30-login");
  await stranger.getByLabel("メールアドレス").fill("nobody@example.com");
  await stranger.getByLabel("パスワード", { exact: true }).fill("wrong");
  await press(stranger, "ログイン");
  await expect(stranger.getByRole("alert")).toBeVisible();
  await check(stranger, "31-login-error");

  await host.goto("/");
  await expect(host.getByText(/^まだミーティングはありません。/)).toBeVisible();
  await check(host, "32-home-empty");
  await createRoom(host, { title: "公開", access: "everyone" });
  await createRoom(host, { title: "限定", guestEntry: "ask" });
  await host.reload();
  await expect(host.getByText("公開")).toBeVisible();
  await press(host, `アカウント：${nameOf("A")}`);
  await check(host, "33-home-menu");

  await host.goto("/new");
  const address = host.getByRole("textbox", { name: "招待する人のメールアドレス" });
  for (const letter of ["B", "C", "D"] as const) {
    await address.fill(emailOf(letter));
    await address.press("Enter");
  }
  await host.getByRole("checkbox", { name: `${emailOf("B")}：共同ホスト` }).check();
  await check(host, "34-create");
  await address.fill("half@");
  await address.press("Enter");
  await expect(host.getByRole("alert")).toBeVisible();
  await check(host, "65-create-no-address");
  await address.fill("");
  await press(host, "作成する");
  await heading(host, "参加者Aさんのミーティング");
  await check(host, "35-meeting-created");
  await press(host, "招待リンクを作り直す");
  await check(host, "36-meeting-new-link");
  await coHost.goto(`/meetings/${mock.lastRoomId}`);
  await heading(coHost, "参加者Aさんのミーティング");
  await check(coHost, "37-meeting-co-host");
  await coHost.goto(`/meetings/${mock.lastRoomId}/recordings`);
  await expect(coHost.getByText("完了した録画はまだありません。")).toBeVisible();
  await check(coHost, "38-recordings");

  await host.goto("/settings");
  await heading(host, "設定");
  await check(host, "39-settings");
  await person("A");
  await host.reload();
  await press(host, "ほかの端末をすべてログアウト");
  await check(host, "40-settings-end-others");
  await host.keyboard.press("Escape");
  accountOf(mock, "A").email_proven = false;
  await host.reload();
  await expect(host.getByText("未確認", { exact: true })).toBeVisible();
  await check(host, "66-settings-unproven");
  await press(host, "変更");
  const dialog = host.getByRole("dialog");
  await dialog.getByLabel("新しいメールアドレス").fill("half@");
  await dialog.getByLabel("現在のパスワード", { exact: true }).fill("wrong");
  await press(host, "確認コードを送る");
  await expect(dialog.getByRole("alert")).toBeVisible();
  await check(host, "67-settings-email");
  await host.keyboard.press("Escape");
  await press(host, "確認する");
  await expect(dialog.getByLabel("確認コード")).toBeFocused();
  await check(host, "68-settings-code");
  await host.keyboard.press("Escape");

  await host.goto("/accounts");
  await host.getByRole("radio", { name: "ドメイン" }).check();
  await press(host, "保存する");
  await expect(host.getByRole("alert")).toBeVisible();
  await press(host, "リンクを作る");
  await expect(host.getByRole("textbox", { name: "登録用リンク" })).toBeFocused();
  await check(host, "69-accounts");
  await host.getByRole("radio", { name: "だれでも" }).click();
  await check(host, "70-accounts-anybody");
  await host.keyboard.press("Escape");
  await press(host, `${nameOf("C")}さん（${emailOf("C")}）の操作`);
  await check(host, "41-accounts-menu");
  await choose(host, "停止する");
  await check(host, "44-accounts-stop");
  await host.keyboard.press("Escape");
  await press(host, `${nameOf("C")}さん（${emailOf("C")}）の操作`);
  await choose(host, "管理者にする");
  await expect(dialog.getByLabel("現在のパスワード", { exact: true })).toBeFocused();
  await check(host, "71-accounts-make-admin");
  mock.registering.mail = false;
  await host.reload();
  await expect(host.getByRole("radio", { name: "だれでも" })).toBeDisabled();
  await check(host, "72-accounts-no-mail");
  mock.registering.mail = true;

  await host.goto("/server");
  await press(host, "音声を文章にするサービス：設定する");
  await dialog.getByRole("radio", { name: "Microsoft Azure" }).check();
  await dialog.getByLabel("リソースの名前").fill("name.example");
  await dialog.getByLabel("API キー", { exact: true }).fill("0123456789abcdef");
  await dialog.getByLabel("現在のパスワード", { exact: true }).fill("wrong");
  await press(host, "保存する");
  await expect(dialog.getByRole("alert")).toBeVisible();
  await check(host, "81-server-speech");
  await host.keyboard.press("Escape");
  await check(host, "82-server");
  await coHost.goto("/accounts");
  await heading(coHost, "このページは表示できません");
  await check(coHost, "45-forbidden");

  await coHost.goto(`/app-login#port=50000&challenge=${"0".repeat(64)}`);
  await heading(coHost, "アプリへのログイン");
  await check(coHost, "47-app-login");
  await press(coHost, "許可しない");
  await check(coHost, "48-app-login-refused");

  await stranger.goto(`/password#${mock.accounts.passwordLink(accountOf(mock, "D"))}`);
  await heading(stranger, "パスワードの設定");
  await check(stranger, "49-password");
  await stranger.goto("/settings");
  await fillLogin(stranger, "E");
  await heading(stranger, "設定");
  await stranger.setViewportSize({ width: 390, height: 800 });
  await check(stranger, "50-settings-narrow");
});

test("nor in the layouts, the menus and the dialog of a call", async ({ person }) => {
  const host = await person("A");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await expect(host.getByRole("heading", { name: "ほかの参加者を待っています" })).toBeVisible();
  await check(host, "15-alone");

  await join(guest, link, "参加者E", true);
  await expectPlaying(host, "参加者Eの映像");
  await host.getByRole("button", { name: "その他の操作" }).click();
  await check(host, "16-more-menu");
  await host.getByRole("menuitem", { name: "レイアウト" }).click();
  await check(host, "17-layout-menu");
  await host.getByRole("menuitemradio", { name: "ステージ" }).click();
  await expect(host.locator(".big figure")).toHaveAccessibleName("参加者E");
  await check(host, "18-stage");

  await guest.getByRole("button", { name: "画面を共有" }).click();
  await expectPlaying(host, "参加者Eの画面");
  await check(host, "19-shared-screen");
  await host.getByRole("button", { name: "マイクを選択" }).click();
  await check(host, "20-microphone-menu");
  await host.getByRole("menuitem", { name: "機器の設定" }).click();
  await expect(host.getByRole("dialog", { name: "機器の設定" })).toBeVisible();
  await check(host, "21-devices");
});

test("nor while somebody has to be let in, for them and for the host", async ({ person, mock }) => {
  const [host, coHost, stranger] = [await person("A"), await person("B"), await person("D")];
  const [guest, second] = [await person(), await person()];
  const link = await createRoom(host, { guestEntry: "ask", invited: ["C"] });
  const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).click();
  const more = async (page: Page, name: string) => {
    await press(page, "その他の操作");
    await page.getByRole("menuitem", { name }).click();
  };
  await join(host, link, "司会");
  await join(coHost, link, "相方");
  await guest.goto(link);
  await expect(guest.getByRole("button", { name: "参加をリクエスト" })).toBeVisible();
  await check(guest, "51-ask");
  await press(guest, "ログイン");
  await expect(guest.getByRole("dialog", { name: "ログイン" })).toBeVisible();
  await check(guest, "52-ask-login");
  await guest.keyboard.press("Escape");
  await expect(guest.getByRole("button", { name: "ログイン" })).toBeFocused();
  await ask(guest, link, "参加者E");
  await ask(second, link, "参加者F");
  await check(guest, "53-waiting");

  await expect(host.getByTestId("requests-notice")).toContainText("2件");
  await check(host, "54-requests-line");
  await openPeople(host);
  await expect(host.getByRole("button", { name: "すべて許可" })).toBeVisible();
  await check(host, "55-requests");
  await host.setViewportSize({ width: 390, height: 800 });
  // A narrow window begins without the panel.
  await expect(host.getByRole("button", { name: "すべて許可" })).toHaveCount(0);
  await openPeople(host);
  await expect(host.getByRole("button", { name: "すべて許可" })).toBeVisible();
  await check(host, "56-requests-narrow");
  await host.setViewportSize({ width: 1280, height: 720 });
  await answerRequest(host, "参加者F", "拒否");
  await expect(second.getByRole("alert")).toBeVisible();
  await check(second, "57-refused");
  await answerRequest(host, "参加者E", "許可");
  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible();

  for (const [page, name] of [[host, "58-settings-host"], [coHost, "59-settings-co-host"]] as const) {
    await more(page, "ミーティングの設定");
    await expect(page.getByRole("radio", { name: "リクエスト" })).toBeChecked();
    await check(page, name);
    await page.keyboard.press("Escape");
    // The menu has gone, and its button has the focus.
    await expect(page.getByRole("button", { name: "その他の操作" })).toBeFocused();
  }
  await setGuestEntry(host, mock.lastRoomId, "open");
  await press(host, "参加者Eさんを退出させる");
  await expect(host.getByRole("checkbox", { name: "ゲストの参加を「リクエスト」に変える" })).toBeVisible();
  await check(host, "60-remove");
  await host.getByRole("dialog").getByRole("button", { name: "退出させる" }).click();
  await expect(guest.getByRole("heading", { name: "会議から退出させられました" })).toBeVisible();
  await check(guest, "61-removed");

  await setGuestEntry(host, mock.lastRoomId, "open");
  await join(stranger, link, "聞く人");
  await more(stranger, "ログイン");
  await expect(stranger.getByText(/招待されていません。/)).toBeVisible();
  await check(stranger, "62-not-invited");
  await press(stranger, "別のアカウントでログイン");
  await check(stranger, "63-login-in-call");
  await setGuestEntry(host, mock.lastRoomId, "closed");
  await guest.goto(link);
  await expect(guest.getByRole("heading", { name: "招待された人だけが参加できます" })).toBeVisible();
  await check(guest, "64-closed");
});

test("nor while nobody hears somebody who does not know why", async ({ person }) => {
  const host = await person("A");
  const link = await createRoom(host);
  await host.context().addInitScript(() => {
    navigator.mediaDevices.getUserMedia = async () => {
      throw new DOMException("Permission denied", "NotAllowedError");
    };
  });
  await join(host, link, "司会");
  await expect(host.getByRole("button", { name: "もう一度試す" })).toBeVisible();
  await check(host, "12-not-heard");
  await host.setViewportSize({ width: 390, height: 800 });
  await check(host, "13-not-heard-narrow");
});

test("nor on the screens before a call that is recorded, for coming back, for guests, for co-hosts and without an invite", async ({ person, mock }) => {
  const host = await person("A");
  const coHost = await person("B");
  const guest = await person();
  const link = await createRoom(host);
  await join(host, link, "司会");
  await join(coHost, link, "相方");
  await join(guest, link, "参加者E");
  await coHost.evaluate(() => {
    navigator.clipboard.writeText = () => Promise.reject(new DOMException("no", "NotAllowedError"));
  });
  await openPeople(coHost);
  await coHost.getByRole("button", { name: "招待リンクをコピー" }).click();
  await expect(coHost.getByRole("textbox", { name: "招待リンク" })).toBeVisible();
  await check(coHost, "8-co-host");

  await openRecords(host);
  await host.getByRole("radio", { name: "参加者全員" }).check();
  await chooseRecording(host, "音声のみ");
  const late = await person();
  await late.goto(link);
  await expect(late.getByRole("button", { name: "録画中の会議に参加" })).toBeVisible();
  await check(late, "22-prejoin-recorded");
  await late.goto("/join/unknown");
  await expect(late.getByRole("heading", { name: "この招待リンクは使えません" })).toBeVisible();
  await check(late, "23-unusable-link");
  mock.interruptNext = true;
  await chooseRecording(host, "録画を停止");
  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByText("この録画は途中で中断されました")).toBeVisible();
  await check(guest, "9-guest-after-leaving");

  await mock.closeApi();
  try {
    await host.reload();
    await expect(host.getByRole("status")).toContainText("自動でもう一度試します");
    await check(host, "10-returning");
  } finally {
    await mock.listenApi();
  }

  await guest.goto("/join");
  await check(guest, "11-no-invite");
  await guest.goto("/?link");
  await guest.getByLabel("招待リンク").fill("https://meet.example/");
  await check(guest, "14-link");
});

test("nor where people are told of services, and in the list and the panel with a transcript", async ({ person, mock }) => {
  const [host, late] = [await person("A"), await person()];
  const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).click();
  await mock.useServices(services);
  const link = await createRoom(host);
  const room = mock.lastRoomId;
  await recordOnce(host, room);
  await host.goto(`/meetings/${room}/recordings`);
  await expect(host.getByText("まだ作っていません")).toBeVisible();
  await check(host, "73-texts-none");
  await press(host, "発言録を作る");
  await expect(host.getByRole("dialog")).toBeVisible();
  await check(host, "74-texts-ask");
  await host.getByRole("dialog").getByRole("button", { name: "作る", exact: true }).click();
  await press(host, "やめる");
  await expect(host.getByRole("dialog", { name: "発言録を作るのをやめますか？" })).toBeVisible();
  await check(host, "75-texts-stop");
  await host.keyboard.press("Escape");
  mock.texts.finish();

  await join(host, link, "司会");
  await chooseRecording(host, "音声のみ");
  await expect(host.getByTestId("told-notice")).toBeVisible();
  await check(host, "76-told");
  await late.goto(link);
  await expect(late.getByText(/送られることがあります。$/)).toBeVisible();
  await check(late, "77-prejoin-told");
  await openRecords(host);
  await expect(host.getByRole("button", { name: "発言録を開く" })).toBeVisible();
  await check(host, "78-panel-texts");
  await press(host, "発言録を開く");
  await expect(host.getByRole("region", { name: "発言録" })).toBeVisible();
  await check(host, "79-panel-transcript");
  await host.setViewportSize({ width: 390, height: 800 });
  await openRecords(host);
  await press(host, "発言録を開く");
  await check(host, "80-panel-transcript-narrow");
});
