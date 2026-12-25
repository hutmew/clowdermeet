import { Icon } from "../parts/Icon";
import { Message } from "../parts/Message";

/** For every address that leads nowhere, and for one that has lost its invite. */
export function MissingView() {
  return (
    <Message icon="file" title="ページが見つかりません" text="URL が正しいか確認してください。">
      <a href="/" className="btn primary">
        <Icon name="left" />
        ミーティングを作成
      </a>
    </Message>
  );
}
