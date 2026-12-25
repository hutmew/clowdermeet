import { useRef, type RefObject } from "react";
import { IconButton } from "../../parts/Button";
import type { DeviceField } from "../../parts/Devices";
import type { IconName } from "../../parts/Icon";
import { Menu } from "../../parts/Menu";
import type { Look, MenuName } from "../look";
import type { RoomActions } from "../room";

type Props = {
  button: RefObject<HTMLButtonElement | null>;
  icon: IconName;
  label: string;
  off: boolean;
  onPress: () => void;
  menu: { name: MenuName; icon: IconName; title: string; field: DeviceField };
  onPick: (id: string) => void;
  look: Look;
  actions: RoomActions;
};

/** Switches the microphone or the camera, with a small menu beside it to choose another one. */
export function DeviceControl({ button, icon, label, off, onPress, menu, onPick, look, actions }: Props) {
  const arrow = useRef<HTMLButtonElement>(null);
  const open = look.menu === menu.name;
  return (
    <div className="split">
      <IconButton
        ref={button}
        icon={icon}
        label={label}
        className={off ? "control off" : "control"}
        onClick={onPress}
      />
      <IconButton
        ref={arrow}
        icon="up"
        label={`${menu.title}を選択`}
        className="arrow"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => actions.setMenu(open ? null : menu.name)}
      />
      {open && (
        <Menu
          anchor={arrow}
          label={menu.title}
          titled
          items={[
            ...menu.field.options.map((option) => ({
              icon: menu.icon,
              label: option.label,
              checked: option.id === menu.field.value,
              onSelect: () => onPick(option.id),
            })),
            { icon: "settings", label: "機器の設定", onSelect: () => actions.setSettings(true) },
          ]}
          onClose={() => actions.setMenu(null)}
        />
      )}
    </div>
  );
}
