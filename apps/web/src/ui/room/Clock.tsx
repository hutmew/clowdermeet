import { formatDuration } from "../../logic/recording";
import { useNow } from "../hooks";

/** How long something has been going on. `since` is on the server's clock. */
export function Clock({ since, label }: { since: number; label: string }) {
  const now = useNow(true);
  return (
    <span className="time" role="timer" aria-label={label}>
      {formatDuration(now - since)}
    </span>
  );
}
