import type { ReactNode } from "react";
import { Brand } from "./Brand";
import { SourceLink } from "./SourceLink";

/** Every page outside a call: the bar on top, the page's own <main>, and the space at its end. */
export function Outside({ beside, children }: { beside?: ReactNode; children: ReactNode }) {
  return (
    <div className="outside">
      <header className="mast spread">
        <Brand />
        {beside}
      </header>
      {children}
      <Space />
    </div>
  );
}

/** A page that only says something, in the middle and without a bar. */
export function OutsideCenter({ children }: { children: ReactNode }) {
  return (
    <div className="outside center">
      {children}
      <Space />
    </div>
  );
}

function Space() {
  return (
    <footer className="space">
      <SourceLink />
    </footer>
  );
}
