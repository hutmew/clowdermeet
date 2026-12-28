import { useCallback, useEffect, useRef, useState } from "react";
import { getTranscript, makeTranscript, toApiFailure } from "../../api";
import type { RecordingSummary, RoomId, SessionToken, TextServices } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { termsIn, termsProblem } from "../../logic/transcript";
import { AskView } from "./AskView";
import { whyRefused } from "./refused";

export type AskProps = {
  roomId: RoomId;
  session?: SessionToken;
  recording: RecordingSummary;
  /** Those that the dialog names, and that the server compares with its own. */
  services: TextServices;
  /** In place of a transcript that is there. */
  replaces?: boolean;
  /** `begun` if a transcript is being made now, by this person or by somebody else. */
  onClose: (begun: boolean) => void;
  /** See Dialog. */
  onLostFocus?: () => void;
};

/** The dialog before a transcript is made, from the list of recordings and from the transcript. */
export function Ask({ roomId, session, recording, services, replaces = false, onClose, onLostFocus }: AskProps) {
  // What it names changes only together with a word about that. The list may know of other services earlier.
  const [shown, setShown] = useState({ services, texts: recording.texts });
  const [terms, setTerms] = useState<string | null>(null);
  /** Nobody is told that something is wrong with them before that. */
  const [tried, setTried] = useState<object | null>(null);
  const [summary, setSummary] = useState(true);
  const [state, setState] = useState<{ busy: boolean; problem: string | null }>({ busy: false, problem: null });
  /** By somebody else. */
  const [isBegun, setBegun] = useState(false);
  /** Whether one was there when the dialog was opened, also one that has failed. */
  const isThere = useRef(recording.texts.transcript.status !== "none").current;
  const { id } = recording;

  const read = useCallback(() => getTranscript(roomId, id, session), [roomId, id, session]);
  const loadTerms = useCallback(async () => {
    setState({ busy: true, problem: null });
    try {
      const { terms: kept } = await read();
      setTerms((typed) => typed ?? kept.join("\n"));
      setState({ busy: false, problem: null });
    } catch (e) {
      setState({ busy: false, problem: apiMessage(toApiFailure(e)) });
    }
  }, [read]);
  useEffect(() => void loadTerms(), [loadTerms]);

  async function send() {
    if (state.busy || isBegun) return;
    // The meeting would forget those that it has kept.
    if (terms === null) return loadTerms();
    if (termsProblem(terms)) return setTried({});
    setState({ busy: true, problem: null });
    const body = {
      terms: termsIn(terms),
      summary: summary && shown.services.summary !== null,
      replace: isThere,
      shown: shown.services,
    };
    try {
      await makeTranscript(roomId, id, body, session);
      onClose(true);
    } catch (e) {
      const why = await whyRefused(e, shown.services, isThere ? "again" : "first", read);
      const { now } = why;
      if (now?.text_services) setShown({ services: now.text_services, texts: now.recording.texts });
      setBegun(why.isBegun ?? false);
      setState({ busy: false, problem: why.text });
    }
  }

  return (
    <AskView
      {...shown}
      replaces={replaces}
      terms={terms}
      onTerms={setTerms}
      wrong={tried && terms !== null ? termsProblem(terms) : null}
      tried={tried}
      summary={summary}
      onSummary={setSummary}
      busy={state.busy || isBegun}
      problem={state.problem}
      onSubmit={() => void send()}
      onClose={() => onClose(isBegun)}
      onLostFocus={onLostFocus}
    />
  );
}
