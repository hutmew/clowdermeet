// The design shows four people. What becomes of another number is ours, in its spirit.

/** How many pictures of the same size stand along the longer side, and how many along the shorter one. */
export function nearlySquare(count: number): { long: number; short: number } {
  const long = Math.ceil(Math.sqrt(count));
  return { long, short: Math.ceil(count / long) };
}

/** The small pictures beside a large one. One or two do not grow into the places of the others. */
export function smallPlaces(count: number): { places: number; amount: "few" | "usual" | "many" } {
  return { places: Math.max(count, 3), amount: count < 3 ? "few" : count > 4 ? "many" : "usual" };
}
