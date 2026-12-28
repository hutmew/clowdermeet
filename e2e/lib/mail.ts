// A mail server of our own on 127.0.0.1, which keeps what it gets and never passes anything on. So no test ever sends a
// real mail. The tests in Rust have one like it in crates/server/tests/support/mail.rs.
import { createServer, type AddressInfo, type Server, type Socket } from "node:net";
import { createInterface } from "node:readline";

/** As a mail program shows it. */
export type Mail = { to: string; subject: string; text: string };

export class MailServer {
  /** The system gives it at the first start, and it stays the same after that. */
  port = 0;
  readonly mails: Mail[] = [];
  private server: Server | null = null;
  private readonly connections = new Set<Socket>();

  /** From the beginning, or again after `stop`. */
  async start() {
    this.server = createServer((socket) => {
      this.connections.add(socket);
      // Other programs on a computer ask each new port what it is, and hang up. That is nothing to worry about.
      socket.on("error", () => {});
      socket.once("close", () => this.connections.delete(socket));
      void this.speak(socket).catch(() => socket.destroy());
    });
    const { server } = this;
    await new Promise<void>((resolve, reject) => {
      server.once("error", reject).listen(this.port, "127.0.0.1", resolve);
    });
    this.port = (server.address() as AddressInfo).port;
  }

  /** From now on nobody reaches it. What it has got already is still there. */
  async stop() {
    const { server } = this;
    this.server = null;
    for (const socket of this.connections) socket.destroy();
    await new Promise((resolve) => (server ? server.close(resolve) : resolve(null)));
  }

  /** All that have come to this address, the oldest first. */
  to(address: string): Mail[] {
    return this.mails.filter(({ to }) => to === address);
  }

  /** What all that have come are about, for each address, the oldest first. */
  subjects(): Record<string, string[]> {
    const subjects: Record<string, string[]> = {};
    for (const { to, subject } of this.mails) (subjects[to] ??= []).push(subject);
    return subjects;
  }

  /** Waits until so many have come to this address, and gives the last of them. */
  async wait(address: string, number: number, seconds = 20): Promise<Mail> {
    const end = Date.now() + seconds * 1000;
    for (;;) {
      const mail = this.to(address)[number - 1];
      if (mail) return mail;
      if (Date.now() > end) throw new Error(`mail ${number} to ${address} has not come within ${seconds} s`);
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
  }

  /** As much of SMTP as our server needs. */
  private async speak(socket: Socket) {
    const say = (...lines: string[]) => socket.write(lines.map((line) => `${line}\r\n`).join(""));
    let to = "";
    let raw: string[] | null = null;
    say("220 mail.test");
    for await (const line of createInterface({ input: socket, crlfDelay: Infinity })) {
      const command = line.toUpperCase();
      if (raw && line !== ".") {
        // SMTP doubles a dot at the beginning of a line.
        raw.push(line.replace(/^\./, ""));
      } else if (raw) {
        this.mails.push({ to, ...read(raw.join("\n")) });
        raw = null;
        say("250 2.0.0 queued");
      } else if (command.startsWith("EHLO ")) {
        say("250-mail.test", "250 8BITMIME");
      } else if (command.startsWith("RCPT TO:")) {
        to = /<(.*)>/.exec(line)?.[1] ?? "";
        say("250 2.1.5 ok");
      } else if (command === "DATA") {
        raw = [];
        say("354 go on");
      } else if (command === "QUIT") {
        say("221 bye");
        socket.end();
      } else if (/^(MAIL FROM:|NOOP$|RSET$)/.test(command)) {
        say("250 ok");
      } else {
        say("500 what?");
      }
    }
  }
}

/** The code stands on a line of its own, in two parts. */
export function codeIn({ text }: Mail): string {
  const code = /^ *(\d{4} \d{4})$/m.exec(text)?.[1];
  if (!code) throw new Error(`no code in the mail: ${text}`);
  return code;
}

function read(raw: string): Omit<Mail, "to"> {
  const end = raw.indexOf("\n\n");
  // A header goes on in the next line if that begins with a space.
  const headers = raw.slice(0, end).replace(/\n[ \t]+/g, " ");
  const header = (name: string) => new RegExp(`^${name}: *(.*)$`, "im").exec(headers)?.[1] ?? "";
  const body = raw.slice(end + 2);
  const isBase64 = header("Content-Transfer-Encoding").toLowerCase() === "base64";
  return { subject: fromWords(header("Subject")), text: isBase64 ? fromBase64(body).replaceAll("\r\n", "\n") : body };
}

/** Letters outside ASCII come in pieces such as `=?utf-8?b?…?=`. The space between two of them does not count. */
const fromWords = (header: string) =>
  header.replace(/\?=\s+=\?/g, "?==?").replace(/=\?utf-8\?b\?([^?]*)\?=/gi, (_, piece: string) => fromBase64(piece));

const fromBase64 = (text: string) => Buffer.from(text, "base64").toString("utf8");
