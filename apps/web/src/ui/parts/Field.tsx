import { useId, type ComponentProps } from "react";

/**
 * Of a name, as MAX_NAME_CHARS in crates/server/src/accounts.rs. The browser counts some characters twice, such as
 * emoji, so it never lets through more than the server.
 */
const maxLength = 64;

type Props = ComponentProps<"input"> & {
  label: string;
  /** What to know about it, below the field. */
  hint?: string;
};

export function Field({ label, hint, ...input }: Props) {
  const id = useId();
  const field = (
    <label className="field">
      {label}
      <input autoComplete="off" maxLength={maxLength} aria-describedby={hint && id} {...input} />
    </label>
  );
  if (!hint) return field;
  return (
    <div className="extra">
      {field}
      <p className="helper" id={id}>
        {hint}
      </p>
    </div>
  );
}

/**
 * For an address to which a mail may go, or that belongs to somebody. The form around it needs `noValidate`, or the
 * browser says in its own words what is wrong with it. We do that with `addressProblem` and `addressText`.
 */
export const EmailField = (field: Props) => (
  <Field type="email" maxLength={254} autoComplete="email" autoCapitalize="none" spellCheck={false} {...field} />
);

/**
 * Says so at the first required field that holds only spaces, which `required` lets through. True if there is one.
 * The browser itself speaks up about an empty one before the form is sent, unless that has `noValidate`.
 */
export function refuseBlank(form: HTMLFormElement): boolean {
  const blank = [...form.querySelectorAll<HTMLInputElement>("input[required]")].find((input) => !input.value.trim());
  if (!blank) return false;
  blank.setCustomValidity("入力してください。");
  blank.addEventListener("input", () => blank.setCustomValidity(""), { once: true });
  blank.reportValidity();
  return true;
}
