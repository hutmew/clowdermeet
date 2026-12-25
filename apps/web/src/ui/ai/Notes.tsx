import { Avatar } from "../parts/Avatar";
import { Icon } from "../parts/Icon";
import type { AiNotes } from "./ai";

type Props = { notes: AiNotes; onToggle: (id: string) => void };

/** What the AI has written down so far. */
export function Notes({ notes: { updated, summary, decisions, tasks }, onToggle }: Props) {
  // For screen readers they come right after the title of the meeting.
  return (
    <div className="notes">
      <section>
        <h3 aria-level={2}>
          <Icon name="sparkle" className="accent" />
          ライブ要約
          <small>{updated}</small>
        </h3>
        <p>{summary}</p>
      </section>
      <section>
        <h3 aria-level={2}>
          <Icon name="done" className="good" />
          決定事項
        </h3>
        <ul>
          {decisions.map((decision) => (
            <li key={decision}>{decision}</li>
          ))}
        </ul>
      </section>
      <section>
        <h3 aria-level={2}>
          <Icon name="tasks" className="warn" />
          次のアクション
        </h3>
        {tasks.map(({ id, text, who, done }) => (
          <button
            key={id}
            type="button"
            className={done ? "task done" : "task"}
            aria-pressed={done}
            aria-label={`${text}　${who.name}`}
            onClick={() => onToggle(id)}
          >
            <i />
            {text}
            <Avatar name={who.name} video={who.video} small />
          </button>
        ))}
      </section>
    </div>
  );
}
