/** The design shows only the best. Bars that are missing are faint. */
export function Signal({ bars }: { bars: number }) {
  return (
    <span
      className="signal"
      role="img"
      aria-label={bars >= 3 ? "接続良好" : bars > 0 ? "接続が不安定です" : "接続が切れています"}
    >
      {[1, 2, 3, 4].map((bar) => (
        <i key={bar} style={bar > bars ? { opacity: 0.3 } : undefined} />
      ))}
    </span>
  );
}
