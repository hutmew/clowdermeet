// The network of a single desktop app, which can be cut and can be slow. The app takes this for its server, and
// everything between the two goes through here, in a thread of its own so that it does not wait for the calculations of a
// test. So does what the app and the media server have to tell each other. Sound and pictures go directly: without the
// rest neither of the two sends them for long.
import { once } from "node:events";
import { Agent, createServer, request, type IncomingMessage } from "node:http";
import { connect, createServer as createRelay, type AddressInfo, type Socket } from "node:net";
import { Transform } from "node:stream";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";
import type { JoinResponse } from "../../apps/web/src/generated/protocol.ts";
import type { Stack } from "./stack.ts";

type Ends = { server: number; media: number };
type Change = { whole?: boolean; bytesPerSecond?: number };
/** A route that was asked and has done what it is there for, like "GET /api/rooms". */
type Asked = { asked: string };

export class Line {
  /** What the app is started with. */
  readonly api: string;
  /** All that the app has got from the server. */
  readonly asked = new Set<string>();
  private readonly thread: Worker;

  private constructor(thread: Worker, port: number) {
    [this.thread, this.api] = [thread, `http://127.0.0.1:${port}`];
  }

  static async lay(stack: Stack): Promise<Line> {
    const [server, media] = [stack.api, stack.env.LIVEKIT_URL!].map((url) => Number(new URL(url).port));
    const thread = new Worker(new URL(import.meta.url), { workerData: { server, media } });
    const [port] = (await once(thread, "message")) as [number];
    const line = new Line(thread, port);
    thread.on("message", ({ asked }: Asked) => line.asked.add(asked));
    // Not earlier: whoever listens waits for more.
    thread.unref();
    return line;
  }

  private tell(change: Change) {
    this.thread.postMessage(change);
  }

  /** From now on nobody can be reached, and what was open is closed. */
  cut() {
    this.tell({ whole: false });
  }

  mend() {
    this.tell({ whole: true });
  }

  /** How fast the files of recordings come, so that something can happen in the middle of one. */
  slowDown(bytesPerSecond: number) {
    this.tell({ bytesPerSecond });
  }
}

/** Lets this many bytes through in a second, in ten portions. */
function slowly(bytesPerSecond: () => number): Transform {
  return new Transform({
    async transform(chunk: Buffer, _, passed) {
      for (let at = 0; at < chunk.length && !this.destroyed; ) {
        const portion = Math.ceil(bytesPerSecond() / 10);
        this.push(chunk.subarray(at, at + portion));
        at += portion;
        if (portion < Infinity) await new Promise((resolve) => setTimeout(resolve, 100));
      }
      passed();
    },
  });
}

if (!isMainThread) {
  const { server, media } = workerData as Ends;
  let whole = true;
  let bytesPerSecond = Infinity;
  const open = new Set<Socket>();
  const keep = (socket: Socket) => {
    open.add(socket);
    socket.on("error", () => {});
    socket.on("close", () => open.delete(socket));
  };

  const relay = createRelay((near) => {
    if (!whole) return void near.destroy();
    const far = connect(media, "127.0.0.1");
    for (const end of [near, far]) {
      keep(end);
      end.on("close", () => {
        near.destroy();
        far.destroy();
      });
    }
    near.pipe(far);
    far.pipe(near);
  }).listen(0, "127.0.0.1");
  await once(relay, "listening");
  const signal = `ws://127.0.0.1:${(relay.address() as AddressInfo).port}`;

  // A connection for each question, or a server that has been killed would be noticed only by the next one.
  const agent = new Agent({ keepAlive: false });
  const proxy = createServer((question, answer) => {
    const { method, url, headers } = question;
    const options = { agent, host: "127.0.0.1", port: server, method, path: url, headers };
    const far = request(options, async (reply: IncomingMessage) => {
      reply.on("error", () => answer.destroy());
      const { statusCode = 502 } = reply;
      const asked = `${method} ${url!.replace(/\?.*/, "")}`;
      if (statusCode < 400) parentPort!.postMessage({ asked } satisfies Asked);
      if (statusCode === 200 && /\/(re)?join$/.test(url!)) {
        const parts: Buffer[] = [];
        for await (const part of reply) parts.push(part);
        const joined = { ...(JSON.parse(Buffer.concat(parts).toString()) as JoinResponse), livekit_url: signal };
        const body = Buffer.from(JSON.stringify(joined));
        answer.writeHead(statusCode, { ...reply.headers, "content-length": body.length }).end(body);
        return;
      }
      answer.writeHead(statusCode, reply.headers);
      const isFile = /\/files\//.test(url!);
      (isFile ? reply.pipe(slowly(() => bytesPerSecond)) : reply).pipe(answer);
    });
    far.on("error", () => answer.destroy());
    answer.on("close", () => far.destroy());
    question.pipe(far);
  });
  proxy.on("connection", (socket) => (whole ? keep(socket) : socket.destroy()));
  proxy.listen(0, "127.0.0.1");
  await once(proxy, "listening");

  parentPort!.postMessage((proxy.address() as AddressInfo).port);
  parentPort!.on("message", (change: Change) => {
    whole = change.whole ?? whole;
    bytesPerSecond = change.bytesPerSecond ?? bytesPerSecond;
    if (!whole) for (const socket of open) socket.destroy();
  });
}
