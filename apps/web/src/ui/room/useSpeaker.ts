import { useState } from "react";
import type { Person } from "../../media";

/** Who of them spoke last, by id. It stays with somebody as long as they go on, also when another one joins in. */
export function useSpeaker(people: Person[]): string | null {
  const [last, setLast] = useState<string | null>(null);
  const speaking = people.filter((person) => person.speaking);
  const now = speaking.find(({ id }) => id === last) ?? speaking[0];
  if (now && now.id !== last) setLast(now.id);
  return now?.id ?? last;
}
