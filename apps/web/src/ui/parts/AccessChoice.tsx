import { useId } from "react";
import type { RecordingAccess } from "../../generated/protocol";
import { accessHint, accessName } from "../../logic/messages";

type Props = { value: RecordingAccess; onChange: (access: RecordingAccess) => void };

/** Not in the design: put together from its heading of a part of a form and its switch between two views. */
export function AccessChoice({ value, onChange }: Props) {
  const id = useId();
  const everyone = value === "everyone";
  return (
    <div
      className="extra"
      role="radiogroup"
      aria-labelledby={id}
      aria-describedby={everyone ? `${id}-hint` : undefined}
      data-addition="recording-access"
    >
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
      {everyone && (
        <p className="helper" id={`${id}-hint`}>
          {accessHint}
        </p>
      )}
    </div>
  );
}
