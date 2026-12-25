import { picture, samples } from "../../gallery/samples";
import type { GalleryViews } from "../../gallery/gallery";
import type { AiRoom } from "../ai/ai";
import type { Look } from "./look";
import { me, others, person, room } from "./sample";

// The two layouts, a shared screen in both of them, and where the side panel, the captions and the AI find their place.

const caption: AiRoom["caption"] = { who: { name: samples.people.C }, text: "先行公開はどのくらいの人数で始めますか？" };
const said = "反応を見て、翌週に対象を広げましょう。";

const listening: Partial<AiRoom> = { participant: { state: "listen" }, caption };
const stopped: Partial<AiRoom> = { participant: { state: "stopped" }, caption };
const speaks: Partial<AiRoom> = { participant: { state: "talk", text: said }, caption: { who: "ai", text: said } };

/** As the stage opens: without the panel, and with captions. */
const stage: Partial<Look> = { layout: "stage", panel: null, captions: true };
/** While the AI speaks, nobody else does. */
const quiet = others.map((person) => ({ ...person, speaking: false }));
const sharing = { me: { ...me, screen: picture(4) }, screenOn: true };

/** The app as it is today, with this many others. One of them has a long name, and one no camera. */
const today = (count: number) => ({
  ai: null,
  others: Array.from({ length: count }, (_, i) =>
    person(i % 5, i === 0 ? "とても長い名前の参加者（東京オフィス）" : `参加者${i + 1}`, "guest", {
      speaking: i === 1,
      ...(i === 2 && { camera: null }),
    }),
  ),
  speaker: "参加者2",
});
const closed: Partial<Look> = { panel: null };
const pinned: Partial<Look> = { layout: "stage", panel: null, pinned: "とても長い名前の参加者（東京オフィス）" };

export const views: GalleryViews = {
  "room-share": { node: room(sharing) },
  "room-stage": { node: room({ look: stage, ai: { caption } }) },
  "room-stage-speak": { node: room({ look: stage, others: quiet, ai: speaks }) },
  "room-stage-listen": { node: room({ look: stage, ai: listening }) },
  "room-stage-stopped": { node: room({ look: stage, ai: stopped }) },
  "room-stage-notes": { node: room({ look: { ...stage, panel: "notes" }, ai: { caption } }) },
  // Under a shared screen there are captions only for the AI.
  "room-stage-share": { node: room({ ...sharing, look: stage }) },
  "room-stage-share-speak": { node: room({ ...sharing, look: stage, others: quiet, ai: speaks }) },
  "room-stage-pinned": { node: room({ look: { ...stage, pinned: samples.people.B }, ai: { caption } }) },
  // The button on the picture comes with the mouse.
  "room-tile-hover": { node: room() },
  "room-panel-closed": { node: room({ look: { panel: null } }) },
  "room-panel-closed-stopped": { node: room({ look: { panel: null }, ai: stopped }) },
  "room-captions": { node: room({ look: { captions: true }, ai: { caption } }) },
  "room-notes-narrow": { node: room({ look: { panel: "notes" } }) },
  "room-notes-medium": { node: room({ look: { panel: "notes" } }) },
  // The design shows four people.
  "room-two-add": { addition: true, node: room({ ...today(1), look: closed }) },
  "room-three-add": { addition: true, node: room({ ...today(2), look: closed }) },
  "room-five-add": { addition: true, node: room({ ...today(4), look: closed }) },
  "room-ten-add": { addition: true, node: room({ ...today(9), look: closed }) },
  "room-stage-two-add": { addition: true, node: room({ ...today(1), look: pinned }) },
  "room-stage-ten-add": { addition: true, node: room({ ...today(9), look: pinned }) },
  "room-share-two-add": { addition: true, node: room({ ...today(1), ...sharing, look: closed }) },
  "room-share-ten-add": { addition: true, node: room({ ...today(9), ...sharing, look: closed }) },
};
