// The libraries and icons in the built client ask that their copyright notices and licence texts go along with them. The
// build writes them all into one file, and index.html says where it is.
import { readdirSync, readFileSync, realpathSync } from "node:fs";
import { findPackageJSON } from "node:module";
import { dirname, join } from "node:path";
import type { Plugin } from "vite";

const fileName = "third-party-licenses.txt";

type Package = {
  name: string;
  version: string;
  license: string;
  dependencies?: Record<string, string>;
  optionalDependencies?: Record<string, string>;
};

/** Packages without a file for it have it at the top of these. */
const inSource: Record<string, string[]> = {
  "@bufbuild/protobuf": ["dist/esm/index.js", "dist/esm/google/varint.js"],
};

export const licenses: Plugin = {
  name: "licenses",
  apply: "build",
  generateBundle() {
    const all = [...packages(join(import.meta.dirname, "package.json")), icons()];
    this.emitFile({ type: "asset", fileName, source: all.join(`\n\n${"=".repeat(80)}\n\n`) + "\n" });
  },
  transformIndexHtml: (_html, { path }) =>
    // Nobody looks at the page that Egress records.
    path === "/index.html" ? [{ tag: "link", attrs: { rel: "license", href: `/${fileName}` }, injectTo: "head" }] : [],
};

/** What this package needs, with everything that this needs in turn. Some libraries are bundled inside of others. */
function packages(packageFile: string, seen = new Set<string>()): string[] {
  const { dependencies, optionalDependencies } = read(packageFile);
  return Object.keys({ ...dependencies, ...optionalDependencies }).flatMap((name) => {
    const found = findPackageJSON(name, packageFile);
    if (!found) throw new Error(`${name} is not installed`);
    const file = realpathSync(found);
    if (seen.has(file)) return [];
    seen.add(file);
    return [describe(file), ...packages(file, seen)];
  });
}

const read = (packageFile: string): Package => JSON.parse(readFileSync(packageFile, "utf8"));

function describe(packageFile: string): string {
  const { name, version, license } = read(packageFile);
  const folder = dirname(packageFile);
  const files = readdirSync(folder).filter((file) => /^(licen[cs]e|notice|copying|copyright)/i.test(file));
  const texts = [
    ...files.map((file) => readFileSync(join(folder, file), "utf8").trim()),
    ...(inSource[name] ?? []).map((file) => firstComment(readFileSync(join(folder, file), "utf8"))),
  ];
  if (texts.length === 0 || texts.includes("")) throw new Error(`${name} ${version} comes without its licence text`);
  return [`${name} ${version}, ${license}`, ...texts].join("\n\n");
}

const firstComment = (source: string) => (/^(\/\/.*\n)+/.exec(source)?.[0] ?? "").replace(/^\/\/ ?/gm, "").trim();

/** Some icons have the shapes of those of Lucide and Feather. The texts are kept where the repository has them. */
function icons(): string {
  const notices = readFileSync(join(import.meta.dirname, "../../THIRD-PARTY-NOTICES.md"), "utf8");
  const text = /^### Lucide のアイコン$[^]*?^```text\n([^]*?)^```$/m.exec(notices)?.[1];
  if (!text) throw new Error("THIRD-PARTY-NOTICES.md has no licence text for the icons");
  return `Icons with the shapes of Lucide and Feather, ISC and MIT\n\n${text.trim()}`;
}
