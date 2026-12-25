import type { Person } from "../../../media";
import { Avatar } from "../../parts/Avatar";

/** Instead of the pictures while nobody else is there and nothing of one's own is to be seen. */
export function Waiting({ me }: { me: Person }) {
  return (
    <div className="wait">
      <Avatar name={me.name} />
      <h2>ほかの参加者を待っています</h2>
      <p className="quiet">参加者が入ると、ここに表示されます。</p>
    </div>
  );
}
