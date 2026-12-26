import { accessName, meetingText } from "../../../logic/messages";
import { AccessChoice } from "../../parts/AccessChoice";
import type { Access } from "../room";

/** Not in the design: who may see and save the recordings. The host changes it, co-hosts read it. */
export function AccessSetting({ value, onChange }: Access) {
  return (
    <div className="foot" data-addition="recording-access">
      {onChange ? (
        <AccessChoice value={value} onChange={onChange} />
      ) : (
        <p className="helper">
          {`録画を見たり保存したりできる人: ${accessName[value]}`}
          <br />
          {meetingText.hostOnly}
        </p>
      )}
    </div>
  );
}
