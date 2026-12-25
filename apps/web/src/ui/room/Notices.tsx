import { useRef, type RefObject } from "react";
import { useLostFocus } from "../hooks";
import { Button } from "../parts/Button";
import { Icon } from "../parts/Icon";
import type { NoticeAction, RoomNotice } from "./room";

type Props = {
  notices: RoomNotice[];
  /** The control that a notice is about. */
  buttons: Partial<Record<RoomNotice["id"], RefObject<HTMLElement | null>>>;
};

/** Below the bar on top, for as long as they are true. */
export function Notices({ notices, buttons }: Props) {
  const goOnFrom = (id: RoomNotice["id"]) => {
    const next = document.querySelector<HTMLElement>(".room > .notice button") ?? buttons[id]?.current;
    (next ?? document.querySelector("h1"))?.focus();
  };
  return notices.map(({ id, text, problem, actions = [] }) => (
    <div key={id} role="alert" className={problem ? "notice problem" : "notice"} data-testid={`${id}-notice`}>
      <Icon name="info" />
      {text}
      {actions.map((action) => (
        <Action key={action.label} {...action} onLostFocus={() => goOnFrom(id)} />
      ))}
    </div>
  ));
}

function Action({ label, onPress, addition, onLostFocus }: NoticeAction & { onLostFocus: () => void }) {
  const button = useRef<HTMLButtonElement>(null);
  useLostFocus(button, onLostFocus);
  return (
    <Button ref={button} data-addition={addition} onClick={onPress}>
      {label}
    </Button>
  );
}
