import { useEffect, useState } from "react";
import type { JoinResponse } from "../generated/protocol";
import { awayTooLong } from "../logic/messages";
import type { CallSession, MediaFailure } from "../media";
import { forgetStay, readStay, remember, saveStay, wasAwayTooLong, type Choices, type Stay } from "../stay";
import { Ended, type Ending } from "./ended/Ended";
import { PrejoinPage } from "./prejoin/PrejoinPage";
import { Returning } from "./prejoin/Returning";
import { RoomPage } from "./room/RoomPage";

type Phase =
  | {
      kind: "prejoin";
      problem: string | null;
      /** They have joined already, and first have to read that the call is recorded. */
      joined?: Stay;
    }
  /** Coming back as the participant this tab was. */
  | { kind: "returning"; stay: Stay }
  | {
      kind: "call";
      join: JoinResponse;
      session: CallSession;
      cameraAtJoin: Promise<MediaFailure | null>;
      joinedAt: number;
    }
  | { kind: "ended"; join: JoinResponse; ending: Ending };

const prejoin = (problem: string | null = null): Phase => ({ kind: "prejoin", problem });

/** What happens to somebody with an invite, from one screen to the next. Each screen has its own folder. */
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

  function showCall(join: JoinResponse, session: CallSession, stay: Stay) {
    // Not awaited: the person is in the room from here on and needs its controls and its recording
    // notice, however long the browser's permission prompt stays unanswered.
    setPhase({ kind: "call", join, session, cameraAtJoin: turnOn(session, stay), joinedAt: stay.joinedAt });
  }

  function ended(join: JoinResponse, ending: Ending) {
    const { reason } = ending;
    // Leaving by the button has forgotten the stay already. A page that is being left ends with
    // "left" too, and has to keep it for the reload.
    if (reason === "duplicate" || reason === "removed" || reason === "room_closed") forgetStay();
    setPhase((reason === "lost" && comeBack()) || { kind: "ended", join, ending });
  }

  switch (phase.kind) {
    case "prejoin":
      return (
        <PrejoinPage invite={invite} problem={phase.problem} joined={phase.joined ?? null} onJoined={showCall} />
      );
    case "returning":
      return (
        <Returning
          stay={phase.stay}
          onBack={(join, session) => {
            saveStay({ ...phase.stay, hasBeenIn: true });
            showCall(join, session, phase.stay);
          }}
          onRecorded={() => setPhase({ kind: "prejoin", problem: null, joined: phase.stay })}
          onGiveUp={(problem) => {
            forgetStay();
            setPhase(prejoin(problem));
          }}
        />
      );
    case "call":
      return (
        <RoomPage
          join={phase.join}
          session={phase.session}
          cameraAtJoin={phase.cameraAtJoin}
          joinedAt={phase.joinedAt}
          onEnded={(ending) => ended(phase.join, ending)}
        />
      );
    case "ended":
      return (
        <Ended join={phase.join} ending={phase.ending} onRejoin={() => setPhase(comeBack() ?? prejoin())} />
      );
  }
}

/**
 * Turns on what was asked for and says what is wrong with the camera. Neither waits for the other, because the
 * browser may ask the person about each. The session itself goes on telling about the microphone.
 */
async function turnOn(session: CallSession, { microphone, camera }: Choices): Promise<MediaFailure | null> {
  session.setMicrophone(microphone);
  const failure = camera ? await session.setCamera(true) : null;
  // After a reload nobody has pressed anything yet. Some browsers let a page play once it records.
  await session.startAudio();
  return failure;
}
