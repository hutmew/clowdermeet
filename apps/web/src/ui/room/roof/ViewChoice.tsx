import { useRef, type RefObject } from "react";
import { Icon } from "../../parts/Icon";
import { Menu } from "../../parts/Menu";
import type { Look } from "../look";
import type { RoomActions } from "../room";

const layouts = [
  { layout: "grid", name: "グリッド" },
  { layout: "stage", name: "ステージ" },
] as const;

type Props = {
  look: Look;
  actions: RoomActions;
  /** Its menu leads to the menu here. */
  moreButton: RefObject<HTMLButtonElement | null>;
};

/** The switch between the two layouts, and the same as a menu. */
export function ViewChoice({ look, actions, moreButton }: Props) {
  const group = useRef<HTMLDivElement>(null);
  return (
    <>
      <div ref={group} className="view-choice" role="group" aria-label="会議の表示">
        {layouts.map(({ layout, name }, i) => (
          <button
            key={layout}
            type="button"
            aria-label={name}
            aria-pressed={look.layout === layout}
            title={`${name} (${i + 1})`}
            onClick={() => actions.setLayout(layout)}
          >
            <Icon name={layout} />
            <span>{name}</span>
          </button>
        ))}
      </div>
      {look.menu === "layout" && (
        <Menu
          anchor={group}
          returnTo={moreButton}
          label="レイアウト"
          titled
          items={layouts.map(({ layout, name }) => ({
            icon: layout,
            label: name,
            checked: look.layout === layout,
            onSelect: () => actions.setLayout(layout),
          }))}
          onClose={() => actions.setMenu(null)}
        />
      )}
    </>
  );
}
