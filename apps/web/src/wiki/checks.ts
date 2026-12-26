import type { JSONContent } from "@tiptap/core";
import { parseMarkdown } from "./editor/extensions";

const marker = /^([ \t]*[-+*][ \t]+\[)[ xX](?=\][ \t])/gm;

const withoutTicks = (name: string, value: unknown) =>
  name === "checked" ? undefined : value;

/** Require a unique list and preceding block, then check the whole
 * section up to that list. Ticks may already differ. */
function lists(markdown: string) {
  const doc = parseMarkdown(markdown);
  const blocks = doc.content ?? [];
  const headings: JSONContent[] = [];
  let section = "";
  const tasks: JSONContent[] = [];
  const pairs = new Map<
    string,
    { section: string; tasks: JSONContent[] } | null
  >();
  function visit(node: JSONContent) {
    if (node.type === "taskItem") tasks.push(node);
    node.content?.forEach(visit);
  }
  for (const [i, block] of blocks.entries()) {
    // The immediate heading can still be under a renamed section.
    if (block.type === "heading") {
      headings.length = block.attrs?.level - 1;
      headings.push(block);
      section = JSON.stringify(headings);
    } else section += JSON.stringify(block, withoutTicks);
    const start = tasks.length;
    visit(block);
    if (start === tasks.length) continue;
    const key = JSON.stringify([blocks[i - 1], block], withoutTicks);
    pairs.set(
      key,
      pairs.has(key) ? null : { section, tasks: tasks.slice(start) },
    );
  }
  return { doc, tasks, pairs };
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
  const changes = new Map<JSONContent, string>();
  for (const [key, list] of live.pairs) {
    const previous = old.pairs.get(key);
    const changed = next.pairs.get(key);
    if (
      !list ||
      list.section !== previous?.section ||
      list.section !== changed?.section
    )
      continue;
    for (const [i, task] of list.tasks.entries()) {
      const checked = task.attrs?.checked;
      if (
        checked === previous.tasks[i].attrs?.checked &&
        checked !== changed.tasks[i].attrs?.checked
      ) {
        task.attrs = { ...task.attrs, checked: !checked };
        changes.set(task, checked ? " " : "x");
      }
    }
  }
  if (!changes.size) return;
  let i = 0;
  const result = published.replace(marker, (line, prefix) => {
    const tick = changes.get(live.tasks[i++]);
    return tick ? prefix + tick : line;
  });
  // Raw markers in examples can offset quoted tasks. Verify that only the
  // intended nodes changed, even when the marker count happens to match.
  if (JSON.stringify(parseMarkdown(result)) === JSON.stringify(live.doc))
    return result;
}
