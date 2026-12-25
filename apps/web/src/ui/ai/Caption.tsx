import { aiName, type CaptionText } from "./ai";

/** What is being said, over the pictures or under a shared screen. */
export function Caption({ who, text }: CaptionText) {
  return (
    <div className="caption">
      {who === "ai" ? (
        <span>
          {`${aiName}　`}
          <b>{text || "…"}</b>
        </span>
      ) : (
        <span>{`${who.name}　${text}`}</span>
      )}
    </div>
  );
}
