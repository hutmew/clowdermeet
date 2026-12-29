// What the host and co-hosts can pass on during the call: the way in, and the recordings.
import { useEffect, useState } from "react";
import { getMeeting, setRecordingAccess, toApiFailure } from "../../api";
import type { JoinResponse, RecordingAccess, Role } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { useCopyLink } from "../useCopyLink";
import type { Access, GuestLink } from "./room";

type Tell = (problem: string | null) => void;

export function useGuestLink({ room_id }: JoinResponse, tell: Tell): GuestLink & { forget: () => void } {
  const copyLink = useCopyLink();
  const [byHand, setByHand] = useState<string | null>(null);

  async function copy() {
    tell(null);
    // Safari lets a page write to the clipboard only right after a press, and asking the server takes longer than
    // that. So the second press takes the link that is shown.
    if (byHand && (await copyLink(byHand))) return setByHand(null);
    try {
      // Asked for each time, because the host or a co-host may have replaced it.
      const { url } = await getMeeting(room_id);
      setByHand((await copyLink(url)) ? null : url);
    } catch (e) {
      tell(apiMessage(toApiFailure(e)));
    }
  }

  return { onCopy: () => void copy(), byHand, forget: () => setByHand(null) };
}

/** A co-host only reads it. */
export function useAccess({ room_id }: JoinResponse, role: Role, access: RecordingAccess, tell: Tell): Access {
  // Shown as chosen until the room says so too.
  const [chosen, setChosen] = useState<RecordingAccess | null>(null);
  useEffect(() => setChosen(null), [access]);

  async function choose(next: RecordingAccess) {
    setChosen(next);
    tell(null);
    try {
      await setRecordingAccess(room_id, next);
    } catch (e) {
      setChosen(null);
      tell(apiMessage(toApiFailure(e)));
    }
  }

  const onChange = role === "host" ? (next: RecordingAccess) => void choose(next) : undefined;
  return { room: room_id, value: chosen ?? access, onChange };
}
