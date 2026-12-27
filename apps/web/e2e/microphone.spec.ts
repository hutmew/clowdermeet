// Somebody whose microphone is meant to be on is heard, or knows that they are not.
import type { Page } from "@playwright/test";
import { expect, createRoom, expectPlaying, join, openPeople, test, voiceOf, type Letter } from "./fixtures";
import { SIGNAL_PROXY_PORT } from "./ports";

type Kind = "audio" | "video";
/** What the page gets when it asks for a device: the device, nothing yet, nothing ever, or this error. */
type Answer = "yes" | "not yet" | "never" | "NotAllowedError" | "NotFoundError" | "NotReadableError";
type Devices = {
  answers: Record<Kind, Answer>;
  asked: Record<Kind, number>;
  opened: MediaStreamTrack[];
  connections: RTCPeerConnection[];
};
declare global {
  interface Window {
    devices: Devices;
  }
}

/** Run in a page that has not been opened yet. */
function controlDevices() {
  const devices: Devices = (window.devices = {
    answers: { audio: "yes", video: "yes" },
    asked: { audio: 0, video: 0 },
    opened: [],
    connections: [],
  });
  const real = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
  navigator.mediaDevices.getUserMedia = async (wanted) => {
    const kind = wanted?.audio ? "audio" : "video";
    devices.asked[kind]++;
    if (devices.answers[kind] === "never") return new Promise(() => {});
    while (devices.answers[kind] === "not yet") await new Promise((done) => setTimeout(done, 20));
    const answer = devices.answers[kind];
    if (answer !== "yes") throw new DOMException("not now", answer);
    const stream = await real(wanted);
    devices.opened.push(...stream.getTracks());
    return stream;
  };
  // Here the browser never asks anybody, and says so.
  const query = navigator.permissions.query.bind(navigator.permissions);
  navigator.permissions.query = async (what) =>
    devices.answers.audio === "not yet" ? ({ state: "prompt" } as PermissionStatus) : query(what);
  const Connection = RTCPeerConnection;
  window.RTCPeerConnection = class extends Connection {
    constructor(configuration?: RTCConfiguration) {
      super(configuration);
      devices.connections.push(this);
    }
  };
}

const answer = (page: Page, kind: Kind, answer: Answer) =>
  page.evaluate(([kind, answer]) => void (window.devices.answers[kind] = answer), [kind, answer] as const);
const timesAsked = (page: Page, kind: Kind) => page.evaluate((kind) => window.devices.asked[kind], kind);
/** Whether each microphone that was opened so far is still open. */
const microphones = (page: Page) =>
  page.evaluate(() => window.devices.opened.filter(({ kind }) => kind === "audio").map((track) => track.readyState));
/** The device is unplugged, or the system silences it for a while. */
const happensToMicrophone = (page: Page, what: "ended" | "mute" | "unmute") =>
  page.evaluate((what) => {
    const microphone = window.devices.opened.findLast(({ kind }) => kind === "audio")!;
    if (what === "ended") microphone.stop();
    microphone.dispatchEvent(new Event(what));
  }, what);

const notice = (page: Page) => page.getByTestId("microphone-notice");
const again = (page: Page) => notice(page).getByRole("button", { name: "もう一度試す" });
const mute = (page: Page) => page.getByRole("button", { name: "ミュートする" });
const unmute = (page: Page) => page.getByRole("button", { name: "ミュートを解除" });
const nobodyHears = "あなたの声は誰にも届いていません。自動でもう一度試します。";

type Answers = Partial<Record<Kind, Answer>>;

/** A host, and a guest who gets these answers from joining on. */
async function meet(person: (letter?: Letter) => Promise<Page>, answers: Answers, microphone = true, beforeGuest = () => {}) {
  const host = await person("A");
  const guest = await person();
  await guest.addInitScript(controlDevices);
  const link = await createRoom(host);
  await join(host, link, "司会");
  beforeGuest();
  await guest.goto(link);
  await guest.getByLabel("表示名").fill("参加者E");
  // The page asks once by itself for the names of the devices. That has to be over first.
  await expect(guest.getByLabel("マイク", { exact: true }).locator("option:not([disabled])")).toHaveCount(3);
  if (!microphone) await guest.getByRole("button", { name: "マイクをオフ" }).click();
  if (answers.video) {
    await guest.getByRole("button", { name: "カメラをオン" }).click();
    await expectPlaying(guest, "カメラのプレビュー");
  }
  for (const [kind, what] of Object.entries(answers)) await answer(guest, kind as Kind, what);
  await guest.getByRole("button", { name: "参加する" }).click();
  await expect(guest.getByRole("button", { name: "退出" })).toBeVisible();
  for (const page of [host, guest]) await openPeople(page);
  return { host, guest };
}

async function expectHeard(host: Page, guest: Page) {
  await expect(voiceOf(host, "参加者E")).toContainText("マイクON");
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  await expect(notice(guest)).toHaveCount(0);
}

test("a microphone that does not open is tried again, and the notice stays until it is heard", async ({ person }) => {
  const { host, guest } = await meet(person, { audio: "NotReadableError" });
  await expect(notice(guest)).toContainText("あなたの声は誰にも届いていません。ほかのアプリが使用中かもしれません");
  await expect(notice(guest).getByRole("button")).toHaveCount(0);
  await expect(mute(guest)).toBeVisible();
  // Not like somebody who is muted on purpose, to nobody.
  for (const page of [host, guest]) await expect(voiceOf(page, "参加者E")).toContainText("音声なし");

  const asked = await timesAsked(guest, "audio");
  await expect.poll(() => timesAsked(guest, "audio")).toBeGreaterThan(asked + 1);
  await expect(notice(guest)).toContainText("ほかのアプリが使用中かもしれません");
  await answer(guest, "audio", "yes");
  await expectHeard(host, guest);
});

for (const [error, reason] of [
  ["NotAllowedError", "マイクが使えません。設定でマイクを許可してください。"],
  ["NotFoundError", "マイクが見つからないため、あなたの声は誰にも届いていません"],
] as const) {
  test(`after ${error} the person is told what to do and tries again`, async ({ person }) => {
    const { host, guest } = await meet(person, { audio: error });
    await expect(notice(guest)).toContainText(reason);
    const asked = await timesAsked(guest, "audio");
    // Longer than the pause before a new attempt.
    await guest.waitForTimeout(4000);
    expect(await timesAsked(guest, "audio")).toBe(asked);

    await again(guest).click();
    await expect.poll(() => timesAsked(guest, "audio")).toBeGreaterThan(asked);
    await expect(notice(guest)).toContainText(reason);
    await answer(guest, "audio", "yes");
    await again(guest).click();
    await expectHeard(host, guest);
  });
}

test("a microphone that the media server does not take is sent again", async ({ person, mock }) => {
  const { host, guest } = await meet(person, {}, false, () => {
    mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  });
  await expect(voiceOf(host, "参加者E")).toBeVisible();
  mock.holdSignal(true);
  await unmute(guest).click();
  await expect(notice(guest)).toContainText(`マイクの音声を送信できていないため、${nobodyHears}`);
  // LiveKit gives up after 10 s.
  await guest.waitForTimeout(9000);
  await expect(notice(guest)).toContainText(nobodyHears);
  await expect(voiceOf(host, "参加者E")).toContainText("音声なし");
  mock.holdSignal(false);
  await expectHeard(host, guest);
});

test("neither of microphone and camera waits for the other", async ({ person }) => {
  const { guest } = await meet(person, { audio: "NotReadableError", video: "not yet" });
  await expect(notice(guest)).toContainText("あなたの声は誰にも届いていません");
  await answer(guest, "audio", "yes");
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  // It is still opening, so it can be taken back and does not look as if it were on.
  await expect(guest.getByRole("button", { name: "カメラを切る" })).toHaveClass(/\boff\b/);
});

test("a prompt for the microphone that nobody answers is explained, and the camera is on", async ({ person }) => {
  const { host, guest } = await meet(person, { audio: "not yet", video: "yes" });
  await expectPlaying(host, "参加者Eの映像");
  await expect(notice(guest)).toContainText("ブラウザの確認画面で許可するまで、あなたの声は届きません");
  await answer(guest, "audio", "yes");
  await expectHeard(host, guest);
});

test("the device settings show the microphones once one could be opened", async ({ person }) => {
  const { guest } = await meet(person, { audio: "NotAllowedError" });
  // The browser tells nothing about devices that the person has not allowed.
  await guest.evaluate(() => {
    const real = navigator.mediaDevices.enumerateDevices.bind(navigator.mediaDevices);
    const { opened } = window.devices;
    const before = opened.length;
    navigator.mediaDevices.enumerateDevices = async () => (opened.length > before ? real() : []);
  });
  const settings = guest.getByRole("button", { name: "機器の設定" });
  await settings.click();
  const choice = guest.getByRole("combobox", { name: "マイク" });
  await expect(choice).toContainText("使える機器がありません");
  await guest.getByRole("button", { name: "完了" }).click();
  await answer(guest, "audio", "yes");
  await again(guest).click();
  await settings.click();
  await expect(choice.locator("option:not([disabled])")).toHaveCount(3);
});

test("a microphone that cannot be switched to is told about where it was chosen", async ({ person }) => {
  const { guest } = await meet(person, {});
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  await guest.getByRole("button", { name: "機器の設定" }).click();
  const dialog = guest.getByRole("dialog", { name: "機器の設定" });
  const choice = dialog.getByRole("combobox", { name: "マイク" });
  await expect(choice.locator("option:not([disabled])")).toHaveCount(3);
  const problem = "マイクを使えません。ほかのアプリが使用中かもしれません。";
  await answer(guest, "audio", "NotReadableError");
  await choice.selectOption({ index: 2 });
  await expect(dialog.getByRole("alert")).toHaveText(problem);
  // Still there once the dialog no longer lies over the page.
  await dialog.getByRole("button", { name: "完了" }).click();
  await expect(guest.getByTestId("problem-notice")).toContainText(problem);
});

test("the device settings show how loud one's own microphone is", async ({ person }) => {
  const { guest } = await meet(person, {});
  await expect(voiceOf(guest, "（あなた）")).toContainText("マイクON");
  const loud = guest.getByRole("dialog").locator(".meter .hot");
  const settings = guest.getByRole("button", { name: "機器の設定" });
  await settings.click();
  // The browser's own microphone beeps once a second.
  await expect.poll(() => loud.count(), { intervals: [50] }).toBeGreaterThan(5);
  await expect.poll(() => loud.count(), { intervals: [50] }).toBeLessThan(3);
  await expect.poll(() => loud.count(), { intervals: [50] }).toBeGreaterThan(5);
  await guest.getByRole("button", { name: "完了" }).click();

  await mute(guest).click();
  await settings.click();
  await guest.waitForTimeout(500);
  for (let i = 0; i < 30; i++) {
    expect(await loud.count()).toBe(0);
    await guest.waitForTimeout(50);
  }
});

test("another microphone and camera out of the short menus", async ({ person }) => {
  const { host, guest } = await meet(person, { video: "yes" });
  await expectPlaying(host, "参加者Eの映像");
  const changed = guest.getByText("機器を変更しました");
  for (const [kind, name] of [
    ["audio", "マイク"],
    ["video", "カメラ"],
  ] as const) {
    const arrow = guest.getByRole("button", { name: `${name}を選択` });
    const menu = guest.getByRole("menu", { name });
    const choices = menu.getByRole("menuitemradio");
    await arrow.press("Enter");
    await expect(choices.first()).toBeFocused();
    const opened = await timesAsked(guest, kind);
    await choices.last().press("Enter");
    await expect(menu).toHaveCount(0);
    await expect(arrow).toBeFocused();
    await expect(changed).toBeVisible();
    await expect(changed).toBeHidden();
    expect(await timesAsked(guest, kind)).toBeGreaterThan(opened);
    await arrow.click();
    await expect(choices.last()).toBeChecked();
    await guest.keyboard.press("Escape");
  }
  await expectHeard(host, guest);
  await expectPlaying(host, "参加者Eの映像");
});

test("whoever mutes before the prompt is answered is not heard afterwards", async ({ person }) => {
  const { host, guest } = await meet(person, { audio: "not yet" });
  await expect(notice(guest)).toContainText("ブラウザの確認画面で許可するまで");
  await mute(guest).click();
  await expect(notice(guest)).toHaveCount(0);
  const before = await microphones(guest);
  await answer(guest, "audio", "yes");
  await expect.poll(() => microphones(guest)).toEqual([...before, "ended"]);
  await expect(voiceOf(host, "参加者E")).toContainText("音声なし");
  await unmute(guest).click();
  await expectHeard(host, guest);
});

test("a microphone that never opens is given up and opened anew", async ({ person }) => {
  const { host, guest } = await meet(person, { audio: "never" });
  await expect(notice(guest)).toContainText(nobodyHears);
  await answer(guest, "audio", "yes");
  await expect(voiceOf(host, "参加者E")).toContainText("マイクON", { timeout: 20_000 });
  await expectHeard(host, guest);
});

test("a microphone that is lost during the call does not look muted", async ({ person }) => {
  const { host, guest } = await meet(person, {});
  await expectHeard(host, guest);
  await answer(guest, "audio", "NotFoundError");
  await happensToMicrophone(guest, "ended");
  await expect(notice(guest)).toContainText("マイクが見つからない");
  await expect(mute(guest)).toBeVisible();
  await expect(voiceOf(guest, "（あなた）")).toContainText("音声なし");
  await answer(guest, "audio", "yes");
  await again(guest).click();
  await expectHeard(host, guest);
});

test("a microphone that the system silences is announced until it is back", async ({ person }) => {
  const { host, guest } = await meet(person, {});
  await expectHeard(host, guest);
  await happensToMicrophone(guest, "mute");
  await expect(notice(guest)).toContainText(nobodyHears);
  await expect(voiceOf(host, "参加者E")).toContainText("ミュート中");
  await happensToMicrophone(guest, "unmute");
  await expectHeard(host, guest);
});

test("a microphone that LiveKit loses in a complete reconnect is sent again", async ({ person, mock }) => {
  const { host, guest } = await meet(person, {}, true, () => {
    mock.livekitUrl = `ws://127.0.0.1:${SIGNAL_PROXY_PORT}`;
  });
  await expectHeard(host, guest);
  const connections = () => guest.evaluate(() => window.devices.connections.length);
  const before = await connections();

  await answer(guest, "audio", "NotReadableError");
  mock.setSignal(false);
  await expect(guest.getByText("再接続しています")).toBeVisible();
  // Nothing can be resumed without them.
  await guest.evaluate(() => window.devices.connections.forEach((connection) => connection.close()));
  mock.setSignal(true);
  await expect.poll(connections, { timeout: 30_000 }).toBeGreaterThan(before);
  await expect(guest.getByText("再接続しています")).toBeHidden({ timeout: 30_000 });
  await expect(notice(guest)).toContainText("あなたの声は誰にも届いていません");
  await expect(voiceOf(host, "参加者E")).toContainText("音声なし");
  await answer(guest, "audio", "yes");
  await expectHeard(host, guest);
});

test("whoever is muted on purpose is left alone", async ({ person }) => {
  const { host, guest } = await meet(person, { audio: "NotReadableError" }, false);
  const quiet = async () => {
    const asked = await timesAsked(guest, "audio");
    // Longer than the pause before a warning and before a new attempt.
    await guest.waitForTimeout(4000);
    await expect(notice(guest)).toHaveCount(0);
    await expect(voiceOf(guest, "（あなた）")).toContainText("ミュート中");
    await expect(unmute(guest)).toBeVisible();
    expect(await timesAsked(guest, "audio")).toBe(asked);
  };
  await quiet();
  // Also after it was meant to be on and did not work,
  await unmute(guest).click();
  await expect(notice(guest)).toContainText("あなたの声は誰にも届いていません");
  await mute(guest).click();
  await quiet();
  // and after it worked.
  await answer(guest, "audio", "yes");
  await unmute(guest).click();
  await expectHeard(host, guest);
  await mute(guest).click();
  await expect(voiceOf(host, "参加者E")).toContainText("ミュート中");
  await quiet();
});

test("a microphone that did not work is still meant to be on after a reload", async ({ person }) => {
  const { host, guest } = await meet(person, { audio: "NotFoundError" }, false);
  await unmute(guest).click();
  await expect(again(guest)).toBeVisible();
  await guest.reload();
  await openPeople(guest);
  await expectHeard(host, guest);
});
