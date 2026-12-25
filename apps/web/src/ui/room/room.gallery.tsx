import { nothing, type GalleryViews } from "../../gallery/gallery";
import { sampleFiles } from "../records/sample";
import { ai, me, others, room, seenBy } from "./sample";

const listening = { ...ai, participant: { state: "listen" as const } };

/** What a host has today: no AI, and what the design does not show. */
const today = {
  ai: null,
  records: sampleFiles(),
  access: { value: "hosts", onChange: nothing },
  guestLink: { onCopy: nothing, byHand: null },
} as const;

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
  "room-more-menu-add": { addition: true, node: room({ ...today, look: { panel: null, menu: "more" } }) },
};
