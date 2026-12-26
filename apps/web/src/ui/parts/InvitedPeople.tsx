import { useId, useRef } from "react";
import type { AccountId, InvitedPerson, Person } from "../../generated/protocol";
import { meetingText } from "../../logic/messages";
import { useLostFocus, useLostRow } from "../hooks";
import { Avatar } from "./Avatar";
import { IconButton, PassingButton } from "./Button";
import { Icon } from "./Icon";
import { Notice } from "./Notice";
import { Tick } from "./Tick";

// MAX_INVITED and MAX_CO_HOSTS in crates/protocol/src/room.rs. The texts name them too.
const maxInvited = 100;
const maxCoHosts = 10;
/** The list scrolls in itself from the next one on. See .invited in home.css. */
const mostAtOnce = 7;

/** The accounts that can be invited, without the own one. Those that are on the list may be among them. */
export type PeopleToInvite =
  | { kind: "loading" }
  | { kind: "failed"; onRetry: () => void }
  | { kind: "list"; people: Person[] };

export type InvitedChanges = {
  people: PeopleToInvite;
  onAdd: (person: Person) => void;
  onRemove: (id: AccountId) => void;
  onCoHost: (id: AccountId, coHost: boolean) => void;
};

type Props = {
  invited: InvitedPerson[];
  /** Absent for whoever can only read the list. */
  changes?: InvitedChanges;
};

/** Who comes in without asking, and which of them are co-hosts. Built of native fields, so long lists work too. */
export function InvitedPeople({ invited, changes }: Props) {
  const heading = useId();
  const coHosts = invited.filter(({ co_host }) => co_host).length;
  const section = useRef<HTMLElement>(null);
  const title = useRef<HTMLElement>(null);
  // Whoever picks the last one there is, or takes the last one off the list, goes on from what is left.
  const goOn = () =>
    (section.current?.querySelector<HTMLElement>("select:enabled, input:enabled, button") ?? title.current)?.focus();
  return (
    <section ref={section} className="extra" aria-labelledby={heading}>
      <div className="spread">
        <span ref={title} tabIndex={-1} className="heading-line" id={heading}>
          招待する人{changes && " "}
          {changes && <small>任意</small>}
        </span>
        <small>{`${invited.length} / ${maxInvited}`}</small>
      </div>
      {changes && <Picker invited={invited} {...changes} onLostFocus={goOn} />}
      {invited.length > 0 && (
        <div
          className="people invited"
          role="list"
          aria-labelledby={heading}
          tabIndex={!changes && invited.length > mostAtOnce ? 0 : undefined}
        >
          {invited.map(({ person, co_host }) => (
            <Row
              key={person.id}
              person={person}
              coHost={co_host}
              changes={changes}
              full={coHosts >= maxCoHosts}
              onLostFocus={goOn}
            />
          ))}
        </div>
      )}
      {changes && coHosts >= maxCoHosts && <small role="status">{meetingText.coHostsFull}</small>}
      <p className="helper">{changes ? meetingText.invitedHint : meetingText.hostOnly}</p>
    </section>
  );
}

type PickerProps = InvitedChanges & Pick<Props, "invited"> & { onLostFocus: () => void };

function Picker({ people, invited, onAdd, onLostFocus }: PickerProps) {
  const field = useRef<HTMLDivElement>(null);
  if (people.kind === "failed") {
    return (
      <>
        <Notice problem>{meetingText.peopleFailed}</Notice>
        <PassingButton className="btn sm fit" onClick={people.onRetry} onLostFocus={onLostFocus}>
          もう一度試す
        </PassingButton>
      </>
    );
  }
  if (people.kind === "list" && people.people.length === 0) return <small>{meetingText.nobodyToInvite}</small>;
  if (invited.length >= maxInvited) return <small role="status">{meetingText.invitedFull}</small>;

  const known = new Set(invited.map(({ person }) => person.id));
  const others = people.kind === "list" ? people.people.filter(({ id }) => !known.has(id)) : [];
  // All of them are on the list.
  if (people.kind === "list" && others.length === 0) return null;
  return (
    <div ref={field} className="field">
      <PickerField others={others} loading={people.kind === "loading"} onAdd={onAdd} onLostFocus={onLostFocus} />
    </div>
  );
}

type PickerFieldProps = {
  others: Person[];
  loading: boolean;
  onAdd: (person: Person) => void;
  onLostFocus: () => void;
};

function PickerField({ others, loading, onAdd, onLostFocus }: PickerFieldProps) {
  const select = useRef<HTMLSelectElement>(null);
  useLostFocus(select, onLostFocus);
  return (
    <label className="picker">
      <select
        ref={select}
        aria-label="追加する人を選ぶ"
        value=""
        disabled={loading}
        onChange={(event) => {
          const person = others.find(({ id }) => id === event.target.value);
          if (person) onAdd(person);
        }}
      >
        <option value="" disabled>
          {loading ? meetingText.peopleLoading : "追加する人を選ぶ"}
        </option>
        {others.map(({ id, display_name }) => (
          <option key={id} value={id}>
            {display_name}
          </option>
        ))}
      </select>
      <Icon name="down" />
    </label>
  );
}

type RowProps = {
  person: Person;
  coHost: boolean;
  changes?: InvitedChanges;
  /** There are as many co-hosts as there may be. */
  full: boolean;
  onLostFocus: () => void;
};

function Row({ person: { id, display_name: name }, coHost, changes, full, onLostFocus }: RowProps) {
  const row = useRef<HTMLDivElement>(null);
  useLostRow(row, onLostFocus);
  return (
    <div ref={row} className="person" role="listitem">
      <Avatar name={name} />
      <div className="grow ellipsis name" title={name}>
        {name}
      </div>
      {changes ? (
        <>
          <Tick
            label={`${name}さん：共同ホスト`}
            checked={coHost}
            disabled={full && !coHost}
            onChange={(checked) => changes.onCoHost(id, checked)}
          >
            共同ホスト
          </Tick>
          <IconButton icon="close" label={`${name}さんを外す`} onClick={() => changes.onRemove(id)} />
        </>
      ) : (
        coHost && <span className="tag">共同ホスト</span>
      )}
    </div>
  );
}
