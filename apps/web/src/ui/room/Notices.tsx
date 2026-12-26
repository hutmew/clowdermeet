import type { RefObject } from "react";
import { PassingButton } from "../parts/Button";
import { Icon } from "../parts/Icon";
import type { RoomNotice } from "./room";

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
  return notices.map(({ id, text, problem, calm, addition, actions = [] }) => (
    <div
      key={id}
      role={calm ? "status" : "alert"}
      className={problem ? "notice problem" : "notice"}
      data-testid={`${id}-notice`}
      data-addition={addition}
    >
      <Icon name="info" />
      {text}
      {actions.map(({ label, onPress, addition }) => (
        <PassingButton key={label} data-addition={addition} onClick={onPress} onLostFocus={() => goOnFrom(id)}>
          {label}
        </PassingButton>
      ))}
    </div>
  ));
}
