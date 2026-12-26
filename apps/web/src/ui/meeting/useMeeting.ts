import { useCallback, useRef, useState } from "react";
import {
  getMeeting,
  removeInvited,
  replaceInvite,
  setGuestEntry,
  setInvited,
  setRecordingAccess,
  toApiFailure,
  type ApiFailure,
} from "../../api";
import type { InvitedPerson, Meeting, MeetingControl, RoomId } from "../../generated/protocol";
import { meetingText } from "../../logic/messages";
import { useChange, useSeenAgain } from "../hooks";
import { useCopyLink } from "../useCopyLink";
import { useLoaded, type Loaded } from "../useLoaded";
import type { NewLink, SettingsActions, SettingsProblem } from "./MeetingSettings";
import { usePeople } from "./usePeople";

/** What the settings of a meeting show, on its page and in the dialog during the call. */
export type MeetingState =
  | Exclude<Loaded<Meeting>, { kind: "loaded" }>
  | {
      kind: "settings";
      meeting: Meeting;
      control: MeetingControl;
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
  const people = usePeople(state.kind === "loaded" && state.value.role === "host", toFailure);

  // One after the other, or an early answer could come last and bring back what has been changed since.
  const last = useRef<Promise<unknown>>(Promise.resolve());
  const inTurn = useCallback(<T>(task: () => Promise<T>): Promise<T> => {
    const mine = last.current.then(task);
    last.current = mine.catch(() => {});
    return mine;
  }, []);

  useSeenAgain(() => void inTurn(refresh));
  useChange(news, () => void inTurn(refresh));

  /** `send` resolves to the meeting as the server has it now, or to what is new about it. */
  async function save(send: () => Promise<Partial<Meeting>>): Promise<boolean> {
    try {
      await inTurn(async () => {
        const answer = await send();
        update((meeting) => ({ ...meeting, ...answer }));
      });
      return true;
    } catch (error) {
      const failure = toFailure(error);
      // Somebody has taken the right away meanwhile.
      if (failure.kind === "api" && failure.code === "forbidden") void inTurn(refresh);
      return false;
    }
  }

  async function change(at: SettingsProblem["at"], apply: Change["apply"], send: () => Promise<Partial<Meeting>>) {
    const mine = { apply };
    setProblem(null);
    setChanges((all) => [...all, mine]);
    if (!(await save(send))) setProblem({ at, text: meetingText.changeFailed });
    setChanges((all) => all.filter((one) => one !== mine));
  }

  const changeInvited = (apply: (invited: InvitedPerson[]) => InvitedPerson[], send: () => Promise<Meeting>) =>
    void change("invited", withControl(({ invited }) => ({ invited: apply(invited) })), send);

  async function makeNewLink() {
    setNewLink({ busy: true, problem: null });
    if (await save(() => replaceInvite(roomId))) return setNewLink(null);
    // Whoever has closed the question reads it where the link is.
    setNewLink((open) => open && { busy: false, problem: meetingText.changeFailed });
    setProblem({ at: "link", text: meetingText.changeFailed });
  }

  if (state.kind !== "loaded") return state;
  const meeting = changes.reduce((shown, { apply }) => apply(shown), state.value);
  const { control } = meeting;
  // Somebody who is only invited.
  if (!control) return { kind: "forbidden" };

  return {
    kind: "settings",
    meeting,
    control,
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
        onAdd: (person) =>
          changeInvited(
            // The server's answer may have them already.
            (invited) => (invited.some((one) => one.person.id === person.id) ? invited : [...invited, { person, co_host: false }]),
            () => setInvited(roomId, person.id, false),
          ),
        onRemove: (id) =>
          changeInvited(
            (invited) => invited.filter(({ person }) => person.id !== id),
            () => removeInvited(roomId, id),
          ),
        onCoHost: (id, co_host) =>
          changeInvited(
            (invited) => invited.map((one) => (one.person.id === id ? { ...one, co_host } : one)),
            () => setInvited(roomId, id, co_host),
          ),
      },
    },
  };
}

const withControl =
  (part: (control: MeetingControl) => Partial<MeetingControl>) =>
  (meeting: Meeting): Meeting => ({
    ...meeting,
    control: meeting.control && { ...meeting.control, ...part(meeting.control) },
  });
