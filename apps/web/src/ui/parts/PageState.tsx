import { pageText } from "../../logic/messages";
import { Button } from "./Button";
import { HomeLink } from "./HomeLink";
import { Message } from "./Message";
import { Sentences } from "./Sentences";

type Props =
  | { kind: "loading" }
  /** `text` is why, from `apiMessage`. */
  | { kind: "failed"; text: string; onReload: () => void }
  /** For a page that this account may not see. */
  | { kind: "forbidden" };

/** Stands for a page as long as that has nothing to show, or when it never will. */
export function PageState(state: Props) {
  switch (state.kind) {
    case "loading":
      return <Message key="loading" icon="clock" title={pageText.loading} />;
    case "failed":
      return (
        <Message
          key="failed"
          icon="info"
          title={pageText.failed}
          text={<Sentences>{state.text}</Sentences>}
          role="alert"
        >
          <Button onClick={state.onReload}>再読み込み</Button>
        </Message>
      );
    case "forbidden":
      return (
        <Message key="forbidden" icon="info" {...pageText.forbidden}>
          <HomeLink className="btn primary" />
        </Message>
      );
  }
}
