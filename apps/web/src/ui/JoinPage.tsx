import { useEffect, useRef, useState } from "react";
import { joinRoom, rejoinRoom, toApiFailure } from "../api";
import type { JoinResponse } from "../generated/protocol";
import { apiMessage, connectMessage, endMessage, mediaMessage } from "../logic/messages";
import { CallSession, connectFailure, type EndReason } from "../media";
import {
  claim,
  forgetStay,
  readStay,
  remember,
  saveStay,
  wasAwayTooLong,
  type Choices,
  type Stay,
} from "../stay";
import { CallView } from "./CallView";
import { useFocusOnMount } from "./hooks";
import { Prejoin } from "./Prejoin";
import { Recordings } from "./Recordings";

export type JoinChoices = Choices & { displayName: string };

type Phase =
  | { kind: "prejoin"; joining: boolean; error: string | null }
  /** Coming back as the participant this tab was. */
  | { kind: "returning"; stay: Stay }
  | { kind: "call"; join: JoinResponse; session: CallSession; joinProblems: Promise<string[]> }
  | { kind: "ended"; join: JoinResponse; reason: EndReason };

const prejoin = (error: string | null = null): Phase => ({ kind: "prejoin", joining: false, error });
const awayTooLong = "長い間接続できませんでした。もう一度参加してください。";

export function JoinPage({ invite }: { invite: string }) {
  const comeBack = (): Phase | null => {
    const stay = readStay(invite);
    return stay && { kind: "returning", stay };
  };
  const [phase, setPhase] = useState<Phase>(() => comeBack() ?? prejoin());

  const session = phase.kind === "call" ? phase.session : null;
  useEffect(() => {
    if (!session) return;
    const check = () => {
      // Whoever is being connected again is away.
      if (session.getSnapshot().status.kind !== "connected") return;
      if (!wasAwayTooLong()) return remember({});
      forgetStay();
      void session.leave();
      setPhase(prejoin(awayTooLong));
    };
    const timer = setInterval(check, 10_000);
    const unsubscribe = session.subscribe(check);
    return () => {
      clearInterval(timer);
      unsubscribe();
    };
  }, [session]);

  function showCall(join: JoinResponse, session: CallSession, choices: Choices) {
    // Not awaited: the person is in the room from here on and needs its controls and its recording
    // notice, however long the browser's permission prompt stays unanswered.
    setPhase({ kind: "call", join, session, joinProblems: turnOn(session, choices) });
  }

  async function enter({ displayName, ...choices }: JoinChoices) {
    setPhase({ kind: "prejoin", joining: true, error: null });

    let join: JoinResponse;
    try {
      join = await joinRoom(invite, { display_name: displayName });
    } catch (e) {
      return setPhase(prejoin(apiMessage(toApiFailure(e))));
    }

    const session = new CallSession(choices.devices);
    try {
      await session.connect(join.livekit_url, join.livekit_token);
    } catch (e) {
      return setPhase(prejoin(connectMessage(connectFailure(e))));
    }

    void claim(join.participant_id);
    saveStay({
      ...choices,
      invite,
      roomId: join.room_id,
      participantId: join.participant_id,
      session: join.session_token,
    });
    showCall(join, session, choices);
  }

  function ended(join: JoinResponse, reason: EndReason) {
    // Leaving by the button has forgotten the stay already. A page that is being left ends with
    // "left" too, and has to keep it for the reload.
    if (reason === "duplicate" || reason === "removed" || reason === "room_closed") forgetStay();
    setPhase((reason === "lost" && comeBack()) || { kind: "ended", join, reason });
  }

  switch (phase.kind) {
    case "prejoin":
      return <Prejoin invite={invite} joining={phase.joining} error={phase.error} onJoin={enter} />;
    case "returning":
      return (
        <Returning
          stay={phase.stay}
          onBack={(join, session) => {
            saveStay(phase.stay);
            showCall(join, session, phase.stay);
          }}
          onGiveUp={(error) => {
            forgetStay();
            setPhase(prejoin(error));
          }}
        />
      );
    case "call":
      return (
        <CallView
          join={phase.join}
          session={phase.session}
          joinProblems={phase.joinProblems}
          onEnded={(reason) => ended(phase.join, reason)}
        />
      );
    case "ended":
      return (
        <Ended join={phase.join} reason={phase.reason} onRejoin={() => setPhase(comeBack() ?? prejoin())} />
      );
  }
}

/** Turns on what was asked for and says what could not be. */
async function turnOn(session: CallSession, choices: Choices): Promise<string[]> {
  const problems: string[] = [];
  if (choices.microphone) {
    const failure = await session.setMicrophone(true);
    if (failure) problems.push(mediaMessage("microphone", failure));
  }
  if (choices.camera) {
    const failure = await session.setCamera(true);
    if (failure) problems.push(mediaMessage("camera", failure));
  }
  // After a reload nobody has pressed anything yet. Some browsers let a page play once it records.
  await session.startAudio();
  return problems;
}

type ReturningProps = {
  stay: Stay;
  onBack: (join: JoinResponse, session: CallSession) => void;
  onGiveUp: (error: string | null) => void;
};

/** Tries until it works, or until there is no point. */
function Returning({ stay, onBack, onGiveUp }: ReturningProps) {
  const [problem, setProblem] = useState<string | null>(null);
  const heading = useFocusOnMount<HTMLHeadingElement>();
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

  return (
    <main className="page">
      <h1 ref={heading} tabIndex={-1}>
        ミーティングに戻っています
      </h1>
      <p role="status">{problem ? `${problem} 自動でもう一度試します。` : "接続しています"}</p>
      <button type="button" onClick={() => onGiveUp(null)}>
        戻るのをやめる
      </button>
    </main>
  );
}

function Ended({ join, reason, onRejoin }: { join: JoinResponse; reason: EndReason; onRejoin: () => void }) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <main className="page">
      <h1 ref={heading} tabIndex={-1}>
        {endMessage(reason)}
      </h1>
      <button type="button" className="primary" onClick={onRejoin}>
        もう一度参加する
      </button>
      <Recordings roomId={join.room_id} session={join.session_token} role={join.role} />
    </main>
  );
}
