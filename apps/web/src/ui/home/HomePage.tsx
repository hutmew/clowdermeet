import { useRef, useState } from "react";
import { listMeetings } from "../../api";
import type { MeetingList, RoomId } from "../../generated/protocol";
import { inviteAddress } from "../../logic/invite";
import { usePolling, useSeenAgain } from "../hooks";
import type { Login } from "../login/LoginGate";
import { useCopyLink } from "../useCopyLink";
import { HomeView, type Meetings } from "./HomeView";

const everyMs = 10_000;
/** How many more さらに表示 brings, and how many the server gives at most. */
const step = 20;
const most = 500;

/** The dashboard. */
export function HomePage({ login }: { login: Login }) {
  const meetings = useMeetings(login);
  const [link, setLink] = useState("");
  const [linkUnusable, setLinkUnusable] = useState(false);
  const [byHand, setByHand] = useState<RoomId | null>(null);
  const copy = useCopyLink();

  function openLink() {
    const address = inviteAddress(link);
    setLinkUnusable(address === null);
    if (address) window.location.assign(address);
  }

  return (
    <HomeView
      account={login.menu}
      link={link}
      onLink={(next) => {
        setLink(next);
        setLinkUnusable(false);
      }}
      linkUnusable={linkUnusable}
      onOpenLink={openLink}
      meetings={meetings}
      onCopy={({ room_id, url }) => void copy(url).then((copied) => setByHand(copied ? null : room_id))}
      byHand={byHand}
    />
  );
}

/** Asked for again and again, so that a new meeting, a call and requests to come in appear by themselves. */
function useMeetings({ toFailure }: Login): Meetings {
  const [count, setCount] = useState(step);
  const [round, setRound] = useState(0);
  const [list, setList] = useState<MeetingList | null>(null);
  const [failed, setFailed] = useState(false);
  const asked = useRef(0);
  const askNow = () => setRound((n) => n + 1);

  usePolling(
    async () => {
      const mine = ++asked.current;
      let next: MeetingList | null = null;
      try {
        next = await listMeetings(count);
      } catch (error) {
        toFailure(error);
      }
      // Somebody has asked for more meanwhile, and the answer to that may be here already.
      if (mine !== asked.current) return;
      if (next) setList(next);
      setFailed(next === null);
    },
    everyMs,
    `${count} ${round}`,
  );
  useSeenAgain(askNow);

  if (list) {
    const onShowMore = list.more && count < most ? () => setCount(Math.min(count + step, most)) : undefined;
    return { kind: "list", meetings: list.meetings, stale: failed, onShowMore };
  }
  if (!failed) return { kind: "loading" };
  return {
    kind: "failed",
    onReload: () => {
      setFailed(false);
      askNow();
    },
  };
}
