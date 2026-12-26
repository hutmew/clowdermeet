import { useCallback, useEffect, useRef, useState } from "react";
import { toApiFailure, type ApiFailure } from "../api";
import { apiMessage } from "../logic/messages";

/** What a page has asked the server for. Everything but `loaded` is what `PageState` takes. */
export type Loaded<T> =
  | { kind: "loading" }
  | { kind: "failed"; failure: ApiFailure; text: string; onReload: () => void }
  /** Not for this account. */
  | { kind: "forbidden" }
  | { kind: "loaded"; value: T };

/**
 * Loads something when the page opens. `refresh` loads it again behind what is there, which stays if that fails.
 * `change` works on what is there, for instance with the answer to a change.
 */
export function useLoaded<T>(load: () => Promise<T>, toFailure: (error: unknown) => ApiFailure = toApiFailure) {
  const [state, setState] = useState<Loaded<T>>({ kind: "loading" });
  const latest = useRef({ load, toFailure });
  latest.current = { load, toFailure };
  /** What was asked for before the last change is out of date. */
  const version = useRef(0);

  const refresh = useCallback(async () => {
    const asked = ++version.current;
    let next: Loaded<T>;
    try {
      next = { kind: "loaded", value: await latest.current.load() };
    } catch (error) {
      if (asked !== version.current) return;
      const failure = latest.current.toFailure(error);
      const reload = () => {
        setState({ kind: "loading" });
        void refresh();
      };
      next =
        failure.kind === "api" && failure.code === "forbidden"
          ? { kind: "forbidden" }
          : { kind: "failed", failure, text: apiMessage(failure), onReload: reload };
    }
    if (asked !== version.current) return;
    setState((old) => (next.kind === "failed" && old.kind === "loaded" ? old : next));
  }, []);

  const change = useCallback((next: (value: T) => T) => {
    version.current++;
    setState((old) => (old.kind === "loaded" ? { kind: "loaded", value: next(old.value) } : old));
  }, []);

  useEffect(() => void refresh(), [refresh]);
  return { state, refresh, change };
}
