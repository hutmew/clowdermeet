// Who sets the services for the texts of recordings: everybody for their own meetings, and administrators for all.
import type { Locator, Page } from "@playwright/test";
import { accountOf, createRoom, emailOf, expect, nameOf, openRecords, join, passwordOf, test } from "./fixtures";
import { services } from "./mock-texts";

const heading = (page: Page, name: string) => page.getByRole("heading", { level: 1, name, exact: true });
const card = (page: Page) => page.getByRole("heading", { level: 2, name: "発言録と要約のサービス", exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const speech = (page: Page) => page.getByRole("group", { name: "音声を文章にするサービス" });
const summary = (page: Page) => page.getByRole("group", { name: "要約を作るサービス" });
const dialog = (page: Page) => page.getByRole("dialog");
const key = (page: Page) => dialog(page).getByLabel("API キー", { exact: true });
const present = (page: Page) => dialog(page).getByLabel("現在のパスワード", { exact: true });
const save = (page: Page) => dialog(page).getByRole("button", { name: "保存する" }).click();
const longerHint =
  "参加した人は、このミーティングのすべての録画を見たり保存したりできます。発言録と要約があれば、それも読めます。";

const needsBoth = "発言録と要約は、もう一方のサービスも設定すると作れます。";

const elevenKey = "sk_0123456789abcdef7f3a";
const claudeKey = "sk-ant-0123456789abcdefQ2w8";

test("somebody sets both services for the own meetings, tries a key, changes one and takes one back", async ({ person, mock }) => {
  const page = await person("B");
  await page.goto("/settings");
  await expect(heading(page, "設定")).toBeFocused();
  for (const part of [speech(page), summary(page)]) await expect(part).toContainText("設定していません。");
  await expect(page.getByText(needsBoth)).toHaveCount(0);

  await speech(page).getByRole("button", { name: "設定する" }).click();
  await expect(dialog(page)).toHaveAccessibleName("音声を文章にするサービス");
  await expect(dialog(page).getByRole("radio", { name: "ElevenLabs" })).toBeFocused();
  await expect(dialog(page).getByLabel(/上限/)).toHaveCount(0);
  await save(page);
  expect(await key(page).evaluate((input: HTMLInputElement) => input.validationMessage)).toBe("入力してください。");
  await key(page).fill("too short");
  await present(page).fill("not the right one");
  await save(page);
  await expect(dialog(page).getByRole("alert")).toHaveText(/^API キーを確認してください。/);
  await expect(key(page)).toBeFocused();
  await key(page).fill(claudeKey);
  await save(page);
  await expect(dialog(page).getByRole("alert")).toHaveText(/^この API キーは、ほかのサービスのもののようです。/);
  await key(page).fill(` ${elevenKey} `);
  await save(page);
  await expect(dialog(page).getByRole("alert")).toHaveText("現在のパスワードが違います。");
  await expect(present(page)).toBeFocused();
  await present(page).fill(passwordOf("B"));
  await present(page).press("Enter");
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText("サービスを保存しました。")).toBeVisible();
  await expect(speech(page)).toContainText("ElevenLabs");
  await expect(speech(page)).toContainText("API キーの末尾 7f3a");
  await expect(speech(page).getByRole("button", { name: "変更" })).toBeFocused();
  await expect(page.getByText(needsBoth)).toBeVisible();
  expect(mock.services.keys.speech).toBe(elevenKey);
  expect(await page.content()).not.toContain(elevenKey);

  for (const [answer, text] of [
    ["works", "ElevenLabs でこの API キーを使えます。"],
    ["refused", "ElevenLabs が受け付けませんでした。API キーと、キーに許可した操作を確認してください。"],
    ["used_up", "ElevenLabs の残高か利用枠が足りません。"],
  ] as const) {
    mock.services.answer = answer;
    await speech(page).getByRole("button", { name: "試す" }).click();
    await expect(speech(page).getByRole(answer === "works" ? "status" : "alert")).toHaveText(text);
  }

  await button(page, "要約を作るサービス：設定する").click();
  await dialog(page).getByRole("radio", { name: "Google" }).check();
  await dialog(page).getByLabel("モデル").fill("claude-opus-5-6");
  await key(page).fill("AIza0123456789abcdefg5h6");
  await present(page).fill(passwordOf("B"));
  await save(page);
  await expect(summary(page)).toContainText("モデルの名前が Anthropic のもののようです。");
  await expect(page.getByText(needsBoth)).toHaveCount(0);
  await summary(page).getByRole("button", { name: "変更" }).click();
  await expect(dialog(page).getByText("空のときは、保存してある末尾 g5h6 のキーを使い続けます。")).toBeVisible();
  // The key of one service never goes to another.
  await dialog(page).getByRole("radio", { name: "OpenAI" }).check();
  await expect(dialog(page).getByText(/^空のときは、保存してある/)).toHaveCount(0);
  await dialog(page).getByRole("radio", { name: "Google" }).check();
  await dialog(page).getByLabel("モデル").fill("");
  await present(page).fill(passwordOf("B"));
  await save(page);
  await expect(summary(page)).toContainText("API キーの末尾 g5h6・モデル gemini-helium");
  await expect(summary(page)).not.toContainText("のもののようです");

  // Both are there, so the recordings of a new meeting can get texts.
  await page.goto("/new");
  await page.getByRole("radio", { name: "参加者全員" }).check();
  await expect(page.getByText(longerHint)).toBeVisible();
  const link = await createRoom(page, { access: "everyone", coHosts: [] });
  await page.goto(`/meetings/${mock.lastRoomId}`);
  await expect(page.getByText(longerHint)).toBeVisible();
  await join(page, link, "司会");
  await openRecords(page);
  await expect(page.getByText(longerHint)).toBeVisible();

  await page.goto("/settings");
  await summary(page).getByRole("button", { name: "削除" }).click();
  await expect(dialog(page)).toContainText("Google の API キーと設定を、このサーバーから消します。");
  await expect(dialog(page)).toContainText("もう一度設定するまで、新しいものは作れません。");
  await present(page).fill(passwordOf("B"));
  await dialog(page).getByRole("button", { name: "削除する" }).click();
  await expect(page.getByText("サービスの設定を削除しました。")).toBeVisible();
  await expect(summary(page)).toContainText("設定していません。");
  // The button that opened the question is gone, and the keyboard is where the next setting would be made.
  await expect(summary(page).getByRole("button", { name: "設定する" })).toBeFocused();
  await page.goto("/new");
  await page.getByRole("radio", { name: "参加者全員" }).check();
  await expect(page.getByText("参加した人は、このミーティングのすべての録画を見たり保存したりできます。", { exact: true })).toBeVisible();
});

test("an administrator sets a service for everybody, and nobody can take another one then", async ({ person, mock }) => {
  const [admin, member] = [await person("A"), await person("B")];
  await member.goto("/settings");
  await speech(member).getByRole("button", { name: "設定する" }).click();
  await key(member).fill(elevenKey);
  await present(member).fill(passwordOf("B"));
  await save(member);
  await expect(speech(member)).toContainText("末尾 7f3a");

  await admin.goto("/");
  await button(admin, `アカウント：${nameOf("A")}`).click();
  await admin.getByRole("menuitem", { name: "サーバーの設定" }).click();
  await expect(heading(admin, "サーバーの設定")).toBeFocused();
  await speech(admin).getByRole("button", { name: "設定する" }).click();
  await dialog(admin).getByRole("radio", { name: "Microsoft Azure" }).check();
  await dialog(admin).getByLabel("リソースの名前").fill("https://meetings.cognitiveservices.azure.com");
  await key(admin).fill("0123456789abcdef0123456789ab09bc");
  await dialog(admin).getByLabel("1日に送る音声の上限（時間）").fill("0");
  await present(admin).fill(passwordOf("A"));
  await save(admin);
  await expect(dialog(admin).getByRole("alert")).toHaveText(/^リソースの名前を確認してください。/);
  await expect(dialog(admin).getByLabel("リソースの名前")).toBeFocused();
  await dialog(admin).getByLabel("リソースの名前").fill("Meetings");
  await save(admin);
  await expect(dialog(admin).getByRole("alert")).toHaveText("上限は、1から1000までの整数にしてください。");
  await dialog(admin).getByLabel("1日に送る音声の上限（時間）").fill("");

  // Meanwhile the member has the dialog open.
  await speech(member).getByRole("button", { name: "変更" }).click();
  await save(admin);
  await expect(speech(admin)).toContainText("Microsoft Azure");
  await expect(speech(admin)).toContainText("API キーの末尾 09bc・リソース meetings・1日20時間まで");
  await present(member).fill(passwordOf("B"));
  await save(member);
  await expect(dialog(member).getByRole("alert")).toHaveText("このサーバー全体で設定されたため、保存できませんでした。");
  await member.keyboard.press("Escape");
  await expect(speech(member)).toContainText("Microsoft Azure");
  await expect(speech(member)).toContainText("このサーバー全体で設定されているため、変更できません。");
  await expect(speech(member)).toContainText("保存してある ElevenLabs の設定は、今は使われません。");
  await expect(speech(member)).not.toContainText("meetings");
  await expect(speech(member).getByRole("button")).toHaveText(["削除"]);
  await expect(card(member)).toBeFocused();
  await expect(summary(member).getByRole("button", { name: "設定する" })).toBeVisible();
  // An administrator tries what counts for everybody.
  await speech(admin).getByRole("button", { name: "試す" }).click();
  await expect(speech(admin).getByRole("status")).toHaveText("Microsoft Azure でこの API キーを使えます。");

  // It counts again as soon as nothing is set for everybody.
  await speech(admin).getByRole("button", { name: "削除" }).click();
  await expect(dialog(admin)).toContainText("それぞれの人が自分の「設定」で決めたサービスを使います。");
  await present(admin).fill(passwordOf("A"));
  await present(admin).press("Enter");
  await expect(speech(admin)).toContainText("設定していません。");
  await member.reload();
  await expect(speech(member)).toContainText("末尾 7f3a");

  await member.goto("/server");
  await expect(heading(member, "このページは表示できません")).toBeVisible();
  accountOf(mock, "A").is_admin = false;
  await speech(admin).getByRole("button", { name: "設定する" }).click();
  await key(admin).fill(elevenKey);
  await present(admin).fill(passwordOf("A"));
  await save(admin);
  await expect(heading(admin, "このページは表示できません")).toBeVisible();
});

test("what the operator has in the settings of the server cannot be changed on a page", async ({ person, mock }) => {
  const [admin, member] = [await person("A"), await person("B")];
  await mock.useServices(services);
  await admin.goto("/server");
  await expect(speech(admin)).toContainText("サーバーの .env で設定されているため、ここでは変更できません。");
  await expect(speech(admin)).toContainText("1日20時間まで");
  await expect(summary(admin)).toContainText("モデル claude-opus-5-6・1日2,500,000トークンまで");
  await member.goto("/settings");
  await expect(summary(member)).toContainText("Anthropic");
  // Nothing says that there is something to set.
  await expect(member.getByText(/^API キーはこのサーバーに保存されます。/)).toHaveCount(0);
  for (const page of [admin, member]) {
    for (const part of [speech(page), summary(page)]) await expect(part.getByRole("button")).toHaveCount(0);
  }
});

test("a key that does not open any more is typed again, and one that is gone cannot be tried", async ({ person, mock }) => {
  const [page, elsewhere] = [await person("C"), await person("C")];
  await page.goto("/settings");
  await speech(page).getByRole("button", { name: "設定する" }).click();
  await key(page).fill(elevenKey);
  await present(page).fill(passwordOf("C"));
  await save(page);
  await expect(speech(page)).toContainText("末尾 7f3a");
  mock.services.loseSecret();
  await speech(page).getByRole("button", { name: "試す" }).click();
  await expect(speech(page).getByRole("alert")).toHaveText(
    "保存した API キーを開けなくなりました。「変更」で、もう一度入力してください。",
  );
  await expect(speech(page).getByRole("button")).toHaveText(["変更", "削除"]);
  await speech(page).getByRole("button", { name: "変更" }).click();
  await present(page).fill(passwordOf("C"));
  await save(page);
  expect(await key(page).evaluate((input: HTMLInputElement) => input.validationMessage)).toBe("入力してください。");
  await key(page).fill(elevenKey);
  await save(page);
  await expect(speech(page)).toContainText("末尾 7f3a");

  await elsewhere.goto("/settings");
  await speech(elsewhere).getByRole("button", { name: "削除" }).click();
  await present(elsewhere).fill(passwordOf("C"));
  await dialog(elsewhere).getByRole("button", { name: "削除する" }).click();
  await expect(speech(elsewhere)).toContainText("設定していません。");
  await speech(page).getByRole("button", { name: "試す" }).click();
  await expect(speech(page)).toContainText("設定していません。");
  await expect(speech(page).getByRole("button", { name: "設定する" })).toBeFocused();
  await expect(page.getByText(emailOf("C"))).toBeVisible();

  // Whoever runs the server has to help here, and not whoever types the key.
  mock.services.secretUnreadable = true;
  await speech(page).getByRole("button", { name: "設定する" }).click();
  await key(page).fill(elevenKey);
  await present(page).fill(passwordOf("C"));
  await save(page);
  await expect(dialog(page).getByRole("alert")).toHaveText(
    "サーバーにある、API キーを守るためのファイルを読めないため、保存できません。サーバーを運用する人に連絡してください。",
  );
});

test("two keys are tried at the same time, and an answer about an older one says nothing", async ({ person, mock }) => {
  const page = await person("B");
  await page.goto("/settings");
  for (const [part, of] of [
    [speech(page), elevenKey],
    [summary(page), claudeKey],
  ] as const) {
    await part.getByRole("button", { name: "設定する" }).click();
    await key(page).fill(of);
    await present(page).fill(passwordOf("B"));
    await save(page);
    await expect(part).toContainText(`末尾 ${of.slice(-4)}`);
  }
  // Neither service answers for now.
  const answers: Partial<Record<string, () => void>> = {};
  await page.route("**/api/account/text-services/*/test", async (route) => {
    const kind = route.request().url().split("/").at(-2)!;
    await new Promise<void>((resolve) => (answers[kind] = resolve));
    await route.fulfill({ json: { result: kind === "speech" ? "refused" : "works" } });
  });
  for (const part of [speech(page), summary(page)]) await part.getByRole("button", { name: "試す" }).click();
  const trying = (part: Locator) => part.getByRole("button", { name: "試しています…" });
  for (const part of [speech(page), summary(page)]) await expect(trying(part)).toBeVisible();
  answers.summary!();
  await expect(summary(page).getByRole("status")).toHaveText("Anthropic でこの API キーを使えます。");
  await expect(summary(page).getByRole("button", { name: "試す" })).toBeVisible();
  await expect(trying(speech(page))).toBeVisible();

  // Meanwhile somebody types another key. The one that was refused is not there any more.
  await speech(page).getByRole("button", { name: "変更" }).click();
  await key(page).fill("sk_0123456789abcdef5b1c");
  await present(page).fill(passwordOf("B"));
  await save(page);
  await expect(speech(page)).toContainText("末尾 5b1c");
  await expect(speech(page).getByRole("button", { name: "試す" })).toBeVisible();
  const answered = page.waitForResponse("**/speech/test");
  answers.speech!();
  await answered;
  await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 100)));
  await expect(speech(page).getByRole("alert")).toHaveCount(0);
});

test("a browser does not take a key for a password", async ({ person }) => {
  const page = await person("B");
  await page.goto("/settings");
  await speech(page).getByRole("button", { name: "設定する" }).click();
  await key(page).fill(elevenKey);
  const look = () => key(page).evaluate((input) => getComputedStyle(input).getPropertyValue("-webkit-text-security"));
  await expect(key(page)).toHaveAttribute("type", "text");
  await expect(key(page)).toHaveAttribute("autocomplete", "off");
  expect(await look()).toBe("disc");
  await button(page, "API キーを表示").click();
  expect(await look()).toBe("none");
  await button(page, "API キーを隠す").click();
  expect(await look()).toBe("disc");
  await page.keyboard.press("Escape");
  await speech(page).getByRole("button", { name: "設定する" }).click();
  await expect(key(page)).toHaveValue("");
});
