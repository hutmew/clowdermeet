import { useId, useState } from "react";
import { servicesText } from "../../logic/messages";
import { IconButton } from "../parts/Button";

type Props = {
  value: string;
  onChange: (key: string) => void;
  hint?: string;
  invalid?: boolean;
  required: boolean;
};

/**
 * For the key of a service. It looks like a field for a password and is none: a browser would keep what stands in one,
 * and offer to make it the password of this account.
 */
export function KeyField({ value, onChange, hint, invalid, required }: Props) {
  const id = useId();
  const [shown, setShown] = useState(false);
  return (
    <div className="field">
      <label htmlFor={id}>{servicesText.key}</label>
      <div className="secret">
        <input
          id={id}
          type="text"
          className={shown ? undefined : "dots"}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          autoComplete="off"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          aria-describedby={hint && `${id}-hint`}
          aria-invalid={invalid || undefined}
          required={required}
        />
        <IconButton
          icon={shown ? "noeye" : "eye"}
          label={shown ? servicesText.hideKey : servicesText.showKey}
          onClick={() => setShown(!shown)}
        />
      </div>
      {hint && (
        <p className="helper" id={`${id}-hint`}>
          {hint}
        </p>
      )}
    </div>
  );
}
