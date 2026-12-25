import { createRoom, expect, join, test } from "./fixtures";

// Browsers let a page play sound only after somebody has pressed something on it, or while it uses their microphone.
test.use({
  launchOptions: {
    args: [
      "--use-fake-device-for-media-stream",
      "--use-fake-ui-for-media-stream",
      "--mute-audio",
      "--autoplay-policy=user-gesture-required",
    ],
  },
});

test("sound that the browser holds back is started with a button", async ({ person }) => {
  const host = await person();
  const guest = await person();
  const links = await createRoom(host);
  await join(host, links.host, "司会");
  await join(guest, links.guest, "ゲスト太郎");
  await guest.getByRole("button", { name: "ミュートする" }).click();
  await expect(guest.getByTestId("audio-notice")).toHaveCount(0);

  // A tab that the browser opens again after it was closed itself. Unlike after a reload, nobody has pressed anything.
  const kept = await guest.evaluate(() => ({ storage: Object.entries(sessionStorage), state: history.state as unknown }));
  const again = await guest.context().newPage();
  await again.addInitScript(({ storage, state }) => {
    for (const [key, value] of storage) sessionStorage.setItem(key, value);
    history.replaceState(state, "");
  }, kept);
  await guest.close();
  await again.goto(guest.url());
  // Every look at the page counts as a press, so there is none before the page has tried to play something.
  await again.waitForTimeout(4000);
  const notice = again.getByTestId("audio-notice");
  await expect(notice).toHaveText("ブラウザが音声の再生を止めています。音声を再生する");
  const time = () =>
    again.locator("body > audio").evaluate((audio: HTMLAudioElement) => (audio.paused ? 0 : audio.currentTime));
  expect(await time()).toBe(0);
  await notice.getByRole("button", { name: "音声を再生する" }).click();
  await expect(notice).toHaveCount(0);
  await expect.poll(time).toBeGreaterThan(0.2);
});
