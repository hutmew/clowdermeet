import { useId, type ChangeEvent, type ComponentProps, type KeyboardEvent } from "react";
import { isComposing } from "../hooks";
import { Notice } from "./Notice";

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

type AreaProps = ComponentProps<"textarea"> & {
  label: string;
  /** What to know about it, below the field. */
  hint?: string;
  /** What is wrong with what stands in it. */
  problem?: string | null;
};

/** A field of several lines. It scrolls when they are more, and can be pulled longer. */
export function TextArea({ label, hint, problem, ...area }: AreaProps) {
  const id = useId();
  return (
    <div className="extra">
      <label className="field">
        {label}
        <textarea
          rows={5}
          autoComplete="off"
          aria-describedby={hint && id}
          aria-invalid={problem ? true : undefined}
          {...area}
        />
      </label>
      {problem && <Notice problem>{problem}</Notice>}
      {hint && (
        <p className="helper" id={id}>
          {hint}
        </p>
      )}
    </div>
  );
}

type WrappingFieldProps = Omit<ComponentProps<"textarea">, "value" | "onChange" | "onSubmit"> & {
  /** Only for screen readers. What stands around the field says what it is. */
  label: string;
  value: string;
  /** Never with a line break in it. */
  onChange: (value: string) => void;
  /** Return, unless it only ends what somebody writes in Japanese. */
  onSubmit: () => void;
  /** Escape. Nobody else hears of that one, such as the panel around the field, which would close. */
  onCancel: () => void;
  hint?: string;
  /** Above the field, because it is about what stood there before. */
  problem?: string | null;
};

/** A field for one line that can be long. It wraps, and gets as high as it has to be. */
export function WrappingField({
  label,
  value,
  onChange,
  onSubmit,
  onCancel,
  hint,
  problem,
  ...area
}: WrappingFieldProps) {
  const id = useId();

  function change({ target }: ChangeEvent<HTMLTextAreaElement>) {
    // One that was pasted. The field itself is changed too, or the cursor would jump to its end.
    if (target.value.includes("\n")) {
      const at = target.selectionStart;
      target.value = target.value.replaceAll("\n", " ");
      target.setSelectionRange(at, at);
    }
    onChange(target.value);
  }

  function press(event: KeyboardEvent) {
    const { key, nativeEvent } = event;
    if (isComposing(nativeEvent)) return;
    if (key !== "Enter" && key !== "Escape") return;
    event.preventDefault();
    if (key === "Enter") onSubmit();
    else onCancel();
  }

  return (
    <div className="extra">
      {problem && <Notice problem>{problem}</Notice>}
      <div className="field wrapping" data-value={value}>
        <textarea
          rows={1}
          autoComplete="off"
          aria-label={label}
          aria-describedby={hint && id}
          aria-invalid={problem ? true : undefined}
          value={value}
          onChange={change}
          onKeyDown={press}
          {...area}
        />
      </div>
      {hint && (
        <p className="helper" id={id}>
          {hint}
        </p>
      )}
    </div>
  );
}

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
