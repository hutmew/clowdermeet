// What the pages for registering and for a forgotten password have in common.
import { useEffect, useState } from "react";
import { currentAccount, onLoginElsewhere } from "../../account";
import { getLoginOptions } from "../../api";
import { forgetOnLeaving, keepProof } from "../../logic/pages";
import type { ProofState } from "../../logic/proof";
import { useLoaded } from "../useLoaded";

/** How far somebody is. This tab keeps every change until they leave, so it is there again after a reload. */
export function useProof(start: ProofState) {
  const [kept, setKept] = useState(start);
  useEffect(forgetOnLeaving, []);
  const keep = (change: Partial<ProofState>) => {
    setKept((old) => ({ ...old, ...change }));
    keepProof(change);
  };
  return [kept, keep] as const;
}

/** What both have to know before they show anything: what this server offers, and whose login the new one replaces. */
export function useVisit() {
  const { state, refresh } = useLoaded(async () => {
    const [options, account] = await Promise.all([getLoginOptions(), currentAccount()]);
    return { options, loggedInAs: account && account.display_name };
  });
  useEffect(() => onLoginElsewhere(() => void refresh()), [refresh]);
  return state;
}
