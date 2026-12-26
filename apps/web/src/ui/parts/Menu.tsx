import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import { Icon, type IconName } from "./Icon";

export type MenuItem = {
  label: string;
  icon?: IconName;
  /** Given for a choice between several, true for the one in force. */
  checked?: boolean;
  onSelect?: () => void;
  /** Makes it a link, which opens in a new tab. */
  href?: string;
  /** For a link that leads on from this page. */
  sameTab?: boolean;
  /** Its name, if the design does not have it. The gallery leaves such things out. */
  addition?: string;
};

type Props = {
  /** The button that opened it. The menu stands over or under it, and gives the focus back to it. */
  anchor: RefObject<HTMLElement | null>;
  /** What gets the focus back instead, if the menu was opened from somewhere else. */
  returnTo?: RefObject<HTMLElement | null>;
  label: string;
  /** Shows the label above the items. */
  titled?: boolean;
  items: MenuItem[];
  onClose: () => void;
};

/** Whoever renders it keeps whether it is open, so that the gallery can show it open. */
export function Menu({ anchor, returnTo = anchor, label, titled, items, onClose }: Props) {
  const menu = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<Element | null>(null);
  const [position, setPosition] = useState({ left: 0, top: 0 });
  const latest = useRef(onClose);
  latest.current = onClose;

  // Outside the bar that holds the button, whose rules would reach the items, but inside the page's landmark.
  useLayoutEffect(
    () => setPlace(anchor.current?.closest("main") ?? document.querySelector("main") ?? document.body),
    [anchor],
  );

  useLayoutEffect(() => {
    if (!place) return;
    const put = () => {
      if (!anchor.current || !menu.current) return;
      const box = anchor.current.getBoundingClientRect();
      const { offsetWidth: width, offsetHeight: height } = menu.current;
      const below = Math.min(box.bottom + 8, innerHeight - height - 56);
      setPosition({
        left: Math.max(12, Math.min(innerWidth - width - 12, box.x + box.width / 2 - width / 2)),
        top: Math.max(10, box.y > innerHeight / 2 ? box.top - height - 8 : below),
      });
    };
    put();
    menu.current?.querySelector<HTMLElement>("button, a")?.focus();
    addEventListener("resize", put);
    // Where the button is part of a page that scrolls.
    addEventListener("scroll", put, true);
    return () => {
      removeEventListener("resize", put);
      removeEventListener("scroll", put, true);
    };
  }, [place, anchor]);

  useEffect(() => {
    const press = ({ target }: PointerEvent) => {
      if (target instanceof Node && !menu.current?.contains(target) && !anchor.current?.contains(target)) {
        latest.current();
      }
    };
    // Before anything else on the page, which has a use for Escape too.
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      returnTo.current?.focus();
      latest.current();
    };
    document.addEventListener("pointerdown", press, true);
    document.addEventListener("keydown", escape, true);
    return () => {
      document.removeEventListener("pointerdown", press, true);
      document.removeEventListener("keydown", escape, true);
    };
  }, [anchor, returnTo]);

  function move(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === "Tab") {
      // From there the browser goes on by itself. The menu stands at the end of the page.
      returnTo.current?.focus();
      return onClose();
    }
    const buttons = [...event.currentTarget.querySelectorAll<HTMLElement>("button, a")];
    const at = buttons.indexOf(document.activeElement as HTMLElement);
    const next = { ArrowDown: at + 1, ArrowUp: at < 0 ? -1 : at - 1, Home: 0, End: -1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    buttons.at(next % buttons.length)?.focus();
  }

  if (!place) return null;
  return createPortal(
    <div ref={menu} className="pop" role="menu" aria-label={label} style={position} onKeyDown={move}>
      {titled && (
        <div className="menutitle" aria-hidden="true">
          {label}
        </div>
      )}
      {items.map(({ label, icon, checked, onSelect, href, sameTab, addition }, i) => {
        const Item = href ? "a" : "button";
        return (
          <Item
            // Two devices may have the same name.
            key={i}
            {...(href ? { href, ...(!sameTab && { target: "_blank", rel: "noopener noreferrer" }) } : { type: "button" })}
            role={checked === undefined ? "menuitem" : "menuitemradio"}
            aria-checked={checked}
            tabIndex={-1}
            data-addition={addition}
            className={checked ? "active" : undefined}
            onClick={() => {
              // First, because the item may open something that takes the focus.
              returnTo.current?.focus();
              onClose();
              onSelect?.();
            }}
          >
            {icon && <Icon name={icon} />}
            {label}
            {checked && <Icon name="check" className="sm check" />}
          </Item>
        );
      })}
    </div>,
    place,
  );
}
