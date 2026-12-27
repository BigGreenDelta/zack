import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { Entry } from "../src/compile.ts";
import type { Translation } from "../src/translation.ts";
import { generate, loadAreas, root } from "./tools.ts";

export const russianDir = join(root, "packages/i18n/messages-ru");

export function loadRussian(): Translation {
  const areas: Translation = {};
  if (!existsSync(russianDir)) return areas;
  for (const file of readdirSync(russianDir).sort())
    if (file.endsWith(".json"))
      areas[file.slice(0, -5)] = JSON.parse(
        readFileSync(join(russianDir, file), "utf8"),
      );
  return areas;
}

/** The author's texts of one file as they were at a commit. */
function areaAt(ref: string, area: string): Record<string, Entry> {
  try {
    return JSON.parse(
      execFileSync(
        "git",
        ["show", `${ref}:packages/i18n/messages/${area}.json`],
        { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
      ),
    );
  } catch {
    return {};
  }
}

/** `missing ru`: what a translator has left to do. */
export function reportMissing(args: string[]) {
  const usage = "bun run i18n missing ru [<file>] [--since <git ref>]";
  const [language, ...rest] = args;
  if (language !== "ru") throw new Error(usage);
  const at = rest.indexOf("--since");
  const ref = at < 0 ? undefined : rest[at + 1];
  if (at >= 0) {
    if (!ref) throw new Error(usage);
    execFileSync("git", ["rev-parse", "--verify", `${ref}^{commit}`], {
      cwd: root,
      stdio: ["ignore", "ignore", "inherit"],
    });
    rest.splice(at, 2);
  }
  const only = rest[0]?.replace(/\.json$/, "");
  const { web, russian } = generate();
  const areas = loadAreas();
  if (only && !areas[only]) throw new Error(`No messages/${only}.json.`);

  if (ref) {
    const changed: Record<string, unknown> = {};
    for (const area of Object.keys(areas)) {
      if (only && area !== only) continue;
      const before = areaAt(ref, area);
      for (const m of web) {
        const old = before[m.key];
        if (m.area !== area || !old || !russian.has(m.key)) continue;
        if (old.en !== m.texts.en || old.de !== m.texts.de)
          changed[m.key] = { before: old, now: m.texts };
      }
    }
    console.log(JSON.stringify(changed, null, 2));
    return;
  }

  const open = web.filter((m) => !russian.has(m.key));
  if (only) {
    const texts = open
      .filter((m) => m.area === only)
      .map((m) => [m.key, areas[only]?.[m.key]]);
    console.log(JSON.stringify(Object.fromEntries(texts), null, 2));
    return;
  }
  const rows = new Map<string, { open: number; size: number }>();
  for (const m of open) {
    const row = rows.get(m.area) ?? { open: 0, size: 0 };
    row.open++;
    row.size += m.texts.en.length;
    rows.set(m.area, row);
  }
  for (const [area, { open: count, size }] of rows)
    console.log(
      `${String(count).padStart(5)}  ${String(size).padStart(6)} characters  ${area}`,
    );
  console.log(`${open.length} of ${web.length} texts have no Russian yet.`);
}
