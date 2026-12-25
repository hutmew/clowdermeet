import { useEffect, useRef, useState } from "react";
import { rejoinRoom, toApiFailure } from "../../api";
import type { JoinResponse } from "../../generated/protocol";
import { apiMessage, awayTooLong, connectMessage } from "../../logic/messages";
import { CallSession, connectFailure } from "../../media";
import { claim, readStay, type Stay } from "../../stay";
import { ReturningView } from "./ReturningView";

type Props = {
  stay: Stay;
  onBack: (join: JoinResponse, session: CallSession) => void;
  onGiveUp: (error: string | null) => void;
};

/** Tries until it works, or until there is no point. */
export function Returning({ stay, onBack, onGiveUp }: Props) {
  const [problem, setProblem] = useState<string | null>(null);
  const done = useRef({ onBack, onGiveUp });
  done.current = { onBack, onGiveUp };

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
          if (failure.kind === "api" && ["unauthorized", "forbidden", "not_found"].includes(failure.code)) {
            if (!cancelled) done.current.onGiveUp(apiMessage(failure));
            return;
          }
          setProblem(apiMessage(failure));
          await wait();
          continue;
        }
        if (cancelled) return;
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
