import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import type { EndReason } from "../../media";
import { sampleFiles } from "../records/sample";
import { EndedView } from "./EndedView";

const ended = (reason: EndReason, files = sampleFiles({ titled: true })) => (
  <EndedView title={samples.title} reason={reason} onRejoin={nothing} onOpenRecords={nothing} files={files} />
);

export const views: GalleryViews = {
  ended: { node: ended("left") },
  "ended-scrolled": {
    node: ended("left"),
    after: () => document.getElementById("root")?.scrollTo(0, 10_000),
  },
  "ended-lost": { node: ended("lost") },
  "ended-removed": { node: ended("removed") },
  "ended-duplicate": { node: ended("duplicate") },
  "ended-closed": { node: ended("room_closed") },
  "ended-empty": { node: ended("left", sampleFiles({ titled: true, listing: { kind: "list", recordings: [] } })) },
  "ended-guest": {
    node: <EndedView title={samples.title} reason="left" onRejoin={nothing} files={null} />,
    addition: true,
  },
};
