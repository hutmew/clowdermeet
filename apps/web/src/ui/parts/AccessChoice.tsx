import { useId } from "react";
import type { RecordingAccess } from "../../generated/protocol";
import { accessName } from "../../logic/messages";

type Props = { value: RecordingAccess; onChange: (access: RecordingAccess) => void };

/** Not in the design: put together from its heading of a part of a form and its switch between two views. */
export function AccessChoice({ value, onChange }: Props) {
  const id = useId();
  return (
    <div className="extra" role="radiogroup" aria-labelledby={id} data-addition="recording-access">
      <span className="heading-line" id={id}>
        録画を見たり保存したりできる人
      </span>
      <div className="choice">
        {(["hosts", "everyone"] as const).map((access) => (
          <label key={access}>
            <input type="radio" name={id} checked={value === access} onChange={() => onChange(access)} />
            {accessName[access]}
          </label>
        ))}
      </div>
    </div>
  );
}
