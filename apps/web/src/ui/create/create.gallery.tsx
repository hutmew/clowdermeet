import { nothing, type GalleryViews } from "../../gallery/gallery";
import { samples } from "../../gallery/samples";
import { CreateView, type RoomDraft } from "./CreateView";
import { InvitesView, type InviteLink } from "./InvitesView";

const { title, people } = samples;

const create = (coHosts: string[], more: Partial<Parameters<typeof CreateView>[0]> = {}) => (
  <CreateView
    draft={draft({ coHosts: coHosts.map((name, key) => ({ key, name })) })}
    onChange={nothing}
    creating={false}
    error={null}
    onCreate={nothing}
    hostExample={samples.hostExample}
    {...more}
  />
);

const draft = (part: Partial<RoomDraft>): RoomDraft => ({
  title,
  hostName: people.A,
  coHosts: [],
  access: "hosts",
  ...part,
});

const ten = Array.from({ length: 10 }, (_, i) => `共同ホスト ${i + 1}`);

const host: InviteLink = { role: "host", name: people.A, url: "https://meet.example/join/host-na74" };
const coHost: InviteLink = { role: "co_host", name: people.B, url: "https://meet.example/join/co-1-ke32" };
const guest: InviteLink = { role: "guest", url: "https://meet.example/join/team-7fn2" };

const invites = (...links: InviteLink[]) => (
  <InvitesView title={title} hostUrl={host.url} links={links} onCopy={nothing} onReset={nothing} />
);

export const views: GalleryViews = {
  create: { node: create([people.B]) },
  "create-empty": { node: create([], { draft: draft({ title: "", hostName: "" }) }) },
  "create-full": { node: create(ten) },
  "create-full-scrolled": {
    node: create(ten),
    after: () => document.getElementById("root")?.scrollTo(0, 10_000),
  },
  "create-error": {
    node: create([people.B], { error: "会議を作成できませんでした。もう一度お試しください。" }),
  },
  "create-added": {
    node: create([people.B, ""]),
    after: () => {
      // As somebody gets there in a low window: the button is in sight, and the new field takes its place.
      const field = document.querySelector<HTMLElement>("[aria-label=共同ホスト2の名前]");
      const add = document.querySelector(".btn.add");
      if (!field?.parentElement || !add) return;
      field.parentElement.style.display = "none";
      if (add.getBoundingClientRect().bottom > innerHeight) add.scrollIntoView({ block: "center" });
      field.parentElement.style.display = "";
      field.focus();
    },
  },
  invites: { node: invites(host, coHost, guest) },
  "invites-none": { node: invites(host, guest) },
  "invites-copied": {
    node: invites(host, coHost, guest),
    toast: samples.copied,
    after: () => document.querySelector<HTMLInputElement>(".invite input")?.select(),
  },
  "create-busy": { node: create([people.B], { creating: true }), addition: true },
};
