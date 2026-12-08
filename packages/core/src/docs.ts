import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import type { Area, AreaState } from "./area-definitions.ts";

const rootCandidates = ["./docs/", "../docs/", "../../../docs/"];
function docsRoot() {
  const root = rootCandidates
    .map((path) => new URL(path, import.meta.url))
    .find((url) => existsSync(new URL("setup.md", url)));
  if (!root) throw new Error("Missing bundled Zack documentation.");
  return root;
}

function markdownFiles(directory: URL, pattern: RegExp) {
  return readdirSync(directory)
    .filter((file) => pattern.test(file))
    .sort();
}
const guideName = /^[a-z][a-z0-9-]*\.md$/;
const stableTitles: Record<string, string> = {
  setup: "Connect a CLI or MCP client",
  time: "Time tracking, reports and Clockify import",
  deletion: "Delete workspace records safely",
  slack: "Slack integration",
  extraction: "Transcript and voice extraction",
};

function skillPaths(root: URL) {
  return [
    "SKILL.md",
    ...markdownFiles(new URL("agents/skill/references/", root), guideName).map(
      (file) => `references/${file}`,
    ),
  ];
}

function docPaths(root: URL) {
  return new Map<string, string>([
    ...markdownFiles(root, guideName).map(
      (file) => [file.slice(0, -3), file] as const,
    ),
    ...markdownFiles(new URL("integrations/", root), guideName).map(
      (file) => [file.slice(0, -3), `integrations/${file}`] as const,
    ),
    ...skillPaths(root).map(
      (file) =>
        [
          file === "SKILL.md"
            ? "skill"
            : `skill/${file.slice("references/".length, -3)}`,
          `agents/skill/${file}`,
        ] as const,
    ),
  ]);
}

const guideAreas: Record<string, Area> = {
  time: "time",
  ideen: "ideas",
  asse: "asse",
  wiki: "wiki",
  "skill/time": "time",
  "skill/ideen": "ideas",
  "skill/asse": "asse",
  "skill/wiki": "wiki",
  slack: "slack",
  runner: "runner",
  "skill/runner": "runner",
};

export function guideArea(name: string): Area | undefined {
  return Object.hasOwn(guideAreas, name) ? guideAreas[name] : undefined;
}

function readDoc(root: URL, name: string, file: string, areas?: AreaState) {
  let markdown = readFileSync(new URL(file, root), "utf8");
  if (areas && name === "skill") {
    markdown = markdown
      .split("\n")
      .filter((line) => {
        const match = /references\/([a-z-]+)\.md/.exec(line);
        const area = match && guideArea(`skill/${match[1]}`);
        return !area || areas[area];
      })
      .join("\n");
  }
  if (areas && name === "skill/code-mode" && !areas.wiki)
    markdown = markdown.replace(
      /^## Patch a phrase across matching pages[\s\S]*?(?=^If a run fails)/m,
      "",
    );
  if (areas && name === "skill/code-mode" && (!areas.time || !areas.wiki))
    markdown = markdown.replace(
      /^## Publish weekly time totals[\s\S]*?(?=^## |$(?![\s\S]))/m,
      "",
    );
  if (areas && name === "skill/requests" && !areas.runner)
    markdown = `${markdown.split("\n## Agent handoffs")[0].trimEnd()}\n`;
  const title = stableTitles[name] ?? /^# (.+)$/m.exec(markdown)?.[1] ?? name;
  return { name, title, markdown };
}

export function bundledDocs(areas?: AreaState) {
  const root = docsRoot();
  return new Map(
    [...docPaths(root)]
      .filter(([name]) => {
        const area = guideArea(name);
        return !areas || !area || areas[area];
      })
      .map(([name, file]) => [name, readDoc(root, name, file, areas)]),
  );
}

export function bundledDoc(name: string, areas?: AreaState) {
  const root = docsRoot();
  const file = docPaths(root).get(name);
  return file === undefined ? undefined : readDoc(root, name, file, areas);
}

export function readBundledDoc(name: string) {
  const guide = bundledDoc(name);
  if (!guide) throw new Error(`Missing bundled Zack documentation: ${name}.`);
  return guide.markdown;
}

export function skillBundle(serverVersion: string, areas?: AreaState) {
  const root = docsRoot();
  const files = Object.fromEntries(
    skillPaths(root).flatMap((file) => {
      const name =
        file === "SKILL.md"
          ? "skill"
          : `skill/${file.slice("references/".length, -3)}`;
      const area = guideArea(name);
      return areas && area && !areas[area]
        ? []
        : [[file, readDoc(root, name, `agents/skill/${file}`, areas).markdown]];
    }),
  );
  const digest = createHash("sha256")
    .update(JSON.stringify(files))
    .digest("hex");
  return { version: `${serverVersion}.${digest}`, files };
}
