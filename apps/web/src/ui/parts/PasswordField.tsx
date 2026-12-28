import { useId, useState } from "react";
import { IconButton } from "./Button";

type Props = {
  label: string;
  value: string;
  onChange: (password: string) => void;
  autoComplete: "current-password" | "new-password";
  /** What to know about it, below the field. */
  hints?: string[];
  /** The problem that stands below the form is about this one. */
  invalid?: boolean;
};

/** While it is shown it also takes Japanese input, which a browser turns off for a hidden one. */
export function PasswordField({ label, value, onChange, autoComplete, hints = [], invalid }: Props) {
  const id = useId();
  const [shown, setShown] = useState(false);
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <div className="secret">
        <input
          id={id}
          type={shown ? "text" : "password"}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          autoComplete={autoComplete}
          autoCapitalize="none"
          spellCheck={false}
          aria-describedby={hints.length > 0 ? `${id}-hint` : undefined}
          aria-invalid={invalid || undefined}
          required
        />
        <IconButton
          icon={shown ? "noeye" : "eye"}
          label={shown ? "パスワードを隠す" : "パスワードを表示"}
          onClick={() => setShown(!shown)}
        />
      </div>
      {hints.length > 0 && (
        <div className="helper" id={`${id}-hint`}>
          {hints.map((hint) => (
            <p key={hint}>{hint}</p>
          ))}
        </div>
      )}
    </div>
  );
}
