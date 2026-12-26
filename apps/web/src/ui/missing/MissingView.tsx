import { HomeLink } from "../parts/HomeLink";
import { Message } from "../parts/Message";

/** For every address that leads nowhere, and for one that has lost its invite. */
export function MissingView() {
  return (
    <Message icon="file" title="ページが見つかりません" text="URL が正しいか確認してください。">
      <HomeLink className="btn primary" />
    </Message>
  );
}
