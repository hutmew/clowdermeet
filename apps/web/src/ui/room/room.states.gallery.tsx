// The recording, the menus, the devices, the notices, what the side panel holds, and the AI in every state.
import type { ComponentProps } from "react";
import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import type { RecordingState } from "../../generated/protocol";
import { mediaMessage } from "../../logic/messages";
import { sampleFiles } from "../records/sample";
import type { AiParticipant, Line } from "../ai/ai";
import { roomNotices } from "./roomNotices";
import { field, me, others, recording, room } from "./sample";

const { people, devices } = samples;

type Known = Parameters<typeof roomNotices>[0];

/** What the app says about this. */
const notices = (known: Partial<Known["call"] & Pick<Known, "cameraProblem" | "recording" | "mayList" | "problem">>) =>
  roomNotices({
    call: { status: { kind: "connected" }, audioBlocked: false, micProblem: null, ...known },
    cameraProblem: null,
    connectionClosed: false,
    recording: { status: "idle" },
    mayList: true,
    problem: null,
    onCloseConnection: nothing,
    onStartAudio: nothing,
    onRetryMicrophone: nothing,
    onOnlyListen: nothing,
    onRetryCamera: nothing,
    onCloseCamera: nothing,
    onCloseProblem: nothing,
    onOpenRecords: nothing,
    ...known,
  });

const recorded = recording as Extract<RecordingState, { status: "recording" }>;
const phases = {
  idle: { status: "idle" },
  starting: { status: "starting" },
  audio: { ...recorded, mode: "audio", video_started_at: null },
  preparing: { ...recorded, video_started_at: null },
} satisfies Record<string, RecordingState>;

const said = "まずは、既存ユーザーの10%に公開しませんか。反応を見て、翌週に対象を広げましょう。";
/** The design shows the sentence that is being said, not everything from the start. */
const talk: AiParticipant = { state: "talk", text: said.slice(said.indexOf("。") + 1) };
const stopped: AiParticipant = { state: "stopped" };

const [C, B, D] = others.map(({ name, camera }) => ({ name, video: camera }));
const lines: Line[] = [
  { id: "1", who: B!, time: "14:18", text: "検索は毎日使うので、スクロールしても見える場所がいいですね。" },
  {
    id: "2",
    who: C!,
    time: "14:19",
    text: "では、検索バーは画面上部に固定しましょう。",
    mark: "検索バーは画面上部に固定",
  },
  { id: "3", who: D!, time: "14:20", text: "最近使った項目は、3件あれば十分だと思います。" },
  {
    id: "4",
    who: { name: people.A, video: me.camera },
    time: "14:21",
    text: "それで進めましょう。最終デザインはいつ頃共有できそうですか？",
  },
  {
    id: "5",
    who: C!,
    time: "14:22",
    text: "金曜までに共有します。先行公開はどのくらいの人数で始めますか？",
  },
];
/** Whoever speaks last is still speaking. */
const transcript = lines.map((line, i) => ({ ...line, live: i === lines.length - 1 }));
const aiLine: Line = { id: "6", who: "ai", time: "14:23", text: said };

const deviceMenus = {
  // The design's menus show no more than two.
  microphone: field(devices.microphones.slice(0, 2)),
  camera: field(devices.cameras),
  speaker: field(devices.speakers),
  level: 0,
};

/**
 * What has just opened has the focus, which the gallery takes away from a view that is ready. After a click with the
 * mouse nobody sees it.
 */
const focusFirst = (where: string, focusVisible = false) => () =>
  document.querySelector<HTMLElement>(`${where} button`)?.focus({ focusVisible } as FocusOptions);

type RoomProps = ComponentProps<typeof import("./RoomView").RoomView>;
/** While the AI speaks, nobody else does. */
const talking = { others: others.map((person) => ({ ...person, speaking: false })), ai: { participant: talk } };

const refused: Pick<RoomProps, "me" | "micOn" | "micSent"> = {
  me: { ...me, voice: "absent" },
  micOn: false,
  micSent: false,
};

export const views: GalleryViews = {
  ...Object.fromEntries(
    Object.entries(phases).flatMap(([name, recording]) => [
      [`room-${name}`, { node: room({ recording }) }],
      [`room-${name}-menu`, { node: room({ recording, look: { menu: "record" } }), after: focusFirst(".pop") }],
    ]),
  ),
  "room-record-menu": { node: room({ look: { menu: "record" } }), after: focusFirst(".pop") },
  "room-stopping": { node: room({ recording: { status: "stopping" } }) },
  "room-failed": {
    node: room({
      recording: { status: "failed", reason: "interrupted" },
      notices: notices({ recording: { status: "failed", reason: "interrupted" } }),
    }),
  },
  "room-unknown": { node: room({ recording: null, notices: notices({ recording: null }) }) },

  "room-mic-menu": {
    node: room({ devices: deviceMenus, look: { menu: "microphone" } }),
    after: focusFirst(".pop"),
  },
  "room-camera-menu": { node: room({ look: { menu: "camera" } }), after: focusFirst(".pop") },
  "room-more-menu": {
    node: room({ records: sampleFiles(), look: { menu: "more" } }),
    after: focusFirst(".pop"),
  },
  "room-more-menu-captions": {
    node: room({
      records: sampleFiles(),
      look: { layout: "stage", panel: null, captions: true, menu: "more" },
      ai: { caption: { who: { name: people.C }, text: "先行公開はどのくらいの人数で始めますか？" } },
    }),
    after: focusFirst(".pop"),
  },
  "room-layout-menu": { node: room({ look: { menu: "layout" } }), after: focusFirst(".pop") },
  "room-devices": { node: room({ look: { settings: true } }), after: focusFirst("dialog", true) },
  "room-devices-speak": { node: room({ ...talking, look: { settings: true } }), after: focusFirst("dialog") },

  "room-reconnect": { node: room({ notices: notices({ status: { kind: "reconnecting" } }) }) },
  "room-blocked": { node: room({ notices: notices({ audioBlocked: true }) }) },
  "room-denied": { node: room({ ...refused, notices: notices({ micProblem: "denied" }) }) },

  "room-records": { node: room({ records: sampleFiles(), look: { panel: "records" } }) },
  "room-records-player": {
    node: room({
      records: sampleFiles({ open: { file: "video.mp4", playing: true, seconds: 0 } }),
      look: { panel: "records" },
    }),
  },
  "room-transcript": { node: room({ look: { panel: "log" }, ai: { transcript } }) },
  "room-transcript-speak": {
    node: room({
      ...talking,
      look: { panel: "log" },
      ai: { participant: talk, transcript: [...lines, { ...aiLine, live: true }] },
    }),
  },
  "room-transcript-stopped": {
    node: room({
      look: { panel: "log" },
      ai: { participant: stopped, transcript: [...lines, { ...aiLine, stopped: true }] },
    }),
  },
  "room-question": {
    node: room({
      look: { panel: "notes" },
      ai: {
        answer: {
          question: "今の決定事項は？",
          text: "今の決定事項は、検索バーを上部に固定し、最近使った項目を3件に絞ることです。先行公開の範囲はまだ決まっていません。",
        },
      },
    }),
  },

  "room-speak": { node: room(talking) },
  "room-listen": { node: room({ ai: { participant: { state: "listen" } } }) },
  "room-stopped": { node: room({ ai: { participant: stopped } }) },
  "room-dismissed": {
    node: room({ ai: { participant: { state: "listen" } } }),
    toast: "今回は発言を見送りました",
  },

  "room-denied-add": {
    addition: true,
    node: room({
      ...refused,
      cameraOn: false,
      ai: null,
      look: { panel: null },
      notices: notices({ micProblem: "denied", cameraProblem: "denied" }),
    }),
  },
  "room-devices-problem-add": {
    addition: true,
    node: room({
      ai: null,
      look: { panel: null, settings: true },
      notices: notices({ problem: mediaMessage("microphone", "in_use") }),
    }),
  },
  "room-notices-add": {
    addition: true,
    node: room({
      ...refused,
      micOn: true,
      ai: null,
      look: { panel: null },
      recording: { ...recorded, mode: "audio", video_lost: true },
      notices: notices({
        micProblem: "in_use",
        recording: { ...recorded, mode: "audio", video_lost: true },
      }),
    }),
  },
};
