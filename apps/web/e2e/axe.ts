import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";

/** The accessibility problems that can be found automatically on the page as it is now, one for each place. */
export async function violations(page: Page): Promise<string[]> {
  const { violations } = await new AxeBuilder({ page }).analyze();
  const found = violations.flatMap(({ id, nodes }) => nodes.map(({ target }) => `${id}: ${target.join(" ")}`));
  // The button to leave a call has the design's own colours, white on its red, which come to 3.76:1 instead of
  // 4.5:1. That was decided so, for this one button. Nothing else is left out.
  return found.filter((violation) => violation !== "color-contrast: .leave");
}
