import { useRef } from "react";
import type { EntryRequest } from "../../../generated/protocol";
import { requestText } from "../../../logic/messages";
import { useLostRow } from "../../hooks";
import { Avatar } from "../../parts/Avatar";
import { Button, PassingButton } from "../../parts/Button";
import { Notice } from "../../parts/Notice";
import type { Requests as Props } from "../room";
import { focusLists } from "./focus";

/** Not in the design: who asks to come in, above the list of those who are there. */
export function Requests({ list, problem, onAnswer }: Props) {
  const people = useRef<HTMLDivElement>(null);
  if (list.length === 0 && !problem) return null;
  const all = list.map(({ id }) => id);
  const answerAll = (letIn: boolean) => ({
    className: "btn sm",
    onClick: () => onAnswer(all, letIn),
    // Somebody else may have answered all but one meanwhile.
    onLostFocus: () => {
      const last = people.current?.querySelector("button");
      if (last) last.focus();
      else focusLists();
    },
  });
  return (
    <section className="requests" aria-labelledby="requests" data-addition="requests">
      <h2 id="requests">参加のリクエスト</h2>
      {problem && <Notice problem>{problem}</Notice>}
      {list.length > 1 && (
        <div className="row">
          <PassingButton {...answerAll(true)}>すべて許可</PassingButton>
          <PassingButton {...answerAll(false)}>すべて拒否</PassingButton>
        </div>
      )}
      <div ref={people} className="people" role="list" aria-labelledby="requests">
        {list.map((request) => (
          <Row key={request.id} request={request} onAnswer={onAnswer} />
        ))}
      </div>
    </section>
  );
}

type RowProps = { request: EntryRequest; onAnswer: Props["onAnswer"] };

/** A name is whatever a stranger has typed. So the line below it is always there and says so. */
function Row({ request: { id, display_name: name, account_name: account }, onAnswer }: RowProps) {
  const row = useRef<HTMLDivElement>(null);
  // Whoever has answered one goes on with the next, and after the last one in the list below.
  useLostRow(row, focusLists);
  return (
    <div ref={row} className="person request" role="listitem">
      <Avatar name={name} />
      <div className="grow">
        <bdi className="name" title={name}>
          {name}
        </bdi>
        <small>
          {account === null ? (
            requestText.typed
          ) : (
            <>
              {requestText.loggedIn}
              <bdi>{account}</bdi>
            </>
          )}
        </small>
        <div className="row">
          <Button
            className="btn primary sm"
            aria-label={`${name}さんの参加を許可`}
            onClick={() => onAnswer([id], true)}
          >
            許可
          </Button>
          <Button className="btn sm" aria-label={`${name}さんの参加を拒否`} onClick={() => onAnswer([id], false)}>
            拒否
          </Button>
        </div>
      </div>
    </div>
  );
}
