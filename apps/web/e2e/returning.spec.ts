// Coming back after a reload or a lost connection, and leaving on purpose.
import type { Page } from "@playwright/test";
import {
  chooseRecording,
  createRoom,
  expect,
  expectPlaying,
  join,
  openPeople,
  people,
  test,
  voiceOf,
} from "./fixtures";
import { SIGNAL_PROXY_PORT } from "./ports";

const returning = (page: Page) => page.getByRole("heading", { name: "ミーティングに戻っています" });
const nameField = (page: Page) => page.getByLabel("表示名");

test("a reload brings back the same participant with microphone, camera and devices", async ({ person, mock }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎", true);
  await expectPlaying(host, "ゲスト太郎の映像");
  await openPeople(host);
  const before = await mock.participants(mock.lastRoomId);

  await guest.getByRole("button", { name: "ミュートする" }).click();
  await guest.getByRole("button", { name: "機器の設定" }).click();
  const microphones = guest.getByRole("combobox", { name: "マイク" });
  const options = microphones.locator("option:not([disabled])");
  await expect(options).toHaveCount(3);
  const chosen = (await options.last().getAttribute("value"))!;
  await microphones.selectOption(chosen);
  await guest.getByRole("button", { name: "完了" }).click();
  await chooseRecording(host, "音声のみ");

  await guest.reload();
  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible();
  await expect(nameField(guest)).toHaveCount(0);
  await expect(guest.getByTestId("recording-notice")).toContainText("録音中");
  await expect(guest.getByRole("button", { name: "ミュートを解除" })).toBeVisible();
  await expect(guest.getByRole("button", { name: "カメラを切る" })).toBeVisible();
  await expectPlaying(host, "ゲスト太郎の映像");
  await expect(people(host, 2)).toBeVisible();
  expect(await mock.participants(mock.lastRoomId)).toEqual(before);

  // And what is changed after coming back is what the next reload brings.
  await guest.getByRole("button", { name: "ミュートを解除" }).click();
  await guest.getByRole("button", { name: "カメラを切る" }).click();
  await expect(guest.getByRole("button", { name: "カメラを入れる" })).toBeVisible();
  await guest.reload();
  await openPeople(guest);
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  await expect(guest.getByRole("button", { name: "カメラを入れる" })).toBeVisible();
  await guest.getByRole("button", { name: "機器の設定" }).click();
  await expect(guest.getByRole("combobox", { name: "マイク" })).toHaveValue(chosen);
});

test("two tabs with the same link are two people, also a duplicated one", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "一つ目");
  await openPeople(host);

  const second = await guest.context().newPage();
  await join(second, links.guest, "二つ目");
  await expect(people(host, 3)).toBeVisible();

  // Opened by the page itself, a tab gets a copy of its sessionStorage, as a duplicated one does.
  const opened = guest.waitForEvent("popup");
  await guest.evaluate((url) => void window.open(url), links.guest);
  const copy = await opened;
  await expect(nameField(copy)).toBeVisible();
  await expect(people(host, 3)).toBeVisible();
  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible();

  // Each of the two still comes back as itself.
  await second.reload();
  await expect(second.getByRole("button", { name: "退出" })).toBeVisible();
  await openPeople(second);
  await expect(second.getByRole("listitem").filter({ hasText: "（あなた）" })).toContainText("二つ目");
});

test("leaving on purpose ends it", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  await guest.getByRole("button", { name: "退出" }).click();
  await expect(guest.getByRole("heading", { name: "会議から退出しました" })).toBeVisible();
  await guest.reload();
  await expect(nameField(guest)).toBeVisible();

  await join(guest, links.guest, "ゲスト太郎");
  await guest.getByRole("button", { name: "退出" }).click();
  await guest.getByRole("button", { name: "もう一度参加する" }).click();
  await expect(nameField(guest)).toBeVisible();
});

test("the microphone is silent for a moment before the connection goes", async ({ person }) => {
  const guest = await person();
  const links = await createRoom(guest);
  await guest.context().addInitScript(() => {
    const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
    navigator.mediaDevices.getUserMedia = async (wanted) => {
      const stream = await real(wanted);
      for (const track of stream.getAudioTracks()) Object.assign(window, { microphone: track });
      return stream;
    };
  });
  await join(guest, links.guest, "ゲスト太郎");
  await openPeople(guest);
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  const { silent, ended } = await guest.evaluate(
    () =>
      new Promise<{ silent: number; ended: number }>((done) => {
        const track = (window as unknown as { microphone: MediaStreamTrack }).microphone;
        let silent = 0;
        const start = performance.now();
        const timer = setInterval(() => {
          if (!track.enabled && !silent) silent = performance.now() - start;
          if (track.readyState !== "ended") return;
          clearInterval(timer);
          done({ silent, ended: performance.now() - start });
        }, 5);
        document.querySelector<HTMLButtonElement>("button.leave")!.click();
      }),
  );
  expect(silent).toBeGreaterThan(0);
  expect(silent).toBeLessThan(100);
  expect(ended - silent).toBeGreaterThan(250);
  expect(ended).toBeLessThan(2000);
});

test("a connection that is lost for good is taken up again by itself", async ({ person, mock }) => {
  test.setTimeout(150_000);
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  await join(guest, links.guest, "ゲスト太郎");
  const before = await mock.participants(mock.lastRoomId);

  mock.setSignal(false);
  await expect(returning(guest)).toBeVisible({ timeout: 80_000 });
  await expect(guest.getByRole("status")).toContainText("自動でもう一度試します", { timeout: 30_000 });
  mock.setSignal(true);
  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible({ timeout: 30_000 });
  for (const page of [host, guest]) await openPeople(page);
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  await expect(people(host, 2)).toBeVisible();
  const identities = (list: { identity: string }[]) => list.map((p) => p.identity).sort();
  expect(identities(await mock.participants(mock.lastRoomId))).toEqual(identities(before));
});

test("coming back waits for a server that is down, and can be given up", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await mock.closeApi();
  try {
    await host.reload();
    await expect(returning(host)).toBeFocused();
    await expect(host.getByRole("status")).toContainText("サーバーに接続できません");
  } finally {
    await mock.listenApi();
  }
  await expect(host.getByRole("button", { name: "退出" })).toBeVisible();

  await mock.closeApi();
  try {
    await host.reload();
    await host.getByRole("button", { name: "戻るのをやめる" }).click();
  } finally {
    await mock.listenApi();
  }
  await expect(nameField(host)).toBeVisible();
  await host.reload();
  await expect(nameField(host)).toBeVisible();
});

/** What the page takes for the time from now on, and after every reload. */
async function letTimePass(page: Page, minutes: number) {
  const shift = (ms: number) => {
    const now = Date.now;
    Date.now = () => now() + ms;
  };
  await page.addInitScript(shift, minutes * 60_000);
  await page.evaluate(shift, minutes * 60_000);
}

test("a tab that is restored later asks before it switches the microphone on", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  await chooseRecording(host, "音声のみ");
  await expect(guest.getByTestId("recording-notice")).toContainText("録音中");

  await openPeople(host);
  await letTimePass(guest, 10);
  await guest.reload();
  await expect(nameField(guest)).toBeVisible();
  await expect(guest.getByText("この会議は録画中です。")).toBeVisible();
  await expect(people(host, 1)).toBeVisible();
});

test("whoever is connected again after a long time is asked before the microphone is on", async ({ person, mock }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  await join(guest, links.guest, "ゲスト太郎");
  await openPeople(host);
  await expect(people(host, 2)).toBeVisible();

  mock.setSignal(false);
  await expect(guest.getByText("再接続しています")).toBeVisible();
  // Longer than the page takes to note that somebody is there. Whoever is being connected again is not.
  await letTimePass(guest, 3);
  await guest.waitForTimeout(11_000);
  await letTimePass(guest, 3);
  mock.setSignal(true);
  await expect(nameField(guest)).toBeVisible({ timeout: 30_000 });
  await expect(guest.getByRole("alert").filter({ hasText: "長い間接続できませんでした" })).toBeVisible();
  await expect(people(host, 1)).toBeVisible();
});

test("coming back ends after some minutes without a server", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await mock.closeApi();
  try {
    await host.reload();
    await expect(host.getByRole("status")).toContainText("自動でもう一度試します");
    await letTimePass(host, 10);
    await expect(returning(host)).toBeHidden();
  } finally {
    await mock.listenApi();
  }
  await expect(host.getByRole("alert").filter({ hasText: "長い間接続できませんでした" })).toBeVisible();
  await expect(nameField(host)).toBeVisible();
});

test("a session that has expired asks the person to join again", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  mock.forgetSessions();
  await host.reload();
  await expect(host.getByRole("alert").filter({ hasText: "参加の有効期限が切れています" })).toBeVisible();
  await expect(nameField(host)).toBeVisible();
});

test("somebody who was removed is not brought back by a reload", async ({ person, mock }) => {
  const host = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await mock.removeParticipant(mock.lastRoomId, "司会");
  await expect(host.getByRole("heading", { name: "ホストにより退出しました" })).toBeVisible();
  await host.reload();
  await expect(nameField(host)).toBeVisible();
});
