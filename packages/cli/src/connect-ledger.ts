import { createHash, randomUUID } from "node:crypto";
import {
  lstat,
  mkdir,
  readFile,
  realpath,
  rename,
  rm,
  stat,
  writeFile,
} from "node:fs/promises";
import { dirname, join } from "node:path";
import {
  applyEdits,
  type Edit,
  findNodeAtLocation,
  getNodeValue,
  type JSONPath,
  modify,
  type ParseError,
  parseTree,
} from "jsonc-parser";
import { directory, saveJson } from "./client.ts";
import type { Harness } from "./hook-events.ts";
import type { StandingIdentity } from "./standing-block.ts";

const digest = (text: string) =>
  createHash("sha256").update(text).digest("hex");
function entryHash(value: unknown): string {
  return digest(
    JSON.stringify(value, (_key, item) =>
      item && typeof item === "object" && !Array.isArray(item)
        ? Object.fromEntries(
            Object.keys(item)
              .sort()
              .map((key) => [key, item[key]]),
          )
        : item,
    ),
  );
}

type Entry = {
  id: string;
  path: string;
  before: string | null;
  after: string;
  offset: number;
  length: number;
  bytes?: number;
  original: string;
  hash: string;
  json?: {
    path: JSONPath;
    array: boolean;
    hash: string;
    created?: JSONPath;
    createdHash?: string;
    arrayCreated?: boolean;
  };
};
export type ConnectLedger = {
  schema: 1;
  identity: StandingIdentity;
  profile: string;
  harnesses: Harness[];
  skills: { harness: Harness; root: string }[];
  entries: Entry[];
};

const receipt = () => join(directory, "connect-install.json");
export async function readConnectLedger(): Promise<ConnectLedger | null> {
  const raw = await readFile(receipt(), "utf8").catch(
    (error: NodeJS.ErrnoException) => {
      if (error.code !== "ENOENT") throw error;
      return null;
    },
  );
  if (raw === null) return null;
  const ledger = JSON.parse(raw) as ConnectLedger;
  if (ledger.schema !== 1 || !Array.isArray(ledger.entries))
    throw new Error("Invalid Zack connect ledger.");
  return ledger;
}
export async function saveConnectLedger(ledger: ConnectLedger | null) {
  if (ledger) await saveJson(receipt(), ledger);
  else await rm(receipt(), { force: true });
}

export async function withConnectLock<T>(callback: () => Promise<T>) {
  const lock = join(directory, "connect-install.lock");
  await mkdir(directory, { recursive: true, mode: 0o700 });
  try {
    await mkdir(lock);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "EEXIST") throw error;
    throw new Error(
      `Another Zack setup holds ${lock}. If it stopped, remove the empty lock directory and retry.`,
    );
  }
  try {
    return await callback();
  } finally {
    await rm(lock, { recursive: true, force: true });
  }
}

export async function readLocal(path: string) {
  try {
    return await readFile(path, "utf8");
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
    throw error;
  }
}

export async function connectFilePath(path: string) {
  try {
    return await realpath(path);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
    const link = await lstat(path).catch((failure: NodeJS.ErrnoException) => {
      if (failure.code !== "ENOENT") throw failure;
      return null;
    });
    if (link?.isSymbolicLink())
      throw new Error(`Repair the dangling link at ${path}.`);
    return path;
  }
}

async function writeLocal(path: string, value: string | null) {
  if (value === null) {
    await rm(path, { force: true });
    return;
  }
  await mkdir(dirname(path), { recursive: true });
  const mode = await stat(path).then(
    ({ mode }) => mode & 0o777,
    () => 0o600,
  );
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    await writeFile(temp, value, { flag: "wx", mode });
    await rename(temp, path);
  } finally {
    await rm(temp, { force: true });
  }
}

function tree(raw: string, path: string) {
  const errors: ParseError[] = [];
  const parsed = parseTree(raw, errors, { allowTrailingComma: true });
  if (errors.length || parsed?.type !== "object")
    throw new Error(`${path} needs a JSON object.`);
  return parsed;
}

export type InstallState = "added" | "current" | "kept";
export class ConnectFiles {
  constructor(readonly ledger: ConnectLedger) {}

  private async place(
    id: string,
    path: string,
    before: string | null,
    edit: Edit,
    json?: Entry["json"],
  ) {
    const original =
      before?.slice(edit.offset, edit.offset + edit.length) ?? "";
    // The receipt contains offsets, hashes and whitespace, never old config values.
    if (original.trim()) throw new Error(`Cannot safely edit ${path}.`);
    const after = applyEdits(before ?? "", [edit]);
    const entry: Entry = {
      id,
      path,
      before: before === null ? null : digest(before),
      after: digest(after),
      offset: edit.offset,
      length: edit.content.length,
      bytes: Buffer.byteLength(edit.content),
      original,
      hash: digest(edit.content),
      json,
    };
    this.ledger.entries.push(entry);
    await saveConnectLedger(this.ledger);
    await writeLocal(path, after);
    return "added" as const;
  }

  private previous(id: string, path: string, raw: string | null) {
    const index = this.ledger.entries.findIndex(
      (entry) => entry.id === id && entry.path === path,
    );
    if (index < 0) return false;
    const before = raw === null ? null : digest(raw);
    if (this.ledger.entries[index].before !== before) return true;
    // The configuration write may have been interrupted after saving the receipt.
    this.ledger.entries.splice(index, 1);
    return false;
  }

  async insertText(
    id: string,
    path: string,
    content: string,
    atStart = false,
  ): Promise<InstallState> {
    path = await connectFilePath(path);
    const raw = await readLocal(path);
    if (this.previous(id, path, raw)) return "kept";
    const offset = atStart
      ? Number(raw?.startsWith("\uFEFF") ?? false)
      : (raw?.length ?? 0);
    return this.place(id, path, raw, { offset, length: 0, content });
  }

  async json(
    id: string,
    path: string,
    at: JSONPath,
    value: unknown,
    array = false,
  ): Promise<InstallState> {
    path = await connectFilePath(path);
    const original = await readLocal(path);
    const raw = original?.trim() ? original : "{}";
    const parsed = tree(raw, path);
    const node = findNodeAtLocation(parsed, at);
    const hash = entryHash(value);
    if (
      array &&
      node?.type === "array" &&
      node.children?.some((child) => entryHash(getNodeValue(child)) === hash)
    )
      return "current";
    if (!array && node && entryHash(getNodeValue(node)) === hash)
      return "current";
    if (this.previous(id, path, original)) return "kept";
    if (!array && node)
      return entryHash(getNodeValue(node)) === hash ? "current" : "kept";
    if (array && node && node.type !== "array")
      throw new Error(`${path} has an invalid ${at.join(".")}.`);
    let created: JSONPath | undefined;
    for (let count = 1; count <= at.length; count++) {
      const prefix = at.slice(0, count);
      const parent = findNodeAtLocation(parsed, prefix);
      if (!parent) {
        created = prefix;
        break;
      }
      if (count < at.length && parent.type !== "object")
        throw new Error(`${path} has an invalid ${prefix.join(".")}.`);
    }
    const updates = modify(raw, array ? [...at, -1] : at, value, {});
    if (updates.length !== 1) throw new Error(`Cannot safely edit ${path}.`);
    const [edit] = updates;
    const updated = applyEdits(raw, updates);
    const scaffold =
      created && findNodeAtLocation(tree(updated, path), created);
    const createdHash = scaffold
      ? entryHash(getNodeValue(scaffold))
      : undefined;
    return this.place(
      id,
      path,
      original,
      original?.trim()
        ? edit
        : { offset: 0, length: original?.length ?? 0, content: updated },
      {
        path: at,
        array,
        hash,
        created,
        createdHash,
        arrayCreated: array && !node,
      },
    );
  }

  async remove(include: (entry: Entry) => boolean) {
    const messages: string[] = [];
    for (const entry of [...this.ledger.entries].reverse().filter(include)) {
      try {
        const raw = await readLocal(entry.path);
        const length = entry.length;
        const before = raw?.slice(0, entry.offset);
        const after = raw?.slice(entry.offset + length);
        if (raw === null || digest(raw) === entry.before) {
          // A removed entry, or a setup interrupted before the write.
        } else if (digest(raw) === entry.after) {
          await writeLocal(
            entry.path,
            entry.before === null
              ? null
              : `${before ?? ""}${entry.original}${after ?? ""}`,
          );
          messages.push(`Removed ${entry.id} from ${entry.path}.`);
        } else if (
          entry.json
            ? await removeJson(raw, entry)
            : await removeText(raw, entry)
        ) {
          messages.push(`Removed ${entry.id} from ${entry.path}.`);
        } else {
          messages.push(
            `Kept changed or missing ${entry.id} in ${entry.path}.`,
          );
          continue;
        }
        this.ledger.entries.splice(this.ledger.entries.indexOf(entry), 1);
        await saveConnectLedger(this.ledger);
      } catch {
        messages.push(`Could not remove ${entry.id} from ${entry.path}.`);
      }
    }
    return messages;
  }

  async replaceBlock(path: string, old: string, replacement: string) {
    const raw = await readLocal(path);
    if (raw === null) return;
    const entry = this.ledger.entries.find(
      (item) => item.path === path && item.id === "standing block",
    );
    const range = entry && textRange(raw, entry);
    if (!entry || !range || !raw.includes(old)) return;
    // Keep the original insertion boundary, including the Cursor frontmatter.
    const { offset } = range;
    const inserted = raw
      .slice(offset, offset + entry.length)
      .replace(old, replacement);
    const next =
      raw.slice(0, offset) + inserted + raw.slice(offset + entry.length);
    entry.offset = offset;
    entry.length = inserted.length;
    entry.bytes = Buffer.byteLength(inserted);
    entry.hash = digest(inserted);
    entry.after = digest(next);
    // Update before/after for a file with surrounding edits as well.
    entry.before =
      next === inserted && entry.before === null
        ? null
        : digest(next.slice(0, offset) + next.slice(offset + inserted.length));
    await writeLocal(path, next);
    await saveConnectLedger(this.ledger);
  }
}

function textRange(raw: string, entry: Entry) {
  if (
    digest(raw.slice(entry.offset, entry.offset + entry.length)) === entry.hash
  )
    return { offset: entry.offset };
  // Find moved blocks without recording originals from the instruction file.
  const markers =
    entry.id === "standing block"
      ? /^<!-- zack:begin /gm
      : /^# zack connect:/gm;
  for (const match of raw.matchAll(markers)) {
    for (const padding of [0, 1, 2]) {
      const offset = match.index - padding;
      if (
        offset >= 0 &&
        digest(raw.slice(offset, offset + entry.length)) === entry.hash
      )
        return { offset };
    }
  }
}

async function removeText(raw: string, entry: Entry) {
  const range = textRange(raw, entry);
  if (!range) return false;
  const next =
    raw.slice(0, range.offset) + raw.slice(range.offset + entry.length);
  await writeLocal(entry.path, next || (entry.before === null ? null : ""));
  return true;
}

async function removeJson(raw: string, entry: Entry) {
  const json = entry.json;
  if (!json) return false;
  const parsed = tree(raw, entry.path);
  const node = findNodeAtLocation(parsed, json.path);
  if (!node) return false;
  const index = json.array
    ? node.children?.findIndex(
        (child) => entryHash(getNodeValue(child)) === json.hash,
      )
    : undefined;
  if (
    json.array
      ? index === undefined || index < 0
      : entryHash(getNodeValue(node)) !== json.hash
  )
    return false;
  const created = json.created && findNodeAtLocation(parsed, json.created);
  const target =
    created && entryHash(getNodeValue(created)) === json.createdHash
      ? (json.created ?? json.path)
      : (json.arrayCreated && node.children?.length === 1) ||
          index === undefined
        ? json.path
        : [...json.path, index];
  const next = applyEdits(raw, modify(raw, target, undefined, {}));
  await writeLocal(entry.path, next);
  return true;
}

export async function ledgerEntryPresent(entry: Entry) {
  const raw = await readLocal(entry.path);
  if (raw === null) return false;
  if (!entry.json) return !!textRange(raw, entry);
  const node = findNodeAtLocation(tree(raw, entry.path), entry.json.path);
  return (
    !!node &&
    (entry.json.array
      ? !!node.children?.some(
          (child) => entryHash(getNodeValue(child)) === entry.json?.hash,
        )
      : entryHash(getNodeValue(node)) === entry.json.hash)
  );
}
