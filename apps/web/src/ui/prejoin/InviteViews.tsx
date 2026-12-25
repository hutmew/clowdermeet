import { Button } from "../parts/Button";
import { Icon } from "../parts/Icon";
import { Message } from "../parts/Message";

export function CheckingView() {
  return (
    <Message icon="clock" title="招待を確認しています" text="会議の情報と参加する役割を確認しています。" role="status">
      <a href="/" className="btn primary">
        <Icon name="left" />
        ミーティングを作成
      </a>
    </Message>
  );
}

/** `problem` is why nobody could tell whether the link works. Without one it does not. */
export function UnusableView({ problem, onRetry }: { problem: string | null; onRetry: () => void }) {
  return (
    <Message
      icon={problem ? "info" : "link"}
      title={problem ? "招待を確認できませんでした" : "この招待リンクは使えません"}
      text={problem ?? "リンクが正しいか、送ってくれた人に確認してください。"}
      role="alert"
    >
      <Button icon="left" onClick={onRetry}>
        招待を再確認
      </Button>
    </Message>
  );
}
