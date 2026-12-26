import { useEffect, useRef, useState } from "react";
import { rejoinRoom, toApiFailure } from "../../api";
import type { ErrorCode, JoinResponse } from "../../generated/protocol";
import { apiMessage, awayTooLong, connectMessage } from "../../logic/messages";
import { isActive } from "../../logic/recording";
import { CallSession, connectFailure } from "../../media";
import { claim, readStay, type Stay } from "../../stay";
import { ReturningView } from "./ReturningView";

/** Asking again would bring the same answer. */
const isFinal: Partial<Record<ErrorCode, true>> = {
  unauthorized: true,
  forbidden: true,
  not_found: true,
  must_ask: true,
  entry_closed: true,
};

type Props = {
  stay: Stay;
  onBack: (join: JoinResponse, session: CallSession) => void;
  /** They have never been in the call, and it is recorded now. That needs a press. */
  onRecorded: () => void;
  onGiveUp: (error: string | null) => void;
};

/** Tries until it works, or until there is no point. */
export function Returning({ stay, onBack, onRecorded, onGiveUp }: Props) {
  const [problem, setProblem] = useState<string | null>(null);
  const done = useRef({ onBack, onRecorded, onGiveUp });
  done.current = { onBack, onRecorded, onGiveUp };

  useEffect(() => {
    let cancelled = false;
    const wait = () => new Promise((resume) => setTimeout(resume, 3000));
    void (async () => {
      // Another tab is this participant: this one is a copy of it.
      if (!(await claim(stay.participantId))) {
        if (!cancelled) done.current.onGiveUp(null);
        return;
      }
      while (!cancelled) {
        if (!readStay(stay.invite)) {
          return done.current.onGiveUp(awayTooLong);
        }
        let join: JoinResponse;
        try {
          join = await rejoinRoom(stay.roomId, stay.session);
        } catch (e) {
          const failure = toApiFailure(e);
          if (failure.kind === "api" && isFinal[failure.code]) {
            // Away for so long that guest entry decides again. The page before the call says how that stands.
            const isTold = failure.code === "must_ask" || failure.code === "entry_closed";
            if (!cancelled) done.current.onGiveUp(isTold ? null : apiMessage(failure));
            return;
          }
          setProblem(apiMessage(failure));
          await wait();
          continue;
        }
        if (cancelled) return;
        if (!stay.hasBeenIn && isActive(join.recording)) return done.current.onRecorded();
        const session = new CallSession(stay.devices);
        try {
          await session.connect(join.livekit_url, join.livekit_token);
        } catch (e) {
          setProblem(connectMessage(connectFailure(e)));
          await wait();
          continue;
        }
        if (cancelled) return void session.leave();
        return done.current.onBack(join, session);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [stay]);

  return <ReturningView problem={problem} onGiveUp={() => onGiveUp(null)} />;
}
