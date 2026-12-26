import type { JSONContent } from "@tiptap/core";
import { parseMarkdown } from "./editor/extensions";

const marker = /^([ \t]*[-+*][ \t]+\[)([ xX])\][ \t]+(.+)$/gm;

/** Match only actual task items. A line in a code fence can look identical. */
function items(markdown: string) {
  const lines = [...markdown.matchAll(marker)];
  const checked: boolean[] = [];
  function visit(node: JSONContent) {
    if (node.type === "taskItem") checked.push(!!node.attrs?.checked);
    node.content?.forEach(visit);
  }
  visit(parseMarkdown(markdown));
  if (checked.length !== lines.length) return;
  const unique = new Map<string, boolean | null>();
  for (const [i, line] of lines.entries()) {
    if (checked[i] !== (line[2] !== " ")) return;
    const key = line[3].trim();
    unique.set(key, unique.has(key) ? null : checked[i]);
  }
  return unique;
}

/** Carry only a changed tick across to a matching published item. New,
 * renamed and ambiguous items stay with the rest of the draft. */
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
  const result = published.replace(marker, (line, prefix, _, label: string) => {
    const key = label.trim();
    const tick = next.get(key);
    if (tick == null || old.get(key) !== !tick || live.get(key) !== !tick)
      return line;
    return prefix + (tick ? "x" : " ") + line.slice(prefix.length + 1);
  });
  return result === published ? undefined : result;
}
