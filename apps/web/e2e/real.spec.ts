// Against crates/server, which also serves the page, with its real recorder and Egress instead of the mock:
// scripts/with-stack.sh --server pnpm --filter @clowdermeet/web e2e
import { stat } from "node:fs/promises";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { codeIn } from "../../../e2e/lib/mail.ts";
import type { AppLoginResponse, MeetingList, RecordingList, RecordingManifest } from "../src/generated/protocol";
import { waitLikeTheApp } from "./app";
import {
  answerRequest,
  ask,
  chooseRecording,
  createMeeting,
  expectPlaying,
  join,
  newPage,
  openPeople,
  openRecords,
  people,
  voiceOf,
} from "./fixtures";
import { linkFor, newAccount, realPeople, serverWithMail, type RealAccount } from "./real-accounts";

/** Three in the room, each with their role, and no recorder among them. */
async function expectRoles(page: Page) {
  await openPeople(page);
  const everybody = people(page, 3).getByRole("listitem");
  for (const [name, role] of [["司会", "ホスト"], ["相方", "共同ホスト"], ["参加者E", "ゲスト"]] as const) {
    await expect(everybody.filter({ hasText: name }).getByText(role, { exact: true })).toBeVisible();
  }
}

const listButton = (page: Page) => page.getByRole("button", { name: "録画一覧" });
const media = (element: HTMLMediaElement) => ({
  time: element.seeking ? 0 : element.currentTime,
  length: element.duration,
  error: element.error?.code ?? null,
});

test("real server: record, come back after a reload, share, play, seek and save", async ({ browser }) => {
  test.setTimeout(240_000);
  const [{ page: host }, { page: coHost, account }] = await realPeople(browser, ["参加者A", "参加者B"]);
  const guest = await newPage(browser);
  const link = await createMeeting(host, { title: "実サーバー確認", coHosts: [account.email] });
  await join(host, link, "司会", true);
  await join(coHost, link, "相方");
  await join(guest, link, "参加者E", true);
  await expectPlaying(host, "参加者Eの映像");
  for (const page of [host, coHost, guest]) await expectRoles(page);
  await expect(listButton(guest)).toHaveCount(0);

  await chooseRecording(host, "音声のみ");
  await expect(guest.getByTestId("recording-notice")).toHaveText("音声のみを録音中", { timeout: 30_000 });
  await host.waitForTimeout(3000);

  // The same participant again, without being asked for a name.
  await guest.reload();
  await expect(guest.getByTestId("recording-notice")).toContainText("録音中", { timeout: 30_000 });
  await openPeople(guest);
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  await expect(guest.getByRole("button", { name: "カメラを切る" })).toBeVisible();
  await expectPlaying(host, "参加者Eの映像");
  await expectRoles(host);

  await chooseRecording(host, "映像も録画する");
  await expect(guest.getByTestId("recording-notice")).toHaveText("映像と音声を録画中", { timeout: 60_000 });
  await expectRoles(guest);
  await host.waitForTimeout(8000);

  await openRecords(host);
  const list = host.getByRole("region", { name: "録画一覧" });
  await expect(list.getByText("完了した録画はまだありません。")).toBeVisible();
  // A co-host named in advance may stop what the host started.
  await chooseRecording(coHost, "録画を停止");
  await expect(guest.getByTestId("recording-notice")).toHaveText("", { timeout: 90_000 });
  await expect(list.getByText("映像あり")).toBeVisible({ timeout: 60_000 });

  await list.getByRole("button", { name: "全員の音声（ミックス）を再生" }).click();
  await expect.poll(async () => (await list.locator("audio").evaluate(media)).time).toBeGreaterThan(0.5);
  await list.getByRole("button", { name: "映像（全員）を再生" }).click();
  const video = list.locator("video");
  await expect.poll(async () => (await video.evaluate(media)).time).toBeGreaterThan(0.5);
  expect(await video.getAttribute("src")).toMatch(/^\/api\/recordings\/[^/]+\/files\/video\.mp4$/);
  const { length } = await video.evaluate(media);
  expect(length).toBeGreaterThan(7);
  for (const target of [length - 3, 1]) {
    await video.evaluate((v: HTMLVideoElement, at) => void (v.currentTime = at), target);
    await expect.poll(async () => (await video.evaluate(media)).time).toBeGreaterThan(target + 0.3);
    expect((await video.evaluate(media)).time).toBeLessThan(target + 3);
  }
  expect((await video.evaluate(media)).error).toBeNull();

  const save = list.getByRole("link", { name: "映像（全員）を保存" });
  const address = (await save.getAttribute("href"))!;
  const downloading = host.waitForEvent("download");
  await save.click();
  const download = await downloading;
  expect(download.suggestedFilename()).toBe("video.mp4");
  const saved = (await stat(await download.path())).size;
  const whole = await host.request.head(address);
  expect(saved).toBe(Number(whole.headers()["content-length"]));
  expect(saved).toBeGreaterThan(100_000);

  // One audio file for each person, the reloaded one too, with the time away declared.
  const manifest = (await (
    await host.request.get(address.replace("video.mp4", "manifest.json"))
  ).json()) as RecordingManifest;
  expect(manifest.participants.map((track) => track.display_name).sort()).toEqual(["参加者E", "司会", "相方"].sort());
  const reloaded = manifest.participants.find((track) => track.display_name === "参加者E")!;
  const gaps = reloaded.gaps.map((gap) => gap.length_samples / manifest.sample_rate);
  console.log("gaps of the reloaded person, in seconds:", gaps);
  expect(gaps.some((seconds) => seconds > 0.2 && seconds < 10)).toBe(true);

  // Guests get the list, and lose it, as the host says. The server holds to it for the files.
  const asGuest = async () => (await guest.request.get(address, { headers: { range: "bytes=0-99" } })).status();
  expect(await asGuest()).toBe(403);
  await host.getByRole("radio", { name: "参加者全員" }).check();
  await expect(listButton(guest)).toBeVisible({ timeout: 2000 });
  await openRecords(coHost);
  await expect(coHost.getByText("録画を見たり保存したりできる人")).toContainText("参加者全員");
  expect(await asGuest()).toBe(206);
  await listButton(guest).click();
  const guests = guest.getByRole("region", { name: "録画一覧" });
  await guests.getByRole("button", { name: "映像（全員）を再生" }).click();
  await expect.poll(async () => (await guests.locator("video").evaluate(media)).time).toBeGreaterThan(0.5);
  await host.getByRole("radio", { name: "ホストと共同ホストのみ" }).check();
  await expect(listButton(guest)).toHaveCount(0, { timeout: 2000 });
  await expect(guests).toHaveCount(0);
  await expect(guest.locator(".player")).toHaveCount(0);
  expect(await asGuest()).toBe(403);

  // The link that a co-host copies during the call is the same one.
  await coHost.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await openPeople(coHost);
  await coHost.getByRole("button", { name: "招待リンクをコピー" }).click();
  await expect(coHost.getByText("コピーしました")).toBeVisible();
  expect(await coHost.evaluate(() => navigator.clipboard.readText())).toBe(link);
  const invited = await newPage(browser);
  await join(invited, link, "後から");
  await expect(invited.locator("footer").getByText("ゲスト", { exact: true })).toBeVisible();

  await invited.goto("/join/abc%ZZ");
  await expect(invited.getByRole("heading", { name: "この招待リンクは使えません" })).toBeVisible();

  for (const page of [host, coHost, guest, invited]) await page.context().close();
});

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const button = (place: Page | Locator, name: string) => place.getByRole("button", { name, exact: true });
const radio = (page: Page, name: string) => page.getByRole("radio", { name, exact: true });
const alert = (page: Page) => page.getByRole("alert");

async function logIn(page: Page, email: string, password: string) {
  await page.getByLabel("メールアドレス").fill(email);
  await page.getByLabel("パスワード", { exact: true }).fill(password);
  await button(page, "ログイン").click();
}

/** The sound of the others goes on arriving. */
async function expectPlayingSound(page: Page) {
  const sound = page.locator("body > audio").first();
  const before = await sound.evaluate((audio: HTMLAudioElement) => audio.currentTime);
  await expect.poll(() => sound.evaluate((audio: HTMLAudioElement) => audio.currentTime)).toBeGreaterThan(before + 0.5);
}

async function setPassword(page: Page, link: string, password: string) {
  // Where this page is open already, the browser changes only the address. The page then loads itself anew, and until
  // that has happened the one from before is still there.
  await Promise.all([page.waitForEvent("load"), page.goto(link)]);
  await expect(heading(page, "パスワードの設定")).toBeVisible();
  expect(await page.evaluate(() => window.location.hash)).toBe("");
  await page.getByLabel("新しいパスワード", { exact: true }).fill(password);
  await button(page, "設定してログイン").click();
}

/** As the administrator. For one person. */
async function registrationLink(page: Page): Promise<string> {
  await page.goto("/accounts");
  await button(page, "リンクを作る").click();
  return page.getByRole("textbox", { name: "登録用リンク" }).inputValue();
}

/** The last step. */
async function finishRegistering(page: Page, { name, password }: RealAccount) {
  await page.getByLabel("名前", { exact: true }).fill(name);
  await page.getByLabel("パスワード", { exact: true }).fill(password);
  await button(page, "登録してログイン").click();
}

/** Presses, and waits until the server has saved what that changes. */
async function save(page: Page, press: () => Promise<unknown>) {
  const answer = page.waitForResponse((response) => response.request().method() !== "GET");
  await press();
  expect((await answer).status()).toBe(200);
}

test("real server: from the first account to a meeting of two, and its settings", async ({ browser }) => {
  const [first, second] = [newAccount("参加者C"), newAccount("参加者D")];
  const host = await newPage(browser);
  const other = await newPage(browser);
  const wrong = "メールアドレスかパスワードが違います。";

  // The page that the server's command leads to, and the own name.
  const link = await linkFor("admin-link", first.email);
  await setPassword(host, link, "too short");
  await expect(alert(host)).toHaveText("パスワードは15文字以上にしてください。");
  await setPassword(host, link, first.password);
  await expect(heading(host, "ホーム")).toBeVisible();
  await expect(host.getByText(/^まだミーティングはありません。/)).toBeVisible();
  await host.goto(link);
  await expect(heading(host, "このリンクは使えません")).toBeVisible();
  await host.goto("/settings");
  await host.getByLabel("名前", { exact: true }).fill(first.name);
  await button(host, "保存する").click();
  await expect(host.getByText("名前を変更しました。")).toBeVisible();

  // Somebody else makes an account with a link from there. This server sends no mail, so it takes no code.
  await other.goto(await registrationLink(host));
  await other.getByLabel("メールアドレス").fill(second.email);
  await button(other, "次へ").click();
  await finishRegistering(other, second);
  await expect(heading(other, "ホーム")).toBeVisible();
  await other.goto("/accounts");
  await expect(heading(other, "このページは表示できません")).toBeVisible();

  // A meeting, which the co-host finds without a link.
  await host.goto("/new");
  await expect(radio(host, "リクエスト")).toBeChecked();
  const invited = host.getByRole("textbox", { name: "招待する人のメールアドレス" });
  await invited.fill(newAccount("").email);
  await button(host, "追加").click();
  await button(host, "作成する").click();
  await expect(alert(host)).toContainText("のアカウントはまだありません。このサーバーでは、登録した人だけを招待できます。");
  await host.reload();
  await invited.fill(second.email);
  await button(host, "追加").click();
  const mark = host.getByRole("checkbox", { name: `${second.email}：共同ホスト` });
  await mark.check();
  await button(host, "作成する").click();
  const title = `${first.name}さんのミーティング`;
  await expect(heading(host, title)).toBeVisible();
  const [meeting, old] = [host.url(), await host.getByRole("textbox", { name: "招待リンク" }).inputValue()];
  await other.goto("/");
  await other.getByRole("link", { name: `${title}の設定` }).click();
  await expect(heading(other, title)).toBeVisible();
  await save(other, () => radio(other, "拒否").check());
  await button(other, "招待リンクを作り直す").click();
  await save(other, () => other.getByRole("dialog").getByRole("button", { name: "作り直す" }).click());
  await expect(other.getByText(`に${second.name}さんが招待リンクを作り直しました。`)).toBeVisible();
  await host.reload();
  await expect(host.getByText(`に${second.name}さんが招待リンクを作り直しました。`)).toBeVisible();
  await expect(host.getByRole("textbox", { name: "招待リンク" })).not.toHaveValue(old);
  await expect(radio(host, "拒否")).toBeChecked();

  // What the host changes is there after a reload, and counts for the other one at once.
  await save(host, () => radio(host, "参加者全員").check());
  await save(host, () => mark.uncheck());
  await host.reload();
  await expect(radio(host, "参加者全員")).toBeChecked();
  await expect(mark).not.toBeChecked();
  await radio(other, "許可").click();
  await expect(heading(other, "このページは表示できません")).toBeVisible();
  await other.goto("/");
  await expect(other.getByText(`ホスト：${first.name}・招待メンバー`)).toBeVisible();
  await other.getByRole("link", { name: `${title}の録画一覧` }).click();
  await expect(other.getByText("完了した録画はまだありません。")).toBeVisible();
  await other.goto(old);
  await expect(heading(other, "この招待リンクは使えません")).toBeVisible();
  // An invited person comes in although guests cannot.
  await other.goto(await host.getByRole("textbox", { name: "招待リンク" }).inputValue());
  await other.getByLabel("表示名").fill("出演者");
  await button(other, "参加する").click();
  await expect(button(other, "退出")).toBeVisible();
  await other.goto("/");
  expect(new URL(meeting).pathname).toMatch(/^\/meetings\/[^/]+$/);

  // A new password ends the login in another browser. Logging out and in again.
  const elsewhere = await newPage(browser);
  await elsewhere.goto("/");
  await logIn(elsewhere, first.email, "not the right password");
  await expect(alert(elsewhere)).toHaveText(wrong);
  await logIn(elsewhere, first.email, first.password);
  await expect(heading(elsewhere, "ホーム")).toBeVisible();
  await host.goto("/settings");
  const logins = host.getByRole("region", { name: "ログイン中の端末" }).getByRole("listitem");
  await expect(logins).toHaveCount(2);
  const next = newAccount("").password;
  await host.getByLabel("現在のパスワード", { exact: true }).fill("not the right password");
  await host.getByLabel("新しいパスワード", { exact: true }).fill(next);
  await button(host, "パスワードを変更する").click();
  await expect(alert(host)).toHaveText("現在のパスワードが違います。");
  await host.getByLabel("現在のパスワード", { exact: true }).fill(first.password);
  await button(host, "パスワードを変更する").click();
  await expect(host.getByText(/^パスワードを変更しました。/)).toBeVisible();
  await expect(logins).toHaveCount(1);
  await elsewhere.reload();
  await expect(heading(elsewhere, "ログイン")).toBeVisible();
  await logIn(elsewhere, first.email, next);
  await expect(heading(elsewhere, "ホーム")).toBeVisible();
  await button(elsewhere, `アカウント：${first.name}`).click();
  await elsewhere.getByRole("menuitem", { name: "ログアウト" }).click();
  await expect(heading(elsewhere, "ログイン")).toBeVisible();

  // A stopped account is out at once. When it goes on, it takes another password, which nobody makes for themselves here.
  await host.goto("/accounts");
  const choose = async (action: string) => {
    await button(host, `${second.name}さん（${second.email}）の操作`).click();
    await host.getByRole("menuitem", { name: action, exact: true }).click();
  };
  await choose("停止する");
  await host.getByRole("dialog").getByRole("button", { name: "停止する" }).click();
  await expect(host.getByText("停止中")).toBeVisible();
  await other.reload();
  await logIn(other, second.email, second.password);
  await expect(alert(other)).toHaveText(wrong);
  await choose("再開する");
  await expect(host.getByText("停止中")).toHaveCount(0);
  await expect(host.getByText(/^再開しました。ログインするには、サーバーのコマンド password-link/)).toBeVisible();
  await button(other, "ログイン").click();
  await expect(alert(other)).toHaveText(wrong);
  await other.getByRole("link", { name: "パスワードを忘れた方はこちら" }).click();
  await expect(heading(other, "ここからは再設定できません")).toBeVisible();
  const third = newAccount("").password;
  await setPassword(other, await linkFor("password-link", second.email), third);
  await expect(heading(other, "ホーム")).toBeVisible();

  // So does another link for somebody who has a password, until they have used it. Nobody has a menu for themselves.
  await linkFor("password-link", second.email);
  await other.reload();
  await logIn(other, second.email, third);
  await expect(alert(other)).toHaveText(wrong);
  await expect(host.getByText(first.email)).toBeVisible();
  await expect(button(host, `${first.name}さん（${first.email}）の操作`)).toHaveCount(0);

  for (const page of [host, other, elsewhere]) await page.context().close();
});

test("real server: ask and be let in, log in during the call, record, and take somebody out", async ({ browser }) => {
  test.setTimeout(180_000);
  const [{ page: host }, { page: elsewhere, account }] = await realPeople(browser, ["参加者A", "参加者B"]);
  const [guest, partner] = [await newPage(browser), await newPage(browser)];
  const link = await createMeeting(host, { title: "お便りの会", coHosts: [account.email], guestEntry: "ask" });
  await join(host, link, "司会");
  await ask(guest, link, "参加者E");
  await expect(host.getByTestId("requests-notice")).toContainText("参加のリクエストが1件あります。");
  await expect(host).toHaveTitle("(1) 参加のリクエスト - clowdermeet");
  await guest.reload();
  await expect(guest.getByText(/^参加をリクエストしました。/)).toBeVisible();
  await answerRequest(host, "参加者E", "許可");
  await expect(button(guest, "退出")).toBeVisible();
  await expect(people(host, 2)).toBeVisible();
  await expect(host).toHaveTitle("clowdermeet");

  // Somebody who has forgotten to log in is refused once, and does it during the call.
  await ask(partner, link, "相方");
  await answerRequest(host, "相方", "拒否");
  await expect(alert(partner)).toHaveText("参加は許可されませんでした。");
  await partner.reload();
  await ask(partner, link, "相方");
  await answerRequest(host, "相方", "許可");
  await expect(button(partner, "退出")).toBeVisible();
  await expect(voiceOf(host, "相方")).toContainText("ゲスト");
  const logInHere = async () => {
    await button(partner, "その他の操作").click();
    await partner.getByRole("menuitem", { name: "ログイン" }).click();
  };
  await logInHere();
  await logIn(partner, account.email, account.password);
  await expect(partner.getByText("あなたの役割が「共同ホスト」に変わりました。")).toBeVisible();
  await expect(partner.getByRole("dialog")).toHaveCount(0);
  await expect(voiceOf(host, "相方")).toContainText("共同ホスト");
  await expectPlayingSound(guest);

  await chooseRecording(partner, "音声のみ");
  await expect(guest.getByTestId("recording-notice")).toHaveText("音声のみを録音中", { timeout: 30_000 });
  await openPeople(partner);
  await button(partner, "参加者Eさんを退出させる").click();
  const question = partner.getByRole("dialog");
  await expect(question).toContainText("もう一度参加するには、ホストか共同ホストの許可が必要です。");
  await question.getByRole("button", { name: "退出させる" }).click();
  await expect(heading(guest, "会議から退出させられました")).toBeVisible();
  await expect(people(partner, 2)).toBeVisible();
  // The button that had the keyboard has gone with them.
  await expect(partner.locator(".panel .scroller")).toBeFocused();
  await button(guest, "もう一度参加する").click();
  await ask(guest, link, "参加者E");
  // Whoever is let in now reads first that it is recorded.
  await answerRequest(partner, "参加者E", "許可");
  await expect(button(guest, "録画中の会議に参加")).toBeVisible();
  await expect(people(host, 2)).toBeVisible();
  await button(guest, "録画中の会議に参加").click();
  await expect(guest.getByTestId("recording-notice")).toHaveText("音声のみを録音中");
  await chooseRecording(host, "録画を停止");
  await expect(guest.getByTestId("recording-notice")).toHaveText("", { timeout: 60_000 });

  // The host changes the settings from inside, and the login of the other one ends in another place.
  // Whoever has them open sees it.
  for (const page of [host, partner]) await button(page, "ミーティングの設定").click();
  await expect(radio(partner, "リクエスト")).toBeChecked();
  await save(host, () => radio(host, "拒否").check());
  await expect(radio(partner, "拒否")).toBeChecked();
  for (const page of [host, partner]) await page.keyboard.press("Escape");
  await button(guest, "退出").click();
  await button(guest, "もう一度参加する").click();
  await expect(heading(guest, "招待された人だけが参加できます")).toBeVisible();
  await elsewhere.goto("/settings");
  await button(elsewhere, "ほかの端末をすべてログアウト").click();
  await elsewhere.getByRole("dialog").getByRole("button", { name: "ログアウトさせる" }).click();
  await expect(partner.getByText("あなたの役割が「ゲスト」に変わりました。")).toBeVisible();
  await expect(button(partner, "退出")).toBeVisible();
  await expect(partner.getByRole("button", { name: "ミーティングの設定" })).toHaveCount(0);

  for (const page of [host, elsewhere, guest, partner]) await page.context().close();
});

/**
 * A microphone with one tone that never stops. By it the pretend service of e2e/lib/services.ts knows who speaks, and it
 * takes the beeps of the browser's own false one for nobody.
 */
const speak = (page: Page, hertz: number) =>
  page.addInitScript((frequency) => {
    const open = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (wish) => {
      if (!wish?.audio) return open(wish);
      const context = new AudioContext();
      const voice = new OscillatorNode(context, { frequency });
      const sound = context.createMediaStreamDestination();
      voice.connect(new GainNode(context, { gain: 0.3 })).connect(sound);
      voice.start();
      return sound.stream;
    };
  }, hertz);

test("real server: what was said in a recording is written down and summed up, corrected and deleted", async ({ browser }) => {
  test.setTimeout(120_000);
  const [{ page: host }] = await realPeople(browser, ["参加者A"]);
  const guest = await newPage(browser);
  await Promise.all([speak(host, 660), speak(guest, 1000)]);
  const link = await createMeeting(host, { title: "発言録の確認" });
  await join(host, link, "司会");
  await join(guest, link, "参加者E");
  await expectPlayingSound(host);
  await chooseRecording(host, "音声のみ");
  for (const page of [host, guest]) {
    await expect(page.getByTestId("told-notice")).toContainText("外部のサービス（ElevenLabs、Anthropic）へ送られることがあります。");
  }
  await host.waitForTimeout(6000);
  await chooseRecording(host, "録画を停止");
  await expect(guest.getByTestId("recording-notice")).toHaveText("", { timeout: 60_000 });

  await openRecords(host);
  const list = host.getByRole("region", { name: "録画一覧" });
  const state = list.locator(".state");
  await expect(state).toHaveText("まだ作っていません");
  await button(list, "発言録を作る").click();
  await button(host.getByRole("dialog", { name: "発言録を作る" }), "作る").click();
  await expect(state).toHaveText(/^要約と\d+件の発言$/, { timeout: 30_000 });
  await button(list, "発言録を開く").click();
  const lines = host.locator("[data-line]");
  await expect(lines.filter({ hasText: "司会" }).first()).toContainText("いち、に、さん、し、");
  await expect(lines.filter({ hasText: "参加者E" }).first()).toContainText("one, two, three, four, ");
  await expect(host.locator(".summary")).toContainText(`2人が${await lines.count()}行を話しました。`);

  // The guest has neither the button nor the right.
  const { meetings } = (await (await host.request.get("/api/rooms")).json()) as MeetingList;
  const room = meetings[0]!.room_id;
  const { recordings } = (await (await host.request.get(`/api/rooms/${room}/recordings`)).json()) as RecordingList;
  const file = `/api/recordings/${recordings[0]!.id}/transcript.txt?utc_offset=540`;
  await expect(listButton(guest)).toHaveCount(0);
  expect((await guest.request.get(file)).status()).toBe(403);
  expect(await (await host.request.get(file)).text()).toContain("いち、に、さん、し、");

  const first = lines.first();
  await first.hover();
  await button(first, "この発言を直す").click();
  await first.getByRole("textbox").fill("ここは直しました。");
  await button(first, "変更する").click();
  await expect(first).toContainText("ここは直しました。 修正済み");

  await button(host.locator(".transcript"), "その他の操作").click();
  await host.getByRole("menuitem", { name: "発言録と要約を削除" }).click();
  await button(host.getByRole("dialog"), "削除する").click();
  await expect(host.getByText("発言録を削除しました。")).toBeVisible();
  await expect(state).toHaveText("まだ作っていません");
  for (const page of [host, guest]) await page.context().close();
});

test("real server: the desktop app gets a login through the browser", async ({ browser }) => {
  const [{ page, account }] = await realPeople(browser, ["参加者E"]);
  const app = await waitLikeTheApp();
  try {
    await page.goto(app.address);
    await expect(page.getByText(`${account.name}さんとしてログイン`)).toBeVisible();
    await button(page, "許可する").click();
    await expect(page.getByRole("heading", { name: "アプリに戻ってください" })).toBeVisible();
    const data = { code: app.codes[0], verifier: app.verifier };
    const answer = await page.request.post(new URL("/api/app-logins/token", process.env.CLOWDERMEET_SERVER).href, { data });
    expect(((await answer.json()) as AppLoginResponse).account.display_name).toBe(account.name);
    await page.goto("/settings");
    await expect(page.getByRole("button", { name: "clowdermeet アプリをログアウトさせる" })).toBeVisible();
  } finally {
    app.close();
  }
  await page.context().close();
});

test("real server with mail: register with a code, forget the password, and change the address", async ({ browser }) => {
  const server = await serverWithMail();
  const { mail } = server;
  const newPerson = async () => (await browser.newContext({ baseURL: server.origin, locale: "ja-JP" })).newPage();
  const [host, person, elsewhere] = [await newPerson(), await newPerson(), await newPerson()];
  const [first, second] = [newAccount("参加者A"), newAccount("参加者B")];
  const wrong = "メールアドレスかパスワードが違います。";
  /** The first step, wherever it is. Types the code from the mail that comes. */
  const prove = async (page: Page, email: string, goOn = "次へ") => {
    const number = mail.to(email).length + 1;
    await button(page, "確認コードを送る").click();
    await page.getByLabel("確認コード", { exact: true }).fill(codeIn(await mail.wait(email, number)));
    await button(page, goOn).click();
  };
  try {
    await setPassword(host, await linkFor("admin-link", first.email, server.env), first.password);
    await expect(heading(host, "ホーム")).toBeVisible();
    const link = await registrationLink(host);
    await person.goto(link);
    await person.getByLabel("メールアドレス").fill(second.email);
    await prove(person, second.email);
    await finishRegistering(person, second);
    await expect(heading(person, "ホーム")).toBeVisible();
    await person.goto("/settings");
    await expect(person.getByText(second.email)).toBeVisible();
    await expect(person.getByText("未確認")).toHaveCount(0);

    // A stranger with the same address sees the same page as anybody, and the mail is for whoever has the account.
    await elsewhere.goto(await registrationLink(host));
    await elsewhere.getByLabel("メールアドレス").fill(second.email);
    await button(elsewhere, "確認コードを送る").click();
    await expect(heading(elsewhere, "確認コードを入力")).toBeVisible();
    const notice = await mail.wait(second.email, 2);
    expect(notice.subject).toBe("【clowdermeet】このメールアドレスのアカウントはもうあります");
    expect(notice.text).not.toMatch(/\d{4} ?\d{4}/);

    // Forgotten. Whoever was logged in with the old password is out.
    await elsewhere.goto("/");
    await logIn(elsewhere, second.email, second.password);
    await expect(heading(elsewhere, "ホーム")).toBeVisible();
    const next = newAccount("").password;
    await person.getByRole("link", { name: "パスワードを忘れた方はこちら" }).click();
    await expect(person.getByLabel("メールアドレス")).toHaveValue(second.email);
    await prove(person, second.email);
    await person.getByLabel("新しいパスワード", { exact: true }).fill(next);
    await button(person, "設定してログイン").click();
    await expect(heading(person, "設定")).toBeVisible();
    await elsewhere.reload();
    await logIn(elsewhere, second.email, second.password);
    await expect(alert(elsewhere)).toHaveText(wrong);
    expect((await mail.wait(second.email, 4)).subject).toBe("【clowdermeet】パスワードが変更されました");

    // Another address, by which they log in from then on. The old one hears of it.
    const { email } = newAccount("参加者B");
    await button(person, "変更").click();
    const dialog = person.getByRole("dialog");
    await dialog.getByLabel("新しいメールアドレス").fill(email);
    await dialog.getByLabel("現在のパスワード", { exact: true }).fill(next);
    await prove(person, email, "変更する");
    await expect(person.getByText("メールアドレスを変更しました。")).toBeVisible();
    await expect(dialog).toHaveCount(0);
    await expect(person.getByText(email)).toBeVisible();
    expect((await mail.wait(second.email, 5)).subject).toBe("【clowdermeet】メールアドレスが変更されました");
    await logIn(elsewhere, second.email, next);
    await expect(alert(elsewhere)).toHaveText(wrong);
    await logIn(elsewhere, email, next);
    await expect(heading(elsewhere, "ホーム")).toBeVisible();
    expect([mail.to(second.email).length, mail.to(email).length]).toEqual([5, 1]);
  } finally {
    for (const page of [host, person, elsewhere]) await page.context().close();
    await server.stop();
  }
});
