import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync } from "node:fs";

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

function readDoc(root: URL, name: string, file: string) {
  const markdown = readFileSync(new URL(file, root), "utf8");
  const title = stableTitles[name] ?? /^# (.+)$/m.exec(markdown)?.[1] ?? name;
  return { name, title, markdown };
}

export function bundledDocs() {
  const root = docsRoot();
  return new Map(
    [...docPaths(root)].map(([name, file]) => [
      name,
      readDoc(root, name, file),
    ]),
  );
}

export function bundledDoc(name: string) {
  const root = docsRoot();
  const file = docPaths(root).get(name);
  return file === undefined ? undefined : readDoc(root, name, file);
}

export function readBundledDoc(name: string) {
  const guide = bundledDoc(name);
  if (!guide) throw new Error(`Missing bundled Zack documentation: ${name}.`);
  return guide.markdown;
}

export function skillBundle(serverVersion: string) {
  const root = docsRoot();
  const files = Object.fromEntries(
    skillPaths(root).map((file) => [
      file,
      readFileSync(new URL(`agents/skill/${file}`, root), "utf8"),
    ]),
  );
  const digest = createHash("sha256")
    .update(JSON.stringify(files))
    .digest("hex");
  return { version: `${serverVersion}.${digest}`, files };
}

/** The setup paths besides the shell one, served at `/setup/<name>.md`. */
export const setupPages = ["mcp", "chat", "http", "more"] as const;
export function readSetupPage(name: string) {
  if (!(setupPages as readonly string[]).includes(name)) return undefined;
  return readFileSync(new URL(`setup/${name}.md`, docsRoot()), "utf8");
}

/** The Slack app manifest the Slack guide points at. */
export function readSlackManifest() {
  return readFileSync(new URL("slack-manifest.yaml", docsRoot()), "utf8");
}
