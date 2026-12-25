import { aiName, type Answer } from "./ai";

/** What somebody asked in writing, and the answer. */
export function AnswerView({ question, text }: Answer) {
  return (
    <div className="qna">
      <b>{question}</b>
      {`${aiName}　${text}`}
    </div>
  );
}
