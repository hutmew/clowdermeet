import type { GalleryViews } from "../../gallery/gallery";
import { MissingView } from "./MissingView";

export const views: GalleryViews = {
  missing: { node: <MissingView /> },
};
