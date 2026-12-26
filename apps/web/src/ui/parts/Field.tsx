import type { ComponentProps } from "react";

/**
 * Of a name, as MAX_NAME_CHARS in crates/server/src/accounts.rs. The browser counts some characters twice, such as
 * emoji, so it never lets through more than the server.
 */
const maxLength = 64;

export function Field({ label, ...input }: ComponentProps<"input"> & { label: string }) {
  return (
    <label className="field">
      {label}
      <input autoComplete="off" maxLength={maxLength} {...input} />
    </label>
  );
}

/**
 * Says so at the first required field that holds only spaces, which `required` lets through. True if there is one.
 * The browser itself speaks up about an empty one before the form is sent.
 */
export function refuseBlank(form: HTMLFormElement): boolean {
  const blank = [...form.querySelectorAll<HTMLInputElement>("input[required]")].find((input) => !input.value.trim());
  if (!blank) return false;
  blank.setCustomValidity("入力してください。");
  blank.addEventListener("input", () => blank.setCustomValidity(""), { once: true });
  blank.reportValidity();
  return true;
}
