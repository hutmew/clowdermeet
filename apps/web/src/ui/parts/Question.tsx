import type { ReactNode } from "react";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { Notice } from "./Notice";

type Props = {
  title: string;
  /** What it means. */
  children: ReactNode;
  /** The word for doing it. */
  confirm: string;
  /** On its way. The dialog stays until whoever shows it takes it away. */
  busy?: boolean;
  /** Why it did not work. */
  problem?: string | null;
  onConfirm: () => void;
  onCancel: () => void;
  /** See Dialog. */
  onLostFocus?: () => void;
};

/** Asks before something that takes something away from somebody. */
export function Question({ title, children, confirm, busy, problem, onConfirm, onCancel, onLostFocus }: Props) {
  return (
    <Dialog
      title={title}
      onClose={onCancel}
      onLostFocus={onLostFocus}
      foot={
        <div className="flex">
          <Button className="btn danger wide" aria-disabled={busy || undefined} onClick={() => !busy && onConfirm()}>
            {confirm}
          </Button>
          <Button className="btn wide" onClick={onCancel}>
            やめる
          </Button>
        </div>
      }
    >
      <div className="said">
        {children}
        {problem && <Notice problem>{problem}</Notice>}
      </div>
    </Dialog>
  );
}
