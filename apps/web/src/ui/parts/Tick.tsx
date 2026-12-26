import { useId } from "react";

type Props = {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  /** What it is, if the words beside it do not say it alone. */
  label?: string;
  /** Below it: what it means. */
  hint?: string;
  children: string;
};

/** A box to tick, which looks like the one of a task in the notes. */
export function Tick({ checked, onChange, disabled, label, hint, children }: Props) {
  const id = useId();
  return (
    <>
      <label className="tick">
        <input
          type="checkbox"
          aria-label={label}
          aria-describedby={hint && id}
          checked={checked}
          disabled={disabled}
          onChange={(event) => onChange(event.target.checked)}
        />
        {children}
      </label>
      {hint && (
        <p className="helper" id={id}>
          {hint}
        </p>
      )}
    </>
  );
}
