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
