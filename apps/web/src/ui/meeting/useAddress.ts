import { useState } from "react";
import type { InvitedPerson, KnownPerson } from "../../generated/protocol";
import { plainAddress, whyNotInvite, type PeopleToInvite } from "../parts/InvitedPeople";

type Options = {
  invited: InvitedPerson[];
  /** Null as long as nobody has said it. */
  ownEmail: string | null;
  people: PeopleToInvite;
};

/** The field for the address of somebody to invite: in creating a meeting, and in its settings. */
export function useAddress({ people, ...list }: Options) {
  const [typed, setTyped] = useState("");
  const [problem, setProblem] = useState<{ text: string } | null>(null);

  /** Empties the field and says whom to invite. Null if that does not work. Then the field stays and says why. */
  function take(): KnownPerson | null {
    const why = whyNotInvite(typed, list);
    setProblem(why === null ? null : { text: why });
    if (why !== null) return null;
    setTyped("");
    const email = plainAddress(typed);
    // The host may have met them already.
    const known = people.kind === "list" && people.people.find((person) => person.email === email);
    return known || { email, display_name: null };
  }

  return {
    typed,
    problem,
    take,
    /** Says why somebody was not invited, or takes that away again. */
    refuse: (why: string | null) => setProblem(why === null ? null : { text: why }),
    /** For an address that the server has not taken, unless the next one stands there by now. */
    putBack: (address: string) => setTyped((now) => now || address),
    onTyped: (address: string) => {
      setTyped(address);
      // It was about another one.
      setProblem(null);
    },
  };
}
