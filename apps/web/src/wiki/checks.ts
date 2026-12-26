import type { JSONContent } from "@tiptap/core";
import { parseMarkdown } from "./editor/extensions";

const marker = /^([ \t]*[-+*][ \t]+\[)([ xX])\][ \t]+(.+)$/gm;

/** Pair raw markers with parsed tasks. Code fences and quoted lists can
 * make that ambiguous. A heading or a parent task is part of the identity. */
function items(markdown: string) {
  const lines = [...markdown.matchAll(marker)];
  const headings: JSONContent[] = [];
  const keys: string[] = [];
  const unique = new Set<string>();
  const duplicate = new Set<string>();
  let ambiguous = false;
  function visit(node: JSONContent, parents: string[] = []) {
    // A marker in code and a quoted task can cancel out in the count.
    if (
      node.type === "codeBlock" &&
      node.content?.some((part) => part.text?.match(marker))
    )
      ambiguous = true;
    if (node.type === "heading") {
      headings.length = node.attrs?.level - 1;
      headings.push(node);
    }
    if (node.type === "taskItem") {
      const line = lines[keys.length];
      if (!line || !!node.attrs?.checked !== (line[2] !== " ")) {
        ambiguous = true;
        return;
      }
      parents = [...parents, line[3].trim()];
      const key = JSON.stringify([headings, parents]);
      if (unique.has(key)) duplicate.add(key);
      unique.add(key);
      keys.push(key);
    }
    for (const child of node.content ?? []) visit(child, parents);
  }
  visit(parseMarkdown(markdown));
  if (ambiguous || keys.length !== lines.length) return;
  return keys.map((key, i) => ({
    key: duplicate.has(key) ? null : key,
    checked: lines[i][2] !== " ",
  }));
}

/** A reused label after an insertion or a move may be a different task.
 * Only publish if it still occupies the same place in all three lists. */
export function publishChecks(
  published: string,
  before: string,
  after: string,
) {
  if (!published.includes("[") || !before.includes("[") || !after.includes("["))
    return;
  const live = items(published);
  const old = published === before ? live : items(before);
  const next = items(after);
  if (!live || !old || !next) return;
  let i = 0;
  const result = published.replace(marker, (line, prefix) => {
    const item = live[i];
    const previous = old[i];
    const changed = next[i++];
    if (
      !item.key ||
      item.key !== previous?.key ||
      item.key !== changed?.key ||
      item.checked !== previous.checked ||
      item.checked === changed.checked
    )
      return line;
    return (
      prefix + (changed.checked ? "x" : " ") + line.slice(prefix.length + 1)
    );
  });
  return result === published ? undefined : result;
}
