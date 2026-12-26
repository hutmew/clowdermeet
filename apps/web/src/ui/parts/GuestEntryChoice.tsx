import { useId } from "react";
import type { GuestEntry } from "../../generated/protocol";
import { guestEntryHint, guestEntryName } from "../../logic/messages";

type Props = { value: GuestEntry; onChange: (entry: GuestEntry) => void };

/** Not in the design: how people come in who are neither the host nor invited. Put together like AccessChoice. */
export function GuestEntryChoice({ value, onChange }: Props) {
  const id = useId();
  return (
    <div
      className="extra"
      role="radiogroup"
      aria-labelledby={id}
      aria-describedby={`${id}-hint`}
      data-addition="guest-entry"
    >
      <span className="heading-line" id={id}>
        ゲストの参加
      </span>
      <div className="choice">
        {(["open", "ask", "closed"] as const).map((entry) => (
          <label key={entry}>
            <input type="radio" name={id} checked={value === entry} onChange={() => onChange(entry)} />
            {guestEntryName[entry]}
          </label>
        ))}
      </div>
      <p className="helper" id={`${id}-hint`}>
        {guestEntryHint[value]}
      </p>
    </div>
  );
}
