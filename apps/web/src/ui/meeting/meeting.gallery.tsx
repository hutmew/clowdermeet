import { nothing, type GalleryViews } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type { Meeting, MeetingControl } from "../../generated/protocol";
import { copyByHand, meetingText } from "../../logic/messages";
import { MeetingView } from "./MeetingView";
import { account, actions, control, invited, longName, longTitle, meeting, person } from "./sample";

const { people } = samples;

type Changes = Partial<Pick<Parameters<typeof MeetingView>[0], "created" | "newLink" | "problem">> &
  Partial<Meeting> & { control?: MeetingControl };

const page = ({ created = false, newLink = null, problem = null, ...changes }: Changes = {}) => {
  const shown = meeting(changes);
  return (
    <MeetingView
      account={account(shown.role === "host" ? {} : { name: people.B })}
      meeting={shown}
      control={changes.control ?? control()}
      actions={actions}
      created={created}
      newLink={newLink}
      problem={problem}
    />
  );
};

const newLink = { busy: false, problem: null, onConfirm: nothing, onCancel: nothing };
const replaced = control({ link_replaced: { by: person(people.B), at: now - 5_400_000 } });
const some = [people.C, people.D, people.G, "参加者1", "参加者2", "参加者3", "参加者4"];
/** So many that their list scrolls. */
const crowd = control({
  guest_entry: "open",
  invited: [invited(people.B, true), invited(longName, true), ...some.map((name) => invited(name))],
});

export const views: GalleryViews = {
  meeting: { node: page(), addition: true },
  "meeting-narrow": { node: page({ control: crowd, title: longTitle }), addition: true },
  "meeting-created": { node: page({ created: true, last_used_at: now, created_at: now }), addition: true },
  "meeting-many": { node: page({ control: crowd, recording_access: "everyone" }), addition: true },
  "meeting-co-host": { node: page({ role: "co_host", host: person(people.A) }), addition: true },
  "meeting-replaced": { node: page({ control: replaced }), addition: true },
  "meeting-new-link": { node: page({ newLink }), addition: true },
  "meeting-new-link-narrow": { node: page({ newLink }), addition: true },
  "meeting-copy-failed": {
    node: page(),
    toast: copyByHand,
    after: () => document.querySelector<HTMLInputElement>(".invite input")?.select(),
    addition: true,
  },
  "meeting-error": {
    node: page({ problem: { at: "guest-entry", text: meetingText.changeFailed } }),
    addition: true,
  },
};
