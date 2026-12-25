import type { ReactNode } from "react";

export type GalleryView = {
  /** The app's own component, given everything it shows. Nothing here may reach for a server or a device. */
  node: ReactNode;
  /** A short notice that is on the screen at that moment. */
  toast?: string;
  /** Runs once the view stands: for the focus, a selection, or how far something is scrolled. */
  after?: () => void;
  /** Not part of the design, so it is listed apart and shows what we added to it. */
  addition?: true;
};

/** What each *.gallery.tsx beside a screen exports as `views`, under the names in names.ts. */
export type GalleryViews = Record<string, GalleryView>;

/** For the callbacks of a view that only stands there. */
export const nothing = () => {};
