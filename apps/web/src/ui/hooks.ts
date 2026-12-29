import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type RefObject,
} from "react";
import { serverNow } from "../api";

/** The server's time, updated every second while `running`. */
export function useNow(running: boolean): number {
  const [now, setNow] = useState(serverNow);
  useEffect(() => {
    if (!running) return;
    setNow(serverNow());
    const timer = setInterval(() => setNow(serverNow()), 1000);
    return () => clearInterval(timer);
  }, [running]);
  return now;
}

/** Calls `then` whenever `value` has become another one, not for the first one. */
export function useChange<T>(value: T, then: (now: T, before: T) => void) {
  const last = useRef(value);
  const latest = useRef(then);
  latest.current = then;
  useEffect(() => {
    const before = last.current;
    last.current = value;
    if (before !== value) latest.current(value, before);
  }, [value]);
}

/** Whether this media query is true now. For what a style sheet cannot do. */
export function useMedia(query: string): boolean {
  const subscribe = useCallback(
    (changed: () => void) => {
      const list = matchMedia(query);
      list.addEventListener("change", changed);
      return () => list.removeEventListener("change", changed);
    },
    [query],
  );
  return useSyncExternalStore(subscribe, () => matchMedia(query).matches);
}

/** Moves focus to the heading of a new screen, so screen readers start reading there. */
export function useFocusOnMount<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  useEffect(() => ref.current?.focus(), []);
  return ref;
}

/**
 * For a form that is one step of several, or stands in a dialog: its first field has the focus when it comes, which is
 * the chosen one if the form begins with a choice. With a problem the focus goes to the field that has `aria-invalid`,
 * or else to the first one again. A `Landing` around the form leaves it there. Another step needs another `key`. An
 * object that is made anew each time brings the focus back also when the same thing is wrong once more. What stands in a
 * field of one line can be typed over at once. In one of several lines the next letter comes after it.
 */
export function useFormFocus(problem?: string | object | null) {
  const form = useRef<HTMLFormElement>(null);
  const isOpen = useRef(false);
  useEffect(() => {
    if (isOpen.current && !problem) return;
    isOpen.current = true;
    const all = form.current?.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>(
      "input:not([hidden], [type=radio]:not(:checked)), textarea",
    );
    const fields = [...(all ?? [])];
    const field = fields.find((input) => input.ariaInvalid === "true") ?? fields[0];
    field?.focus();
    if (field instanceof HTMLTextAreaElement) field.setSelectionRange(field.value.length, field.value.length);
    else field?.select();
  }, [problem]);
  // While we develop, React takes every new part away once and puts it back. A dialog takes the focus again then.
  useEffect(() => () => void (isOpen.current = false), []);
  return form;
}

/** Calls `then` when this element goes while the focus is in it. Otherwise the keyboard would be nowhere. */
export function useLostFocus(element: RefObject<HTMLElement | null>, then: () => void) {
  const latest = useRef(then);
  latest.current = then;
  useLayoutEffect(
    () => () => {
      if (!element.current?.contains(document.activeElement)) return;
      // By then it has gone, and whatever else wants the focus has it.
      queueMicrotask(() => document.activeElement === document.body && latest.current());
    },
    [element],
  );
}

/**
 * Whether this key belongs to a word that is being composed, as in Japanese, and is none of ours. Safari tells of the
 * one that ends the word only afterwards, with this number and nothing else.
 */
export const isComposing = (event: KeyboardEvent) => event.isComposing || event.keyCode === 229;

/** What somebody can go on with in this part of the page. */
const controlsIn = (part: Element) =>
  [...part.querySelectorAll<HTMLElement>(
    "a[href], button:enabled, input:enabled, select:enabled, textarea:enabled",
  )];

/**
 * The same for a row that goes out of its list. The focus then is on the same control of the row that has come into its
 * place, or else of the one before. `otherwise` is for when no row has anything to press.
 */
export function useLostRow(row: RefObject<HTMLElement | null>, otherwise: () => void) {
  const from = useRef<{ list: Element; place: number; control: number } | null>(null);
  // Before the next one, which only acts later. By then the row does not know where it was.
  useLayoutEffect(
    () => () => {
      const { current } = row;
      const list = current?.parentElement;
      if (!list) return;
      const control = controlsIn(current).findIndex((one) => one === document.activeElement);
      from.current = { list, place: [...list.children].indexOf(current), control };
    },
    [row],
  );
  useLostFocus(row, () => {
    if (!from.current?.list.isConnected) return otherwise();
    const { list, place, control } = from.current;
    const rows = [...list.children].map(controlsIn);
    const near = [...rows.slice(place), ...rows.slice(0, place).reverse()].find(({ length }) => length > 0);
    const next = near?.[control] ?? near?.at(-1);
    if (next) next.focus();
    else otherwise();
  });
}

/** How loud this microphone is, from 0 to 1. Nothing is played. */
export function useLevel(microphone: MediaStreamTrack | null): number {
  const [level, setLevel] = useState(0);
  useEffect(() => {
    if (!microphone) return;
    const context = new AudioContext();
    const analyser = context.createAnalyser();
    try {
      context.createMediaStreamSource(new MediaStream([microphone])).connect(analyser);
    } catch {
      // Some browsers refuse a microphone with another sample rate than the speakers'. The meter then stays empty.
      return void context.close();
    }
    const samples = new Float32Array(analyser.fftSize);
    const timer = setInterval(() => {
      analyser.getFloatTimeDomainData(samples);
      const power = samples.reduce((sum, sample) => sum + sample * sample, 0) / samples.length;
      // From -60 dB, a quiet room, to 0 dB.
      setLevel(Math.min(1, Math.max(0, 1 + (10 * Math.log10(power || 1e-9)) / 60)));
    }, 100);
    // A page that nobody has touched yet may not even listen.
    const wake = () => void context.resume();
    document.addEventListener("pointerdown", wake);
    document.addEventListener("keydown", wake);
    return () => {
      clearInterval(timer);
      document.removeEventListener("pointerdown", wake);
      document.removeEventListener("keydown", wake);
      void context.close();
      setLevel(0);
    };
  }, [microphone]);
  return level;
}

/** Calls `then` when somebody looks at this page again. A browser hardly lets a hidden one do anything. */
export function useSeenAgain(then: () => void) {
  const latest = useRef(then);
  latest.current = then;
  useEffect(() => {
    const seen = () => document.visibilityState === "visible" && latest.current();
    document.addEventListener("visibilitychange", seen);
    return () => document.removeEventListener("visibilitychange", seen);
  }, []);
}

/**
 * Runs `task` now and again after each completion, but ever more seldom, down to once a minute, while it resolves to
 * "in vain". A new `restartOn` runs it again at once.
 */
export function usePolling(task: () => Promise<"in vain" | void>, intervalMs: number, restartOn?: unknown) {
  const latest = useRef(task);
  latest.current = task;
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let stopped = false;
    let wait = intervalMs;
    const run = async () => {
      const result = await latest.current();
      if (stopped) return;
      if (result !== "in vain") wait = intervalMs;
      timer = setTimeout(run, wait);
      wait = Math.min(2 * wait, 60_000);
    };
    void run();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [intervalMs, restartOn]);
}
