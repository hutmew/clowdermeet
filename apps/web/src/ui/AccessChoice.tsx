import { useId } from "react";
import type { RecordingAccess } from "../generated/protocol";
import { accessName } from "../logic/messages";

type Props = { value: RecordingAccess; onChange: (access: RecordingAccess) => void };

export function AccessChoice({ value, onChange }: Props) {
  const name = useId();
  return (
    <fieldset>
      <legend>録画を見たり保存したりできる人</legend>
      {(["hosts", "everyone"] as const).map((access) => (
        <label className="check" key={access}>
          <input type="radio" name={name} checked={value === access} onChange={() => onChange(access)} />
          {accessName[access]}
        </label>
      ))}
    </fieldset>
  );
}
