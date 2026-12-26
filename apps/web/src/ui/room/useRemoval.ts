import { useState } from "react";
import { removePerson, toApiFailure } from "../../api";
import type { GuestEntry, RoomId } from "../../generated/protocol";
import { apiMessage, removalText } from "../../logic/messages";
import type { Person } from "../../media";
import { useSay } from "../parts/Toast";
import type { Remove } from "./room";

type Question = { person: Person; busy: boolean; problem: string | null };

/** Takes somebody out of the call, after a question. */
export function useRemoval(roomId: RoomId, others: Person[], guestEntry: GuestEntry): Remove & { close: () => void } {
  const say = useSay();
  const [question, setQuestion] = useState<Question | null>(null);

  async function takeOut({ id, name }: Person, alsoAsk: boolean) {
    setQuestion((open) => open && { ...open, busy: true, problem: null });
    try {
      await removePerson(roomId, { participant_id: id, guest_entry: alsoAsk ? "ask" : null });
      setQuestion(null);
      say(alsoAsk ? removalText.doneAndAsking(name) : removalText.done(name));
    } catch (e) {
      // For instance because they have become a co-host meanwhile.
      const problem = apiMessage(toApiFailure(e));
      setQuestion((open) => open && { ...open, busy: false, problem });
    }
  }

  return {
    onAsk: (person) => setQuestion({ person, busy: false, problem: null }),
    question: question && {
      ...question,
      // What it means depends on their role of this moment.
      person: others.find(({ id }) => id === question.person.id) ?? question.person,
      guestEntry,
      onConfirm: (alsoAsk) => void takeOut(question.person, alsoAsk),
      onCancel: () => setQuestion(null),
    },
    close: () => setQuestion(null),
  };
}
