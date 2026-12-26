import { nothing, type GalleryViews } from "../../gallery/gallery";
import { now, samples } from "../../gallery/samples";
import { copyByHand } from "../../logic/messages";
import type { Meeting } from "../../generated/protocol";
import { account, control, longName, longTitle, meeting, person } from "../meeting/sample";
import { HomeView, type Meetings } from "./HomeView";

const { people } = samples;

const hour = 3_600_000;

const running = meeting({ people_inside: 4, control: control({ waiting: 2 }), last_used_at: now - 600_000 });
const asCoHost = meeting({
  room_id: "co-host",
  title: "週次レビュー",
  role: "co_host",
  host: person(people.C),
  last_used_at: now - 26 * hour,
});
const asInvited = meeting({
  room_id: "invited",
  title: "リリース準備",
  role: "invited",
  host: person(people.D),
  recording_access: "everyone",
  last_used_at: now - 50 * hour,
  control: null,
});
const notRecorded = { ...asInvited, room_id: "invited-2", title: "公開イベントのリハーサル", people_inside: 12 };
const lastYear = meeting({ room_id: "old", title: `${people.A}さんのミーティング`, last_used_at: now - 400 * 24 * hour });

const some: Meeting[] = [running, asCoHost, asInvited, { ...notRecorded, recording_access: "hosts" }, lastYear];

const many = Array.from({ length: 20 }, (_, i): Meeting => {
  const sample = some[i % some.length]!;
  return {
    ...sample,
    room_id: `many-${i}`,
    title: i % 4 === 1 ? longTitle : i === 0 ? longTitle : `${sample.title} ${i + 1}`,
    host: sample.role === "host" ? sample.host : person(longName),
    last_used_at: now - i * 7 * hour,
  };
});

const list = (meetings: Meeting[], more: Partial<Extract<Meetings, { kind: "list" }>> = {}): Meetings => ({
  kind: "list",
  meetings,
  stale: false,
  ...more,
});

const home = (meetings: Meetings, more: Partial<Parameters<typeof HomeView>[0]> = {}) => (
  <HomeView
    account={account()}
    link=""
    onLink={nothing}
    linkUnusable={false}
    onOpenLink={nothing}
    meetings={meetings}
    onCopy={nothing}
    byHand={null}
    {...more}
  />
);

const first = home(list(some));
const crowded = home(list(many, { onShowMore: nothing }));

export const views: GalleryViews = {
  home: { node: first, addition: true },
  "home-narrow": { node: first, addition: true },
  "home-empty": { node: home(list([])), addition: true },
  "home-loading": { node: home({ kind: "loading" }), addition: true },
  "home-unreachable": { node: home({ kind: "failed", onReload: nothing }), addition: true },
  "home-stale": { node: home(list(some, { stale: true })), addition: true },
  "home-many": { node: crowded, addition: true },
  "home-many-narrow": { node: crowded, addition: true },
  "home-menu": { node: home(list(some), { account: account({ isAdmin: true, open: true }) }), addition: true },
  "home-link-unusable": {
    node: home(list(some), { link: "https://meet.example/", linkUnusable: true }),
    addition: true,
  },
  "home-copy-failed": {
    node: home(list(some), { byHand: running.room_id }),
    toast: copyByHand,
    after: () => document.querySelector<HTMLInputElement>(".invite input")?.select(),
    addition: true,
  },
};
