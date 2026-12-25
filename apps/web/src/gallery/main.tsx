// Every state of the web client's screens, on its own address and standing still. Only the dev server has it.
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { Toast } from "../ui/parts/Toast";
import { Index } from "./Index";
import type { GalleryViews } from "./gallery";
import { sizeOf } from "./names";
import { now } from "./samples";
import "../styles/index.css";
import "./gallery.css";

standStill();

const files = import.meta.glob<{ views: GalleryViews }>("../ui/**/*.gallery.tsx", { eager: true });
const views: GalleryViews = Object.assign({}, ...Object.values(files).map((file) => file.views));
const name = decodeURIComponent(location.pathname.split("/")[2] ?? "");
const view = views[name] ?? views[sizeOf(name).base];
const html = document.documentElement;
const element = document.getElementById("root");
if (!element) throw new Error("gallery/index.html has no #root");

html.toggleAttribute("data-additions", Boolean(view?.addition) || new URLSearchParams(location.search).has("additions"));
const page = view ? (
  <>
    {view.node}
    <Toast text={view.toast ?? ""} />
  </>
) : (
  <Index asked={name} views={views} />
);
flushSync(() => createRoot(element).render(page));
void settle();

/** Then it says so on <html>, as data-gallery="ready", or "missing" for a view that does not exist. */
async function settle() {
  const frame = () => new Promise(requestAnimationFrame);
  await frame();
  await frame();
  await document.fonts.ready;
  // Where a screen puts the focus by itself, the design shows it without.
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
  element?.scrollTo(0, 0);
  view?.after?.();
  await frame();
  html.dataset.gallery = view || !name ? "ready" : "missing";
}

/** The same moment for ever, and no way to a server or a device. */
function standStill() {
  Date.now = () => now;
  const refuse = async () => {
    throw new Error("The gallery has no server and no devices.");
  };
  window.fetch = refuse;
  if (navigator.mediaDevices) {
    Object.assign(navigator.mediaDevices, { getUserMedia: refuse, getDisplayMedia: refuse });
  }
}
