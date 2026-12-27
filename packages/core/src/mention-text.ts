import { createHash } from "node:crypto";
import { marked } from "marked";
import { mentionName, mentionPattern } from "./agent-handles.ts";
import type { Snapshot } from "./db/schema.ts";
import { conflict } from "./errors.ts";

// Delivery accepts punctuation and ASCII boundaries. Keep a reservation
// when that might be a path, part of a longer word or a domain name.
function ambiguous(text: string, at: number, end: number) {
  const before = text.slice(0, at);
  return (
    /[\p{L}\p{N}\p{M}\\]$/u.test(before) ||
    (before.endsWith("/") &&
      !/(?<![\w@.+-])@[a-z0-9][a-z0-9-]*\/$/i.test(before)) ||
    /^(?:[\p{L}\p{N}\p{M}@]|\.[\p{L}\p{N}])/u.test(text.slice(end))
  );
}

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
  const uncertain: string[] = [];
  for (const [key, value] of Object.entries(fields)) {
    const edits: Edit[][] = [];
    const changed = strings(value, (text) => {
      const list: Edit[] = [];
      edits.push(list);
      if (!text.includes("@")) return text;
      // Tag candidates first so that even nested lists, quotes and
      // repeated words map back to their precise original offsets.
      const candidates: { at: number; handle: string; unclear: boolean }[] = [];
      for (const m of text.matchAll(mentionPattern)) {
        const handle = mentionName(m[1].toLowerCase(), free);
        if (handles.has(handle))
          candidates.push({
            at: m.index + 1,
            handle,
            unclear: ambiguous(text, m.index, m.index + m[0].length),
          });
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
      tagged += text.slice(offset);
      for (const m of tagged.matchAll(
        /(?:\b[a-z][\w+.-]*:\/\/|www\.|mailto:|\b[\w-]+\.[a-z]{2,}[/?#])[^\s<>]+|<code\b[^>]*>[\s\S]*?<\/code>/gi,
      ))
        for (const item of m[0].matchAll(tag)) literals.add(Number(item[1]));
      marked.walkTokens(marked.lexer(tagged), (block) => {
        if (block.type === "html") {
          for (const m of block.raw.matchAll(tag))
            candidates[Number(m[1])].unclear = true;
          return;
        }
        const raw =
          block.type === "link" || block.type === "image"
            ? block.href
            : ["code", "codespan", "def"].includes(block.type)
              ? block.raw
              : "";
        for (const m of raw.matchAll(tag)) literals.add(Number(m[1]));
      });
      offset = 0;
      let result = "";
      for (const [i, { at, handle, unclear }] of candidates.entries()) {
        if (literals.has(i)) continue;
        if (unclear) {
          uncertain.push(handle);
          continue;
        }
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
  return { values, patches, hits, uncertain };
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
