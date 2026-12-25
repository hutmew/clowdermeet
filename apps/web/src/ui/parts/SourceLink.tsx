/** The licence lets everybody who uses the app over a network have its source. */
export const sourceUrl = "https://github.com/hutmew/clowdermeet";

/** data-addition names what the design does not have, here and elsewhere. src/gallery can leave it out. */
export function SourceLink() {
  return (
    <a href={sourceUrl} target="_blank" rel="noopener noreferrer" data-addition="source-link">
      ソースコード
    </a>
  );
}
