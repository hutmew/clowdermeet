// What the host and co-hosts can pass on during the call: the way in, and the recordings.
import { useEffect, useRef, useState } from "react";
import { createGuestInvite, setRecordingAccess, toApiFailure } from "../../api";
import type { JoinResponse, RecordingAccess } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { useSay } from "../parts/Toast";
import type { Access, GuestLink } from "./room";

type Tell = (problem: string | null) => void;

export function useGuestLink({ role, room_id, session_token }: JoinResponse, tell: Tell): GuestLink | undefined {
  const say = useSay();
  // Kept, so that pressing again does not make yet another link. Safari also lets a page write to the
  // clipboard only right after a press, which the second one then is.
  const link = useRef<string>(null);
  const [byHand, setByHand] = useState<string | null>(null);

  async function copy() {
    tell(null);
    try {
      const url = (link.current ??= (await createGuestInvite(room_id, session_token)).url);
      try {
        await navigator.clipboard.writeText(url);
        setByHand(null);
        say("リンクをコピーしました");
      } catch {
        setByHand(url);
        say("選択したリンクを手動でコピーしてください。");
      }
    } catch (e) {
      tell(apiMessage(toApiFailure(e)));
    }
  }

  return role === "guest" ? undefined : { onCopy: () => void copy(), byHand };
}

export function useAccess(
  { role, room_id, session_token }: JoinResponse,
  access: RecordingAccess,
  tell: Tell,
): Access | undefined {
  // Shown as chosen until the room says so too.
  const [chosen, setChosen] = useState<RecordingAccess | null>(null);
  useEffect(() => setChosen(null), [access]);

  async function choose(next: RecordingAccess) {
    setChosen(next);
    tell(null);
    try {
      await setRecordingAccess(room_id, session_token, next);
    } catch (e) {
      setChosen(null);
      tell(apiMessage(toApiFailure(e)));
    }
  }

  if (role === "guest") return undefined;
  return { value: chosen ?? access, onChange: role === "host" ? (next) => void choose(next) : undefined };
}
