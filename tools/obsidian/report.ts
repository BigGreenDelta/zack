import { maxFileSize } from "../../packages/core/src/file-limit.ts";
import type { Report } from "./import.ts";

const total = <T>(items: T[], name: (item: T) => string) =>
  new Set(items.map(name)).size;

/** Totals without any note names. */
export function reportNumbers(report: Report) {
  const rows: [string, string | number][] = [
    ["Notes", report.notes],
    ["Folders", report.folders],
    ["Other files", report.files],
    ["Size", `${(report.bytes / 1024 / 1024).toFixed(1)} MB`],
    ["Pages to create", report.created],
    ["Pages to update", report.updated],
    ["Pages to move", report.moved],
    ["Notes renamed", report.renamed.length],
    ["Pages to archive", report.archived.length],
    ["Pages to bring back", report.restored],
    ["Pages unchanged", report.unchanged],
    ["Files to upload", report.uploaded],
    ["Conflicts (changed in Zack, left alone)", report.conflicts.length],
    ["Failed", report.failed.length],
    [
      "Links that name nothing",
      `${report.unresolved.length} in ${total(report.unresolved, ({ note }) => note)} notes, ${total(report.unresolved, ({ target }) => target.toLowerCase())} different names`,
    ],
    ["Links found by title or alias only", report.resolvedByTitle],
    ["Links that fit several notes", report.ambiguous.length],
    [
      "Links to a heading or block (open the page at its top)",
      report.headingLinks,
    ],
    ["Names used more than once", report.duplicates.length],
    [
      `Too large (files over ${maxFileSize / 2 ** 20} MB, notes over 9 MB), not carried`,
      report.tooLarge.length,
    ],
    ["Hidden or linked entries, not read", report.skipped.length],
    ["Notes and files left out with --skip", report.leftOut.length],
    ["Notes that are not text, carried as files", report.notText.length],
    ["Callouts converted", report.callouts],
    ["Notes with %% comments %% (Zack shows them)", report.comments.length],
    [
      "Names too long or too many for an alias (kept for the way back)",
      report.aliasesLeftOut.length,
    ],
    ["Notes kept whole for the way back", report.keptWhole.length],
  ];
  if (report.refused) rows.push(["Needs --allow-archive", report.refused]);
  const width = Math.max(...rows.map(([name]) => name.length));
  return [
    `${report.dryRun ? "Dry run, nothing was written. " : ""}Top page: ${report.page}`,
    ...rows.map(([name, value]) => `${name.padEnd(width)}  ${value}`),
  ].join("\n");
}

/** The same with the names, for the vault's owner. */
export function reportNames(report: Report) {
  const section = (title: string, items: string[]) =>
    items.length ? [`## ${title}`, "", ...items.map((i) => `- ${i}`), ""] : [];
  return [
    "# Obsidian import: names",
    "",
    ...section(
      "Conflicts",
      report.conflicts.map((c) => `${c.path} (/wiki/${c.slug}): ${c.why}`),
    ),
    ...section(
      "Failed",
      report.failed.map((f) => `${f.path}: ${f.error}`),
    ),
    ...section(
      "Links that name nothing",
      report.unresolved.map((l) => `${l.note}: ${l.target}`),
    ),
    ...section(
      "Links that fit several notes",
      report.ambiguous.map((l) => `${l.note}: ${l.target} -> ${l.chosen}`),
    ),
    ...section(
      "Names used more than once",
      report.duplicates.map((d) => d.paths.join(", ")),
    ),
    ...section(
      "Too large",
      report.tooLarge.map((f) => `${f.path}: ${f.size} bytes`),
    ),
    ...section("Not read", report.skipped),
    ...section("Left out with --skip", report.leftOut),
    ...section("Not text", report.notText),
    ...section("Comments that become visible", report.comments),
    ...section(
      "Aliases left out",
      report.aliasesLeftOut.map((a) => `${a.note}: ${a.alias}`),
    ),
    ...section("Kept whole", report.keptWhole),
    ...section(
      "Renamed",
      report.renamed.map((r) => `${r.from} -> ${r.to}`),
    ),
    ...section("Archived", report.archived),
  ]
    .join("\n")
    .trimEnd();
}
