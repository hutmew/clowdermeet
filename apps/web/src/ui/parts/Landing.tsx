import { useEffect, useRef, type ReactNode } from "react";
import { Icon, type IconName } from "./Icon";

type Props = {
  icon: IconName;
  eyebrow: string;
  title: string;
  text?: ReactNode;
  /** The form, or whatever else has the class `fields`. */
  children?: ReactNode;
};

/** A title above a form, in front of the lines. */
export function Landing({ icon, eyebrow, title, text, children }: Props) {
  const main = useRef<HTMLElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    // As on every new screen, unless the form has it already. See `useFormFocus`.
    if (!main.current?.contains(document.activeElement)) heading.current?.focus();
  }, []);
  return (
    <main ref={main} className="landing">
      <section className="intro">
        <Art />
        <div>
          <div className="eyebrow">
            <Icon name={icon} />
            {eyebrow}
          </div>
          <h1 ref={heading} tabIndex={-1}>
            {title}
          </h1>
          {text && <p>{text}</p>}
        </div>
      </section>
      {children}
    </main>
  );
}

const lines = Array.from(
  { length: 42 },
  (_, i) => `M-2 ${120 + i * 1.5} Q70 ${6 + i * 4} 128 ${170 + i} T270 146 T400 198 T525 ${29 + i * 4}`,
);

function Art() {
  return (
    <div className="art" aria-hidden="true">
      <svg viewBox="0 0 500 300" preserveAspectRatio="none" fill="none" stroke="url(#wave)" strokeWidth=".95">
        <defs>
          <linearGradient id="wave" x2="1" y2=".45">
            <stop stopColor="currentColor" />
            <stop offset=".52" stopColor="#804b43" />
            <stop offset="1" stopColor="#ffbd87" />
          </linearGradient>
        </defs>
        {lines.map((d) => (
          <path key={d} d={d} />
        ))}
      </svg>
    </div>
  );
}
