import type { GuestEntry } from "../../generated/protocol";
import { guestEntryHint, guestEntryName } from "../../logic/messages";
import { Segments } from "./Segments";

type Props = { value: GuestEntry; onChange: (entry: GuestEntry) => void };

/** Not in the design: how people come in who are neither the host nor invited. */
export function GuestEntryChoice({ value, onChange }: Props) {
  return (
    <Segments
      label="ゲストの参加"
      choices={(["open", "ask", "closed"] as const).map((entry) => ({ value: entry, label: guestEntryName[entry] }))}
      value={value}
      onChange={onChange}
      hint={guestEntryHint[value]}
      addition="guest-entry"
    />
  );
}
