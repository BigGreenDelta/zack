import type { Node } from "@tiptap/pm/model";
import { markdownBlocks } from "@zack/core/markdown-text";
import { changes } from "@zack/core/merge-markdown";
import { publishChecks } from "../wiki/checks";
import {
  editorBlocks,
  serializeMarkdown,
  writeBack,
} from "../wiki/editor/extensions";
import { storedDocument } from "./document";

/** The reader protects literal punctuation before parsing. Its tokens still
 * have the original line numbers, even when their byte lengths differ. */
function sourceBlocks(source: string, split = false) {
  const tokens = markdownBlocks(source);
  if (Object.keys(tokens.links).length) return;
  const lines = source.split("\n");
  const pieces: string[] = [];
  let line = 0;
  let end = 0;
  const blocks = split ? tokens.flatMap((t) => editorBlocks(t.raw)) : tokens;
  for (const token of blocks) {
    const start = line;
    line += token.raw.split("\n").length - 1;
    if (token.type === "space") continue;
    pieces.push(...lines.slice(end, start));
    end = line + 1 - (/\n+$/.exec(token.raw)?.[0].length ?? 0);
    pieces.push(lines.slice(start, end).join("\n"));
  }
  pieces.push(...lines.slice(end, source.endsWith("\n") ? -1 : undefined));
  return pieces;
}

const keys = (doc: Node) => doc.children.map((n) => JSON.stringify(n.toJSON()));

/** Keep each untouched block and blank line in its original spelling. A
 * trailing paragraph added automatically by Tiptap is only a typing aid. */
export function descriptionBody(source: string, doc: Node) {
  const before = doc.type.schema.nodeFromJSON(storedDocument(source));
  if (before.eq(doc)) return source;
  const old = keys(before);
  const next = keys(doc);
  const last = doc.lastChild;
  if (
    last?.type.name === "paragraph" &&
    !last.content.size &&
    doc.childCount > 1 &&
    doc.child(doc.childCount - 2).type.name !== "paragraph" &&
    before.lastChild?.type.name !== "paragraph"
  )
    next.pop();
  if (old.length === next.length && old.every((key, i) => key === next[i]))
    return source;
  // Stored text goes through both lexers. The second can split a checklist
  // and its continuation into two blocks even without a blank line.
  let original = sourceBlocks(source);
  if (original && original.length < old.length)
    original = sourceBlocks(source, true);
  if (!original || original.length !== old.length)
    return writeBack(source, doc.toJSON());

  // Ambiguous repeated blank lines still have an unambiguous common prefix
  // and suffix. Keep those even when the block diff refuses a move.
  let head = 0;
  let to = old.length;
  let end = next.length;
  while (head < to && old[head] === next[head]) head++;
  while (to > head && end > head && old[to - 1] === next[end - 1]) {
    to--;
    end--;
  }
  const edits = changes(old, next) ?? [{ from: head, to, start: head, end }];
  const result = original.map((text, index) => ({ text, index }));
  for (const edit of edits.reverse()) {
    const added = doc.children.slice(edit.start, edit.end).map((node, i) => {
      const raw = original[edit.from + i];
      if (node.type.name === "paragraph" && !node.content.size) return "";
      const encoded = serializeMarkdown({
        type: "doc",
        content: [node.toJSON()],
      });
      // The stored reader already treats single line feeds as hard breaks.
      const text =
        node.type.name === "paragraph"
          ? encoded.replace(/\\\n/g, "\n")
          : encoded;
      if (raw && node.type.name === "taskList") {
        const tick = publishChecks(raw, raw, text);
        const item =
          tick && doc.type.schema.nodeFromJSON(storedDocument(tick)).firstChild;
        if (item && node.eq(item)) return tick;
      }
      return text + (raw?.endsWith("\r") ? "\r" : "");
    });
    result.splice(
      edit.from,
      edit.to - edit.from,
      ...added.map((text, i) => ({
        text,
        index: edit.from + i < edit.to ? edit.from + i : -1,
      })),
    );
  }
  // A line after a list or a table would be swallowed as another item or
  // cell. Preserve a new paragraph boundary when leaving either block.
  for (let i = result.length - 1; i > 0; i--) {
    const previous = doc.child(i - 1).type;
    const index = result[i - 1].index;
    if (
      index >= 0 &&
      result[i].index === index + 1 &&
      before.child(index).type === previous &&
      before.child(index + 1).type === doc.child(i).type
    )
      continue;
    if (
      result[i].text &&
      doc.child(i).type.name === "paragraph" &&
      (previous.isInGroup("list") ||
        previous.name === "table" ||
        previous.name === "blockquote")
    )
      result.splice(i, 0, { text: "", index: -1 });
  }
  return (
    result.map((block) => block.text).join("\n") +
    (source.endsWith("\n") && result.length ? "\n" : "")
  );
}

export const descriptionFormat = {
  parse: storedDocument,
  write: descriptionBody,
};
