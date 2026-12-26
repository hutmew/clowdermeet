import { useRef, type ComponentProps } from "react";
import { useLostFocus } from "../hooks";
import { Icon, type IconName } from "./Icon";

type ButtonProps = ComponentProps<"button"> & { icon?: IconName };

/** `className` is the whole class: "btn", "btn primary", "btn sm" and so on, or "" for one without a surface. */
export function Button({ icon, className = "btn", children, ...rest }: ButtonProps) {
  return (
    <button type="button" className={className || undefined} {...rest}>
      {icon && <Icon name={icon} />}
      {children}
    </button>
  );
}

/** One that goes while it has the focus, mostly after its own press. `onLostFocus` then puts the focus elsewhere. */
export function PassingButton({ onLostFocus, ...button }: ButtonProps & { onLostFocus: () => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  useLostFocus(ref, onLostFocus);
  return <Button ref={ref} {...button} />;
}

type IconButtonProps = ComponentProps<"button"> & { icon: IconName; label: string };

/** Only an icon, so the words are in the tooltip and for screen readers. */
export function IconButton({ icon, label, className = "ico", children, ...rest }: IconButtonProps) {
  return (
    <button type="button" className={className} aria-label={label} title={label} {...rest}>
      <Icon name={icon} />
      {children}
    </button>
  );
}

/** While `busy` it says so instead, and stays focusable. The form has to ignore being sent again. */
export function SubmitButton({ busy, children, ...rest }: ComponentProps<"button"> & { busy?: string | false }) {
  return (
    <button type="submit" className="btn primary wide" aria-disabled={busy ? true : undefined} {...rest}>
      {busy || (
        <>
          {children}
          <Icon name="right" className="sm" />
        </>
      )}
    </button>
  );
}
