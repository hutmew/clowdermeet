import type { ComponentProps, ReactNode } from "react";
import { nothing } from "../../gallery/gallery";
import { now, picture, samples } from "../../gallery/samples";
import type { RecordingState, Role } from "../../generated/protocol";
import type { Person } from "../../media";
import type { AiParticipant, AiRoom } from "../ai/ai";
import type { DeviceField } from "../parts/Devices";
import { narrowWindow, type Look } from "./look";
import type { RoomActions } from "./room";
import { RoomView } from "./RoomView";

// For the gallery only: the call as the design shows it, for every *.gallery.tsx of the room. Each view says only what
// is different in it.
const { people, title, devices } = samples;

/** The design's pictures are numbered: 0 to 2 are the others, and 3 is oneself. */
export const person = (index: number, name: string, role: Role, more: Partial<Person> = {}): Person => ({
  id: name,
  name,
  role,
  isLocal: false,
  voice: "on",
  speaking: false,
  camera: picture(index),
  screen: null,
  ...more,
});

/** The three others. C speaks, and D is muted. */
export const others: Person[] = [
  person(0, people.C, "guest", { speaking: true }),
  person(1, people.B, "co_host"),
  person(2, people.D, "guest", { voice: "muted" }),
];

export const me = person(3, people.A, "host", { isLocal: true });

/** For the views of a guest or a co-host. In these the design makes C the host. */
export const seenBy = (role: Exclude<Role, "host">) => ({
  me: { ...me, name: { guest: people.E, co_host: people.F, invited: people.G }[role], role },
  others: others.map((person, i) => (i === 0 ? { ...person, role: "host" as const } : person)),
});

const look: Look = {
  layout: "grid",
  // The design starts without the panel where it would lie over the pictures.
  panel: matchMedia(narrowWindow).matches ? null : "notes",
  captions: false,
  pinned: null,
  menu: null,
  settings: false,
};

export const field = (names: string[]): DeviceField => ({
  options: names.map((name) => ({ id: name, label: name })),
  value: names[0],
  onChange: nothing,
});

const actions: RoomActions = {
  setMicrophone: nothing,
  setCamera: nothing,
  setShare: nothing,
  pickDevice: nothing,
  startRecording: nothing,
  stopRecording: nothing,
  toggleFullscreen: nothing,
  leave: nothing,
  setLayout: nothing,
  pin: nothing,
  setPanel: nothing,
  setCaptions: nothing,
  setMenu: nothing,
  setSettings: nothing,
};

/** The sound and the picture have been recorded for 18:42. */
export const recording: RecordingState = {
  status: "recording",
  mode: "video",
  started_at: now - 1_122_000,
  video_started_at: now - 1_122_000,
  video_lost: false,
};

export const hand: AiParticipant = { state: "hand", text: "先行公開の対象について提案があります。" };

export const ai: AiRoom = {
  participant: hand,
  notes: {
    updated: "たった今",
    summary: "ホーム画面の新しいデザインが決まりました。今は、先行公開の対象とスケジュールを話し合っています。",
    decisions: ["検索バーをホーム画面の上部に固定する", "最近使った項目を3件まで表示する"],
    tasks: [
      { id: "design", text: "最終デザインを金曜までに共有", who: { name: people.C, video: picture(0) }, done: false },
      { id: "release", text: "先行公開の手順をまとめる", who: { name: people.B, video: picture(1) }, done: false },
    ],
  },
  transcript: [],
  caption: null,
  actions: {
    allow: nothing,
    dismiss: nothing,
    silence: nothing,
    release: nothing,
    ask: nothing,
    question: nothing,
    toggleTask: nothing,
  },
};

type Changes = Partial<Omit<ComponentProps<typeof RoomView>, "look" | "ai">> & {
  look?: Partial<Look>;
  /** Null for the app as it is today, without any AI. */
  ai?: Partial<AiRoom> | null;
};

/** The standard view, with these differences. `look` and `ai` may name only what is different in them. */
export const room = ({ look: looks, ai: aiChanges, ...changes }: Changes = {}): ReactNode => (
  <RoomView
    title={title}
    me={me}
    others={others}
    speaker={people.C}
    joinedAt={now - 1_467_000}
    signal={4}
    micOn
    micSent
    cameraOn
    screenOn={false}
    devices={{
      microphone: field(devices.microphones),
      camera: field(devices.cameras),
      speaker: field(devices.speakers),
      level: 19 / 32,
    }}
    recording={recording}
    recordingBusy={false}
    notices={[]}
    leaving={false}
    actions={actions}
    {...changes}
    look={{ ...look, ...looks }}
    ai={aiChanges === null ? undefined : { ...ai, ...aiChanges }}
  />
);
