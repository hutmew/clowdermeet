import type { ReactNode } from "react";
import { useFocusOnMount } from "../hooks";
import { Icon, type IconName } from "./Icon";
import { OutsideCenter } from "./Outside";
import { Sentences } from "./Sentences";

type Props = {
  icon: IconName;
  title: string;
  text?: ReactNode;
  /** For a text that changes, or that tells about a failure. */
  role?: "status" | "alert";
  /** What there is to press. */
  children?: ReactNode;
};

/** A whole page that only says something. Another `key` makes it a new page, which takes the focus again. */
export function Message({ icon, title, text, role, children }: Props) {
  const heading = useFocusOnMount<HTMLHeadingElement>();
  return (
    <OutsideCenter>
      <main className="error-content">
        <div className="symbol">
          <Icon name={icon} />
        </div>
        <h1 ref={heading} tabIndex={-1}>
          <Sentences>{title}</Sentences>
        </h1>
        {text && <p role={role}>{text}</p>}
        {children}
      </main>
    </OutsideCenter>
  );
}
