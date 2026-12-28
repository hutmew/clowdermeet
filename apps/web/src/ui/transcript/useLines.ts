import { useEffect, useRef, useState } from "react";
import { correctLines, toApiFailure } from "../../api";
import type { Correction, LineId, RoomId, SessionToken, Transcript, TranscriptLine } from "../../generated/protocol";
import { apiMessage, transcriptText } from "../../logic/messages";
import { replacements } from "../../logic/transcript";
import { isComposing } from "../hooks";
import { useSay } from "../parts/Toast";

/** A line that somebody is correcting. */
export type Correcting = Pick<TranscriptLine, "id" | "start_ms" | "participant_id"> & {
  /** What stood there when it was opened. If something else stands there now, somebody else was quicker. */
  was: string;
  typed: string;
  busy: boolean;
  /** Another object for each time that it did not work, with what there is to say beside that somebody was quicker. */
  problem: { text: string } | null;
};

/** One word for another in all lines that were found. */
export type Replacing = { typed: string; busy: boolean; problem: string | null };

export type LinesActions = {
  onSearch: (text: string) => void;
  /** Shows a line that was found among the others. */
  onAround: (id: LineId) => void;
  /** Opens a line for correcting it, and the next ones do what the field and its buttons say. */
  onCorrect: (id: LineId) => void;
  onType: (typed: string) => void;
  onSave: () => void;
  onGiveUp: () => void;
  /** The same for one word in all lines that were found. */
  onReplace: () => void;
  onReplaceBy: (typed: string) => void;
  onReplaceAll: () => void;
  onNotReplace: () => void;
};

type Asked = {
  roomId: RoomId;
  session?: SessionToken;
  recording: string;
  lines: TranscriptLine[];
  change: (next: (text: Transcript) => Transcript) => void;
  onChanged: () => void;
};

/** Looking for something in the lines, correcting one, and replacing a word in all: what is open, and what it does. */
export function useLines({ roomId, session, recording, lines, change, onChanged }: Asked) {
  const say = useSay();
  const [search, setSearch] = useState("");
  const [correcting, setCorrecting] = useState<Correcting | null>(null);
  const [replacing, setReplacing] = useState<Replacing | null>(null);
  /** The line that somebody wants to see among the others. Another object each time. */
  const [near, setNear] = useState<{ id: LineId } | null>(null);
  const open = correcting && lineOf(lines, correcting);
  const isGone = correcting !== null && !open;
  useEffect(() => {
    if (isGone) setCorrecting(null);
  }, [isGone]);

  function find(text: string) {
    setSearch(text);
    if (text === "") setReplacing(null);
  }

  /** What was typed into another line is not lost by a press beside it. The focus goes back there. */
  const isUnsaved = () => {
    if (!correcting || !open || correcting.typed === correcting.was) return false;
    document.querySelector<HTMLElement>(".transcript .correction textarea")?.focus();
    return true;
  };

  /** How many of them were late. */
  async function send(corrections: Correction[]): Promise<number> {
    const answer = await correctLines(roomId, recording, corrections, session);
    const asked = new Set(corrections.map(({ id }) => id));
    const now = new Map(answer.lines.map((line) => [line.id, line]));
    // One that is not in the answer is gone.
    const next = (line: TranscriptLine) => (asked.has(line.id) ? (now.get(line.id) ?? []) : line);
    change((text) => ({ ...text, lines: text.lines.flatMap(next) }));
    return answer.late.length;
  }

  async function save() {
    if (!correcting || !open || correcting.busy) return;
    const { id, typed } = correcting;
    const text = typed.trim();
    if (text === open.text) return setCorrecting(null);
    /** Unless another line is open by now. */
    const goOn = (next: Pick<Correcting, "busy" | "problem"> | null) =>
      setCorrecting((now) => (now?.id === id ? next && { ...now, ...next } : now));
    goOn({ busy: true, problem: null });
    try {
      const late = await send([{ id, was: open.text, text }]);
      goOn(late > 0 ? { busy: false, problem: { text: "" } } : null);
    } catch (e) {
      goOn({ busy: false, problem: { text: apiMessage(toApiFailure(e)) } });
    }
    onChanged();
  }

  async function replaceAll() {
    if (!replacing || replacing.busy) return;
    const { parts, tooLong } = replacements(lines, search, replacing.typed.trim());
    let [done, left] = [0, tooLong];
    setReplacing({ ...replacing, busy: true, problem: null });
    try {
      for (const part of parts) {
        const late = await send(part);
        done += part.length - late;
        left += late;
      }
      setReplacing(null);
      const { replace } = transcriptText;
      say((done > 0 ? replace.done(done) : "") + (left > 0 ? replace.notDone(left) : ""));
    } catch (e) {
      // Those that were corrected before are not found any more, and the rest can be tried again.
      setReplacing((now) => now && { ...now, busy: false, problem: apiMessage(toApiFailure(e)) });
    }
    onChanged();
  }

  const actions: LinesActions = {
    onSearch: find,
    onAround(id: LineId) {
      find("");
      setNear({ id });
    },
    onCorrect(id: LineId) {
      const line = lines.find((one) => one.id === id);
      if (!line || isUnsaved()) return;
      const { start_ms, participant_id, text } = line;
      setReplacing(null);
      setCorrecting({ id, start_ms, participant_id, was: text, typed: text, busy: false, problem: null });
    },
    onType: (typed: string) => setCorrecting((now) => now && { ...now, typed }),
    onSave: () => void save(),
    onGiveUp: () => setCorrecting(null),
    onReplace() {
      if (isUnsaved()) return;
      setCorrecting(null);
      setReplacing({ typed: "", busy: false, problem: null });
    },
    onReplaceBy: (typed: string) => setReplacing((now) => now && { ...now, typed }),
    onReplaceAll: () => void replaceAll(),
    onNotReplace: () => setReplacing(null),
  };

  useEscape(() => {
    if (correcting) actions.onGiveUp();
    else if (replacing) actions.onNotReplace();
    else if (search) find("");
    else return false;
    return true;
  });

  return { search, correcting: open ? correcting : null, replacing, near, actions };
}

/** The same line. Another transcript in place of this one can have a line of the same number. */
const lineOf = (lines: TranscriptLine[], { id, start_ms, participant_id }: Correcting) =>
  lines.find((line) => line.id === id && line.start_ms === start_ms && line.participant_id === participant_id);

/**
 * Calls `take` for each Escape that no menu and no dialog has a use for. If it has done something, nobody else hears of
 * that one, such as the side panel of a call, which would close.
 */
function useEscape(take: () => boolean) {
  const latest = useRef(take);
  latest.current = take;
  useEffect(() => {
    const press = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || isComposing(event) || event.defaultPrevented) return;
      if (document.querySelector("dialog[open], [role=menu]")) return;
      if (latest.current()) event.preventDefault();
    };
    document.addEventListener("keydown", press, true);
    return () => document.removeEventListener("keydown", press, true);
  }, []);
}
