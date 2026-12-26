import { useState } from "react";
import { createRoom } from "../../api";
import { apiMessage, meetingText } from "../../logic/messages";
import { pages } from "../../logic/pages";
import type { Login } from "../login/LoginGate";
import { usePeople } from "../meeting/usePeople";
import { CreateView, firstDraft } from "./CreateView";

/** The form for a new meeting. It goes on to the page of the meeting. */
export function CreatePage({ login }: { login: Login }) {
  const [draft, setDraft] = useState(() => firstDraft(login.account.display_name));
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const people = usePeople(true, login.toFailure);

  async function create() {
    setCreating(true);
    setError(null);
    try {
      const { room_id } = await createRoom({
        title: draft.title.trim(),
        invited: draft.invited.map(({ person, co_host }) => ({ account_id: person.id, co_host })),
        guest_entry: draft.guestEntry,
        recording_access: draft.access,
      });
      // In place of this page, so that going back does not lead to a form that would make the same meeting again.
      window.location.replace(pages.created(room_id));
    } catch (e) {
      const failure = login.toFailure(e);
      const unexplained = failure.kind === "api" && failure.code === "internal";
      setError(unexplained ? meetingText.createFailed : apiMessage(failure));
      setCreating(false);
    }
  }

  return (
    <CreateView
      account={login.menu}
      draft={draft}
      onChange={setDraft}
      people={people}
      creating={creating}
      error={error}
      onCreate={() => void create()}
    />
  );
}
