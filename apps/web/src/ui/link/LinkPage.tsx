import { useState } from "react";
import { inviteAddress } from "../../logic/invite";
import { LinkView } from "./LinkView";

export function LinkPage() {
  const [link, setLink] = useState("");
  const address = inviteAddress(link);
  return (
    <LinkView
      link={link}
      onChange={setLink}
      state={!link.trim() ? "empty" : address ? "usable" : "unusable"}
      onOpen={() => address && window.location.assign(address)}
    />
  );
}
