import { useEffect, useState } from "react";
import { joinRoom, serverNow, toApiFailure } from "../api";
import type { JoinResponse } from "../generated/protocol";
import { apiMessage, awayTooLong, connectMessage } from "../logic/messages";
import { CallSession, connectFailure, type EndReason, type MediaFailure } from "../media";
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
import { Ended } from "./ended/Ended";
import { PrejoinPage } from "./prejoin/PrejoinPage";
import { Returning } from "./prejoin/Returning";
import { RoomPage } from "./room/RoomPage";

type Phase =
  | { kind: "prejoin"; joining: boolean; error: string | null }
  /** Coming back as the participant this tab was. */
  | { kind: "returning"; stay: Stay }
  | {
      kind: "call";
      join: JoinResponse;
      session: CallSession;
      cameraAtJoin: Promise<MediaFailure | null>;
      joinedAt: number;
    }
  | { kind: "ended"; join: JoinResponse; reason: EndReason };

const prejoin = (error: string | null = null): Phase => ({ kind: "prejoin", joining: false, error });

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

  function showCall(join: JoinResponse, session: CallSession, { joinedAt, ...choices }: Choices & { joinedAt: number }) {
    // Not awaited: the person is in the room from here on and needs its controls and its recording
    // notice, however long the browser's permission prompt stays unanswered.
    setPhase({ kind: "call", join, session, cameraAtJoin: turnOn(session, choices), joinedAt });
  }

  async function enter(displayName: string, chosen: () => Choices) {
    setPhase({ kind: "prejoin", joining: true, error: null });

    let join: JoinResponse;
    try {
      join = await joinRoom(invite, { display_name: displayName });
    } catch (e) {
      return setPhase(prejoin(apiMessage(toApiFailure(e))));
    }

    const { devices } = chosen();
    const session = new CallSession(devices);
    try {
      await session.connect(join.livekit_url, join.livekit_token);
    } catch (e) {
      return setPhase(prejoin(connectMessage(connectFailure(e))));
    }

    // Somebody may have muted themselves while it was connecting.
    const choices = { ...chosen(), devices, joinedAt: serverNow() };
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
      return <PrejoinPage invite={invite} joining={phase.joining} error={phase.error} onJoin={enter} />;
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
        <RoomPage
          join={phase.join}
          session={phase.session}
          cameraAtJoin={phase.cameraAtJoin}
          joinedAt={phase.joinedAt}
          onEnded={(reason) => ended(phase.join, reason)}
        />
      );
    case "ended":
      return (
        <Ended join={phase.join} reason={phase.reason} onRejoin={() => setPhase(comeBack() ?? prejoin())} />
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
