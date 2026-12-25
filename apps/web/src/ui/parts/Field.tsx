import type { ComponentProps } from "react";

export function Field({ label, ...input }: ComponentProps<"input"> & { label: string }) {
  return (
    <label className="field">
      {label}
      <input autoComplete="off" maxLength={60} {...input} />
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
