import { gunzipSync, gzipSync } from "node:zlib";
import type { Zack } from "../../packages/client/src/index.ts";
import { type Kept, marker } from "./markdown.ts";
import { maxFile, sha } from "./vault.ts";
import { errorCode, type Remote } from "./zack.ts";

export type Row = Awaited<ReturnType<Zack["doc"]["list"]>>[number];
export type Page = {
  slug: string;
  title: string;
  body: string;
  aliases: string[];
};
export type Entry = {
  slug: string;
  /** The page as last written, and as it was before that. */
  hash: string;
  was?: string;
  /** Someone changed the page in Zack: looked at again every time. */
  edited?: boolean;
  sha: string;
  mtime: number;
  title: string;
  aliases: string[];
  kept: Kept;
};
export type FolderEntry = {
  slug: string;
  hash: string;
  was?: string;
  edited?: boolean;
};
export type FileEntry = {
  id: string;
  sha: string;
  size: number;
  mtime: number;
};
/**
 * What the pages do not show, as one packed file beside the import's top
 * page. It is uploaded before the pages change, with the old and the new
 * hash of each, so a refresh that stopped half-way is simply run again.
 */
export type State = {
  version: 1;
  notes: Record<string, Entry>;
  folders: Record<string, FolderEntry>;
  files: Record<string, FileEntry>;
  /** Notes deleted in Obsidian; their pages are archived. */
  gone: Record<string, Entry>;
};
export const emptyState = (): State => ({
  version: 1,
  notes: {},
  folders: {},
  files: {},
  gone: {},
});

export const pageHash = (page: Omit<Page, "slug">) =>
  sha(JSON.stringify([page.title.trim(), page.body, [...page.aliases].sort()]));

export async function allRows({ zack }: Remote) {
  const rows = new Map<string, Row>();
  for (let offset = 0; ; offset += 500) {
    const some = await zack.doc.list({ archived: true, limit: 500, offset });
    for (const row of some) rows.set(row.slug, row);
    if (some.length < 500) return rows;
  }
}

export async function readPage({ zack }: Remote, slug: string) {
  const doc = await zack.doc.get({ slug }).catch((error) => {
    if (errorCode(error) === "not_found") return undefined;
    throw error;
  });
  // An alias answers too; that is another page.
  return doc?.slug === slug ? doc : undefined;
}

export type Top = {
  body: string;
  updatedAt: string;
  stateFiles: string[];
  /** When the last refresh finished; undefined when it did not. */
  finished?: string;
  state: State;
};

const block = new RegExp(
  `^> \\[!NOTE\\]\\n> ${marker}vault[\\s\\S]*?\\nImport state: [^\\n]*`,
);
export async function readTop(
  remote: Remote,
  slug: string,
): Promise<Top | undefined> {
  const doc = await readPage(remote, slug);
  if (!doc) return undefined;
  const own = block.exec(doc.bodyMd)?.[0];
  const line = own?.slice(own.lastIndexOf("\n"));
  const stateFiles = [
    ...(line ?? "").matchAll(/\/api\/v1\/files\/([\w-]+)/g),
  ].map((match) => match[1]);
  if (!stateFiles.length)
    throw new Error(
      `The page "${slug}" exists and is not an Obsidian import. Choose another one with --page.`,
    );
  const parts: Uint8Array[] = [];
  for (const id of stateFiles) parts.push((await remote.download(id)).data);
  const state = JSON.parse(
    gunzipSync(Buffer.concat(parts)).toString(),
  ) as State;
  if (state.version !== 1)
    throw new Error("This import was made by a newer version of the tool.");
  return {
    body: doc.bodyMd,
    updatedAt: doc.updatedAt,
    stateFiles,
    finished: /Last refresh: (\d{4}-[\dT:.Z-]+)/.exec(own ?? "")?.[1],
    state,
  };
}

export async function saveState(remote: Remote, state: State) {
  const data = gzipSync(JSON.stringify(state), { level: 9 });
  const ids: string[] = [];
  for (let at = 0; at < data.length; at += maxFile)
    ids.push(
      await remote.upload(
        "obsidian-import-state.json.gz",
        "application/gzip",
        data.subarray(at, at + maxFile),
      ),
    );
  return ids;
}

/** The top page's own block; text people add below it stays. */
export function topBody(
  before: string | undefined,
  status: string,
  state: State,
  stateFiles: string[],
  loose: string[],
) {
  const count = (items: object) => Object.keys(items).length;
  const text = [
    "> [!NOTE]",
    `> ${marker}vault. Change the notes in Obsidian: a refresh replaces the pages below.`,
    ">",
    `> ${status} - Notes: ${count(state.notes)} - Files: ${count(state.files)}`,
    "",
    ...looseFiles(loose, state),
    `Import state: ${stateFiles.map((id, index) => `[part ${index + 1}](/api/v1/files/${id})`).join(", ")} (keep it: refresh and export need it)`,
  ].join("\n");
  return before === undefined ? text : before.replace(block, () => text);
}

function looseFiles(paths: string[], state: State) {
  if (!paths.length) return [];
  const label = (path: string) =>
    path.slice(path.lastIndexOf("/") + 1).replace(/[\\`*_[\]<>~]/g, "\\$&");
  return [
    "Files no note links to:",
    "",
    ...paths.map(
      (path) => `- [${label(path)}](/api/v1/files/${state.files[path].id})`,
    ),
    "",
  ];
}

export function folderBody(path: string, loose: string[], state: State) {
  return [
    "> [!NOTE]",
    `> ${marker}folder, \`${path.replaceAll("`", "'")}\`.`,
    ...(loose.length ? ["", ...looseFiles(loose, state)] : []),
  ]
    .join("\n")
    .trimEnd();
}
