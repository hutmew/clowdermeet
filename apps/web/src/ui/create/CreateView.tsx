import { useEffect, useRef, type FormEvent } from "react";
import type { GuestEntry, InvitedPerson, RecordingAccess } from "../../generated/protocol";
import { meetingText } from "../../logic/messages";
import { AccessChoice } from "../parts/AccessChoice";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { SubmitButton } from "../parts/Button";
import { Field, refuseBlank } from "../parts/Field";
import { GuestEntryChoice } from "../parts/GuestEntryChoice";
import { InvitedPeople, type PeopleToInvite } from "../parts/InvitedPeople";
import { Landing } from "../parts/Landing";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { Sentences } from "../parts/Sentences";

export type RoomDraft = {
  title: string;
  invited: InvitedPerson[];
  guestEntry: GuestEntry;
  access: RecordingAccess;
};

/** With `ask` whatever was chosen last time: a remembered `open` would open a private meeting without a word. */
export const firstDraft = (name: string): RoomDraft => ({
  title: meetingText.firstTitle(name),
  invited: [],
  guestEntry: "ask",
  access: "hosts",
});

type Props = {
  account: AccountMenu;
  draft: RoomDraft;
  onChange: (draft: RoomDraft) => void;
  /** Creating works without them. */
  people: PeopleToInvite;
  creating: boolean;
  error: string | null;
  onCreate: () => void;
};

export function CreateView({ account, draft, onChange, people, creating, error, onCreate }: Props) {
  const { title, invited, guestEntry, access } = draft;
  const change = (part: Partial<RoomDraft>) => onChange({ ...draft, ...part });
  const form = useRef<HTMLFormElement>(null);
  // Somebody types another name over the one that is there, or goes on. The heading has had the focus before.
  useEffect(() => form.current?.querySelector("input")?.select(), []);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!creating && !refuseBlank(event.currentTarget)) onCreate();
  }

  return (
    <Outside beside={<AccountButton {...account} />}>
      <Landing
        icon="cam"
        eyebrow="新しいミーティング"
        title="ミーティングを作成"
        text={<Sentences>{meetingText.aboutCreating}</Sentences>}
      >
        <form ref={form} className="fields" onSubmit={submit}>
          <Field
            label="ミーティング名"
            value={title}
            onChange={(e) => change({ title: e.target.value })}
            maxLength={120}
            placeholder="例　プロダクトデザイン定例"
            required
          />
          <InvitedPeople
            invited={invited}
            changes={{
              people,
              onAdd: (person) => change({ invited: [...invited, { person, co_host: false }] }),
              onRemove: (id) => change({ invited: invited.filter(({ person }) => person.id !== id) }),
              onCoHost: (id, co_host) =>
                change({ invited: invited.map((one) => (one.person.id === id ? { ...one, co_host } : one)) }),
            }}
          />
          <GuestEntryChoice value={guestEntry} onChange={(entry) => change({ guestEntry: entry })} />
          <AccessChoice value={access} onChange={(next) => change({ access: next })} />
          {error && <Notice problem>{error}</Notice>}
          <SubmitButton busy={creating && "作成しています…"}>作成する</SubmitButton>
        </form>
      </Landing>
    </Outside>
  );
}
