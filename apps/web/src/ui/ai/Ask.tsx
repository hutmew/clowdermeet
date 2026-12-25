import { useState } from "react";
import { refuseBlank } from "../parts/Field";
import { Icon } from "../parts/Icon";
import { aiName } from "./ai";

/** Asks the AI something in writing. */
export function Ask({ onSend }: { onSend: (question: string) => void }) {
  const [question, setQuestion] = useState("");
  return (
    <form
      className="ask"
      onSubmit={(event) => {
        event.preventDefault();
        if (refuseBlank(event.currentTarget)) return;
        onSend(question.trim());
        setQuestion("");
      }}
    >
      <input
        value={question}
        onChange={(event) => setQuestion(event.target.value)}
        maxLength={180}
        placeholder={`${aiName}に質問する…`}
        aria-label={`${aiName}に質問する`}
        autoComplete="off"
        required
      />
      <button type="submit" aria-label="質問を送る">
        <Icon name="send" />
      </button>
    </form>
  );
}
