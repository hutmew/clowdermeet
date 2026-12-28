import type { GuestEntry, Meeting, MeetingControl, RecordingAccess } from "../../generated/protocol";
import { accessName, meetingText } from "../../logic/messages";
import { dateAndTime } from "../../logic/when";
import { AccessChoice } from "../parts/AccessChoice";
import { Button } from "../parts/Button";
import { GuestEntryChoice } from "../parts/GuestEntryChoice";
import { InvitedPeople, type InvitedChanges } from "../parts/InvitedPeople";
import { LinkField } from "../parts/LinkField";
import { Notice } from "../parts/Notice";
import { Question } from "../parts/Question";

/** Every one is saved at once. There is no button for saving. */
export type SettingsActions = {
  onCopy: () => void;
  /** Asks first, with NewLinkQuestion. */
  onNewLink: () => void;
  onGuestEntry: (entry: GuestEntry) => void;
  /** Only the host can do these two. */
  invited: InvitedChanges;
  onAccess: (access: RecordingAccess) => void;
};

export type SettingsProblem = {
  /** The part at which it is shown. */
  at: "link" | "guest-entry" | "invited" | "access";
  text: string;
};

type Props = {
  /** Its `role` decides whether the last two parts can be changed: only by the host. */
  meeting: Pick<Meeting, "url" | "role" | "recording_access">;
  /** `meeting.control`, which only the host and the co-hosts get. */
  control: MeetingControl;
  /** See `AccessChoice`. */
  texts: boolean;
  actions: SettingsActions;
  /** What has just been changed and did not work. */
  problem: SettingsProblem | null;
};

/** The link of a meeting and who may do what in it: on its page, and in a dialog during the call. */
export function MeetingSettings({ meeting, control, texts, actions, problem }: Props) {
  const { guest_entry, invited, link_replaced } = control;
  const mayChangeAll = meeting.role === "host";
  const problemAt = (at: SettingsProblem["at"]) => problem?.at === at && <Notice problem>{problem.text}</Notice>;
  return (
    <>
      <div className="extra">
        <LinkField label="招待リンク" url={meeting.url} onCopy={actions.onCopy} />
        <p className="helper">{meetingText.sameLink}</p>
        {link_replaced && (
          <Notice>{meetingText.linkReplaced(dateAndTime(link_replaced.at), link_replaced.by.display_name)}</Notice>
        )}
        <Button icon="link" className="btn add sm fit" onClick={actions.onNewLink}>
          招待リンクを作り直す
        </Button>
        {problemAt("link")}
      </div>
      <div className="extra">
        <GuestEntryChoice value={guest_entry} onChange={actions.onGuestEntry} />
        {problemAt("guest-entry")}
      </div>
      <div className="extra">
        <InvitedPeople invited={invited} changes={mayChangeAll ? actions.invited : undefined} />
        {problemAt("invited")}
      </div>
      <div className="extra">
        {mayChangeAll ? (
          <AccessChoice value={meeting.recording_access} texts={texts} onChange={actions.onAccess} />
        ) : (
          <>
            <span className="heading-line">録画を見たり保存したりできる人</span>
            <span>{accessName[meeting.recording_access]}</span>
            <p className="helper">{meetingText.hostOnly}</p>
          </>
        )}
        {problemAt("access")}
      </div>
    </>
  );
}

export type NewLink = { busy: boolean; problem: string | null; onConfirm: () => void; onCancel: () => void };

/** Stands beside the settings and not in them, because it is a dialog too. */
export function NewLinkQuestion(props: NewLink) {
  return (
    <Question title={meetingText.newLink.question} confirm="作り直す" {...props}>
      <p>{meetingText.newLink.text}</p>
    </Question>
  );
}
