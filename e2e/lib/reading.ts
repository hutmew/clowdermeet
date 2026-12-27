// What can be read in a picture. Apple's text recognition overlooks a small word now and then. What it has overlooked
// is looked for again in the same picture, only larger, and never in a later one, which could show something else.
import { existsSync, mkdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { root, run } from "./stack.ts";

/** From the left and from the top. */
export type Box = { x: number; y: number; width: number; height: number };
export type Words = Box & { text: string };

/** Its size is in the unit of all places in it. */
export type Picture = { path: string; width: number; height: number };

export const roleNames = { host: "ホスト", co_host: "共同ホスト", invited: "招待メンバー", guest: "ゲスト" };

/** All text in a piece of the picture, which is looked at so many times larger. */
export async function readText(picture: Picture, piece: Box = { x: 0, y: 0, ...picture }, larger = 1): Promise<Words[]> {
  const shares = [piece.x / picture.width, piece.y / picture.height, piece.width / picture.width, piece.height / picture.height];
  const { stdout } = await run(await textReader(), [picture.path, ...shares.map(String), String(larger)]);
  return stdout
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      const [x, y, width, height, text] = line.split("\t") as [string, string, string, string, string];
      return {
        text,
        x: piece.x + Number(x) * piece.width,
        y: piece.y + Number(y) * piece.height,
        width: Number(width) * piece.width,
        height: Number(height) * piece.height,
      };
    });
}

/** Name and role in each of these lines of a list, and in whatever else looks like one, as the picture shows them. */
export async function readPeople(picture: Picture, list: Box, lines: Box[]): Promise<Record<string, string>> {
  let words = await readText(picture, list);
  const people: [name: string, role: string][] = [];
  for (const line of lines) {
    const isHere = ({ y, height }: Box) => y + height / 2 > line.y && y + height / 2 < line.y + line.height;
    const found = peopleIn(words.filter(isHere));
    people.push(...(found.length > 0 ? found : await lookCloser(picture, line, peopleIn)));
    words = words.filter((other) => !isHere(other));
  }
  return Object.fromEntries([...people, ...peopleIn(words)]);
}

/** Looks at a piece of the picture again, larger and larger, until `find` finds something in it. */
async function lookCloser<T>(picture: Picture, piece: Box, find: (words: Words[]) => T[]): Promise<T[]> {
  for (const larger of [2, 3, 4, 5]) {
    const found = find(await readText(picture, piece, larger));
    if (found.length > 0) return found;
  }
  return [];
}

/** Whoever has both a name and, right below it, a role. */
function peopleIn(words: Words[]): [name: string, role: string][] {
  return words.flatMap((role): [string, string][] => {
    if (!Object.values(roleNames).includes(role.text)) return [];
    // The first letter of the name stands in a circle to the left.
    const above = words.filter((other) => other.y < role.y && Math.abs(other.x - role.x) < 10);
    const name = above.toSorted((a, b) => b.y - a.y)[0]?.text;
    // Without its last bracket the name was not read to the end.
    if (!name || /[（(][^）)]*$/.test(name)) return [];
    return [[name.replace(/[（(]あなた[）)]$/, ""), role.text]];
  });
}

/** With what was read in it already. */
export type Read = Picture & { words: Words[] };

/**
 * Whether the picture shows this name, which never moves. If it was not read there, pictures of other moments tell
 * where it stands, and only that.
 */
export async function showsName(name: string, picture: Read, others: () => AsyncIterable<Read>): Promise<boolean> {
  // Now and then there is a comma beside it.
  const find = (words: Words[]) => words.filter(({ text }) => text.includes(name));
  if (find(picture.words).length > 0) return true;
  for await (const other of others()) {
    const [place] = find(other.words);
    if (place) return (await lookCloser(picture, around(place), find)).length > 0;
  }
  return false;
}

/** Twice as wide and as high. */
const around = ({ x, y, width, height }: Box): Box => ({
  x: x - width / 2,
  y: y - height / 2,
  width: 2 * width,
  height: 2 * height,
});

/** Builds the small text recognition program once. */
async function textReader(): Promise<string> {
  const source = join(root, "e2e/lib/read-text.swift");
  const program = join(root, "target/e2e/read-text");
  if (!existsSync(program) || statSync(program).mtimeMs < statSync(source).mtimeMs) {
    mkdirSync(join(root, "target/e2e"), { recursive: true });
    const env = { ...process.env, DEVELOPER_DIR: "/Library/Developer/CommandLineTools" };
    await run("swiftc", ["-O", source, "-o", program], { env });
  }
  return program;
}
