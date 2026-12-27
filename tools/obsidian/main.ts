import { writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { compareFolders, exportVault } from "./export.ts";
import { importVault } from "./import.ts";
import { reportNames, reportNumbers } from "./report.ts";
import { connect } from "./zack.ts";

const help = `Copy an Obsidian vault into Zack's wiki, refresh it, and bring it back.

  bun tools/obsidian/main.ts import <folder> [--page <slug>] [--project <slug>] [--parent <slug>]
                                    [--dry-run] [--report <file>] [--overwrite <note>]...
                                    [--allow-archive] [--final]
                                    [--skip <note or folder/>]... [--keep <note or folder/>]...
  bun tools/obsidian/main.ts export <page> <folder>
  bun tools/obsidian/main.ts compare <folder> <folder>

Set ZACK_URL and ZACK_TOKEN (a personal token). A dry run without them checks
the folder only; with them it also shows what a refresh would change.
--report writes the note names to a file and prints numbers only.
--overwrite replaces a page someone changed in Zack; "all" for every one.
--allow-archive goes on when the folder has no notes, or many of them are gone.
--final makes ordinary pages of them, which no later import touches. What the
notes' properties say is then a section "Details" at the end of each page.
--skip leaves a note, a file or a "folder/" out and archives its pages;
--keep brings something in it along all the same.`;

async function main() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      page: { type: "string" },
      project: { type: "string" },
      parent: { type: "string" },
      report: { type: "string" },
      overwrite: { type: "string", multiple: true },
      "dry-run": { type: "boolean" },
      "allow-archive": { type: "boolean" },
      final: { type: "boolean" },
      skip: { type: "string", multiple: true },
      keep: { type: "string", multiple: true },
      help: { type: "boolean", short: "h" },
    },
  });
  const [command, first, second] = positionals;
  const { ZACK_URL, ZACK_TOKEN } = process.env;
  const remote =
    ZACK_URL && ZACK_TOKEN ? connect(ZACK_URL, ZACK_TOKEN) : undefined;
  const need = () => {
    if (!remote) throw new Error("Set ZACK_URL and ZACK_TOKEN.");
    return remote;
  };
  if (!values.help && command === "import" && first && !second) {
    const dryRun = values["dry-run"] ?? false;
    const start = performance.now();
    const report = await importVault({
      folder: resolve(first),
      remote: dryRun ? remote : need(),
      dryRun,
      page: values.page,
      project: values.project,
      parent: values.parent,
      overwrite: values.overwrite,
      allowArchive: values["allow-archive"],
      final: values.final,
      skip: values.skip,
      keep: values.keep,
    });
    console.log(reportNumbers(report));
    if (values.report)
      await writeFile(values.report, `${reportNames(report)}\n`);
    else console.log(`\n${reportNames(report)}`);
    console.log(`\n${((performance.now() - start) / 1000).toFixed(1)} s`);
    if (report.failed.length) process.exitCode = 1;
  } else if (!values.help && command === "export" && first && second) {
    const report = await exportVault(need(), first, resolve(second));
    console.log(JSON.stringify(report, null, 2));
    if (report.failed.length) process.exitCode = 1;
  } else if (!values.help && command === "compare" && first && second) {
    const { same, differences } = await compareFolders(
      resolve(first),
      resolve(second),
    );
    for (const { path, what } of differences) console.log(`${what}: ${path}`);
    console.log(`${same} files are the same, ${differences.length} differ.`);
  } else {
    console.log(help);
    if (!values.help) process.exitCode = 1;
  }
}

main().catch((error) => {
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 1;
});
