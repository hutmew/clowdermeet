// The network of a single browser, which can be cut. Everything between that browser and the media server
// goes through here, in a thread of its own so that it does not wait for the calculations of a test.
import { createSocket, type Socket } from "node:dgram";
import { once } from "node:events";
import { connect, createServer, type AddressInfo, type Socket as Connection } from "node:net";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";
import type { BrowserContext } from "@playwright/test";
import type { JoinResponse } from "../../apps/web/src/generated/protocol.ts";
import type { Stack } from "./stack.ts";

export class Cable {
  private readonly context: BrowserContext;
  private readonly relay: Worker;

  private constructor(context: BrowserContext, relay: Worker) {
    [this.context, this.relay] = [context, relay];
  }

  /** Has to come before the browser opens a page. */
  static async lay(context: BrowserContext, stack: Stack): Promise<Cable> {
    const media = Number(new URL(stack.env.LIVEKIT_URL!).port);
    const relay = new Worker(new URL(import.meta.url), { workerData: media });
    relay.unref();
    const [[signal, packets]] = (await once(relay, "message")) as [[number, number]];

    await context.route(/\/(re)?join$/, async (route) => {
      if (route.request().method() !== "POST") return route.fallback();
      const response = await route.fetch();
      if (!response.ok()) return route.fulfill({ response });
      const json = { ...((await response.json()) as JoinResponse), livekit_url: `ws://127.0.0.1:${signal}` };
      await route.fulfill({ response, json });
    });
    await context.addInitScript(
      ([udp, tcp, ours]) => {
        const connection = RTCPeerConnection.prototype as unknown as {
          addIceCandidate(candidate: RTCIceCandidateInit): Promise<void>;
          setRemoteDescription(description: RTCSessionDescriptionInit): Promise<void>;
          createOffer(options?: RTCOfferOptions): Promise<RTCSessionDescriptionInit>;
        };
        const { addIceCandidate, setRemoteDescription, createOffer } = connection;
        // The media server names its own ports. Nothing listens at port 9.
        const change = (text: string) =>
          text.replaceAll(` ${udp} typ`, ` ${ours} typ`).replaceAll(` ${tcp} typ`, " 9 typ");
        connection.addIceCandidate = function (candidate) {
          return addIceCandidate.call(this, { ...candidate, candidate: change(candidate.candidate!) });
        };
        connection.setRemoteDescription = function ({ type, sdp }) {
          return setRemoteDescription.call(this, { type, sdp: change(sdp!) });
        };
        // It is not told where the browser is, or it would send packets there directly.
        connection.createOffer = async function (options) {
          const { type, sdp } = await createOffer.call(this, options);
          return { type, sdp: sdp!.replace(/a=candidate.*\r\n/g, "") };
        };
        Object.defineProperty(connection, "onicecandidate", { set() {} });
      },
      [media + 2, media + 1, packets],
    );
    return new Cable(context, relay);
  }

  /** From now on nothing gets through, and nobody is told. */
  async cut() {
    this.relay.postMessage(false);
    await this.context.setOffline(true);
  }

  async mend() {
    this.relay.postMessage(true);
    await this.context.setOffline(false);
  }
}

if (!isMainThread) {
  const media = workerData as number;
  let whole = true;
  const connections = new Set<Connection>();
  const signal = createServer((near) => {
    if (!whole) return void near.destroy();
    const far = connect(media, "127.0.0.1");
    for (const end of [near, far]) {
      connections.add(end);
      end.on("error", () => {});
      end.on("close", () => {
        connections.delete(end);
        near.destroy();
        far.destroy();
      });
    }
    near.on("data", (data) => far.write(data));
    far.on("data", (data) => near.write(data));
  }).listen(0, "127.0.0.1");

  const packets = createSocket("udp4").bind(0, "127.0.0.1");
  // The media server tells people apart by where their packets come from.
  const lines = new Map<string, Socket>();
  packets.on("message", (data, { address, port }) => {
    if (!whole) return;
    let line = lines.get(`${address} ${port}`);
    if (!line) {
      line = createSocket("udp4").on("message", (answer) => whole && packets.send(answer, port, address));
      lines.set(`${address} ${port}`, line);
    }
    line.send(data, media + 2, "127.0.0.1");
  });

  await Promise.all([once(signal, "listening"), once(packets, "listening")]);
  parentPort!.postMessage([(signal.address() as AddressInfo).port, packets.address().port]);
  parentPort!.on("message", (now: boolean) => {
    whole = now;
    for (const end of connections) whole ? end.resume() : end.pause();
  });
}
