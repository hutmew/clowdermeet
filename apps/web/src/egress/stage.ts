export type Box = { x: number; y: number; width: number; height: number };

const gap = 8;

/** As many equal places as there are people, as large as 16:9 pictures can get in `area`. */
function grid(people: number, area: Box): Box[] {
  let best = { columns: 1, width: 0 };
  for (let columns = 1; columns <= people; columns++) {
    const rows = Math.ceil(people / columns);
    const width = Math.min(
      (area.width - gap * (columns + 1)) / columns,
      (((area.height - gap * (rows + 1)) / rows) * 16) / 9,
    );
    if (width > best.width) best = { columns, width };
  }
  const { columns, width } = best;
  const height = (width * 9) / 16;
  const rows = Math.ceil(people / columns);
  const top = area.y + (area.height - rows * height - (rows - 1) * gap) / 2;
  return Array.from({ length: people }, (_, n) => {
    const row = Math.floor(n / columns);
    const inRow = Math.min(columns, people - row * columns);
    const left = area.x + (area.width - inRow * width - (inRow - 1) * gap) / 2;
    return { x: left + (n % columns) * (width + gap), y: top + row * (height + gap), width, height };
  });
}

/** Where everybody is in the picture. A shared screen is large, with the people beside it. */
export function arrange(people: number, withScreen: boolean, width: number, height: number) {
  const beside = withScreen ? Math.round(width / 5) : width;
  return {
    screen: withScreen ? { x: 0, y: 0, width: width - beside, height } : null,
    people: grid(people, { x: width - beside, y: 0, width: beside, height }),
  };
}
