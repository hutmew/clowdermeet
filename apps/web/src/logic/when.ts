/** As in the list of recordings, and with the year if it is not this one. */
export function dateAndTime(milliseconds: number, now = Date.now()): string {
  const date = new Date(milliseconds);
  const year = date.getFullYear() === new Date(now).getFullYear() ? undefined : "numeric";
  const day = date.toLocaleDateString("ja-JP", { year, month: "long", day: "numeric" });
  return `${day}　${date.toLocaleTimeString("ja-JP", { hour: "numeric", minute: "2-digit" })}`;
}
