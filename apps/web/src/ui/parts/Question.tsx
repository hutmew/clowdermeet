import { useId, type FormEvent, type ReactNode } from "react";
import { passwordText } from "../../logic/messages";
import { useFormFocus } from "../hooks";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { Notice } from "./Notice";
import { PasswordField } from "./PasswordField";

type Props = {
  title: string;
  /** What it means. */
  children: ReactNode;
  /** The word for doing it. */
  confirm: string;
  /** The word for leaving it as it is. Another one where this one would mean stopping what is going on. */
  cancel?: string;
  /** For what not everybody at this computer may do: the present password of whoever is asked. */
  password?: Password;
  /** On its way. The dialog stays until whoever shows it takes it away. */
  busy?: boolean;
  /** Why it did not work. */
  problem?: string | null;
  onConfirm: () => void;
  onCancel: () => void;
  /** See Dialog. */
  onLostFocus?: () => void;
};

type Password = {
  /** Tells a password manager whose it is. */
  email: string;
  value: string;
  onChange: (password: string) => void;
};

/** Asks before something that takes something away from somebody, or lets them do much. */
export function Question(props: Props) {
  const { title, children, confirm, cancel = "やめる", password, busy, problem, onConfirm, onCancel, onLostFocus } = props;
  const form = useId();
  const go = () => !busy && onConfirm();
  return (
    <Dialog
      title={title}
      onClose={onCancel}
      onLostFocus={onLostFocus}
      foot={
        <div className="flex">
          <Button
            className="btn danger wide"
            aria-disabled={busy || undefined}
            // The browser speaks up about an empty password.
            {...(password ? { type: "submit", form } : { onClick: go })}
          >
            {confirm}
          </Button>
          <Button className="btn wide" onClick={onCancel}>
            {cancel}
          </Button>
        </div>
      }
    >
      {password ? (
        <PasswordForm id={form} {...password} problem={problem} onSend={go}>
          {children}
        </PasswordForm>
      ) : (
        <div className="said">
          {children}
          {problem && <Notice problem>{problem}</Notice>}
        </div>
      )}
    </Dialog>
  );
}

type PasswordFormProps = Password & Pick<Props, "problem" | "children"> & { id: string; onSend: () => void };

/** The same with the field, which has the focus. */
function PasswordForm({ id, email, value, onChange, problem, onSend, children }: PasswordFormProps) {
  const form = useFormFocus(problem);
  function submit(event: FormEvent) {
    event.preventDefault();
    onSend();
  }
  return (
    <form ref={form} id={id} className="said" onSubmit={submit}>
      {children}
      <input type="text" autoComplete="username" value={email} readOnly hidden />
      <PasswordField label={passwordText.current} value={value} onChange={onChange} autoComplete="current-password" />
      {problem && <Notice problem>{problem}</Notice>}
    </form>
  );
}
