import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { IconButton } from "./Button";

type Props = { title: string; onClose: () => void; children: ReactNode };

/** Open for as long as it is rendered. The browser keeps the focus inside and gives it back afterwards. */
export function Dialog({ title, onClose, children }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useId();

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);

  return (
    <dialog
      ref={dialog}
      className="dialog"
      aria-labelledby={heading}
      // By Escape. Browsers may leave out the first event. The second comes late, so it may be about an earlier time
      // that this, or one before it, was open.
      onCancel={onClose}
      onClose={({ currentTarget }) => currentTarget.isConnected && !currentTarget.open && onClose()}
      // The area around the dialog belongs to it too.
      onClick={(event) => event.target === event.currentTarget && onClose()}
    >
      <div className="spread heading">
        <h2 id={heading}>{title}</h2>
        <IconButton icon="close" label="閉じる" onClick={onClose} />
      </div>
      {children}
    </dialog>
  );
}
