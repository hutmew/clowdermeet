import type { LineId, TranscriptLine } from "../../generated/protocol";

/** So much earlier than its line a recording is played, or the first word would be cut. In seconds. */
const lead = 0.5;

/** Where to begin for something that was said then, in seconds. */
export const beginAt = (ms: number) => Math.max(0, ms / 1000 - lead);

/**
 * The line that is heard at this second: the last one that has begun, which stays it in the silence after it. One that
 * was just pressed is it at once, although the player is still before it. Null before the first one. `lines` are in
 * the order in which they began.
 */
export const playedLine = (lines: Pick<TranscriptLine, "id" | "start_ms">[], seconds: number): LineId | null =>
  // Seconds are not exact, and the player says them only a few times in each.
  lines.findLast(({ start_ms }) => start_ms <= Math.round((seconds + lead) * 1000))?.id ?? null;
