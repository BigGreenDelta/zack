import { randomUUID } from "node:crypto";
import { lstat, opendir, realpath } from "node:fs/promises";
import { basename, join, relative, sep } from "node:path";
import { replyData } from "@zack/core/line-ask";
import { t } from "@zack/i18n";
import { checkAgentFolder, within } from "./line-agents.ts";
import type { LineStore, Place } from "./line-state.ts";

const skipped = new Set([
  "node_modules",
  "vendor",
  "target",
  "dist",
  "build",
  "__pycache__",
  "venv",
]);
const depth = 12;
const visible = (name: string) =>
  !name.startsWith(".") &&
  !skipped.has(name.toLowerCase()) &&
  !!name.trim() &&
  replyData.folder.safeParse({ name }).success;

export function lineProjects(
  store: LineStore,
  base: string,
  home: string,
  root?: string,
) {
  async function place(
    path: string,
    legacy = false,
  ): Promise<Place | undefined> {
    if (!root || !within(root, path) || path === root || path === base) return;
    const parts = relative(root, path).split(sep);
    if (
      legacy
        ? parts.length !== 1 || parts[0].startsWith(".")
        : parts.length > depth ||
          !parts.every(visible) ||
          (base !== root && within(base, path))
    )
      return;
    try {
      const info = await lstat(path, { bigint: true });
      if (!info.isDirectory() || (await realpath(path)) !== path) return;
      await checkAgentFolder(path, home);
      return { path, stamp: `${info.ino}:${info.birthtimeNs}` };
    } catch {
      return;
    }
  }

  // A saved folder came from either picker.
  const find = async (path: string) =>
    (await place(path)) ?? (await place(path, true));
  const valid = async (selected?: Place) =>
    !selected || (await find(selected.path))?.stamp === selected.stamp;

  // Keep only the places actually shown. Replacing a directory retires its ref.
  async function describe(places: (Place | undefined)[]) {
    let changed = false;
    store.data.projectRefs ??= {};
    const refs = store.data.projectRefs;
    const rows = places.map((item) => {
      const path = item?.path ?? base;
      const stamp = item?.stamp ?? "own";
      if (refs[path]?.stamp !== stamp) {
        refs[path] = { ref: randomUUID(), stamp };
        changed = true;
      }
      return {
        ref: refs[path].ref,
        name: item
          ? basename(path)
          : t(store.data.language, "listener.ownFolder"),
        ...(!item && { own: true }),
      };
    });
    if (changed) await store.change(() => undefined);
    return rows;
  }

  // undefined means the agent's own folder. null is never a fallback.
  async function resolve(ref: string): Promise<Place | null | undefined> {
    if (!root) return null;
    const found = Object.entries(store.data.projectRefs ?? {}).find(
      ([, item]) => item.ref === ref,
    );
    if (!found) return null;
    const [path, item] = found;
    if (path === base && item.stamp === "own") return;
    const selected = { path, stamp: item.stamp };
    return (await valid(selected)) ? selected : null;
  }

  async function browse(
    selected: Place | undefined,
    requested: number,
    parent?: string,
  ) {
    if (!root) return;
    const dir = parent ? await resolve(parent) : undefined;
    if (parent && !dir) return;
    const path = dir?.path ?? root;
    const list: (Place | undefined)[] = [];
    let truncated = false;
    try {
      if ((await realpath(path)) !== path) return;
      let scanned = 0;
      for await (const entry of await opendir(path)) {
        if (++scanned > 2048 || list.length >= 256) {
          truncated = true;
          break;
        }
        if (!entry.isDirectory() || !visible(entry.name)) continue;
        const child = await place(join(path, entry.name));
        if (child) list.push(child);
      }
      if ((await realpath(path)) !== path || (dir && !(await valid(dir))))
        return;
    } catch {
      if (parent) return;
      list.length = 0;
      truncated = true;
    }
    list.sort((a, b) => (a?.path ?? "").localeCompare(b?.path ?? ""));
    if (!parent) list.unshift(undefined);
    const pages = Math.max(1, Math.ceil(list.length / 20));
    const page = Math.min(requested, pages - 1);
    const shown = list.slice(page * 20, page * 20 + 20);
    const available = await valid(selected);
    const rows = await describe(available ? [...shown, selected] : shown);
    const current = available ? rows.pop() : undefined;
    return {
      items: rows.map((row) => ({
        ...row,
        ...(row.ref === current?.ref && { current: true }),
      })),
      page,
      pages,
      ...(truncated && { truncated: true }),
      ...(current ? { selected: current } : { missing: true }),
    };
  }

  return { place, find, valid, describe, resolve, browse };
}
