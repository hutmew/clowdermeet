import { entryText } from "../../logic/messages";
import { Button } from "../parts/Button";
import { Message } from "../parts/Message";
import { Sentences } from "../parts/Sentences";

type Props = {
  /** Name of the account that is logged in here and not invited. Null without a login. */
  stranger: string | null;
  onLogin: () => void;
};

/** In place of the page before a call, as long as guests cannot come in. */
export function ClosedView({ stranger, onLogin }: Props) {
  const { title, text, stranger: notInvited } = entryText.closed;
  const why = stranger === null ? text : notInvited(stranger);
  return (
    <Message icon="users" title={title} text={<Sentences>{why}</Sentences>} role="status">
      <Button className="btn primary" onClick={onLogin}>
        {stranger === null ? "ログイン" : "別のアカウントでログイン"}
      </Button>
    </Message>
  );
}
