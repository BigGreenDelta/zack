import { createHash } from "node:crypto";
import { readdir, readFile, stat } from "node:fs/promises";
import { join, posix } from "node:path";
import { maxFileSize } from "../../packages/core/src/file-limit.ts";
import { aliasesOf, baseName, type Links, readFields } from "./markdown.ts";

/** The most Zack takes as JSON, and the size of one part of the packed state. */
export const maxPart = 10 * 1024 * 1024;

export const sha = (data: string | Uint8Array) =>
  createHash("sha256").update(data).digest("hex").slice(0, 24);
export const folderOf = (path: string) => {
  const folder = posix.dirname(path);
  return folder === "." ? "" : folder;
};
/** One spelling for names: some systems store accents as separate signs. */
const key = (text: string) => text.normalize("NFC").toLowerCase();

export type Note = {
  path: string;
  title: string;
  aliases: string[];
  text: string;
  sha: string;
  mtime: number;
};
export type VaultFile = {
  path: string;
  sha: string;
  size: number;
  mtime: number;
};
export type Vault = {
  root: string;
  notes: Map<string, Note>;
  files: Map<string, VaultFile>;
  folders: string[];
  tooLarge: { path: string; size: number }[];
  /** Hidden folders, links to elsewhere: not read. */
  skipped: string[];
  /** `.md` files that are not UTF-8 text: carried as attachments. */
  notText: string[];
};

const utf8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

/** Reads a folder of notes. Nothing in it is ever written. */
export async function readVault(root: string): Promise<Vault> {
  const vault: Vault = {
    root,
    notes: new Map(),
    files: new Map(),
    folders: [],
    tooLarge: [],
    skipped: [],
    notText: [],
  };
  const walk = async (folder: string) => {
    const entries = await readdir(join(root, folder), { withFileTypes: true });
    entries.sort((a, b) => (a.name < b.name ? -1 : 1));
    for (const entry of entries) {
      const path = posix.join(folder, entry.name);
      if (
        entry.name.startsWith(".") ||
        !(entry.isFile() || entry.isDirectory())
      )
        vault.skipped.push(path);
      else if (entry.isDirectory()) {
        vault.folders.push(path);
        await walk(path);
      } else await readOne(path);
    }
  };
  const readOne = async (path: string) => {
    const { size, mtimeMs } = await stat(join(root, path));
    const mtime = Math.round(mtimeMs);
    if (size > maxFileSize) {
      vault.tooLarge.push({ path, size });
      return;
    }
    const data = await readFile(join(root, path));
    const file = { path, sha: sha(data), size: data.length, mtime };
    if (/\.md$/i.test(path)) {
      let text: string | undefined;
      try {
        text = utf8.decode(data);
      } catch {}
      if (text === undefined) vault.notText.push(path);
      // A page goes out as JSON, which has a lower limit than a file.
      else if (JSON.stringify(text).length > maxPart * 0.9) {
        vault.tooLarge.push({ path, size });
        return;
      } else {
        const fields = readFields(text);
        const title = fields.title;
        vault.notes.set(path, {
          path,
          title:
            (typeof title === "string" && title.trim()) ||
            baseName(path).trim() ||
            "Untitled",
          aliases: aliasesOf(fields),
          text,
          sha: file.sha,
          mtime,
        });
        return;
      }
    }
    vault.files.set(path, file);
  };
  await walk("");
  return vault;
}

/**
 * Takes notes, files and folders out of what was read. A name that ends in
 * `/` is a folder with all in it; `keep` wins over `skip`. A name that fits
 * nothing is a mistake, and a page would stay or go that should not.
 */
export function leaveOut(vault: Vault, skip: string[], keep: string[]) {
  const fits = (name: string, path: string) =>
    name.endsWith("/") ? path.startsWith(name) : path === name;
  const paths = [
    ...vault.notes.keys(),
    ...vault.files.keys(),
    ...vault.folders.map((path) => `${path}/`),
  ];
  for (const name of new Set([...skip, ...keep]))
    if (!paths.some((path) => fits(name, path)))
      throw new Error(
        `"${name}" is no note, file or folder of the vault. A folder's name ends with "/".`,
      );
  const out = (path: string) =>
    skip.some((name) => fits(name, path)) &&
    !keep.some((name) => fits(name, path));
  const notes = new Map([...vault.notes].filter(([path]) => out(path)));
  const files = [...vault.files.keys()].filter(out);
  for (const path of notes.keys()) vault.notes.delete(path);
  for (const path of files) vault.files.delete(path);
  const left = [...vault.notes.keys(), ...vault.files.keys()];
  vault.folders = vault.folders.filter(
    (folder) =>
      !out(`${folder}/`) || left.some((path) => path.startsWith(`${folder}/`)),
  );
  return { notes, files };
}

/** Not `svg`: Zack sends every file as plain bytes, and browsers draw no SVG from that. */
const image = /\.(?:png|jpe?g|gif|webp|bmp|avif)$/i;
export const isImage = (path: string) => image.test(path);

const add = (map: Map<string, string[]>, name: string, path: string) => {
  const paths = map.get(name);
  if (paths) paths.push(path);
  else map.set(name, [path]);
};
/** Note names used more than once, by lower-case name. */
export function byName(paths: Iterable<string>, name = baseName) {
  const names = new Map<string, string[]>();
  for (const path of paths) add(names, key(name(path)), path);
  return names;
}

/** Finds what a link means, the way Obsidian does: path, then nearest name. */
export function linkIndex(
  notes: { path: string; title: string; aliases: string[] }[],
  files: Iterable<string>,
) {
  const fileName = (path: string) => posix.basename(path);
  const paths = new Map<string, string>();
  const spoken = new Map<string, string[]>();
  const names = byName(notes.map(({ path }) => path));
  const fileNames = new Map<string, string[]>();
  for (const { path, title, aliases } of notes) {
    paths.set(key(path), path);
    for (const name of new Set([title, ...aliases].map(key)))
      add(spoken, name, path);
  }
  for (const path of files) {
    paths.set(key(path), path);
    add(fileNames, key(fileName(path)), path);
  }
  return (target: string, from: string) => {
    const wanted = key(target.trim().replace(/^\/+/, ""));
    const near = key(posix.normalize(posix.join(folderOf(from), wanted)));
    for (const path of wanted.startsWith(".") ? [near] : [wanted, near])
      for (const exact of [`${path}.md`, path]) {
        const found = paths.get(exact);
        if (found) return { path: found, ambiguous: false, bySpoken: false };
      }
    const tail = wanted.replace(/^(?:\.{1,2}\/)+/, "");
    const candidates = (
      names.get(key(baseName(tail))) ??
      fileNames.get(fileName(tail)) ??
      []
    ).filter((path) =>
      `/${key(path).replace(/\.md$/, "")}`.endsWith(
        `/${tail.replace(/\.md$/, "")}`,
      ),
    );
    if (!candidates.length) {
      const said = spoken.get(wanted) ?? [];
      return said.length === 1
        ? { path: said[0], ambiguous: false, bySpoken: true }
        : undefined;
    }
    const [path] = [...candidates].sort(
      (a, b) =>
        Number(folderOf(b) === folderOf(from)) -
          Number(folderOf(a) === folderOf(from)) ||
        a.split("/").length - b.split("/").length ||
        (a < b ? -1 : 1),
    );
    return { path, ambiguous: candidates.length > 1, bySpoken: false };
  };
}

/** How notes and files of the vault are written in a link. */
export function linkNames(
  notes: Record<string, { slug: string; formerly?: string[] }>,
  files: Record<string, { id: string }>,
): Pick<Links, "noteName" | "fileName"> {
  const shortest = (
    entries: [string, string][],
    name: (path: string) => string,
    whole: (path: string) => string,
  ) => {
    const names = byName(
      entries.map(([path]) => path),
      name,
    );
    return new Map(
      entries.map(([path, id]) => [
        id,
        names.get(key(name(path)))?.length === 1 ? name(path) : whole(path),
      ]),
    );
  };
  const pages = shortest(
    Object.entries(notes).map(([path, { slug }]) => [path, slug]),
    baseName,
    (path) => path.replace(/\.md$/i, ""),
  );
  const attachments = shortest(
    Object.entries(files).map(([path, { id }]) => [path, id]),
    (path) => posix.basename(path),
    (path) => path,
  );
  // Texts written before the address changed have the old one.
  const now = new Map(
    Object.values(notes).flatMap(({ slug, formerly = [] }) =>
      formerly.map((old) => [old, slug]),
    ),
  );
  return {
    noteName: (slug) => pages.get(slug) ?? pages.get(now.get(slug) ?? ""),
    fileName: (id) => {
      const name = attachments.get(id);
      return name === undefined ? undefined : { name, image: isImage(name) };
    },
  };
}

/** A page address from a name; other alphabets get one from the path. */
export function freeSlug(name: string, path: string, taken: Set<string>) {
  const plain = (text: string) =>
    text
      .normalize("NFKD")
      .replace(/\p{M}/gu, "")
      .toLowerCase()
      .replace(/ß/g, "ss")
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 60)
      .replace(/-+$/, "");
  const letters = name.match(/\p{L}|\p{N}/gu)?.length ?? 0;
  const own = plain(name);
  const base =
    own.replaceAll("-", "").length * 2 > letters && own
      ? own
      : `note-${sha(path).slice(0, 8)}`;
  const folder = plain(posix.basename(folderOf(path)));
  const options = [base, ...(folder ? [`${folder.slice(0, 18)}-${base}`] : [])];
  let slug = options.find((option) => !taken.has(option));
  for (let n = 2; !slug; n++)
    if (!taken.has(`${base}-${n}`)) slug = `${base}-${n}`;
  taken.add(slug);
  return slug;
}
