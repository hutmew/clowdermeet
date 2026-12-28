import { useEffect, useRef, useState } from "react";
import {
  getAccount,
  getMeeting,
  invite,
  removeInvited,
  replaceInvite,
  setGuestEntry,
  setInvited,
  setRecordingAccess,
  toApiFailure,
  type ApiFailure,
} from "../../api";
import type {
  InvitedId,
  InvitedPerson,
  KnownPerson,
  Meeting,
  MeetingControl,
  RoomId,
} from "../../generated/protocol";
import { meetingText } from "../../logic/messages";
import { useChange, useSeenAgain } from "../hooks";
import { refusedAddress } from "../parts/InvitedPeople";
import { useCopyLink } from "../useCopyLink";
import { useInTurn } from "../useInTurn";
import { useLoaded, type Loaded } from "../useLoaded";
import { useLoginOptions } from "../useLoginOptions";
import type { NewLink, SettingsActions, SettingsProblem } from "./MeetingSettings";
import { useAddress } from "./useAddress";
import { usePeople } from "./usePeople";

/** What the settings of a meeting show, on its page and in the dialog during the call. */
export type MeetingState =
  | Exclude<Loaded<Meeting>, { kind: "loaded" }>
  | {
      kind: "settings";
      meeting: Meeting;
      control: MeetingControl;
      texts: boolean;
      actions: SettingsActions;
      problem: SettingsProblem | null;
      newLink: NewLink | null;
    };

/** One change on its way to the server. */
type Change = {
  /** What it makes of the meeting, shown until the server has answered. */
  apply: (meeting: Meeting) => Meeting;
};

type Options = {
  toFailure?: (error: unknown) => ApiFailure;
  /** Another value means that somebody may have changed the meeting, so it is read again. */
  news?: string;
};

/** Reads a meeting and changes it. Every change is saved at once. */
export function useMeeting(roomId: RoomId, { toFailure = toApiFailure, news }: Options = {}): MeetingState {
  const { state, refresh, change: update } = useLoaded(() => getMeeting(roomId), toFailure);
  const [changes, setChanges] = useState<Change[]>([]);
  const [problem, setProblem] = useState<SettingsProblem | null>(null);
  const [newLink, setNewLink] = useState<Pick<NewLink, "busy" | "problem"> | null>(null);
  const copy = useCopyLink();
  const meeting = state.kind === "loaded" ? changes.reduce((shown, { apply }) => apply(shown), state.value) : null;
  const isHost = meeting?.role === "host";
  const people = usePeople(isHost, toFailure);
  const ownEmail = useOwnEmail(isHost);
  const options = useLoginOptions();
  const address = useAddress({ invited: meeting?.control?.invited ?? [], ownEmail, people });
  const inTurn = useInTurn();
  /** The id of whoever was added here is their address until the server has given them one. Null: it has not. */
  const given = useRef(new Map<InvitedId, InvitedId | null>());

  useSeenAgain(() => void inTurn(refresh));
  useChange(news, () => void inTurn(refresh));

  /** `send` resolves to the meeting as the server has it now, or to what is new about it. Null if that has worked. */
  async function save(send: () => Promise<Partial<Meeting>>): Promise<ApiFailure | null> {
    try {
      await inTurn(async () => {
        const answer = await send();
        update((meeting) => ({ ...meeting, ...answer }));
      });
      return null;
    } catch (error) {
      const failure = toFailure(error);
      // Somebody has taken the right away meanwhile.
      if (failure.kind === "api" && failure.code === "forbidden") void inTurn(refresh);
      return failure;
    }
  }

  async function change(
    at: SettingsProblem["at"],
    apply: Change["apply"],
    send: () => Promise<Partial<Meeting>>,
    /** Says somewhere else why it did not work, if it knows. */
    explain: (failure: ApiFailure) => boolean = () => false,
  ) {
    const mine = { apply };
    setProblem(null);
    setChanges((all) => [...all, mine]);
    const failure = await save(send);
    if (failure && !explain(failure)) setProblem({ at, text: meetingText.changeFailed });
    setChanges((all) => all.filter((one) => one !== mine));
  }

  type ChangeInvited = (invited: InvitedPerson[]) => InvitedPerson[];
  function changeInvited(
    apply: ChangeInvited,
    send: () => Promise<Partial<Meeting>>,
    explain?: (failure: ApiFailure) => boolean,
  ) {
    address.refuse(null);
    void change("invited", withControl(({ invited }) => ({ invited: apply(invited) })), send, explain);
  }

  async function sendInvitation(email: string) {
    given.current.set(email, null);
    const meeting = await invite(roomId, { email, co_host: false });
    const added = meeting.control?.invited.find((one) => one.email === email);
    if (added) given.current.set(email, added.id);
    // The server has them under another address. What was pressed meanwhile fails then, and that is said.
    else given.current.delete(email);
    return meeting;
  }

  /** For `changeInvited`, whose turn comes when the server has answered to all changes before. */
  const withId = (id: InvitedId, send: (id: InvitedId) => Promise<Meeting>) => async () => {
    const now = given.current.get(id);
    // Whoever was not taken is on no list, and the field for the address says why.
    return now === null ? {} : send(now ?? id);
  };

  /** `typed` is what stood in the field, if they do not come from the list. */
  const add = (person: KnownPerson, typed = "") =>
    changeInvited(
      // The server's answer may have them already, and has their id.
      (invited) =>
        invited.some(({ email }) => email === person.email)
          ? invited
          : [...invited, { ...person, id: person.email, co_host: false }],
      () => sendInvitation(person.email),
      (failure) => {
        const why = refusedAddress(failure);
        address.refuse(why);
        address.putBack(typed);
        return why !== null;
      },
    );

  async function makeNewLink() {
    setNewLink({ busy: true, problem: null });
    if (!(await save(() => replaceInvite(roomId)))) return setNewLink(null);
    // Whoever has closed the question reads it where the link is.
    setNewLink((open) => open && { busy: false, problem: meetingText.changeFailed });
    setProblem({ at: "link", text: meetingText.changeFailed });
  }

  if (state.kind !== "loaded") return state;
  // Somebody who is only invited.
  if (!meeting?.control) return { kind: "forbidden" };
  const { control } = meeting;

  return {
    kind: "settings",
    meeting,
    control,
    texts: options?.texts ?? false,
    problem,
    newLink: newLink && { ...newLink, onConfirm: () => void makeNewLink(), onCancel: () => setNewLink(null) },
    actions: {
      onCopy: () => void copy(meeting.url),
      onNewLink: () => {
        setProblem(null);
        setNewLink({ busy: false, problem: null });
      },
      onGuestEntry: (guest_entry) =>
        void change("guest-entry", withControl(() => ({ guest_entry })), () => setGuestEntry(roomId, guest_entry)),
      onAccess: (recording_access) =>
        void change("access", (shown) => ({ ...shown, recording_access }), () => setRecordingAccess(roomId, recording_access)),
      invited: {
        people,
        mail: options?.mail ?? null,
        typed: address.typed,
        onTyped: address.onTyped,
        problem: address.problem,
        onInvite: () => {
          const person = address.take();
          if (person) add(person, address.typed);
        },
        onAdd: (person) => add(person),
        onRemove: (id) =>
          changeInvited(
            (invited) => invited.filter((one) => !isMeant(one, id)),
            withId(id, (id) => removeInvited(roomId, id)),
          ),
        onCoHost: (id, co_host) =>
          changeInvited(
            (invited) => invited.map((one) => (isMeant(one, id) ? { ...one, co_host } : one)),
            withId(id, (id) => setInvited(roomId, id, co_host)),
          ),
      },
    },
  };
}

/** By the id from the server, or by the one that they had here before that. */
const isMeant = (one: InvitedPerson, id: InvitedId) => one.id === id || one.email === id;

/** Of whoever is logged in, for the host who types it into their own list. */
function useOwnEmail(wanted: boolean): string | null {
  const [email, setEmail] = useState<string | null>(null);
  useEffect(() => {
    // Without it the server still refuses that address.
    if (wanted) getAccount().then((account) => setEmail(account.email), () => {});
  }, [wanted]);
  return email;
}

const withControl =
  (part: (control: MeetingControl) => Partial<MeetingControl>) =>
  (meeting: Meeting): Meeting => ({
    ...meeting,
    control: meeting.control && { ...meeting.control, ...part(meeting.control) },
  });
