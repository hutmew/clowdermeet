import { nothing, type GalleryViews } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type { EntryRequest, GuestEntry } from "../../generated/protocol";
import { toldSentence } from "../../logic/transcript";
import type { Person } from "../../media";
import { LoginDialog } from "../login/LoginView";
import { actions as settingsActions, control, invited, longName, meeting } from "../meeting/sample";
import { sampleFiles, sampleServices } from "../records/sample";
import { sampleTranscript } from "../transcript/sample";
import type { RoomViewProps } from "./room";
import { roomNotices } from "./roomNotices";
import { ai, me, others, person, room, seenBy } from "./sample";

const { people } = samples;

const listening = { ...ai, participant: { state: "listen" as const } };

/** What a host has today: no AI, and what the design does not show. */
const today = {
  ai: null,
  records: sampleFiles(),
  access: { value: "hosts", onChange: nothing },
  guestLink: { onCopy: nothing, byHand: null },
  settings: { onOpen: nothing, dialog: null },
  remove: { onAsk: nothing, question: null },
} as const;

const asks = (i: number, display_name: string, account_name: string | null = null): EntryRequest => ({
  id: String(i),
  display_name,
  account_name,
  asked_at: now - 60_000 + i * 1000,
});
const three = [asks(0, people.E), asks(1, "企画の者です", people.F), asks(2, `${longName}と、その同僚の${longName}`)];
const twenty = Array.from({ length: 20 }, (_, i) => asks(i, `参加者${i + 1}`, i % 5 === 2 ? `参加者${i + 1}` : null));

/** What the room says when this is all there is to know. */
const notices = (known: Partial<Parameters<typeof roomNotices>[0]>) =>
  roomNotices({
    call: { status: { kind: "connected" }, audioBlocked: false, micProblem: null },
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
const requestsOf = (list: EntryRequest[]) => ({ count: list.length, onOpen: nothing, onClose: nothing });

/** With these waiting, and what the room says about them. */
const asked = (list: EntryRequest[], closed = false): Partial<RoomViewProps> => ({
  requests: { list, problem: null, onAnswer: nothing },
  notices: closed ? [] : notices({ requests: requestsOf(list) }),
});

/** A recording has just begun, and what is said may go to both services. */
const told = {
  recording: { status: "starting" },
  told: { text: toldSentence(sampleServices), closed: null, onClose: nothing },
} as const;

const settings = (role: "host" | "co_host") => ({
  onOpen: nothing,
  dialog: {
    onClose: nothing,
    content: {
      kind: "settings" as const,
      meeting: meeting({ role }),
      control: control({ invited: [invited(people.B, true), invited(people.G)] }),
      texts: false,
      actions: settingsActions,
      problem: null,
      newLink: null,
    },
  },
});

/** The question whether somebody is taken out. */
const removing = (who: Person, guestEntry: GuestEntry) =>
  room({
    ...today,
    look: { panel: "people" },
    remove: {
      onAsk: nothing,
      question: { person: who, guestEntry, busy: false, problem: null, onConfirm: nothing, onCancel: nothing },
    },
  });
const [guest, coHost] = [others[2]!, others[1]!];
const member = person(2, people.G, "invited");
export const views: GalleryViews = {
  room: { node: room() },
  "room-guest": { node: room(seenBy("guest")) },
  "room-co": { node: room(seenBy("co_host")) },
  "room-people": { node: room({ look: { panel: "people" } }) },
  "room-wait": {
    node: room({
      me: { ...me, camera: null },
      others: [],
      cameraOn: false,
      recording: { status: "idle" },
      look: { panel: null },
      ai: { participant: undefined },
    }),
  },
  "room-off": {
    node: room({
      me: { ...me, camera: null },
      others: others.map((person) => ({ ...person, camera: null })),
      cameraOn: false,
      ai: listening,
    }),
  },
  "room-muted": { node: room({ me: { ...me, voice: "muted" }, micOn: false, micSent: false }) },
  "room-camera-off": { node: room({ me: { ...me, camera: null }, cameraOn: false }) },
  "room-add": { addition: true, node: room({ ...today, look: { panel: null } }) },
  "room-people-add": { addition: true, node: room({ ...today, look: { panel: "people" } }) },
  "room-records-add": { addition: true, node: room({ ...today, look: { panel: "records" } }) },
  "room-request-add": {
    addition: true,
    node: room({ ...today, ...asked(three.slice(0, 1)), look: { panel: null } }),
  },
  "room-requests-add": { addition: true, node: room({ ...today, ...asked(three), look: { panel: "people" } }) },
  "room-requests-add-narrow": {
    addition: true,
    node: room({ ...today, ...asked(three), look: { panel: "people" } }),
  },
  "room-requests-full-add": {
    addition: true,
    node: room({ ...today, ...asked(twenty, true), look: { panel: "people" } }),
  },
  "room-told": {
    addition: true,
    node: room({ ...today, recording: told.recording, notices: notices(told), look: { panel: null } }),
  },
  "room-told-three": {
    addition: true,
    node: room({
      ...today,
      ...asked(three),
      recording: told.recording,
      cameraOn: false,
      me: { ...me, camera: null },
      notices: notices({ ...told, cameraProblem: "denied", requests: requestsOf(three) }),
      look: { panel: null },
    }),
  },
  "room-reading": {
    addition: true,
    node: room({
      ...today,
      records: sampleTranscript({ place: { kind: "panel" } }),
      reading: true,
      look: { panel: "records" },
    }),
  },
  "room-settings-add": { addition: true, node: room({ ...today, settings: settings("host"), look: { panel: null } }) },
  "room-settings-co-add": {
    addition: true,
    node: room({ ...today, ...seenBy("co_host"), settings: settings("co_host"), look: { panel: null } }),
  },
  "room-settings-add-narrow": { addition: true, node: room({ ...today, settings: settings("host") }) },
  "room-settings-add-h600": {
    addition: true,
    node: room({ ...today, settings: settings("host"), look: { panel: null } }),
  },
  "room-remove-open-add": { addition: true, node: removing(guest, "open") },
  "room-remove-ask-add": { addition: true, node: removing(guest, "ask") },
  "room-remove-closed-add": { addition: true, node: removing(guest, "closed") },
  "room-remove-invited-add": { addition: true, node: removing(coHost, "open") },
  "room-login-add": {
    addition: true,
    node: (
      <>
        {room({ ai: null, ...seenBy("guest"), onLogin: nothing, look: { panel: null } })}
        <LoginDialog
          duringCall
          form={{
            email: "",
            onEmail: nothing,
            password: "",
            onPassword: nothing,
            busy: false,
            problem: null,
            onLogin: nothing,
          }}
          onClose={nothing}
        />
      </>
    ),
  },
  "room-people-invited-add": {
    addition: true,
    node: room({ ...today, others: [...others, member], look: { panel: "people" } }),
  },
  "room-guest-menu-add": {
    addition: true,
    node: room({ ai: null, ...seenBy("guest"), onLogin: nothing, look: { panel: null, menu: "more" } }),
  },
  "room-more-menu-add": { addition: true, node: room({ ...today, look: { panel: null, menu: "more" } }) },
};
