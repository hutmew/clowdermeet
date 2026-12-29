import type { ReactNode } from "react";
import type {
  EntryRequest,
  EntryRequestId,
  RecordingAccess,
  RecordingMode,
  RecordingState,
  RoomId,
} from "../../generated/protocol";
import type { Person } from "../../media";
import type { AiRoom } from "../ai/ai";
import type { DeviceField } from "../parts/Devices";
import type { Layout, Look, MenuName, PanelName } from "./look";
import type { RemoveDialogProps } from "./RemoveDialog";
import type { SettingsDialogProps } from "./SettingsDialog";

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
  /** It may still be opening. Then `me` has none yet. */
  cameraOn: boolean;
  screenOn: boolean;
  devices: { microphone: DeviceField; camera: DeviceField; speaker: DeviceField | false; level: number };
  /** Null if it cannot be read. */
  recording: RecordingState | null;
  /** A start or a stop is on its way, and the room does not show it yet. */
  recordingBusy: boolean;
  /** The list of recordings, or what was said in one of them. Absent for whoever may not see it. */
  records?: ReactNode;
  /** Whether it is the text of one recording. The panel then belongs to that alone. */
  reading?: boolean;
  /** Who may see and save the recordings. Only for the host and co-hosts, like the next four. */
  access?: Access;
  /** The link of the meeting. */
  guestLink?: GuestLink;
  /** Who asks to come in. Absent for whoever cannot let them in. */
  requests?: Requests;
  /** The settings of the meeting. Absent for whoever may not see them. */
  settings?: Settings;
  /** Taking somebody out of the call. Absent for whoever can do it to nobody. */
  remove?: Remove;
  /** Opens the login, which whoever shows the room puts over it. Only for guests. */
  onLogin?: () => void;
  notices: RoomNotice[];
  leaving: boolean;
  look: Look;
  /** Absent as long as the app has no AI. */
  ai?: AiRoom;
  actions: RoomActions;
};

export type Access = {
  room: RoomId;
  value: RecordingAccess;
  /** Absent for co-hosts, who can only read it. */
  onChange?: (access: RecordingAccess) => void;
};

export type GuestLink = {
  onCopy: () => void;
  /** The link itself, once it could not be copied. */
  byHand: string | null;
};

export type Requests = {
  /** The one that came first is the first. */
  list: EntryRequest[];
  /** An answer that did not get through: `requestText.answerFailed`. */
  problem: string | null;
  /** More than one for the two buttons for all, which mean those that are on the screen. */
  onAnswer: (requests: EntryRequestId[], letIn: boolean) => void;
};

export type Settings = {
  onOpen: () => void;
  /** Null while the dialog is closed. */
  dialog: SettingsDialogProps | null;
};

export type Remove = {
  /** Asks first, by `question`. */
  onAsk: (person: Person) => void;
  question: RemoveDialogProps | null;
};

export type RoomNotice = {
  id: "connection" | "audio" | "microphone" | "camera" | "recording-problem" | "requests" | "problem" | "told";
  text: string;
  /** In red. */
  problem?: boolean;
  /** Screen readers first finish what they are saying. */
  calm?: boolean;
  /** Its name, if the design does not have it. The gallery leaves such things out. */
  addition?: string;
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
