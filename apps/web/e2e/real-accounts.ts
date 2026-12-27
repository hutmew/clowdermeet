// Accounts on the real server, made as an owner makes them: the first one with the server's own command, and the others
// by that administrator. Every run makes new ones, so it does not matter what the database has already.
import { execFile } from "node:child_process";
import { randomBytes } from "node:crypto";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { APIRequestContext, Browser, Page } from "@playwright/test";
import type { CreateAccountResponse } from "../src/generated/protocol";
import { expect, newPage } from "./fixtures";

const program =
  process.env.E2E_SERVER ?? fileURLToPath(new URL("../../../target/server/debug/clowdermeet-server", import.meta.url));

export type RealAccount = { email: string; name: string; password: string };

/** What to fill in for an account that nobody has yet. */
export function newAccount(name: string): RealAccount {
  const own = randomBytes(4).toString("hex");
  return {
    email: `${name.toLowerCase().replace(/[^a-z]/g, "")}-${own}@example.com`,
    name: `${name}-${own}`,
    password: randomBytes(16).toString("hex"),
  };
}

/** The address of the page that sets the password of an administrator. */
export async function adminLink(email: string): Promise<string> {
  // The variables of scripts/with-stack.sh tell it which database that is. There is no .env where it runs, so it can
  // never be the one of somebody at work.
  const { stdout } = await promisify(execFile)(program, ["admin-link", email], { cwd: tmpdir() });
  return stdout.trim();
}

async function setPassword(request: APIRequestContext, link: string, password: string) {
  const token = new URL(link).hash.slice(1);
  expect((await request.post("/api/password-links/use", { data: { token, password } })).status()).toBe(200);
}

/** A browser in which a new account is logged in. The first of these names is the administrator. */
export async function realPeople<const Names extends string[]>(browser: Browser, names: Names) {
  const [first, ...others] = names.map(newAccount) as [RealAccount, ...RealAccount[]];
  const admin = await newPage(browser);
  await setPassword(admin.request, await adminLink(first.email), first.password);
  expect((await admin.request.put("/api/account", { data: { display_name: first.name } })).status()).toBe(200);
  const people: { page: Page; account: RealAccount }[] = [{ page: admin, account: first }];
  for (const other of others) {
    const data = { email: other.email, display_name: other.name };
    const answer = await admin.request.post("/api/accounts", { data });
    expect(answer.status()).toBe(200);
    const page = await newPage(browser);
    const { password_link } = (await answer.json()) as CreateAccountResponse;
    await setPassword(page.request, password_link.url, other.password);
    people.push({ page, account: other });
  }
  return people as { [Index in keyof Names]: (typeof people)[number] };
}
