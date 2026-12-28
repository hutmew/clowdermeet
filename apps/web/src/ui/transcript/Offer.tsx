import type { ReactNode } from "react";
import { Icon } from "../parts/Icon";

type Props = {
  /** It is red then, and screen readers interrupt. */
  problem?: boolean;
  text: ReactNode;
  /** The buttons, if there is something to do about it. */
  children?: ReactNode;
};

/** A notice with something to press below its words. Only the words are read out by themselves. */
export function Offer({ problem, text, children }: Props) {
  return (
    <div className={problem ? "notice problem" : "notice"}>
      <Icon name="info" className="sm" />
      <div>
        <p role={problem ? "alert" : undefined}>{text}</p>
        {children && <div className="flex">{children}</div>}
      </div>
    </div>
  );
}
