import type { RefObject } from "react";
import { IconButton } from "../../parts/Button";
import { Menu, type MenuItem } from "../../parts/Menu";
import { sourceUrl } from "../../parts/SourceLink";
import type { RoomViewProps } from "../room";

type Props = { room: RoomViewProps; button: RefObject<HTMLButtonElement | null> };

/** Everything else, and what has no button of its own in a narrow window. */
export function MoreMenu({ room: { look, ai, records, settings, onLogin, actions }, button }: Props) {
  const open = look.menu === "more";
  const items: (MenuItem | false | undefined)[] = [
    Boolean(records) && { icon: "folder", label: "録画一覧", onSelect: () => actions.setPanel("records") },
    { icon: "settings", label: "機器の設定", onSelect: () => actions.setSettings(true) },
    ai?.caption !== undefined && {
      icon: "cc",
      label: look.captions ? "字幕をオフ" : "字幕をオン",
      onSelect: () => actions.setCaptions(!look.captions),
    },
    { icon: "grid", label: "レイアウト", onSelect: () => actions.setMenu("layout") },
    actions.toggleFullscreen && { icon: "full", label: "全画面表示", onSelect: actions.toggleFullscreen },
    settings && {
      icon: "users",
      label: "ミーティングの設定",
      addition: "meeting-settings",
      onSelect: settings.onOpen,
    },
    onLogin && { icon: "users", label: "ログイン", addition: "login", onSelect: onLogin },
    { icon: "link", label: "ソースコード", addition: "source-link", href: sourceUrl },
  ];
  return (
    <>
      <IconButton
        ref={button}
        icon="more"
        label="その他の操作"
        className="control"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => actions.setMenu(open ? null : "more")}
      />
      {open && (
        <Menu
          anchor={button}
          label="その他の操作"
          items={items.filter((item) => typeof item === "object")}
          onClose={() => actions.setMenu(null)}
        />
      )}
    </>
  );
}
