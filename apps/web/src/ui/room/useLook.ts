import { useEffect, useMemo, useState } from "react";
import { isComposing } from "../hooks";
import { firstLook, narrowWindow, withLayout, withPin, type Look } from "./look";
import type { RoomActions } from "./room";

type LookActions = Pick<
  RoomActions,
  "setLayout" | "pin" | "setPanel" | "setCaptions" | "setMenu" | "setSettings" | "toggleFullscreen"
>;

const isNarrow = () => matchMedia(narrowWindow).matches;

/** Keeps what is open and chosen, and the keys for it: 1 and 2 for the layouts, Escape for the panel. */
export function useLook(): LookActions & { look: Look; isNarrow: () => boolean } {
  const [look, setLook] = useState(firstLook);

  const actions = useMemo((): LookActions => {
    const change = (part: Partial<Look>) => setLook((look) => ({ ...look, ...part }));
    return {
      setLayout: (layout) => setLook((look) => withLayout(look, layout, isNarrow())),
      pin: (id) => setLook((look) => withPin(look, id, isNarrow())),
      setPanel: (panel) => change({ panel }),
      setCaptions: (captions) => change({ captions }),
      setMenu: (menu) => change({ menu }),
      setSettings: (settings) => change({ settings }),
      toggleFullscreen: document.fullscreenEnabled ? () => void toggleFullscreen() : undefined,
    };
  }, []);

  useEffect(() => {
    // A panel beside the pictures would suddenly lie over them.
    const follow = ({ matches }: MediaQueryListEvent) => matches && actions.setPanel(null);
    const query = matchMedia(narrowWindow);
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, [actions]);

  useEffect(() => {
    const press = (event: KeyboardEvent) => {
      if (isComposing(event) || document.querySelector("dialog[open], [role=menu]")) return;
      const { key, metaKey, ctrlKey, altKey, target, defaultPrevented } = event;
      // A field in the panel may have used it to give something up.
      if (key === "Escape") return defaultPrevented ? undefined : actions.setPanel(null);
      if (metaKey || ctrlKey || altKey) return;
      if (target instanceof Element && target.matches("input, select, textarea")) return;
      if (key === "1") actions.setLayout("grid");
      if (key === "2") actions.setLayout("stage");
    };
    document.addEventListener("keydown", press);
    return () => document.removeEventListener("keydown", press);
  }, [actions]);

  return { look, isNarrow, ...actions };
}

async function toggleFullscreen() {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await document.documentElement.requestFullscreen();
  } catch {
    // The browser refuses it, for instance inside another page. Nothing has changed then.
  }
}
