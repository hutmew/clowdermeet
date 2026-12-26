import { useState } from "react";
import type { GuestEntry } from "../../generated/protocol";
import { removalText } from "../../logic/messages";
import type { Person } from "../../media";
import { Question } from "../parts/Question";
import { Tick } from "../parts/Tick";
import { focusLists } from "./panel/focus";

export type RemoveDialogProps = {
  /** Whom it is about. Somebody who is invited also comes off the list. */
  person: Pick<Person, "name" | "role">;
  /** Of the meeting now. It decides whether they can come back. */
  guestEntry: GuestEntry;
  busy: boolean;
  problem: string | null;
  /** `alsoAsk`: from now on guests have to ask. Only with `open` is there a box for it, otherwise it is false. */
  onConfirm: (alsoAsk: boolean) => void;
  onCancel: () => void;
};

/** Asks before somebody is taken out of the call. */
export function RemoveDialog({ person, guestEntry, onConfirm, ...question }: RemoveDialogProps) {
  // Ticked, because without it they are back a moment later.
  const [alsoAsk, setAlsoAsk] = useState(true);
  const open = guestEntry === "open";
  return (
    <Question
      title={removalText.question(person.name)}
      confirm="退出させる"
      onConfirm={() => onConfirm(open && alsoAsk)}
      // They may be gone from the list before the question is, and with them the button that has opened it.
      onLostFocus={focusLists}
      {...question}
    >
      <p>{removalText.effect[guestEntry]}</p>
      {open && (
        <div>
          <Tick checked={alsoAsk} onChange={setAlsoAsk} hint={removalText.askFromNowOnHint}>
            {removalText.askFromNowOn}
          </Tick>
        </div>
      )}
      {(person.role === "invited" || person.role === "co_host") && <p>{removalText.alsoOffTheList}</p>}
    </Question>
  );
}
