import { nothing } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import type { InvitedPerson, KnownPerson, Meeting, MeetingControl, Person } from "../../generated/protocol";
import type { AccountMenu } from "../parts/AccountButton";
import type { InvitedChanges, PeopleToInvite } from "../parts/InvitedPeople";
import type { SettingsActions } from "./MeetingSettings";

// For the gallery only: an account, the people it has invited, and a meeting, for every page that needs a login.
const { people, title } = samples;

export const longName = "とても長い名前の参加者（東京オフィス）";
export const longTitle = "とても長い名前のミーティング（来年の春に向けた新しいサービスの企画と設計とデザインの打ち合わせ）";
export const url = "https://meet.example/join/team-7fn2";

export const person = (name: string): Person => ({ id: name, display_name: name });

/** The bar on top as A sees it. */
export const account = (more: Partial<AccountMenu> = {}): AccountMenu => ({
  name: people.A,
  isAdmin: false,
  open: false,
  onOpen: nothing,
  onLogout: nothing,
  ...more,
});

/** Any two people have two addresses. */
const known = (name: string): KnownPerson => {
  const [letter] = Object.entries(people).find(([, one]) => one === name) ?? [];
  const local = letter?.toLowerCase() ?? /\d+$/.exec(name)?.[0] ?? "very.long.address.of.somebody";
  return { email: `${local}@example.com`, display_name: name };
};

/** The last one was invited before, and has not come yet. */
export const everybody: PeopleToInvite = {
  kind: "list",
  people: [
    ...[people.B, people.C, people.D, people.E, people.F, people.G].map(known),
    { email: "newcomer@example.com", display_name: null },
  ],
};

export const invited = (name: string, co_host = false): InvitedPerson => ({ id: name, ...known(name), co_host });

/** Somebody who has not been in a meeting of A's yet, so A sees only what was typed. */
export const unknown = (email: string, co_host = false): InvitedPerson => ({
  id: email,
  email,
  display_name: null,
  co_host,
});

/** Without the address: as a co-host sees somebody, or as the host does when the address belongs to another account. */
export const withoutAddress = (person: InvitedPerson): InvitedPerson => ({ ...person, email: null });

/** For the list of invited people as its host sees it, on a server that sends mail. */
export const inviting: InvitedChanges = {
  people: everybody,
  typed: "",
  onTyped: nothing,
  mail: true,
  problem: null,
  onInvite: nothing,
  onAdd: nothing,
  onRemove: nothing,
  onCoHost: nothing,
};

/** As many as a meeting can have, with as many co-hosts. */
export const hundred = Array.from({ length: 100 }, (_, i) => invited(`参加者${i + 1}`, i < 10));

export const control = (more: Partial<MeetingControl> = {}): MeetingControl => ({
  guest_entry: "ask",
  invited: [invited(people.B, true), invited(people.G)],
  link_replaced: null,
  waiting: 0,
  ...more,
});

/** A's own one, used an hour ago. */
export const meeting = (more: Partial<Meeting> = {}): Meeting => ({
  room_id: "sample",
  title,
  url,
  created_at: now - 3 * 86_400_000,
  last_used_at: now - 3_600_000,
  role: "host",
  host: person(people.A),
  recording_access: "hosts",
  texts: false,
  people_inside: 0,
  control: control(),
  ...more,
});

export const actions: SettingsActions = {
  onCopy: nothing,
  onNewLink: nothing,
  onGuestEntry: nothing,
  invited: inviting,
  onAccess: nothing,
};
