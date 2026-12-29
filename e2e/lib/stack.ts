// A private copy of the whole system: the containers of infra/compose.yaml under another name and on
// other ports, and the real server with the built web client. clowdermeet-dev is never touched, and several
// copies can run at the same time.
import { execFile, execFileSync, spawn, type ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
import { once } from "node:events";
import {
  closeSync,
  createWriteStream,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createServer, type Server } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { MailServer } from "./mail.ts";
import { keys, PretendServices, type Services } from "./services.ts";

export const root = fileURLToPath(new URL("../..", import.meta.url));
export const run = promisify(execFile);
export const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Asks again until `probe` returns something, and says what was waited for if it never does. */
export async function until<T>(
  what: string,
  probe: () => Promise<T | null | undefined | false> | T | null | undefined | false,
  seconds = 20,
): Promise<T> {
  const end = Date.now() + seconds * 1000;
  let last: unknown = "";
  for (;;) {
    try {
      const found = await probe();
      if (found) return found;
    } catch (error) {
      last = error;
    }
    if (Date.now() > end) throw new Error(`waited ${seconds} s for: ${what} ${last}`);
    await sleep(100);
  }
}

/** Another build can be tested, for example one that is broken on purpose. */
export const serverProgram = process.env.E2E_SERVER ?? join(root, "target/server/debug/clowdermeet-server");
export const desktopProgram = process.env.E2E_DESKTOP ?? join(root, "target/desktop/debug/clowdermeet-desktop");
const webFolder = process.env.E2E_WEB ?? join(root, "apps/web");

const composeArguments = ["compose", "--project-directory", join(root, "infra"), "--file", "-"];

export type Service = "postgres" | "redis" | "livekit" | "egress";

/** Null if somebody else has the port. Whoever knocks is sent away: an open connection would keep this process alive. */
function listen(port: number): Promise<Server | null> {
  return new Promise((resolve) => {
    const server = createServer((socket) => socket.destroy()).once("error", () => resolve(null));
    server.listen(port, "127.0.0.1", () => resolve(server.unref()));
  });
}

/**
 * Finds a port that is free together with the next four. The tenth is held as long as this process
 * lives, which keeps other copies away from all ten.
 */
async function claimPorts(first: number): Promise<{ port: number; claim: Server }> {
  for (let port = first; port < first + 100; port += 10) {
    const claim = await listen(port + 9);
    if (!claim) continue;
    const probes = await Promise.all([0, 1, 2, 3, 4].map((n) => listen(port + n)));
    for (const probe of probes) probe?.close();
    if (probes.every(Boolean)) return { port, claim };
    claim.close();
  }
  throw new Error(`no five free ports from ${first} on`);
}

/** Removes what is left of copies that were killed. The name of a copy ends with its process id. */
async function removeAbandoned() {
  const project = "com.docker.compose.project";
  const format = `{{.Label "${project}"}}`;
  const { stdout } = await run("docker", ["ps", "--all", "--filter", `label=${project}`, "--format", format]);
  for (const [name, id] of stdout.matchAll(/^clowdermeet-e2e-.*-(\d+)$/gm)) {
    try {
      process.kill(Number(id), 0);
    } catch {
      await run("docker", ["compose", "--project-name", name, "down", "--timeout", "2"]);
      // Without the file, compose does not know of the volume.
      await run("docker", ["volume", "rm", "--force", `${name}_postgres`]);
    }
  }
}

export class Stack {
  /** Everything that a run writes. Removed at the end unless KEEP is set. Only this user can open it. */
  readonly folder: string;
  readonly recordings: string;
  server: ChildProcess | null = null;
  /** Our server knows it if it was started with `start`, and until `withoutMail`. */
  readonly mail = new MailServer();
  sendsMail = false;
  /** Our server always knows where they are. It asks those that its .env sets, or those that somebody sets on a page. */
  readonly services = new PretendServices();
  private inEnv: Services | null = null;
  private port: number;
  private claim: Server | null = null;
  private readonly project: string;
  private readonly secrets = {
    LIVEKIT_API_KEY: `e2e${randomBytes(8).toString("hex")}`,
    LIVEKIT_API_SECRET: randomBytes(32).toString("hex"),
    POSTGRES_PASSWORD: randomBytes(32).toString("hex"),
  };
  private readonly children = new Set<ChildProcess>();
  private readonly guests: (() => Promise<unknown>)[] = [];
  private readonly atExit = () => this.stopNow();

  /** Uses five ports from `port` on, or from E2E_PORT on, or others a little higher if those are taken. */
  constructor(name: string, port: number) {
    this.port = Number(process.env.E2E_PORT ?? port);
    this.project = `clowdermeet-e2e-${name}-${process.pid}`;
    this.folder = mkdtempSync(join(tmpdir(), `${this.project}-`));
    this.recordings = join(this.folder, "recordings");
    mkdirSync(this.recordings);
    // Our server runs here. Without this one it would look for an .env in the folders above.
    writeFileSync(join(this.folder, ".env"), "");
  }

  /** Where the server is. Its addresses are known once the stack has been started. */
  get api() {
    return `http://127.0.0.1:${this.port + 3}`;
  }

  /** Where people open the web client, which the server serves too. */
  get origin() {
    return this.api;
  }

  /** Everything that .env has for the normal stack. */
  get env(): NodeJS.ProcessEnv {
    return {
      ...process.env,
      ...this.secrets,
      LIVEKIT_URL: `ws://127.0.0.1:${this.port}`,
      DATABASE_URL: `postgres://clowdermeet:${this.secrets.POSTGRES_PASSWORD}@127.0.0.1:${this.port + 4}/clowdermeet`,
      SERVER_ADDR: `127.0.0.1:${this.port + 3}`,
      WEB_ORIGIN: this.origin,
      WEB_DIR: join(this.folder, "web"),
      EGRESS_PAGE_URL: `http://host.docker.internal:${this.port + 3}/egress/`,
      RECORDINGS_DIR: this.recordings,
      EGRESS_RECORDINGS_DIR: "/recordings",
      ...this.mailSettings,
      ...this.textSettings,
      TRUSTED_PROXIES: "",
      NO_COLOR: "1",
    };
  }

  /** All of them are there, so that none is ever taken from whoever runs this. Empty counts as not set. */
  private get mailSettings() {
    const [host, port] = this.sendsMail ? ["127.0.0.1", `${this.mail.port}`] : ["", ""];
    return {
      MAIL_HOST: host,
      MAIL_PORT: port,
      MAIL_SECURITY: "none",
      MAIL_USER: "",
      MAIL_PASSWORD: "",
      MAIL_FROM: "meet@example.com",
      MAIL_FROM_NAME: "",
      CONTACT: "",
    };
  }

  /** The same for transcripts and summaries: without this a run could ask a real service, with the key of whoever runs it. */
  private get textSettings() {
    const { url } = this.services;
    const { speech, summary } = this.inEnv ?? {};
    return {
      SPEECH_SERVICE: speech ?? "",
      SPEECH_KEY: speech ? keys[speech] : "",
      SPEECH_URL: speech ? url : "",
      SPEECH_HOURS_PER_DAY: "",
      SUMMARY_SERVICE: summary ?? "",
      SUMMARY_KEY: summary ? keys[summary] : "",
      SUMMARY_MODEL: "",
      SUMMARY_URL: summary ? url : "",
      SUMMARY_TOKENS_PER_DAY: "",
      // For what is set on a page.
      SPEECH_URL_ELEVENLABS: url,
      SPEECH_URL_AZURE: url,
      SUMMARY_URL_ANTHROPIC: url,
      SUMMARY_URL_OPENAI: url,
      SUMMARY_URL_GOOGLE: url,
      // Beside the .env, which is in `folder`.
      KEYS_SECRET_FILE: "",
    };
  }

  private get compose(): string {
    let compose = readFileSync(join(root, "infra/compose.yaml"), "utf8");
    const changes: [string, string][] = [
      ["name: clowdermeet-dev", `name: ${this.project}`],
      ["7880", `${this.port}`],
      ["7881", `${this.port + 1}`],
      ["7882", `${this.port + 2}`],
      ["8787", `${this.port + 3}`],
      ["7883", `${this.port + 4}`],
      ["../recordings:", `${this.recordings}:`],
    ];
    for (const [from, to] of changes) {
      if (!compose.includes(from)) throw new Error(`infra/compose.yaml no longer has ${from}`);
      compose = compose.replaceAll(from, to);
    }
    return compose;
  }

  /**
   * With a server that sends mail to `mail`. Its .env sets `inEnv` for transcripts and summaries. Without that nobody
   * makes any before somebody sets them on a page.
   */
  async start(inEnv: Services | null = null) {
    await Promise.all([this.startMedia(), this.mail.start(), this.useServices(inEnv)]);
    this.sendsMail = true;
    await this.startServer();
  }

  /** Our server knows them from its next start on. */
  async useServices(inEnv: Services | null) {
    await this.services.start();
    this.inEnv = inEnv;
  }

  /** Everything but the server. */
  async startMedia() {
    await removeAbandoned();
    ({ port: this.port, claim: this.claim } = await claimPorts(this.port));
    // Also covers Ctrl-C and a test that takes too long. SIGKILL is covered by the next start.
    process.once("exit", this.atExit);
    for (const signal of ["SIGINT", "SIGTERM"] as const) process.once(signal, () => process.exit(1));
    const vite = join(root, "apps/web/node_modules/.bin/vite");
    // Vite allows one build of a project at a time. Ours has a folder of its own, so it need not wait for
    // others, nor others for it.
    const build = ["build", "--bypass-lock", "--outDir", this.env.WEB_DIR!, "--emptyOutDir", "--logLevel", "error"];
    await Promise.all([this.composeUp(), run(vite, build, { cwd: webFolder })]);
  }

  async startServer() {
    // In a folder with an empty .env, so that it can only use what we give to it.
    this.server = this.spawn("server", serverProgram, [], { cwd: this.folder });
    await this.answers(this.server, `${this.api}/api/invites/none`);
  }

  /** Another start, after which it sends no mail any more. */
  async withoutMail() {
    await this.endServer("SIGTERM");
    this.sendsMail = false;
    await this.startServer();
  }

  /** One more in the same PostgreSQL, with nothing in it. Returns its address. */
  async anotherDatabase(name: string): Promise<string> {
    const create = ["createdb", "--username", "clowdermeet", name];
    await run("docker", ["exec", await this.container("postgres"), ...create]);
    return this.env.DATABASE_URL!.replace(/[^/]+$/, name);
  }

  /**
   * What whoever runs a server can do for this address: make an administrator, or help somebody who has forgotten the
   * password. Returns the page where that person sets one.
   */
  async command(command: "admin-link" | "password-link", address: string): Promise<string> {
    const { stdout } = await run(serverProgram, [command, address], { cwd: this.folder, env: this.env });
    return stdout.trim();
  }

  private answers(child: ChildProcess, url: string) {
    const ended = once(child, "exit").then(([code]) => {
      throw new Error(`the program behind ${url} ended with ${code}. KEEP=1 keeps its log`);
    });
    return Promise.race([ended, until(`${url} to answer`, async () => (await fetch(url)).status < 500)]);
  }

  /** Starts a program whose error output goes to a file in `folder`. */
  spawn(name: string, program: string, args: string[], options: { cwd?: string; env?: NodeJS.ProcessEnv } = {}) {
    const child = spawn(program, args, {
      cwd: options.cwd,
      env: { ...this.env, ...options.env },
      stdio: ["pipe", "pipe", "pipe"],
    });
    const log = createWriteStream(join(this.folder, `${name}.log`), { flags: "a" });
    child.stderr.pipe(log, { end: false });
    if (name === "server") child.stdout.pipe(log, { end: false });
    this.children.add(child);
    child.once("exit", () => this.children.delete(child));
    return child;
  }

  private async composeUp() {
    const up = run("docker", [...composeArguments, "up", "--detach", "--wait", "--wait-timeout", "120"], {
      env: this.env,
    });
    up.child.stdin!.end(this.compose);
    await up;
  }

  /** These logs are kept as they are. A token in them opens nothing once the stack is gone. */
  private keepLogs(service: Service) {
    const log = openSync(join(this.folder, `${service}.log`), "w");
    execFileSync("docker", [...composeArguments, "logs", "--no-log-prefix", service], {
      input: this.compose,
      env: this.env,
      stdio: ["pipe", log, log],
    });
    closeSync(log);
  }

  private composeDown() {
    execFileSync("docker", [...composeArguments, "down", "--volumes", "--timeout", "2"], {
      input: this.compose,
      env: this.env,
      stdio: ["pipe", "ignore", "ignore"],
    });
  }

  /** The id of one of our own containers. */
  async container(service: Service): Promise<string> {
    const labels = [`com.docker.compose.project=${this.project}`, `com.docker.compose.service=${service}`];
    const filters = labels.flatMap((label) => ["--filter", `label=${label}`]);
    const { stdout } = await run("docker", ["ps", "--all", "--quiet", ...filters]);
    const id = stdout.trim();
    if (!/^[0-9a-f]+$/.test(id)) throw new Error(`no single container of ${service}: ${stdout}`);
    return id;
  }

  async healthy(service: Service) {
    const id = await this.container(service);
    const format = "{{.State.Health.Status}}";
    await until(`${service} to be healthy`, async () => {
      const { stdout } = await run("docker", ["inspect", "--format", format, id]);
      return stdout.trim() === "healthy";
    }, 60);
  }

  /** Whatever joins has to say how it goes away, also if the test fails halfway. */
  beforeStop(leave: () => Promise<unknown>) {
    this.guests.push(leave);
  }

  /** On SIGTERM it finishes running recordings first. */
  async endServer(signal: "SIGTERM" | "SIGKILL") {
    if (!this.server || this.server.exitCode !== null || this.server.signalCode !== null) return;
    const ended = once(this.server, "exit");
    this.server.kill(signal);
    await Promise.race([ended, sleep(20_000)]);
  }

  /** Everything is switched off overnight, and all that has a date in the database gets a day older. */
  async nextDay() {
    await this.endServer("SIGTERM");
    const dates = {
      accounts: ["created_at", "email_proven_at"],
      former_addresses: ["proven_at", "left_at"],
      password_links: ["expires_at"],
      registration_links: ["created_at", "expires_at"],
      proofs: ["proven_at", "created_at", "expires_at"],
      logins: ["created_at", "last_used_at", "expires_at"],
      known_browsers: ["last_used_at"],
      rooms: ["created_at", "last_used_at", "invite_replaced_at"],
      invited: ["added_at", "came_at"],
      participants: ["joined_at", "seen_at"],
      sessions: ["expires_at"],
      entry_requests: ["asked_at", "seen_at", "decided_at"],
      transcripts: ["asked_at", "again_at"],
      summaries: ["made_at", "again_at"],
      service_leftovers: ["since"],
      service_settings: ["saved_at"],
    };
    const older = Object.entries(dates).map(([table, columns]) => {
      const changes = columns.map((column) => `${column} = ${column} - interval '1 day'`);
      return `update ${table} set ${changes.join(", ")}`;
    });
    older.push("update recordings set started_at = started_at - 86400000, ended_at = ended_at - 86400000");
    older.push("update service_use set day = day - 1");
    const psql = ["psql", "--username", "clowdermeet", "--set", "ON_ERROR_STOP=1", "--command", older.join("; ")];
    await run("docker", ["exec", await this.container("postgres"), ...psql]);
    // Redis keeps nothing, so the media server forgets the rooms.
    await run("docker", ["restart", "--timeout", "2", await this.container("redis"), await this.container("livekit")]);
    await this.healthy("livekit");
    await this.startServer();
  }

  async stop() {
    await Promise.allSettled(this.guests.map((leave) => leave()));
    await this.endServer("SIGTERM");
    this.stopNow();
  }

  private stopNow() {
    process.off("exit", this.atExit);
    void this.mail.stop();
    void this.services.stop();
    for (const child of this.children) child.kill("SIGKILL");
    try {
      if (this.claim && process.env.KEEP) for (const service of ["livekit", "egress"] as const) this.keepLogs(service);
    } finally {
      if (this.claim) this.composeDown();
    }
    this.claim?.close();
    if (process.env.KEEP) console.log(`kept ${this.folder}`);
    else rmSync(this.folder, { recursive: true, force: true });
  }
}
