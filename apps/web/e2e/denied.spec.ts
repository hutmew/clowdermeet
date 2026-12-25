import { expect, createRoom, newPage, test } from "./fixtures";

// The browser's own refusal, not an injected one. Devices are still the fake ones.
test.use({
  launchOptions: { args: ["--use-fake-device-for-media-stream", "--deny-permission-prompts", "--mute-audio"] },
});

test("a microphone and camera refused by the browser are explained", async ({ browser, person }) => {
  const host = await newPage(browser);
  const links = await createRoom(host);
  await host.goto(links.host);
  const problem = host.getByRole("alert");
  const toast = host.getByText("機器へのアクセスが許可されていません");
  await expect(problem).toHaveText("マイクが許可されていません。聞くだけで参加できます。");
  await host.getByRole("button", { name: "マイクをオン" }).click();
  await expect(toast).toBeVisible();
  await expect(toast).toBeHidden();
  await host.getByRole("button", { name: "カメラをオン" }).click();
  await expect(toast).toBeVisible();
  await expect(problem).toHaveText("マイクとカメラが許可されていません。聞くだけで参加できます。");
  for (const device of ["マイク", "カメラ"]) {
    await expect(host.getByRole("button", { name: `${device}をオン` })).toBeVisible();
  }
  await host.getByLabel("表示名").fill("司会");
  await host.getByRole("button", { name: "参加する" }).click();
  // For both devices the same words and buttons.
  const notice = host.getByTestId("microphone-notice");
  await expect(notice).toContainText("マイクが使えません。設定でマイクを許可してください。");
  // Nobody has pressed anything yet.
  await expect(toast).toBeHidden();
  const unmute = host.getByRole("button", { name: "ミュートを解除" });
  for (const again of [unmute, notice.getByRole("button", { name: "もう一度試す" })]) {
    await again.click();
    await expect(toast).toBeVisible();
    await expect(toast).toBeHidden();
    await expect(notice).toBeVisible();
  }
  // Whoever only wants to listen can say so.
  await notice.getByRole("button", { name: "閉じる" }).click();
  await expect(notice).toHaveCount(0);
  await expect(unmute).toBeFocused();
  await unmute.click();
  await expect(toast).toBeVisible();
  await expect(notice).toBeVisible();
  await expect(toast).toBeHidden();

  const camera = host.getByRole("button", { name: "カメラを入れる" });
  const refusal = host.getByTestId("camera-notice");
  for (const again of [camera, refusal.getByRole("button", { name: "もう一度試す" })]) {
    await again.click();
    await expect(toast).toBeVisible();
    await expect(toast).toBeHidden();
    await expect(refusal).toContainText("カメラが使えません。設定でカメラを許可してください。");
  }
  // The focus stays with what there is to do: first in the notice that is left, then at the device's own button.
  await notice.getByRole("button", { name: "閉じる" }).press("Enter");
  await expect(notice).toHaveCount(0);
  await expect(refusal.getByRole("button", { name: "閉じる" })).toBeFocused();
  await host.keyboard.press("Enter");
  await expect(refusal).toHaveCount(0);
  await expect(camera).toBeFocused();
  await host.context().close();
});
