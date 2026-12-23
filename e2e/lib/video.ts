// Reads every picture of an MP4 file and the clocks that the synthetic people show in it.
import { closeSync, createReadStream, fstatSync, openSync, readSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { chromium, quiet } from "./people.ts";
import { fullTime, readClocks, type Colour } from "./signal.ts";

type Sample = [offset: number, size: number, microseconds: number, key: boolean];
type Track = {
  kind: string;
  seconds: number;
  /** Seconds that an edit list cuts from the beginning, or adds to it as a negative number. */
  cut: number;
  samples: Sample[];
  codec: string;
  description: string;
};

export type Picture = { time: number; clocks: Partial<Record<Colour, number | null>> };

/** The boxes in a part of the file, by name. */
function boxes(data: Buffer, from = 0): [name: string, body: Buffer][] {
  const found: [string, Buffer][] = [];
  for (let at = from; at + 8 <= data.length; ) {
    const size = data.readUInt32BE(at);
    if (size < 8) break;
    found.push([data.toString("latin1", at + 4, at + 8), data.subarray(at + 8, at + size)]);
    at += size;
  }
  return found;
}

function inside(data: Buffer, ...path: string[]): Buffer {
  for (const name of path) {
    const body = boxes(data).find(([found]) => found === name)?.[1];
    if (!body) throw new Error(`the video has no ${name}`);
    data = body;
  }
  return data;
}

function readIndex(path: string): Buffer {
  const file = openSync(path, "r");
  try {
    const head = Buffer.alloc(16);
    for (let at = 0; at + 8 <= fstatSync(file).size; ) {
      readSync(file, head, 0, 16, at);
      const long = head.readUInt32BE(0) === 1;
      const size = long ? Number(head.readBigUInt64BE(8)) : head.readUInt32BE(0);
      if (head.toString("latin1", 4, 8) === "moov") {
        const body = Buffer.alloc(size - 8);
        readSync(file, body, 0, body.length, at + 8);
        return body;
      }
      if (size < 8) break;
      at += size;
    }
    throw new Error(`${path} has no index, so it cannot be played`);
  } finally {
    closeSync(file);
  }
}

/** The tables of one track. Enough for the files that Egress writes. */
function readTrack(trak: Buffer, movieScale: number): Track {
  const media = inside(trak, "mdia");
  const head = inside(media, "mdhd");
  const [scale, length] =
    head[0] === 0
      ? [head.readUInt32BE(12), head.readUInt32BE(16)]
      : [head.readUInt32BE(20), Number(head.readBigUInt64BE(24))];
  const table = inside(media, "minf", "stbl");
  const numbers = (name: string, skip: number, wide = false) => {
    const body = boxes(table).find(([found]) => found === name)?.[1];
    if (!body) return null;
    const size = wide ? 8 : 4;
    return Array.from({ length: (body.length - skip) >> (wide ? 3 : 2) }, (_, n) =>
      wide ? Number(body.readBigUInt64BE(skip + n * size)) : body.readInt32BE(skip + n * size),
    );
  };
  const kind = inside(media, "hdlr").toString("latin1", 8, 12);
  const samples: Sample[] = [];
  let [codec, description] = ["", ""];
  if (kind === "vide") {
    const sizes = numbers("stsz", 12)!;
    const durations = numbers("stts", 8)!;
    const delays = numbers("ctts", 8) ?? [sizes.length, 0];
    const keys = new Set(numbers("stss", 8));
    const chunks = numbers("stco", 8) ?? numbers("co64", 8, true)!;
    const runs = numbers("stsc", 8)!;
    const each = (pairs: number[]) => pairs.flatMap((count, n) => (n % 2 ? [] : Array<number>(count).fill(pairs[n + 1]!)));
    const [duration, delay] = [each(durations), each(delays)];
    let [sample, time] = [0, 0];
    chunks.forEach((chunk, n) => {
      const row = runs.findLastIndex((first, at) => at % 3 === 0 && first <= n + 1);
      let offset = chunk;
      for (let k = 0; k < runs[row + 1]!; k++, sample++) {
        const shown = Math.round(((time + delay[sample]!) / scale) * 1e6);
        samples.push([offset, sizes[sample]!, shown, keys.size === 0 || keys.has(sample + 1)]);
        offset += sizes[sample]!;
        time += duration[sample]!;
      }
    });
    const entry = boxes(inside(table, "stsd"), 8)[0]!;
    // A picture description has 78 bytes before its boxes.
    const avcC = boxes(entry[1], 78).find(([name]) => name === "avcC")![1];
    codec = `avc1.${avcC.toString("hex", 1, 4)}`;
    description = avcC.toString("base64");
  }
  let cut = 0;
  const edits = boxes(trak).find(([name]) => name === "edts")?.[1];
  if (edits) {
    const list = inside(edits, "elst");
    if (list[0] !== 0) throw new Error("an edit list with long numbers");
    for (let n = 0, at = 8; n < list.readUInt32BE(4); n++, at += 12) {
      const [duration, start] = [list.readUInt32BE(at), list.readInt32BE(at + 4)];
      cut += start === -1 ? -duration / movieScale : start / scale;
    }
  }
  return { kind, seconds: length / scale, cut, samples, codec, description };
}

export function readTracks(path: string): { video: Track; audio: Track } {
  const movie = readIndex(path);
  const scale = inside(movie, "mvhd").readUInt32BE(12);
  const tracks = boxes(movie).filter(([name]) => name === "trak").map(([, body]) => readTrack(body, scale));
  const [video, audio] = ["vide", "soun"].map((kind) => tracks.find((track) => track.kind === kind));
  if (!video || !audio) throw new Error(`${path} needs a picture and a sound track`);
  return { video, audio };
}

/** Decodes every picture in Chromium. */
export async function watch(path: string): Promise<Picture[]> {
  const { video } = readTracks(path);
  const server = createServer((request, response) => {
    const range = /^bytes=(\d+)-(\d+)$/.exec(request.headers.range ?? "");
    if (!range) return response.setHeader("content-type", "text/html").end("<title>e2e</title>");
    createReadStream(path, { start: Number(range[1]), end: Number(range[2]) }).pipe(response.writeHead(206));
  }).listen(0, "127.0.0.1");
  const browser = await chromium.launch({ channel: "chromium", args: quiet });
  try {
    const page = await browser.newPage();
    await page.addInitScript({ content: `globalThis.readClocks = ${readClocks};` });
    await page.goto(`http://127.0.0.1:${(server.address() as AddressInfo).port}/`);
    const rows = await page.evaluate(
      async ({ codec, description, samples }) => {
        const found: [number, Partial<Record<Colour, number | null>>][] = [];
        const draw = new OffscreenCanvas(320, 180).getContext("2d", { willReadFrequently: true })!;
        let problem: DOMException | null = null;
        const decoder = new VideoDecoder({
          output(frame) {
            draw.drawImage(frame, 0, 0, 320, 180);
            found.push([frame.timestamp, readClocks(draw.getImageData(0, 0, 320, 180))]);
            frame.close();
          },
          error: (error) => (problem = error),
        });
        decoder.configure({ codec, description: Uint8Array.from(atob(description), (c) => c.charCodeAt(0)) });
        for (let n = 0; n < samples.length && !problem; n += 100) {
          const part = samples.slice(n, n + 100);
          const start = Math.min(...part.map(([offset]) => offset));
          const end = Math.max(...part.map(([offset, size]) => offset + size));
          const answer = await fetch("/video", { headers: { range: `bytes=${start}-${end - 1}` } });
          const bytes = await answer.arrayBuffer();
          for (const [offset, size, timestamp, key] of part) {
            const data = new Uint8Array(bytes, offset - start, size);
            decoder.decode(new EncodedVideoChunk({ type: key ? "key" : "delta", timestamp, data }));
          }
          while (decoder.decodeQueueSize > 20) await new Promise((resolve) => setTimeout(resolve, 1));
        }
        if (!problem) await decoder.flush();
        if (problem) throw problem;
        return found;
      },
      { codec: video.codec, description: video.description, samples: video.samples },
    );
    return rows.map(([time, clocks]) => ({ time: time / 1e6 - video.cut, clocks }));
  } finally {
    await browser.close();
    server.close();
  }
}

export type Shown = {
  /** Median of how much later a picture is in the video than it was made, in ms. */
  lateMs: number;
  /** The part of the pictures made in this time that the video never shows. */
  lost: number;
  /** The longest time for which the video shows nothing new, in ms. */
  frozenMs: number;
  /** The part of the pictures in the video in which the clock is there and can be read. */
  readable: number;
};

/**
 * What a video whose second 0 is `zeroMs` of the clock shows of one person between two seconds.
 * `drawn` are the times at which that person's pictures were made.
 */
export function shown(pictures: Picture[], colour: Colour, zeroMs: number, from: number, to: number, drawn: number[]): Shown {
  const during = pictures.filter(({ time }) => time >= from && time < to);
  const seen = during.flatMap(({ time, clocks }) => {
    const value = clocks[colour];
    return value == null ? [] : [{ time, made: fullTime(value, zeroMs + time * 1000) }];
  });
  const late = seen.map(({ time, made }) => zeroMs + time * 1000 - made).toSorted((a, b) => a - b);
  const values = new Set(seen.map(({ made }) => made));
  const [first, last] = [seen[0]?.made ?? 0, seen.at(-1)?.made ?? 0];
  const made = drawn.map((time) => Math.floor(time / 10) * 10).filter((time) => time >= first && time <= last);
  let [frozenMs, since] = [0, seen[0]];
  for (const picture of seen) {
    if (picture.made !== since!.made) since = picture;
    frozenMs = Math.max(frozenMs, (picture.time - since!.time) * 1000);
  }
  return {
    lateMs: late[late.length >> 1] ?? NaN,
    lost: made.length ? made.filter((time) => !values.has(time)).length / made.length : NaN,
    frozenMs,
    readable: seen.length / during.length,
  };
}
