import type { ReactNode } from "react";
import type { RecordingAccess, RecordingMode, RecordingState } from "../../generated/protocol";
import type { Person } from "../../media";
import type { AiRoom } from "../ai/ai";
import type { DeviceField } from "../parts/Devices";
import type { Layout, Look, MenuName, PanelName } from "./look";

/** Everything that the room shows, and what can be done there. Every area of it gets all of this. */
export type RoomViewProps = {
  title: string;
  me: Person;
  /** In the order in which they came. */
  others: Person[];
  /** Which of the others spoke last, by id. */
  speaker: string | null;
  /** On the server's clock. */
  joinedAt: number;
  /** From 0 to 4 bars. */
  signal: number;
  micOn: boolean;
  /** Whether the others can hear it. */
  micSent: boolean;
  cameraOn: boolean;
  screenOn: boolean;
  devices: { microphone: DeviceField; camera: DeviceField; speaker: DeviceField | false; level: number };
  /** Null if it cannot be read. */
  recording: RecordingState | null;
  /** A start or a stop is on its way, and the room does not show it yet. */
  recordingBusy: boolean;
  /** The list of recordings. Absent for whoever may not see it. */
  records?: ReactNode;
  /** Who may see and save the recordings. Absent for guests. */
  access?: Access;
  /** Absent for guests. */
  guestLink?: GuestLink;
  notices: RoomNotice[];
  leaving: boolean;
  look: Look;
  /** Absent as long as the app has no AI. */
  ai?: AiRoom;
  actions: RoomActions;
};

export type Access = {
  value: RecordingAccess;
  /** Absent for co-hosts, who can only read it. */
  onChange?: (access: RecordingAccess) => void;
};

export type GuestLink = {
  onCopy: () => void;
  /** The link itself, once it could not be copied. */
  byHand: string | null;
};

export type RoomNotice = {
  id: "connection" | "audio" | "microphone" | "camera" | "recording-problem" | "problem";
  text: string;
  /** In red. */
  problem?: boolean;
  actions?: NoticeAction[];
};

export type NoticeAction = {
  label: string;
  onPress: () => void;
  /** Its name, if the design does not have it. The gallery leaves such things out. */
  addition?: string;
};

export type RoomActions = {
  setMicrophone: (on: boolean) => void;
  setCamera: (on: boolean) => void;
  setShare: (on: boolean) => void;
  /** Out of the short menu beside the button. The dialog has the callbacks in `devices`. */
  pickDevice: (kind: "audioinput" | "videoinput", id: string) => void;
  /** Also adds the video to a recording of the sound. */
  startRecording: (mode: RecordingMode) => void;
  stopRecording: () => void;
  /** Absent where the browser cannot do it. */
  toggleFullscreen?: () => void;
  leave: () => void;
  setLayout: (layout: Layout) => void;
  /** Null takes the pin away. */
  pin: (id: string | null) => void;
  /** Null closes it. */
  setPanel: (panel: PanelName | null) => void;
  setCaptions: (on: boolean) => void;
  setMenu: (menu: MenuName | null) => void;
  setSettings: (open: boolean) => void;
};
