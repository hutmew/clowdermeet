import { useRef, type ComponentProps } from "react";
import { pageText } from "../../logic/messages";
import { MeetingSettings, NewLinkQuestion, type NewLink } from "../meeting/MeetingSettings";
import { Button, PassingButton } from "../parts/Button";
import { Dialog } from "../parts/Dialog";
import { Notice } from "../parts/Notice";

export type SettingsDialogProps = {
  onClose: () => void;
  content:
    | { kind: "loading" }
    /** `text` is why, from `apiMessage`. */
    | { kind: "failed"; text: string; onReload: () => void }
    | ({
        kind: "settings";
        /** Whether the question about a new link is open, and how far that is. */
        newLink: NewLink | null;
      } & ComponentProps<typeof MeetingSettings>);
};

/** The settings of the meeting, over the call. They are those of its page. */
export function SettingsDialog({ content, onClose }: SettingsDialogProps) {
  const parts = useRef<HTMLDivElement>(null);
  return (
    <>
      <Dialog
        title="ミーティングの設定"
        onClose={onClose}
        foot={
          <Button className="btn primary wide" onClick={onClose}>
            完了
          </Button>
        }
      >
        <div ref={parts} tabIndex={-1} className="parts">
          {content.kind === "loading" && <p role="status">{pageText.loading}</p>}
          {content.kind === "failed" && (
            <>
              <Notice problem>{content.text}</Notice>
              <PassingButton onClick={content.onReload} onLostFocus={() => parts.current?.focus()}>
                再読み込み
              </PassingButton>
            </>
          )}
          {content.kind === "settings" && <MeetingSettings {...content} />}
        </div>
      </Dialog>
      {content.kind === "settings" && content.newLink && <NewLinkQuestion {...content.newLink} />}
    </>
  );
}
