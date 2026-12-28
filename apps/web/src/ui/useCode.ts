import { useEffect, useRef, useState } from "react";
import { sendCodeAgain, toApiFailure, type ApiFailure } from "../api";
import type { ProofToken } from "../generated/protocol";
import { apiMessage, codeText } from "../logic/messages";
import { codeIn, pauseLeft } from "../logic/proof";
import type { CodeState } from "./parts/CodeForm";

type Options = {
  proof: ProofToken;
  /** When the last mail went out. */
  sentAt: number;
  /** Another one has gone out just now. Whoever keeps that gives it back as `sentAt`. */
  onSent: (at: number) => void;
  /** Sends the digits to the server, and throws what `api.ts` throws. */
  check: (code: string) => Promise<unknown>;
  /** The address is proven. */
  onProven: () => void;
  /** This proof is over. The first step comes again, with `codeText.tooLate`. */
  onTooLate: () => void;
  toFailure?: (error: unknown) => ApiFailure;
  /** The sentence for what the server has refused. */
  explain?: (failure: ApiFailure) => string;
};

/**
 * The step with the code from the mail, for `CodeForm`. It belongs into a component that is there for this step only:
 * once that has gone, no answer changes anything any more.
 */
export function useCode({ proof, sentAt, onSent, check, onProven, onTooLate, ...options }: Options): CodeState {
  const { toFailure = toApiFailure, explain = apiMessage } = options;
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<CodeState["problem"]>(null);
  const [sentAgain, setSentAgain] = useState(false);
  const pausing = usePause(sentAt);

  const isOpen = useRef(false);
  useEffect(() => {
    isOpen.current = true;
    return () => void (isOpen.current = false);
  }, []);

  function refused(error: unknown) {
    const failure = toFailure(error);
    if (!isOpen.current) return;
    if (failure.kind === "api" && failure.code === "not_found") return onTooLate();
    setProblem({ text: explain(failure) });
  }

  async function send() {
    setSentAgain(false);
    setProblem(null);
    const digits = codeIn(code);
    if (!digits) return setProblem({ text: codeText.notEightDigits });
    setBusy(true);
    try {
      await check(digits);
      if (isOpen.current) onProven();
    } catch (error) {
      refused(error);
    }
    setBusy(false);
  }

  async function again() {
    setSentAgain(false);
    setProblem(null);
    setSending(true);
    try {
      await sendCodeAgain(proof);
      if (isOpen.current) {
        onSent(Date.now());
        setCode("");
        setSentAgain(true);
      }
    } catch (error) {
      const failure = toFailure(error);
      // The right code was sent already, and its answer got lost on the way or came to another tab.
      if (isOpen.current && failure.kind === "api" && failure.code === "conflict") onProven();
      else refused(error);
    }
    setSending(false);
  }

  return {
    code,
    onCode: setCode,
    busy,
    problem,
    sentAgain,
    mayAgain: !pausing && !sending && !busy,
    onAgain: () => void again(),
    onSend: () => void send(),
  };
}

/** True for a minute after each mail. */
function usePause(sentAt: number): boolean {
  const [pausing, setPausing] = useState(() => pauseLeft(sentAt, Date.now()) > 0);
  useEffect(() => {
    const left = pauseLeft(sentAt, Date.now());
    setPausing(left > 0);
    if (left === 0) return;
    const timer = setTimeout(() => setPausing(false), left);
    return () => clearTimeout(timer);
  }, [sentAt]);
  return pausing;
}
