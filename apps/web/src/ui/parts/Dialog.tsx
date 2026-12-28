import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { useLostFocus } from "../hooks";
import { IconButton } from "./Button";

type Props = {
  title: string;
  onClose: () => void;
  /** Its buttons, if it can get long: in a low window only what is above them scrolls, and they stay in sight. */
  foot?: ReactNode;
  /** Not by a press beside it, where a slip of the hand would lose something. The keyboard closes it as always. */
  staysOpen?: boolean;
  /** What had the focus before has gone meanwhile. Without this the heading of the page gets it. */
  onLostFocus?: () => void;
  children: ReactNode;
};

/** Open for as long as it is rendered. The browser keeps the focus inside and gives it back afterwards. */
export function Dialog({ title, onClose, foot, staysOpen, onLostFocus, children }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useId();

  // Before the next one, which has the browser give the focus back.
  useLostFocus(dialog, onLostFocus ?? (() => document.querySelector("h1")?.focus()));
  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);

  return (
    <dialog
      ref={dialog}
      className={foot ? "dialog long" : "dialog"}
      aria-labelledby={heading}
      // By Escape. Browsers may leave out the first event. The second comes late, so it may be about an earlier time
      // that this, or one before it, was open.
      onCancel={onClose}
      onClose={({ currentTarget }) => currentTarget.isConnected && !currentTarget.open && onClose()}
      // The area around the dialog belongs to it too.
      onClick={(event) => !staysOpen && event.target === event.currentTarget && onClose()}
    >
      <div className="spread heading">
        <h2 id={heading}>{title}</h2>
        <IconButton icon="close" label="閉じる" onClick={onClose} />
      </div>
      {foot ? (
        <>
          <div className="scroller" tabIndex={0}>
            {children}
          </div>
          <div className="foot">{foot}</div>
        </>
      ) : (
        children
      )}
    </dialog>
  );
}
