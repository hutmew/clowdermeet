import { useId, useRef, type KeyboardEvent } from "react";
import type { ApiFailure } from "../../api";
import type { InvitedId, InvitedPerson, KnownPerson } from "../../generated/protocol";
import { addressMessage, addressText, invitedText, meetingText } from "../../logic/messages";
import { addressProblem } from "../../logic/proof";
import { useLostFocus, useLostRow, useMedia } from "../hooks";
import { Avatar } from "./Avatar";
import { Button, IconButton, PassingButton } from "./Button";
import { Icon } from "./Icon";
import { Notice } from "./Notice";
import { Tick } from "./Tick";

// MAX_INVITED and MAX_CO_HOSTS in crates/protocol/src/room.rs. The texts name them too.
const maxInvited = 100;
const maxCoHosts = 10;
/** The list scrolls in itself from the next one on. See .invited in home.css. */
const mostAtOnce = 7;

/** Those whom the host has invited before. Whoever is on the list may be among them. */
export type PeopleToInvite =
  | { kind: "loading" }
  | { kind: "failed"; onRetry: () => void }
  | { kind: "list"; people: KnownPerson[] };

export type InvitedChanges = {
  people: PeopleToInvite;
  /** What stands in the field for an address. */
  typed: string;
  onTyped: (address: string) => void;
  /** Whether this server sends mail. Null until it has said so. */
  mail: boolean | null;
  /** Why the last address was not taken. */
  problem: { text: string } | null;
  /** Invites whoever has the address in the field. */
  onInvite: () => void;
  /** Somebody of `people`. */
  onAdd: (person: KnownPerson) => void;
  onRemove: (id: InvitedId) => void;
  onCoHost: (id: InvitedId, coHost: boolean) => void;
};

type Props = {
  invited: InvitedPerson[];
  /** Absent for whoever can only read the list. They see no addresses. */
  changes?: InvitedChanges;
};

/** The form in which the server keeps an address, as far as that can be seen without it. */
export const plainAddress = (typed: string) => typed.trim().toLowerCase();

type List = Pick<Props, "invited"> & { ownEmail: string | null };

/** Why nobody can be invited by what somebody has typed, if that can be seen without the server. */
export function whyNotInvite(typed: string, { invited, ownEmail }: List): string | null {
  // Somebody from before can have an address that no mail reaches.
  const wrong = addressProblem(typed, false);
  if (wrong) return addressText[wrong];
  const email = plainAddress(typed);
  if (email === ownEmail) return invitedText.own;
  if (invited.some((person) => person.email === email)) return invitedText.already;
  return invited.length >= maxInvited ? meetingText.invitedFull : null;
}

/** Why the server has not taken an address. Null if it is not about that. */
export function refusedAddress(failure: ApiFailure): string | null {
  const code = failure.kind === "api" && failure.code;
  const isAbout = code === "invalid_request" || code === "address_unknown" || code === "too_often";
  // Only without mail the server says that nobody has an address, and counts how often.
  return isAbout ? addressMessage(failure, false) : null;
}

/** Who comes in without asking, and which of them are co-hosts. Built of native fields, so long lists work too. */
export function InvitedPeople({ invited, changes }: Props) {
  const heading = useId();
  const coHosts = invited.filter(({ co_host }) => co_host).length;
  const section = useRef<HTMLElement>(null);
  const title = useRef<HTMLElement>(null);
  // Whoever picks the last one there is, or takes the last one off the list, goes on where people are added.
  const goOn = () => {
    const find = (what: string) => section.current?.querySelector<HTMLElement>(what);
    (find("select:enabled") ?? find("input:enabled, button") ?? title.current)?.focus();
  };
  // Whoever sees no addresses could not tell those apart who have not been there yet.
  const rows = changes ? invited : invited.filter(({ display_name }) => display_name !== null);
  const others = invited.length - rows.length;
  const isFull = invited.length >= maxInvited;
  return (
    <section ref={section} className="extra" aria-labelledby={heading}>
      <div className="spread">
        <span ref={title} tabIndex={-1} className="heading-line" id={heading}>
          招待する人{changes && " "}
          {changes && <small>任意</small>}
        </span>
        <small>{`${invited.length} / ${maxInvited}`}</small>
      </div>
      {changes && isFull && !changes.problem && <small role="status">{meetingText.invitedFull}</small>}
      {/* What still stands in it counts when a meeting is made, so nobody is left with something they cannot see. */}
      {changes && (!isFull || changes.typed !== "") && <AddressField {...changes} onLostFocus={goOn} />}
      {changes && <Picker invited={invited} {...changes} onLostFocus={goOn} />}
      {rows.length > 0 && (
        <div
          className="people invited"
          role="list"
          aria-labelledby={heading}
          tabIndex={!changes && rows.length > mostAtOnce ? 0 : undefined}
        >
          {rows.map((person) => (
            <Row
              key={person.id}
              person={person}
              changes={changes}
              full={coHosts >= maxCoHosts}
              onLostFocus={goOn}
            />
          ))}
        </div>
      )}
      {others > 0 && <span>{invitedText.notYetHere(others)}</span>}
      {changes && coHosts >= maxCoHosts && <small role="status">{meetingText.coHostsFull}</small>}
      <p className="helper">{changes ? meetingText.invitedHint : meetingText.hostOnly}</p>
    </section>
  );
}

type AddressFieldProps = Pick<InvitedChanges, "typed" | "onTyped" | "mail" | "problem" | "onInvite"> & {
  onLostFocus: () => void;
};

function AddressField({ typed, onTyped, mail, problem, onInvite, onLostFocus }: AddressFieldProps) {
  const hint = useId();
  const field = useRef<HTMLInputElement>(null);
  /** Beside the button there is no room for all of the words. The heading above them says whose address it is. */
  const isNarrow = useMedia("(max-width: 440px)");
  useLostFocus(field, onLostFocus);

  function invite() {
    if (typed.trim()) onInvite();
    // For the next one, or to look at this one again.
    field.current?.focus();
  }

  function press(event: KeyboardEvent) {
    // This one only ends what somebody writes in Japanese.
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    event.preventDefault();
    invite();
  }

  return (
    <div className="extra" data-addition="invite-by-address">
      <div className="flex join">
        <div className="field">
          <input
            ref={field}
            type="email"
            // Not a part of the form around it, which would be sent by the same key and have the browser judge it.
            form=""
            aria-label={invitedText.address}
            placeholder={isNarrow ? "メールアドレス" : invitedText.address}
            value={typed}
            onChange={(event) => onTyped(event.target.value)}
            onKeyDown={press}
            maxLength={254}
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            aria-invalid={problem ? true : undefined}
            aria-describedby={mail === null ? undefined : hint}
          />
        </div>
        <Button onClick={invite}>{invitedText.add}</Button>
      </div>
      {problem && <Notice problem>{problem.text}</Notice>}
      {mail !== null && (
        <p className="helper" id={hint}>
          {mail ? invitedText.withMail : invitedText.noMail}
        </p>
      )}
    </div>
  );
}

type PickerProps = Pick<InvitedChanges, "people" | "onAdd"> & Pick<Props, "invited"> & { onLostFocus: () => void };

function Picker({ people, invited, onAdd, onLostFocus }: PickerProps) {
  if (people.kind === "failed") {
    return (
      <>
        <small role="status">{meetingText.peopleFailed}</small>
        <PassingButton className="btn sm fit" onClick={people.onRetry} onLostFocus={onLostFocus}>
          もう一度試す
        </PassingButton>
      </>
    );
  }
  if (invited.length >= maxInvited) return null;

  const known = new Set(invited.map(({ email }) => email));
  const others = people.kind === "list" ? people.people.filter(({ email }) => !known.has(email)) : [];
  // Nobody was invited before, or all of them are on the list.
  if (people.kind === "list" && others.length === 0) return null;
  return (
    <div className="field">
      <PickerField others={others} loading={people.kind === "loading"} onAdd={onAdd} onLostFocus={onLostFocus} />
    </div>
  );
}

type PickerFieldProps = {
  others: KnownPerson[];
  loading: boolean;
  onAdd: (person: KnownPerson) => void;
  onLostFocus: () => void;
};

function PickerField({ others, loading, onAdd, onLostFocus }: PickerFieldProps) {
  const select = useRef<HTMLSelectElement>(null);
  useLostFocus(select, onLostFocus);
  return (
    <label className="picker">
      <select
        ref={select}
        aria-label={invitedText.choose}
        value=""
        disabled={loading}
        onChange={(event) => {
          const person = others.find(({ email }) => email === event.target.value);
          if (person) onAdd(person);
        }}
      >
        <option value="" disabled>
          {loading ? meetingText.peopleLoading : invitedText.choose}
        </option>
        {others.map(({ email, display_name }) => (
          <option key={email} value={email}>
            {display_name === null ? email : invitedText.known(display_name, email)}
          </option>
        ))}
      </select>
      <Icon name="down" />
    </label>
  );
}

type RowProps = {
  person: InvitedPerson;
  changes?: InvitedChanges;
  /** There are as many co-hosts as there may be. */
  full: boolean;
  onLostFocus: () => void;
};

function Row({ person, changes, full, onLostFocus }: RowProps) {
  const { id, email, display_name, co_host: coHost } = person;
  const name = display_name ?? email ?? invitedText.movedAway;
  /** For whoever only hears it. */
  const called = display_name === null ? name : `${name}さん`;
  /** For the host: which of those with this name it is. Without an address somebody else has it by now. */
  const which = changes && display_name !== null && (email ?? invitedText.moved);
  const row = useRef<HTMLDivElement>(null);
  useLostRow(row, onLostFocus);
  return (
    <div ref={row} className="person" role="listitem">
      <Face name={display_name} email={email} />
      <div className="grow">
        <div className={display_name === null ? "address name" : "ellipsis name"} title={name}>
          {name}
        </div>
        {which && <small className="address">{which}</small>}
      </div>
      {changes ? (
        <>
          <Tick
            label={`${called}：共同ホスト`}
            checked={coHost}
            disabled={full && !coHost}
            onChange={(checked) => changes.onCoHost(id, checked)}
          >
            共同ホスト
          </Tick>
          <IconButton icon="close" label={`${called}を外す`} onClick={() => changes.onRemove(id)} />
        </>
      ) : (
        coHost && <span className="tag">共同ホスト</span>
      )}
    </div>
  );
}

/** A letter, or a sign for somebody of whom neither the name nor the address is known. */
function Face({ name, email }: { name: string | null; email: string | null }) {
  if (name !== null || email !== null) return <Avatar name={name ?? email!.toUpperCase()} />;
  return (
    <span className="avatar nobody" aria-hidden="true">
      <Icon name="users" />
    </span>
  );
}
