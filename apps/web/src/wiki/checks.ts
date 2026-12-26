import type { JSONContent } from "@tiptap/core";
import { parseMarkdown } from "./editor/extensions";

const marker = /^([ \t]*[-+*][ \t]+\[)([ xX])\][ \t]+.+$/gm;

/** Match whole lists, including nested items, by their preceding block and
 * contents. Keep the original marker offsets so only ticks are written. */
function lists(markdown: string) {
  const lines = [...markdown.matchAll(marker)];
  const blocks = parseMarkdown(markdown).content ?? [];
  const headings: JSONContent[] = [];
  const pairs = new Map<
    string,
    { section: string; tasks: typeof lines } | null
  >();
  let at = 0;
  function visit(node: JSONContent): boolean {
    // A marker in code and a quoted task can cancel out in the count.
    if (
      node.type === "codeBlock" &&
      node.content?.some((p) => p.text?.match(marker))
    )
      return false;
    if (node.type === "taskItem") {
      const line = lines[at++];
      if (!line || !!node.attrs?.checked !== (line[2] !== " ")) return false;
      node.attrs = { ...node.attrs, checked: false };
    }
    return node.content?.every(visit) ?? true;
  }
  for (const [i, block] of blocks.entries()) {
    // The immediate heading can still be under a renamed section.
    if (block.type === "heading") {
      headings.length = block.attrs?.level - 1;
      headings.push(block);
    }
    const start = at;
    if (!visit(block)) return;
    if (start === at) continue;
    const key = JSON.stringify([blocks[i - 1], block]);
    pairs.set(
      key,
      pairs.has(key)
        ? null
        : { section: JSON.stringify(headings), tasks: lines.slice(start, at) },
    );
  }
  if (at === lines.length) return pairs;
}

export function publishChecks(
  published: string,
  before: string,
  after: string,
) {
  if (!published.includes("[") || !before.includes("[") || !after.includes("["))
    return;
  const live = lists(published);
  const old = published === before ? live : lists(before);
  const next = lists(after);
  if (!live || !old || !next) return;
  const changes = new Map<number, string>();
  for (const [key, list] of live) {
    const previous = old.get(key);
    const changed = next.get(key);
    if (
      !list ||
      list.section !== previous?.section ||
      list.section !== changed?.section
    )
      continue;
    for (const [i, line] of list.tasks.entries()) {
      const checked = line[2] !== " ";
      if (
        checked === (previous.tasks[i][2] !== " ") &&
        checked !== (changed.tasks[i][2] !== " ")
      )
        changes.set(line.index, checked ? " " : "x");
    }
  }
  if (changes.size)
    return published.replace(marker, (line, prefix, _, index) => {
      const tick = changes.get(index);
      return tick ? prefix + tick + line.slice(prefix.length + 1) : line;
    });
}
