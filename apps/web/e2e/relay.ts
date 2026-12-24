// Stands between a page and the media server, makes the way between them long, and loses packets.
import { createSocket, type Socket } from "node:dgram";
import { once } from "node:events";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";

/** RTP and RTCP begin with their version, 2. The type of RTCP packets is in another range. */
const isMedia = (packet: Buffer) => packet[0]! >> 6 === 2 && (packet[1]! < 192 || packet[1]! > 223);
const payloadType = (packet: Buffer) => packet[1]! & 127;

export class Relay {
  private readonly delayMs: number;
  private readonly loseOneIn: number;
  private open = true;
  /** Media packets from the page so far. */
  private sent = 0;
  private readonly front = createSocket("udp4");
  private readonly back = new Map<number, Socket>();
  /** The payload type of the video. The one after it is that of its retransmissions. */
  private video: number | null = null;
  private picturesToLose = 0;
  private readonly lostPictures = new Set<number>();

  /** Everything takes `delayMs` in each direction, and one in so many media packets from the page is lost. */
  constructor({ delayMs = 0, loseOneIn = Infinity } = {}) {
    [this.delayMs, this.loseOneIn] = [delayMs, loseOneIn];
  }

  /** All media of `page`, which has not been opened yet, goes through here to `port` on this computer. */
  async takeOver(page: Page, port: number) {
    this.front.on("message", (packet, { port: client, address }) => {
      let back = this.back.get(client);
      if (!back) {
        back = createSocket("udp4").on("message", (packet) => {
          if (this.arrives(packet)) this.pass(() => this.front.send(packet, client, address));
        });
        this.back.set(client, back);
      }
      if (isMedia(packet) && ++this.sent % this.loseOneIn === 0) return;
      this.pass(() => back.send(packet, port, "127.0.0.1"));
    });
    this.front.bind(0, "127.0.0.1");
    await once(this.front, "listening");
    await page.addInitScript((port) => {
      const { addIceCandidate, setRemoteDescription, createOffer } = RTCPeerConnection.prototype;
      const withoutCandidates = ({ type, sdp }: RTCSessionDescriptionInit) => ({
        type,
        sdp: sdp?.replace(/a=(candidate|end-of-candidates).*\r\n/g, ""),
      });
      // The media server would send to the page directly if it knew where that is.
      Object.defineProperty(RTCPeerConnection.prototype, "onicecandidate", { set() {} });
      RTCPeerConnection.prototype.createOffer = async function (this: RTCPeerConnection, ...options: unknown[]) {
        return withoutCandidates(await Reflect.apply(createOffer, this, options));
      } as typeof createOffer;
      RTCPeerConnection.prototype.addIceCandidate = function (init?: RTCIceCandidateInit | null) {
        const candidate = init?.candidate?.replace(/( udp \d+) \S+ \d+ typ/, `$1 127.0.0.1 ${port} typ`);
        if (candidate && !candidate.includes(" udp ")) return Promise.resolve();
        return Reflect.apply(addIceCandidate, this, [candidate ? { ...init, candidate } : init]);
      };
      RTCPeerConnection.prototype.setRemoteDescription = function (description) {
        return Reflect.apply(setRemoteDescription, this, [withoutCandidates(description)]);
      };
    }, (this.front.address() as AddressInfo).port);
  }

  /** The next `count` pictures never arrive, however often they are sent again, but everything after them does. */
  losePictures(count: number) {
    this.picturesToLose = count;
  }

  private pass(send: () => void) {
    setTimeout(() => this.open && send(), this.delayMs);
  }

  private arrives(packet: Buffer): boolean {
    if (!isMedia(packet)) return true;
    if (packet.length > 600) this.video ??= payloadType(packet);
    if (this.video === null) return true;
    if (payloadType(packet) !== this.video) return payloadType(packet) !== this.video + 1;
    // All packets of a picture have the same time.
    const time = packet.readUInt32BE(4);
    if (this.picturesToLose > 0 && !this.lostPictures.has(time)) {
      this.picturesToLose--;
      this.lostPictures.add(time);
    }
    return !this.lostPictures.has(time);
  }

  close() {
    this.open = false;
    for (const socket of [this.front, ...this.back.values()]) socket.close();
  }
}
