import type { FormEvent } from "react";
import { linkUnusable } from "../../logic/messages";
import { SubmitButton } from "../parts/Button";
import { Field } from "../parts/Field";
import { Landing } from "../parts/Landing";
import { Notice } from "../parts/Notice";
import { Outside } from "../parts/Outside";

type Props = {
  link: string;
  onChange: (link: string) => void;
  /** "unusable" for something that cannot be an invite. */
  state: "empty" | "unusable" | "usable";
  onOpen: () => void;
};

/** For somebody who was sent a link and opened this site instead. */
export function LinkView({ link, onChange, state, onOpen }: Props) {
  function submit(event: FormEvent) {
    event.preventDefault();
    if (state === "usable") onOpen();
  }
  return (
    <Outside>
      <Landing
        icon="link"
        eyebrow="リンクで参加"
        title="ミーティングに参加"
        text="招待リンクを貼り付けて、参加する会議と自分の役割を確認してください。"
      >
        <form className="fields" onSubmit={submit}>
          <Field
            label="招待リンク"
            value={link}
            onChange={(e) => onChange(e.target.value)}
            maxLength={500}
            placeholder="https://meet.example/join/…"
            required
          />
          {state === "empty" && <small>招待リンクを貼り付けてください。</small>}
          {state === "unusable" && <Notice problem>{linkUnusable}</Notice>}
          <SubmitButton disabled={state !== "usable"}>参加する</SubmitButton>
        </form>
      </Landing>
    </Outside>
  );
}
