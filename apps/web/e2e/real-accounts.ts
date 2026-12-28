// Accounts on the real server, made as people make them: the first one with the server's own command, and the others
// with links for registering from that administrator. The server of scripts/with-stack.sh sends no mail, so nobody has to
// type a code there. Every run makes new ones, so it does not matter what the database has already.
import { execFile, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer, type AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import type { APIRequestContext, Browser, Page } from "@playwright/test";
import { MailServer } from "../../../e2e/lib/mail.ts";
import type { ProofStarted, RegistrationLinkCreated } from "../src/generated/protocol";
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

/**
 * A folder for the program to run in, with an .env that says nothing. Without one it would look in the folders above,
 * and could find that of somebody at work.
 */
async function ownFolder(): Promise<string> {
  const folder = await mkdtemp(join(tmpdir(), "clowdermeet-program-"));
  await writeFile(join(folder, ".env"), "");
  return folder;
}

/** The address of the page where somebody sets a password: as an administrator, or because they have forgotten it. */
export async function linkFor(command: "admin-link" | "password-link", email: string, env = process.env): Promise<string> {
  const cwd = await ownFolder();
  try {
    // The variables of scripts/with-stack.sh tell it which database that is.
    const { stdout } = await promisify(execFile)(program, [command, email], { cwd, env });
    return stdout.trim();
  } finally {
    await rm(cwd, { recursive: true });
  }
}

/** The link has the secret behind its #. */
async function register(request: APIRequestContext, link: string, { email, name, password }: RealAccount) {
  const started = await request.post("/api/registrations", { data: { email, link: new URL(link).hash.slice(1) } });
  expect(started.status()).toBe(202);
  const { proof } = (await started.json()) as ProofStarted;
  const data = { proof, display_name: name, password };
  expect((await request.post("/api/registrations/finish", { data })).status()).toBe(200);
}

async function setPassword(request: APIRequestContext, link: string, password: string) {
  const token = new URL(link).hash.slice(1);
  expect((await request.post("/api/password-links/use", { data: { token, password } })).status()).toBe(200);
}

/** A browser in which a new account is logged in. The first of these names is the administrator. */
export async function realPeople<const Names extends string[]>(browser: Browser, names: Names) {
  const [first, ...others] = names.map(newAccount) as [RealAccount, ...RealAccount[]];
  const admin = await newPage(browser);
  await setPassword(admin.request, await linkFor("admin-link", first.email), first.password);
  expect((await admin.request.put("/api/account", { data: { display_name: first.name } })).status()).toBe(200);
  const people: { page: Page; account: RealAccount }[] = [{ page: admin, account: first }];
  for (const other of others) {
    const answer = await admin.request.post("/api/registration-links", { data: { max_uses: 1 } });
    expect(answer.status()).toBe(200);
    const { url } = (await answer.json()) as RegistrationLinkCreated;
    const page = await newPage(browser);
    await register(page.request, url, other);
    people.push({ page, account: other });
  }
  return people as { [Index in keyof Names]: (typeof people)[number] };
}

async function freePort(): Promise<number> {
  const server = createServer().listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address() as AddressInfo;
  await new Promise((resolve) => server.close(resolve));
  return port;
}

/** Another server, with a database of its own. It sends mail, to `mail` and nowhere else. */
export async function serverWithMail() {
  const mail = new MailServer();
  await mail.start();
  const [port, folder] = [await freePort(), await ownFolder()];
  const origin = `http://127.0.0.1:${port}`;
  const env = {
    ...process.env,
    DATABASE_URL: process.env.E2E_DATABASE_FOR_MAIL,
    RECORDINGS_DIR: folder,
    SERVER_ADDR: `127.0.0.1:${port}`,
    WEB_ORIGIN: origin,
    MAIL_HOST: "127.0.0.1",
    MAIL_PORT: `${mail.port}`,
    MAIL_SECURITY: "none",
    MAIL_FROM: "meet@example.com",
  };
  const server = spawn(program, { cwd: folder, env, stdio: "ignore" });
  const stop = async () => {
    if (server.exitCode === null && server.signalCode === null) {
      server.kill();
      await once(server, "exit");
    }
    await mail.stop();
    await rm(folder, { recursive: true });
  };
  try {
    await expect.poll(() => fetch(`${origin}/api/login`).then(({ ok }) => ok, () => false)).toBe(true);
  } catch (error) {
    await stop();
    throw error;
  }
  return { origin, env, mail, stop };
}
