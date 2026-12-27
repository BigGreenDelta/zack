import type { JSONContent } from "@tiptap/core";
import { textReferences } from "@zack/core/markdown-text";

export type TaskRefs = readonly { ref: string; num: number; key: string }[];

export function taskLinks(refs: TaskRefs, pages?: string[]) {
  const keys = new Map(refs.map((task) => [task.ref.toUpperCase(), task]));
  const slugs = pages && new Set(pages.map((slug) => slug.toUpperCase()));
  return function* links(text: string) {
    if (!keys.size) return;
    for (const match of textReferences(text)) {
      const ref = match[0].toUpperCase();
      const task = keys.get(ref);
      if (!task) continue;
      const { key, num } = task;
      const from = match.index;
      if (slugs) {
        // A project target or the label of another wiki link is not a task.
        const before = /\[\[([^[\]\r\n]*)$/
          .exec(text.slice(0, from))?.[1]
          .trim();
        if (
          before !== undefined &&
          (before ? !/^task:$/i.test(before) : slugs.has(ref))
        )
          continue;
      }
      yield { from, to: from + ref.length, key, num, href: `/tasks/${key}` };
    }
  };
}

/** Add marks to the display tree only. The editor still starts from the original text. */
export function linkComment(doc: JSONContent, refs?: TaskRefs) {
  if (!refs?.length) return doc;
  const links = taskLinks(refs);
  function visit(node: JSONContent): JSONContent[] {
    if (node.type === "codeBlock") return [node];
    if (node.content)
      return [{ ...node, content: node.content.flatMap(visit) }];
    const { text, marks = [] } = node;
    if (!text || marks.some((m) => m.type === "code" || m.type === "link"))
      return [node];
    const parts: JSONContent[] = [];
    let start = 0;
    for (const { from, to, key, href } of links(text)) {
      if (start < from) parts.push({ ...node, text: text.slice(start, from) });
      parts.push({
        ...node,
        text: key,
        marks: [...marks, { type: "link", attrs: { href } }],
      });
      start = to;
    }
    if (start < text.length) parts.push({ ...node, text: text.slice(start) });
    return parts;
  }
  return visit(doc)[0];
}
