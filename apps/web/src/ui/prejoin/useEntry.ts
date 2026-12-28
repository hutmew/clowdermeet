// The way from a link into the call: what the meeting takes to come in, asking for it, waiting, and joining.
import { useEffect, useReducer, useRef, useState } from "react";
import {
  askToComeIn,
  checkEntryRequest,
  codeOf,
  getInvite,
  joinRoom,
  rejoinRoom,
  serverNow,
  toApiFailure,
  withdrawEntryRequest,
  type ApiFailure,
} from "../../api";
import type { InviteInfo, JoinResponse } from "../../generated/protocol";
import { apiMessage, connectMessage } from "../../logic/messages";
import { isActive } from "../../logic/recording";
import { toldSentence } from "../../logic/transcript";
import { CallSession, connectFailure } from "../../media";
import {
  claim,
  forgetRequest,
  forgetStay,
  keepRequest,
  readRequest,
  remember,
  saveStay,
  type Asked,
  type Choices,
  type Stay,
} from "../../stay";
import { usePolling, useSeenAgain } from "../hooks";
import type { Asking } from "./PrejoinView";

const inviteEveryMs = 4000;
/** The server takes a request away of which it has not heard for 2 minutes. */
const checkEveryMs = 3000;
/** Without an answer for this long, the page says what else there is to do. */
const lateAfterMs = 3 * 60_000;
const pauseAfterRefusalMs = 60_000;

/** What the link leads to. */
export type Invitation =
  | { kind: "checking" }
  | { kind: "ready"; info: InviteInfo }
  | { kind: "failed"; failure: ApiFailure };

/** How far somebody is. Every change makes a new one, so an answer to a question that was asked before it is known. */
type Step =
  /** They can join, or ask. `again` is why they have to ask once more. */
  | { kind: "door"; again: "ended" | "full" | null }
  /** `at` is on this computer's clock. */
  | { kind: "refused"; at: number }
  | { kind: "sending" }
  | { kind: "waiting"; asked: Asked; offline: boolean }
  | { kind: "let_in"; asked: Asked; recording: boolean }
  /** They have joined, and the media server did not answer. The request is used up, and the session lets them in. */
  | { kind: "joined"; stay: Stay; recording: boolean };

const door: Step = { kind: "door", again: null };

type Now = {
  step: Step;
  /** Joining is on its way. Then nothing else is asked for. */
  joining: boolean;
  /** Why the last try did not work. */
  problem: string | null;
};

type Joined = (join: JoinResponse, session: CallSession, stay: Stay) => void;

/**
 * `problem` is what has brought somebody back to this page. `joined` is for whoever has joined already, has never been
 * in the call, and has not read yet that it is recorded.
 */
export function useEntry(invite: string, problem: string | null, joined: Stay | null, onJoined: Joined) {
  const [asked] = useState(() => (joined ? null : readRequest(invite)));
  const kept = joined ?? asked;
  const [invitation, setInvitation] = useState<Invitation>({ kind: "checking" });
  /** Null until somebody types one. Then it is the name of the account. */
  const [typed, setTyped] = useState<string | null>(kept && kept.name);
  const [choices, setChoices] = useState<Choices>(() =>
    kept
      ? { microphone: kept.microphone, camera: kept.camera, devices: kept.devices }
      : { microphone: true, camera: false, devices: {} },
  );
  const info = invitation.kind === "ready" ? invitation.info : null;
  const name = typed ?? info?.logged_in_as ?? "";

  // What happens after a press and what the server answers have to see each other's changes at once, and not only when
  // the page is drawn again.
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const current = useRef<Now>({
    step:
      (joined && { kind: "joined", stay: joined, recording: true }) ||
      (asked && { kind: "waiting", asked, offline: false }) ||
      door,
    joining: false,
    problem,
  });
  function go(change: Partial<Now>) {
    current.current = { ...current.current, ...change };
    redraw();
  }
  const { step, joining } = current.current;
  /** What the page says about it. Null as long as it does not know. */
  let recording = info?.recording_active ?? null;
  if (step.kind === "let_in") recording = step.recording;
  // That there is none was true when they joined. Nobody who would have to ask is told when one begins.
  if (step.kind === "joined" && info?.entry !== "open") recording = step.recording || null;
  /** Where what is recorded may go. Null as long as nothing is, or if it goes nowhere. */
  const told = recording ? toldSentence(info?.text_services ?? null) : null;
  const latest = useRef({ name, choices, recording });
  latest.current = { name, choices, recording };

  const [round, setRound] = useState(0);
  /** While somebody waits, the server is asked about the link only if something about it may be different. */
  const inviteIsOld = useRef(true);
  function askNow() {
    inviteIsOld.current = true;
    setRound((n) => n + 1);
  }

  const asks = step.kind === "waiting" || step.kind === "let_in";
  usePolling(
    async () => {
      const { step, joining } = current.current;
      if (joining || step.kind === "sending") return;
      const waits = step.kind === "waiting" || step.kind === "let_in";
      if (!waits || inviteIsOld.current) await readInvite();
      if (waits) await check(step);
    },
    asks ? checkEveryMs : inviteEveryMs,
    `${asks} ${round}`,
  );
  // A browser hardly lets a hidden page ask.
  useSeenAgain(askNow);

  // Whoever reloads the page finds what they have switched on and off since they asked or joined.
  useEffect(() => {
    const { step } = current.current;
    if (step.kind === "waiting" || step.kind === "let_in") keepRequest({ ...step.asked, ...choices });
    if (step.kind === "joined") remember(choices);
  }, [choices]);

  const questions = useRef(0);
  async function readInvite() {
    const mine = ++questions.current;
    let next: Invitation;
    try {
      next = { kind: "ready", info: await getInvite(invite) };
    } catch (e) {
      next = { kind: "failed", failure: toApiFailure(e) };
    }
    if (mine !== questions.current) return;
    const { step, joining } = current.current;
    if (next.kind === "ready") {
      inviteIsOld.current = false;
      // Whatever has become of an earlier request does not matter any more.
      const isAtTheDoor = step.kind === "door" || step.kind === "refused";
      if (next.info.entry !== "ask" && !joining && isAtTheDoor && step !== door) go({ step: door });
    }
    // A passing outage must not take away a form the person is filling in.
    setInvitation((old) =>
      old.kind === "ready" && next.kind === "failed" && next.failure.kind === "unreachable" ? old : next,
    );
  }

  /** What another answer has said about the link. The one that is on its way is older. */
  function correct(part: Partial<InviteInfo>) {
    questions.current++;
    setInvitation((old) => (old.kind === "ready" ? { ...old, info: { ...old.info, ...part } } : old));
  }

  /** Whether they have been let in. It is also the sign that they still wait. */
  async function check(step: Extract<Step, { asked: Asked }>) {
    const { asked } = step;
    const isOver = () => current.current.step !== step || current.current.joining;
    let answer;
    try {
      answer = await checkEntryRequest(invite, { request: asked.request });
    } catch (e) {
      if (isOver()) return;
      // The link has been replaced, and the request went with it.
      if (codeOf(toApiFailure(e)) === "not_found") return backToTheDoor(null);
      // Nobody knows whether the request is still there. So they go on as if it were.
      if (step.kind === "waiting" && !step.offline) go({ step: { ...step, offline: true } });
      return;
    }
    if (isOver()) return;
    switch (answer.status) {
      case "waiting":
        if (step.kind === "let_in" || step.offline) go({ step: { kind: "waiting", asked, offline: false } });
        return;
      case "let_in": {
        const recording = answer.recording_active;
        if (step.kind === "let_in" && step.recording === recording) return;
        go({ step: { kind: "let_in", asked, recording } });
        // Nobody comes into a recording without a press, and nobody by themselves who has been asked for one.
        if (step.kind === "waiting" && !recording) await join();
        return;
      }
      case "refused":
        forgetRequest();
        go({ step: { kind: "refused", at: Date.now() } });
        return;
      case "ended":
        return backToTheDoor("ended");
      case "closed":
        correct({ entry: "closed" });
        return backToTheDoor(null);
    }
  }

  function backToTheDoor(again: "ended" | "full" | null, problem: string | null = null) {
    forgetRequest();
    go({ step: { kind: "door", again }, joining: false, problem });
    askNow();
  }

  async function ask() {
    const { step, joining } = current.current;
    if (joining || (step.kind !== "door" && step.kind !== "refused")) return;
    const name = latest.current.name.trim();
    go({ step: { kind: "sending" }, problem: null });
    try {
      const { request } = await askToComeIn(invite, { display_name: name });
      const asked = { ...latest.current.choices, invite, request, name, askedAt: Date.now() };
      keepRequest(asked);
      setTyped(name);
      go({ step: { kind: "waiting", asked, offline: false } });
    } catch (e) {
      const failure = toApiFailure(e);
      const code = codeOf(failure);
      if (code === "waiting_full") return backToTheDoor("full");
      // Nobody has to ask any more, or nobody can, or the link is another one. The page says so by itself.
      const isTold = code === "conflict" || code === "entry_closed" || code === "not_found";
      backToTheDoor(null, isTold ? null : apiMessage(failure));
    }
  }

  async function join() {
    const { step, joining } = current.current;
    if (joining) return;
    go({ joining: true, problem: null });
    const name = latest.current.name.trim();
    // Whoever has changed the name since wants to come in as somebody else.
    const before = step.kind === "joined" && step.stay.name === name ? step.stay : null;
    const request = step.kind === "let_in" ? step.asked.request : null;

    let joined: JoinResponse;
    try {
      joined = before
        ? await rejoinRoom(before.roomId, before.session)
        : await joinRoom(invite, { display_name: name, request });
    } catch (e) {
      const failure = toApiFailure(e);
      const code = codeOf(failure);
      const hasEnded = before && (code === "unauthorized" || code === "forbidden");
      const isTold = code === "must_ask" || code === "entry_closed" || code === "not_found";
      if (!hasEnded && !isTold) return go({ joining: false, problem: apiMessage(failure) });
      if (before) forgetStay();
      // Somebody else has used the request, such as a copy of this tab, or it is too old.
      return backToTheDoor(code === "must_ask" && request ? "ended" : null, isTold ? null : apiMessage(failure));
    }

    forgetRequest();
    const { devices } = latest.current.choices;
    let stay: Stay = {
      ...latest.current.choices,
      invite,
      roomId: joined.room_id,
      participantId: joined.participant_id,
      session: joined.session_token,
      name,
      joinedAt: serverNow(),
      hasBeenIn: false,
    };
    void claim(stay.participantId);
    // Before connecting, so that whoever reloads because that does not work does not have to ask again.
    saveStay(stay);
    const isRecorded = isActive(joined.recording);
    go({ step: { kind: "joined", stay, recording: isRecorded } });
    if (isRecorded && !latest.current.recording) {
      // It has begun since the page was told last. Nobody comes into a recording without having read about it.
      correct({ recording_active: true });
      return go({ joining: false });
    }
    const session = new CallSession(devices);
    try {
      await session.connect(joined.livekit_url, joined.livekit_token);
    } catch (e) {
      return go({ joining: false, problem: connectMessage(connectFailure(e)) });
    }
    // Somebody may have muted themselves while it was connecting.
    stay = { ...stay, ...latest.current.choices, devices, joinedAt: serverNow(), hasBeenIn: true };
    saveStay(stay);
    onJoined(joined, session, stay);
  }

  /** Takes the request back, or does not come in after all. */
  function giveUp() {
    const { step } = current.current;
    if (step.kind === "waiting" || step.kind === "let_in") {
      // If it does not get through, the request ends by itself after 2 minutes.
      withdrawEntryRequest(invite, { request: step.asked.request }).catch(() => {});
    }
    if (step.kind === "joined") forgetStay();
    backToTheDoor(null);
  }

  const isLate = useIsPast(step.kind === "waiting" ? step.asked.askedAt + lateAfterMs : null);
  const mayAskAgain = useIsPast(step.kind === "refused" ? step.at + pauseAfterRefusalMs : null);

  function asking(): Asking | null {
    switch (step.kind) {
      case "waiting":
        return { kind: "waiting", late: isLate, offline: step.offline };
      case "let_in":
        return { kind: "let_in" };
      case "sending":
        return { kind: "sending" };
    }
    if (!info || info.entry === "open") return null;
    switch (step.kind) {
      case "joined":
        return { kind: "let_in" };
      case "refused":
        return { kind: "refused", mayAskAgain };
      case "door":
        return { kind: step.again ?? "ready" };
    }
  }

  const isAtTheDoor = step.kind === "door" || step.kind === "refused";
  return {
    invitation,
    /** Guests cannot come in, and this is one. */
    isClosed: info?.entry === "closed" && isAtTheDoor && !joining,
    name,
    setName: setTyped,
    choices,
    choose: (part: Partial<Choices>) => setChoices((old) => ({ ...old, ...part })),
    asking: asking(),
    recording,
    told,
    joining,
    problem: current.current.problem,
    ask: () => void ask(),
    join: () => void join(),
    giveUp,
    /** After something may have changed, such as the login. */
    askNow,
    /** For a link that did not work. */
    askAgain: () => {
      setInvitation({ kind: "checking" });
      askNow();
    },
  };
}

/**
 * Whether this moment on this computer's clock is over. By the clock and not by a timer, which comes late in a hidden
 * page and stands still while a computer sleeps.
 */
function useIsPast(moment: number | null): boolean {
  const [, look] = useReducer((n: number) => n + 1, 0);
  const isPast = moment !== null && Date.now() >= moment;
  useEffect(() => {
    if (moment === null || isPast) return;
    const timer = setInterval(look, 1000);
    return () => clearInterval(timer);
  }, [moment, isPast]);
  return isPast;
}
