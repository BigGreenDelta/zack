import { gunzipSync, gzipSync } from "node:zlib";
import type { Zack } from "../../packages/client/src/index.ts";
import { type Kept, marker } from "./markdown.ts";
import { maxPart, sha } from "./vault.ts";
import { each, errorCode, type Remote } from "./zack.ts";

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
  /** Addresses the page had before someone changed it: aliases now. */
  formerly?: string[];
  sha: string;
  mtime: number;
  title: string;
  aliases: string[];
  kept: Kept;
  /** Its page is archived because the import was told to leave it out. */
  leftOut?: boolean;
};
export type FolderEntry = {
  slug: string;
  hash: string;
  was?: string;
  edited?: boolean;
  formerly?: string[];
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
  /** Pages the last refresh archives: the next one does it if it stopped. */
  leaving?: Record<string, FolderEntry>;
  /** The packed files up to the last finished refresh, for a restored page. */
  previous?: string[];
  /** The pages are ordinary ones now: no refresh touches them again. */
  final?: boolean;
};
/** Without a prototype, so that a folder may be called `__proto__`. */
const record = <T>(from: Record<string, T> = {}): Record<string, T> =>
  Object.assign(Object.create(null), from);
export const emptyState = (): State => ({
  version: 1,
  notes: record(),
  folders: record(),
  files: record(),
  gone: record(),
});

/** The hash of a page as it is in Zack, without the addresses it had before. */
export const currentHash = (
  doc: { title: string; bodyMd: string; aliases: string[] },
  entry: { formerly?: string[] } | undefined,
) =>
  pageHash({
    title: doc.title,
    body: doc.bodyMd,
    aliases: doc.aliases.filter((alias) => !entry?.formerly?.includes(alias)),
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

/** The page with this address or alias. */
const anyPage = ({ zack }: Remote, slug: string) =>
  zack.doc.get({ slug }).catch((error) => {
    if (errorCode(error) === "not_found") return undefined;
    throw error;
  });
export async function readPage(remote: Remote, slug: string) {
  const doc = await anyPage(remote, slug);
  // An alias answers too; that is another page.
  return doc?.slug === slug ? doc : undefined;
}

/** Tells whether a page is somewhere below another one. */
export function isBelow(rows: Map<string, Row>, top: string) {
  const byId = new Map([...rows.values()].map((row) => [row.id, row]));
  return (slug: string) => {
    const seen = new Set<string>();
    let row = rows.get(slug);
    while (row && !seen.has(row.id)) {
      seen.add(row.id);
      row = row.parentId ? byId.get(row.parentId) : undefined;
      if (row?.slug === top) return true;
    }
    return false;
  };
}

/**
 * Pages whose address someone changed answer to the old one as an alias.
 * Another page may have that alias too, so it must be below the import's top
 * page, or read exactly as the import wrote it.
 */
export async function followAddresses(
  remote: Remote,
  rows: Map<string, Row>,
  top: string,
  state: State,
) {
  const entries = [state.notes, state.folders, state.gone].flatMap(
    (some): (Entry | FolderEntry)[] => Object.values(some),
  );
  const known = new Set(entries.map(({ slug }) => slug));
  const below = isBelow(rows, top);
  const lost = entries.filter(({ slug }) => !rows.has(slug));
  await each(lost, 6, async (entry) => {
    const doc = await anyPage(remote, entry.slug);
    if (!doc || known.has(doc.slug)) return;
    const formerly = [...(entry.formerly ?? []), entry.slug];
    const hash = currentHash(doc, { formerly });
    if (!below(doc.slug) && hash !== entry.hash && hash !== entry.was) return;
    known.add(doc.slug);
    entry.slug = doc.slug;
    entry.formerly = formerly;
  });
}

export type Top = {
  slug: string;
  body: string;
  updatedAt: string;
  stateFiles: string[];
  /** When the last refresh finished; undefined when it did not. */
  finished?: string;
  state: State;
};

const finalMark = "Imported from an Obsidian vault";
const block = new RegExp(
  `^> \\[!NOTE\\]\\n> (?:${marker}vault|${finalMark})[\\s\\S]*?\\nImport state: [^\\n]*`,
);
/** The packed files the top page links to. */
export function stateLinks(body: string) {
  const own = block.exec(body)?.[0] ?? "";
  return [
    ...own.slice(own.lastIndexOf("\n")).matchAll(/\/api\/v1\/files\/([\w-]+)/g),
  ].map((match) => match[1]);
}
export async function readTop(
  remote: Remote,
  slug: string,
): Promise<Top | undefined> {
  const doc = await anyPage(remote, slug);
  if (!doc) return undefined;
  const own = block.exec(doc.bodyMd)?.[0];
  const stateFiles = stateLinks(doc.bodyMd);
  if (!stateFiles.length && doc.slug !== slug) return undefined;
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
  for (const part of ["notes", "folders", "files", "gone"] as const)
    Object.assign(state, { [part]: record<unknown>(state[part]) });
  return {
    slug: doc.slug,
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
  for (let at = 0; at < data.length; at += maxPart)
    ids.push(
      await remote.upload(
        "obsidian-import-state.json.gz",
        "application/gzip",
        data.subarray(at, at + maxPart),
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
    state.final
      ? `> ${finalMark}. The pages below are ordinary pages: change them here.`
      : `> ${marker}vault. Change the notes in Obsidian: a refresh replaces the pages below.`,
    ">",
    `> ${status} - Notes: ${count(state.notes)} - Files: ${count(state.files)}`,
    "",
    ...looseFiles(loose, state),
    `Import state: ${stateFiles.map((id, index) => `[part ${index + 1}](/api/v1/files/${id})`).join(", ")} (keep it: ${state.final ? "the export needs" : "refresh and export need"} it)`,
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
    ...(state.final
      ? []
      : [
          "> [!NOTE]",
          `> ${marker}folder, \`${path.replaceAll("`", "'")}\`.`,
          "",
        ]),
    ...looseFiles(loose, state),
  ]
    .join("\n")
    .trimEnd();
}
