import { useRef } from "react";
import { pages } from "../../logic/pages";
import { Avatar } from "./Avatar";
import { Menu, type MenuItem } from "./Menu";

export type AccountMenu = {
  /** Of the account that is logged in. */
  name: string;
  isAdmin: boolean;
  open: boolean;
  onOpen: (open: boolean) => void;
  onLogout: () => void;
};

/** Who is logged in, in the bar of every page that needs a login, and what there is to do about it. */
export function AccountButton({ name, isAdmin, open, onOpen, onLogout }: AccountMenu) {
  const button = useRef<HTMLButtonElement>(null);
  const label = `アカウント：${name}`;
  const items: MenuItem[] = [{ icon: "settings", label: "設定", href: pages.settings, sameTab: true }];
  if (isAdmin) {
    items.push({ icon: "users", label: "アカウント管理", href: pages.accounts, sameTab: true });
    items.push({ icon: "stage", label: "サーバーの設定", href: pages.server, sameTab: true });
  }
  items.push({ icon: "right", label: "ログアウト", onSelect: onLogout });
  return (
    <>
      <button
        ref={button}
        type="button"
        className="account"
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => onOpen(!open)}
        data-addition="account"
      >
        <span className="unseen">{label}</span>
        <Avatar name={name} />
        <span className="ellipsis" aria-hidden="true">
          {name}
        </span>
      </button>
      {open && <Menu anchor={button} label={label} items={items} onClose={() => onOpen(false)} />}
    </>
  );
}
