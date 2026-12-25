import { nothing, type GalleryViews } from "../../gallery/gallery";
import { LinkView } from "./LinkView";

const link = (link: string, state: Parameters<typeof LinkView>[0]["state"]) => (
  <LinkView link={link} state={state} onChange={nothing} onOpen={nothing} />
);

export const views: GalleryViews = {
  link: { node: link("https://meet.example/join/team-7fn2", "usable"), addition: true },
  "link-empty": { node: link("", "empty"), addition: true },
  "link-unusable": { node: link("https://meet.example/", "unusable"), addition: true },
};
