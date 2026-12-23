import { expect, createRoom, newPage, test } from "./fixtures";

// The browser's own refusal, not an injected one. Devices are still the fake ones.
test.use({
  launchOptions: { args: ["--use-fake-device-for-media-stream", "--deny-permission-prompts", "--mute-audio"] },
});

test("a microphone and camera refused by the browser are explained", async ({ browser, person }) => {
  const host = await newPage(browser);
  const links = await createRoom(host);
  await host.goto(links.host);
  await expect(host.getByRole("alert").filter({ hasText: "マイクの使用が許可されていません" })).toBeVisible();
  await host.getByLabel("カメラをオンにして参加").click();
  await expect(host.getByRole("alert").filter({ hasText: "カメラの使用が許可されていません" })).toBeVisible();
  await host.getByLabel("表示名").fill("司会");
  await host.getByRole("button", { name: "参加する" }).click();
  await expect(host.getByRole("button", { name: "ミュートを解除" })).toBeVisible();
  await host.context().close();
});
