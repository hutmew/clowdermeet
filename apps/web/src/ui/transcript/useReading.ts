import { useCallback, useEffect, useRef, useState } from "react";
import { codeOf, getTranscript, toApiFailure } from "../../api";
import type { RecordingSummary, RoomId, SessionToken, Transcript } from "../../generated/protocol";

/** What was said in a recording, as far as it is here. */
export type Reading =
  | { kind: "loading" }
  | { kind: "failed"; onReload: () => void }
  | { kind: "there"; text: Transcript };

type Asked = {
  roomId: RoomId;
  session?: SessionToken;
  /** Another object whenever the list was asked for again. */
  recording: RecordingSummary;
  /** Somebody may not see it any more. The list knows what that means for them. */
  onRefused: () => void;
};

/**
 * What was said in a recording. It is asked for when there is something to read, and again as soon as the list has
 * another version than the one that is here, which stays until the new one has come.
 */
export function useReading({ roomId, session, recording, onRefused }: Asked) {
  const [reading, setReading] = useState<Reading>({ kind: "loading" });
  const latest = useRef({ reading, onRefused });
  latest.current = { reading, onRefused };
  /**
   * The version that is on its way. Null for none, and also once something was changed here: the answer to an earlier
   * question would bring back what was changed.
   */
  const expected = useRef<{ version: string } | null>(null);
  const { id, texts } = recording;
  const { version } = texts;

  const load = useCallback(async () => {
    const mine = { version };
    expected.current = mine;
    let next: Reading;
    try {
      next = { kind: "there", text: await getTranscript(roomId, id, session) };
    } catch (e) {
      if (mine === expected.current && codeOf(toApiFailure(e)) === "forbidden") latest.current.onRefused();
      const reload = () => {
        setReading({ kind: "loading" });
        void load();
      };
      next = { kind: "failed", onReload: reload };
    }
    if (mine !== expected.current) return;
    expected.current = null;
    setReading((old) => (next.kind === "failed" && old.kind === "there" ? old : next));
  }, [roomId, id, session, version]);

  // With each new list, so that one that did not come is asked for again.
  useEffect(() => {
    const { reading } = latest.current;
    if (version === "") {
      expected.current = null;
      setReading({ kind: "loading" });
      return;
    }
    const isHere = reading.kind === "there" && reading.text.recording.texts.version === version;
    if (!isHere && expected.current?.version !== version) void load();
  }, [recording, version, load]);

  /** Works on what is here, with the answer to a change. */
  const change = useCallback((next: (text: Transcript) => Transcript) => {
    expected.current = null;
    setReading((old) => (old.kind === "there" ? { kind: "there", text: next(old.text) } : old));
  }, []);

  return { reading, change };
}
