import { useEffect, useRef, type FormEvent } from "react";
import type { GuestEntry, InvitedPerson, RecordingAccess } from "../../generated/protocol";
import { meetingText } from "../../logic/messages";
import { AccessChoice } from "../parts/AccessChoice";
import { AccountButton, type AccountMenu } from "../parts/AccountButton";
import { SubmitButton } from "../parts/Button";
import { Field, refuseBlank } from "../parts/Field";
import { GuestEntryChoice } from "../parts/GuestEntryChoice";
import { InvitedPeople, type InvitedChanges } from "../parts/InvitedPeople";
import { Landing } from "../parts/Landing";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";
import { Sentences } from "../parts/Sentences";

export type RoomDraft = {
  title: string;
  /** Here the id of somebody is their address. The server gives them another one. */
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
  /** What there is for changing `draft.invited`. Creating works without `people`. */
  inviting: InvitedChanges;
  /** See `AccessChoice`. */
  texts: boolean;
  creating: boolean;
  error: string | null;
  /** Also invites whoever has the address that still stands in the field. */
  onCreate: () => void;
};

export function CreateView({ account, draft, onChange, inviting, texts, creating, error, onCreate }: Props) {
  const { title, invited, guestEntry, access } = draft;
  const change = (part: Partial<RoomDraft>) => onChange({ ...draft, ...part });
  const form = useRef<HTMLFormElement>(null);
  // Somebody types another name over the one that is there, or goes on. The heading has had the focus before.
  useEffect(() => form.current?.querySelector("input")?.select(), []);
  // The same with the address that keeps the meeting from being made.
  useEffect(() => {
    if (inviting.problem) form.current?.querySelector<HTMLInputElement>("input[type=email]")?.focus();
  }, [inviting.problem]);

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
          <InvitedPeople invited={invited} changes={inviting} />
          <GuestEntryChoice value={guestEntry} onChange={(entry) => change({ guestEntry: entry })} />
          <AccessChoice value={access} texts={texts} onChange={(next) => change({ access: next })} />
          {error && <Notice problem>{error}</Notice>}
          <SubmitButton busy={creating && "作成しています…"}>作成する</SubmitButton>
        </form>
      </Landing>
    </Outside>
  );
}
