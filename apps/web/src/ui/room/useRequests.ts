// Who asks to come in, for the host and the co-hosts during a call.
import { useEffect, useRef, useState } from "react";
import { answerEntryRequests, listEntryRequests } from "../../api";
import type { EntryRequest, EntryRequestId, EntryRequestList, RoomId } from "../../generated/protocol";
import { requestText } from "../../logic/messages";
import { usePolling } from "../hooks";
import type { Requests } from "./room";

const everyMs = 3000;
/** Otherwise the title of the page, as in index.html. */
const title = "clowdermeet";

/** `active` while somebody can ask and this person can answer. With another guest entry nobody waits. */
export function useRequests(roomId: RoomId, active: boolean) {
  const [list, setList] = useState<EntryRequest[]>([]);
  /** Their answer is on its way. */
  const [answering, setAnswering] = useState<EntryRequestId[]>([]);
  /** Those that were there when somebody closed the line about them. */
  const [closed, setClosed] = useState<EntryRequestId[]>([]);
  const [failed, setFailed] = useState(false);
  /** Whatever was asked for before the last answer is out of date. */
  const version = useRef(0);

  function show({ requests }: EntryRequestList) {
    version.current++;
    setList(requests);
    if (requests.length === 0) setFailed(false);
  }

  usePolling(
    async () => {
      if (!active) return;
      const asked = version.current;
      try {
        const answer = await listEntryRequests(roomId);
        if (asked === version.current) show(answer);
      } catch {
        // The next round may work. The list stays as it is.
      }
    },
    everyMs,
    active,
  );

  useEffect(() => {
    if (active) return;
    // Whatever is still on its way belongs to the time before.
    version.current++;
    setList([]);
    setFailed(false);
  }, [active]);

  const waiting = active ? list.filter(({ id }) => !answering.includes(id)) : [];
  const count = waiting.length;
  useEffect(() => {
    document.title = count > 0 ? requestText.tabTitle(count) : title;
    return () => {
      document.title = title;
    };
  }, [count]);

  async function answer(requests: EntryRequestId[], let_in: boolean) {
    setFailed(false);
    setAnswering((all) => [...all, ...requests]);
    try {
      show(await answerEntryRequests(roomId, { requests, let_in }));
    } catch {
      setFailed(true);
    }
    setAnswering((all) => all.filter((id) => !requests.includes(id)));
  }

  return {
    requests: {
      list: waiting,
      problem: active && failed ? requestText.answerFailed : null,
      onAnswer: (ids, letIn) => void answer(ids, letIn),
    } satisfies Requests,
    /** How many the line above the pictures tells about. None after it was closed, until somebody new asks. */
    announced: waiting.some(({ id }) => !closed.includes(id)) ? count : 0,
    closeAnnouncement: () => setClosed(list.map(({ id }) => id)),
  };
}
