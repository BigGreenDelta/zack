import { createHash } from "node:crypto";
import { marked } from "marked";
import { mentionName } from "./agent-handles.ts";
import type { Snapshot } from "./db/schema.ts";
import { conflict } from "./errors.ts";

// Addresses, link destinations and code are literals, even when they
// contain a token which looks just like a handle.
const token =
  /(?:https?:\/\/|www\.|mailto:)[^\s<>]+|\]\([^)]*\)|<[^>\n]+>|(?<![\p{L}\p{N}\p{M}_@.+/\\-])@([a-z0-9][a-z0-9-]*)(?![\p{L}\p{N}\p{M}_@-]|\.[\p{L}\p{N}])/giu;

type Edit = { at: number; was: string };
export type Patch = { digest: string; edits: Edit[][] };
const digest = (value: unknown) =>
  createHash("sha256").update(JSON.stringify(value)).digest("hex");

// Playbooks have lists of steps, with a title and body in each.
function strings(value: unknown, visit: (text: string) => string): unknown {
  if (typeof value === "string") return visit(value);
  if (Array.isArray(value)) return value.map((item) => strings(item, visit));
  if (value && typeof value === "object")
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [key, strings(item, visit)]),
    );
  return value;
}

export function rewrite(
  fields: Snapshot,
  handles: ReadonlySet<string>,
  current: string,
  free: Set<string>,
) {
  const values: Snapshot = {};
  const patches: Record<string, Patch> = {};
  const hits: string[] = [];
  for (const [key, value] of Object.entries(fields)) {
    const edits: Edit[][] = [];
    const changed = strings(value, (text) => {
      const list: Edit[] = [];
      edits.push(list);
      if (!text.includes("@")) return text;
      // Tag candidates first so that even nested lists, quotes and
      // repeated words map back to their precise original offsets.
      const candidates = [];
      for (const m of text.matchAll(token)) {
        if (!m[1]) continue;
        const handle = mentionName(m[1].toLowerCase(), free);
        if (handles.has(handle)) candidates.push({ at: m.index + 1, handle });
      }
      if (!candidates.length) return text;
      let marker = "zackmention";
      while (text.includes(marker)) marker += "x";
      const literals = new Set<number>();
      const tag = new RegExp(`${marker}(\\d+)`, "g");
      let offset = 0;
      let tagged = "";
      for (const [i, { at }] of candidates.entries()) {
        tagged += `${text.slice(offset, at)}${marker}${i}-`;
        offset = at;
      }
      marked.walkTokens(marked.lexer(tagged + text.slice(offset)), (block) => {
        const raw =
          block.type === "link" || block.type === "image"
            ? block.href
            : ["code", "codespan", "html", "def"].includes(block.type)
              ? block.raw
              : "";
        for (const m of raw.matchAll(tag)) literals.add(Number(m[1]));
      });
      offset = 0;
      let result = "";
      for (const [i, { at, handle }] of candidates.entries()) {
        if (literals.has(i)) continue;
        result += text.slice(offset, at);
        list.push({
          at: result.length,
          was: text.slice(at, at + handle.length),
        });
        hits.push(handle);
        result += current;
        offset = at + handle.length;
      }
      return result + text.slice(offset);
    });
    if (edits.some((list) => list.length)) {
      values[key] = changed;
      patches[key] = { digest: digest(changed), edits };
    }
  }
  return { values, patches, hits };
}

/** Exact inverse without keeping the surrounding text in history. */
export function restore(
  fields: Snapshot,
  patches: Record<string, Patch>,
  current: string,
) {
  const values: Snapshot = {};
  for (const [key, patch] of Object.entries(patches)) {
    if (fields[key] == null || digest(fields[key]) !== patch.digest)
      conflict("The text has changed since the mentions were replaced.");
    let index = 0;
    values[key] = strings(fields[key], (text) => {
      let result = "";
      let offset = 0;
      for (const { at, was } of patch.edits[index++]) {
        result += text.slice(offset, at) + was;
        offset = at + current.length;
      }
      return result + text.slice(offset);
    });
  }
  return values;
}
