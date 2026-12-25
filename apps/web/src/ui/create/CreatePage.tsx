import { useState } from "react";
import { createRoom, toApiFailure } from "../../api";
import type { CreateRoomResponse } from "../../generated/protocol";
import { apiMessage } from "../../logic/messages";
import { useSay } from "../parts/Toast";
import { CreateView, type RoomDraft } from "./CreateView";
import { InvitesView, type InviteLink } from "./InvitesView";

// Kept for this tab only, so that a reload does not lose the host link.
const storageKey = "clowdermeet:created-room";

type Created = { title: string; response: CreateRoomResponse };

function restore(): Created | null {
  try {
    return JSON.parse(sessionStorage.getItem(storageKey) ?? "null") as Created | null;
  } catch {
    return null;
  }
}

/** The form, and then the links of the meeting that it made. */
export function CreatePage() {
  const [created, setCreated] = useState(restore);

  if (created) {
    return (
      <Invites
        created={created}
        onReset={() => {
          sessionStorage.removeItem(storageKey);
          setCreated(null);
        }}
      />
    );
  }
  return (
    <Create
      onCreated={(next) => {
        sessionStorage.setItem(storageKey, JSON.stringify(next));
        setCreated(next);
      }}
    />
  );
}

function Create({ onCreated }: { onCreated: (created: Created) => void }) {
  const [draft, setDraft] = useState<RoomDraft>({ title: "", hostName: "", coHosts: [], access: "hosts" });
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function create() {
    setCreating(true);
    setError(null);
    const title = draft.title.trim();
    try {
      const response = await createRoom({
        title,
        host_name: draft.hostName.trim(),
        co_host_names: draft.coHosts.map((c) => c.name.trim()).filter(Boolean),
        recording_access: draft.access,
      });
      onCreated({ title, response });
    } catch (e) {
      const failure = toApiFailure(e);
      const unexplained = failure.kind === "api" && failure.code === "internal";
      setError(unexplained ? "会議を作成できませんでした。もう一度お試しください。" : apiMessage(failure));
      setCreating(false);
    }
  }

  return (
    <CreateView draft={draft} onChange={setDraft} creating={creating} error={error} onCreate={() => void create()} />
  );
}

function Invites({ created, onReset }: { created: Created; onReset: () => void }) {
  const say = useSay();
  const { host, co_hosts, guest } = created.response.invites;
  const links: InviteLink[] = [
    { role: "host", name: host.name, url: host.url },
    ...co_hosts.map(({ name, url }) => ({ role: "co_host" as const, name, url })),
    { role: "guest", url: guest.url },
  ];

  async function copy(url: string) {
    try {
      await navigator.clipboard.writeText(url);
      say("リンクをコピーしました");
    } catch {
      say("選択したリンクを手動でコピーしてください。");
    }
  }

  return (
    <InvitesView
      title={created.title}
      hostUrl={host.url}
      links={links}
      onCopy={(url) => void copy(url)}
      onReset={onReset}
    />
  );
}
