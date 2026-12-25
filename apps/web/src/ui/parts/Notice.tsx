import type { ReactNode } from "react";
import { Icon } from "./Icon";

/** A message inside a page. `problem` turns it red and lets screen readers interrupt. */
export function Notice({ problem, children }: { problem?: boolean; children: ReactNode }) {
  return (
    <div className={problem ? "notice problem" : "notice"} role={problem ? "alert" : "status"}>
      <Icon name="info" className="sm" />
      <span>{children}</span>
    </div>
  );
}
