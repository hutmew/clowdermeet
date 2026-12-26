import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { AppLoginView } from "./AppLoginView";

const ask = (
  <AppLoginView
    kind="ask"
    name={samples.people.A}
    busy={false}
    onAllow={nothing}
    onRefuse={nothing}
    onOtherAccount={nothing}
  />
);

export const views: GalleryViews = {
  "app-login": { node: ask, addition: true },
  "app-login-narrow": { node: ask, addition: true },
  "app-login-refused": { node: <AppLoginView kind="refused" />, addition: true },
  "app-login-broken": { node: <AppLoginView kind="broken" />, addition: true },
};
