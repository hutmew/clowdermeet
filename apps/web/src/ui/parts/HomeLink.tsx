import { pages } from "../../logic/pages";
import { Icon } from "./Icon";

/** `className` as for a Button. */
export function HomeLink({ className = "btn sm" }: { className?: string }) {
  return (
    <a href={pages.home} className={className}>
      <Icon name="left" />
      ホームに戻る
    </a>
  );
}
