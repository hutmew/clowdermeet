import { useEffect, useState } from "react";
import { createRoom, getOwnServices } from "../../api";
import type { InvitedPerson, KnownPerson } from "../../generated/protocol";
import { apiMessage, meetingText } from "../../logic/messages";
import { pages } from "../../logic/pages";
import type { Login } from "../login/LoginGate";
import { useAddress } from "../meeting/useAddress";
import { usePeople } from "../meeting/usePeople";
import { refusedAddress } from "../parts/InvitedPeople";
import { useLoginOptions } from "../useLoginOptions";
import { CreateView, firstDraft } from "./CreateView";

const entry = (person: KnownPerson): InvitedPerson => ({ ...person, id: person.email, co_host: false });

/** The form for a new meeting. It goes on to the page of the meeting. */
export function CreatePage({ login }: { login: Login }) {
  const [draft, setDraft] = useState(() => firstDraft(login.account.display_name));
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { invited } = draft;
  const options = useLoginOptions();
  const texts = useOwnTexts();
  const people = usePeople(true, login.toFailure);
  const address = useAddress({ invited, ownEmail: login.account.email, people });

  function setInvited(next: InvitedPerson[]) {
    address.refuse(null);
    setDraft({ ...draft, invited: next });
  }

  /** The list, with whoever has the address that stands in the field. Null if nobody can be invited by that. */
  function withTyped(): InvitedPerson[] | null {
    if (!address.typed.trim()) return invited;
    const person = address.take();
    if (!person) return null;
    const all = [...invited, entry(person)];
    setDraft({ ...draft, invited: all });
    return all;
  }

  async function create() {
    // Otherwise there would be a meeting without somebody who was typed, and nothing would say so.
    const invited = withTyped();
    if (!invited) return;
    setCreating(true);
    setError(null);
    address.refuse(null);
    try {
      const { room_id } = await createRoom({
        title: draft.title.trim(),
        invited: invited.map(({ id, co_host }) => ({ email: id, co_host })),
        guest_entry: draft.guestEntry,
        recording_access: draft.access,
      });
      // In place of this page, so that going back does not lead to a form that would make the same meeting again.
      window.location.replace(pages.created(room_id));
    } catch (e) {
      const failure = login.toFailure(e);
      const refused = invited.length > 0 ? refusedAddress(failure) : null;
      const unexplained = failure.kind === "api" && failure.code === "internal";
      if (refused) address.refuse(refused);
      else setError(unexplained ? meetingText.createFailed : apiMessage(failure));
      setCreating(false);
    }
  }

  return (
    <CreateView
      account={login.menu}
      draft={draft}
      onChange={setDraft}
      inviting={{
        people,
        mail: options?.mail ?? null,
        typed: address.typed,
        onTyped: address.onTyped,
        problem: address.problem,
        onInvite: withTyped,
        onAdd: (person) => setInvited([...invited, entry(person)]),
        onRemove: (id) => setInvited(invited.filter((one) => one.id !== id)),
        onCoHost: (id, co_host) => setInvited(invited.map((one) => (one.id === id ? { ...one, co_host } : one))),
      }}
      texts={texts}
      creating={creating}
      error={error}
      onCreate={() => void create()}
    />
  );
}

/** Whether the recordings of the own meetings get texts. False as long as nobody knows. */
function useOwnTexts(): boolean {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    getOwnServices().then((settings) => setReady(settings.ready), () => {});
  }, []);
  return ready;
}
