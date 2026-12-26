import type { VideoHandle } from "../media";

/**
 * What the views show. Another name or title can be put in its place from outside, without it being in here:
 * /gallery/create?samples={"title":"...","people":{"A":"..."}}
 */
const neutral = {
  title: "プロダクトデザイン定例",
  /**
   * A is the host, B the co-host, C and D are guests, G is an invited person. E and F are you as a guest and as a
   * co-host.
   */
  people: {
    A: "参加者A",
    B: "参加者B",
    C: "参加者C",
    D: "参加者D",
    E: "参加者E",
    F: "参加者F",
    G: "参加者G",
  },
  devices: {
    microphones: ["内蔵マイク", "ヘッドセット", "USB マイク"],
    cameras: ["内蔵カメラ", "外付けカメラ"],
    speakers: ["内蔵スピーカー", "ヘッドセット"],
  },
  /** Addresses of pictures to show instead of the drawn ones. */
  pictures: [] as string[],
};

export type Samples = typeof neutral;

function read(): Samples {
  const given = JSON.parse(new URLSearchParams(location.search).get("samples") ?? "{}") as Partial<Samples>;
  return {
    ...neutral,
    ...given,
    people: { ...neutral.people, ...given.people },
    devices: { ...neutral.devices, ...given.devices },
  };
}

export const samples = read();

/** The moment at which every view stands still: 14:24:27 on 22 December 2026 in Japan. */
export const now = Date.UTC(2026, 11, 22, 5, 24, 27);

/** A camera or a screen that is only a drawing. */
export function picture(index: number): VideoHandle {
  const hue = (index * 67 + 205) % 360;
  const drawing = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1600 900" width="1600" height="900">
    <rect width="1600" height="900" fill="hsl(${hue} 22% 34%)"/>
    <circle cx="800" cy="390" r="170" fill="hsl(${hue} 28% 62%)"/>
    <path d="M400 900q0-300 400-300t400 300Z" fill="hsl(${hue} 30% 52%)"/></svg>`;
  const address = samples.pictures[index] ?? `data:image/svg+xml,${encodeURIComponent(drawing)}`;
  return {
    attach(element) {
      element.poster = address;
      return () => element.removeAttribute("poster");
    },
  };
}
