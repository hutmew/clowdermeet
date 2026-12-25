/** What somebody has open and chosen in the room. Nobody else sees it, and the server knows nothing of it. */
export type Look = {
  layout: Layout;
  panel: PanelName | null;
  captions: boolean;
  /** Who stays large on the stage, by id. Otherwise it is whoever speaks. */
  pinned: string | null;
  menu: MenuName | null;
  /** The device settings. */
  settings: boolean;
};

export type Layout = "grid" | "stage";
/** notes and log are written by the AI. */
export type PanelName = "notes" | "log" | "people" | "records";
export type MenuName = "record" | "microphone" | "camera" | "more" | "layout";

/** Each layout keeps its own panel and captions. Here are those of the one that is not shown. */
export type LookState = Look & { other: Pick<Look, "panel" | "captions"> };

/** A narrow window has no room for the panel beside the pictures: it lies over them. */
export const narrowWindow = "(max-width: 800px)";

export const firstLook: LookState = {
  layout: "grid",
  panel: null,
  captions: false,
  pinned: null,
  menu: null,
  settings: false,
  other: { panel: null, captions: true },
};

export function withLayout(look: LookState, layout: Layout, narrow: boolean): LookState {
  if (look.layout === layout) return look;
  const { panel, captions, other } = look;
  return {
    ...look,
    layout,
    panel: narrow ? null : other.panel,
    captions: other.captions,
    other: { panel, captions },
  };
}

/** Whoever is pinned is large on the stage. Taking the pin away leads back to the grid. */
export function withPin(look: LookState, id: string | null, narrow: boolean): LookState {
  return withLayout({ ...look, pinned: id }, id === null ? "grid" : "stage", narrow);
}
