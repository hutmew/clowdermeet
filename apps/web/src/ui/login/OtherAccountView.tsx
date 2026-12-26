import { otherAccount } from "../../logic/messages";
import { Button } from "../parts/Button";
import { Message } from "../parts/Message";
import { Sentences } from "../parts/Sentences";

type Props = {
  /** Of the account of this browser. */
  name: string;
  onOtherAccount: () => void;
  onShowAnyway: () => void;
};

/** The app has opened a page, and this browser is logged in as somebody else. */
export function OtherAccountView({ name, onOtherAccount, onShowAnyway }: Props) {
  return (
    <Message icon="users" title="アカウントの確認" text={<Sentences>{otherAccount(name)}</Sentences>}>
      <div className="flex choices">
        <Button className="btn primary" onClick={onOtherAccount}>
          別のアカウントでログイン
        </Button>
        <Button onClick={onShowAnyway}>このまま表示する</Button>
      </div>
    </Message>
  );
}
