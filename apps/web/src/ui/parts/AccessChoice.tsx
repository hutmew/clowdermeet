import type { RecordingAccess } from "../../generated/protocol";
import { accessHint, accessName } from "../../logic/messages";
import { Segments } from "./Segments";

type Props = {
  value: RecordingAccess;
  /** Whether this server has texts of recordings, or makes some: `LoginOptions.texts`. False as long as nobody knows. */
  texts: boolean;
  onChange: (access: RecordingAccess) => void;
};

/** Not in the design: who sees and saves the recordings of a meeting. */
export function AccessChoice({ value, texts, onChange }: Props) {
  return (
    <Segments
      label="録画を見たり保存したりできる人"
      choices={(["hosts", "everyone"] as const).map((access) => ({ value: access, label: accessName[access] }))}
      value={value}
      onChange={onChange}
      hint={value === "everyone" && accessHint(texts)}
      addition="recording-access"
    />
  );
}
