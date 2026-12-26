import { useEffect, useRef, useState } from "react";
import { listPeople, type ApiFailure } from "../../api";
import type { PeopleToInvite } from "../parts/InvitedPeople";

/** The accounts that somebody can invite. They are asked for once, and only while `wanted`. */
export function usePeople(wanted: boolean, toFailure: (error: unknown) => ApiFailure): PeopleToInvite {
  const [people, setPeople] = useState<PeopleToInvite>({ kind: "loading" });
  const latest = useRef(toFailure);
  latest.current = toFailure;

  useEffect(() => {
    if (!wanted) return;
    const load = async () => {
      setPeople({ kind: "loading" });
      try {
        setPeople({ kind: "list", ...(await listPeople()) });
      } catch (error) {
        latest.current(error);
        setPeople({ kind: "failed", onRetry: () => void load() });
      }
    };
    void load();
  }, [wanted]);
  return people;
}
