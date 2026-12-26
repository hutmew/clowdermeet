import { useRef } from "react";
import { Button } from "./Button";

type Props = {
  /** What it is a link to. Also its heading. */
  label: string;
  url: string;
  onCopy: () => void;
  /** For one that has just been made: it has the focus and is selected. */
  autoFocus?: boolean;
};

/** A link to pass on, with the button that copies it. */
export function LinkField({ label, url, onCopy, autoFocus }: Props) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <div className="invite">
      <span className="heading-line">{label}</span>
      <div className="field">
        <input
          ref={input}
          readOnly
          aria-label={label}
          autoFocus={autoFocus}
          value={url}
          onFocus={(e) => e.target.select()}
        />
        <Button
          icon="copy"
          className="btn sm copy"
          aria-label={`${label}をコピー`}
          onClick={() => {
            // Shows what is copied, and is ready for doing it by hand.
            input.current?.focus();
            input.current?.select();
            onCopy();
          }}
        >
          コピー
        </Button>
      </div>
    </div>
  );
}
