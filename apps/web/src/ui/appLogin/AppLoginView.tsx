import { appLoginText } from "../../logic/messages";
import { Button } from "../parts/Button";
import { Message } from "../parts/Message";
import { Notice } from "../parts/Notice";
import { Sentences } from "../parts/Sentences";

type Props =
  | {
      kind: "ask";
      /** Of the account of this browser, which the app would get. */
      name: string;
      /** The answer is on its way. Afterwards the app shows a page of its own. */
      busy: boolean;
      /** Why it did not work, from `apiMessage`. */
      problem?: string | null;
      onAllow: () => void;
      onRefuse: () => void;
      onOtherAccount: () => void;
    }
  | { kind: "refused" }
  /** The address is not one that the app opens, or it is too old. */
  | { kind: "broken" };

const title = "アプリへのログイン";

/** Whether the desktop app may log in with the account of this browser. */
export function AppLoginView(props: Props) {
  if (props.kind !== "ask") {
    const text = <Sentences>{appLoginText[props.kind]}</Sentences>;
    return <Message key={props.kind} icon="users" title={title} text={text} role="status" />;
  }
  const { name, busy, problem, onAllow, onRefuse, onOtherAccount } = props;
  const text = appLoginText.question(name) + appLoginText.warning;
  return (
    <Message key="ask" icon="users" title={title} text={<Sentences>{text}</Sentences>}>
      <div className="flex choices">
        <Button className="btn primary" aria-disabled={busy || undefined} onClick={() => !busy && onAllow()}>
          許可する
        </Button>
        <Button onClick={onRefuse}>許可しない</Button>
      </div>
      {problem && <Notice problem>{problem}</Notice>}
      <Button className="plain" onClick={onOtherAccount}>
        別のアカウントでログイン
      </Button>
      <small>
        <Sentences>{appLoginText.noReturn}</Sentences>
      </small>
    </Message>
  );
}
