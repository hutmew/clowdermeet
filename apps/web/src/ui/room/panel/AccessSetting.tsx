import { useEffect, useState } from "react";
import { getMeeting } from "../../../api";
import { accessName, meetingText } from "../../../logic/messages";
import { AccessChoice } from "../../parts/AccessChoice";
import type { Access } from "../room";

/** Not in the design: who may see and save the recordings. The host changes it, co-hosts read it. */
export function AccessSetting({ room, value, onChange }: Access) {
  return (
    <div className="foot" data-addition="recording-access">
      {onChange ? (
        <Choice room={room} value={value} onChange={onChange} />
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

/** Nothing else in a call needs to know what this meeting can have, so it asks by itself. */
function Choice({ room, ...choice }: Required<Access>) {
  const [texts, setTexts] = useState(false);
  useEffect(() => {
    getMeeting(room).then((meeting) => setTexts(meeting.texts), () => {});
  }, [room]);
  return <AccessChoice {...choice} texts={texts} />;
}
