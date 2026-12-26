/**
 * A short text in the middle of a page. If it does not fit on one line, it breaks after a sentence or a comma rather
 * than inside a word.
 */
export function Sentences({ children }: { children: string }) {
  return children.split(/(?<=[。？])/).map((sentence) => (
    <span key={sentence} className="sentence">
      {sentence.split(/(?<=、)/).map((clause) => (
        <span key={clause} className="sentence">
          {clause}
        </span>
      ))}
    </span>
  ));
}
