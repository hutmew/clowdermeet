// What the dev server gives out, which people use as the real one on their own computer.
import { fileURLToPath } from "node:url";
import { expect, test } from "./fixtures";

const root = fileURLToPath(new URL("../../..", import.meta.url));

test("nothing beside the web client can be loaded, such as recordings and the secret for the keys", async ({ request }) => {
  const status = async (path: string) => (await request.get(`/@fs${root}${path}`)).status();
  expect(await status("apps/web/src/main.tsx")).toBe(200);
  // One that is there for everybody, in the folder of `recordings` and of `keys.secret`.
  expect(await status("README.md")).toBe(403);
  expect(await status("README.md?raw")).toBe(403);
  expect(await status("README.md?url&raw")).toBe(403);
  expect(await status("crates/server/Cargo.toml")).toBe(403);
});
