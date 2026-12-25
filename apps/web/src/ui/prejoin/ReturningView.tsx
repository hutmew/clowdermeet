import { Button } from "../parts/Button";
import { Message } from "../parts/Message";

/** While somebody comes back after a reload or a lost connection. The design does not have it. */
export function ReturningView({ problem, onGiveUp }: { problem: string | null; onGiveUp: () => void }) {
  // Without the advice that may follow the problem, because this page does by itself what there is to do.
  const [what] = (problem ?? "").split("。");
  return (
    <Message
      icon="clock"
      title="ミーティングに戻っています"
      text={what ? `${what}。自動でもう一度試します。` : "接続しています…"}
      role="status"
    >
      <Button onClick={onGiveUp}>戻るのをやめる</Button>
    </Message>
  );
}
