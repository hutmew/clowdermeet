import { nothing, type GalleryViews } from "../../gallery/gallery";
import { apiMessage } from "../../logic/messages";
import { PageState } from "./PageState";

export const views: GalleryViews = {
  "page-loading": { node: <PageState kind="loading" />, addition: true },
  "page-unreachable": {
    node: <PageState kind="failed" text={apiMessage({ kind: "unreachable" })} onReload={nothing} />,
    addition: true,
  },
  "page-forbidden": { node: <PageState kind="forbidden" />, addition: true },
};
