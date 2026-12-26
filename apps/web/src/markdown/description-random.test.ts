import { getSchema } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import { documentExtensions } from "../wiki/editor/extensions";
import { descriptionBody } from "./description";
import { storedDocument } from "./document";

const schema = getSchema(documentExtensions());
const read = (text: string) => schema.nodeFromJSON(storedDocument(text));

it("keeps every other byte and reads back the edited document on both saves", () => {
  let seed = Number(process.env.DESCRIPTION_SEED ?? 47);
  const pick = <T>(values: T[]) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return values[Math.floor((seed * values.length) / 2 ** 32)];
  };
  let serial = 0;
  function line() {
    const value = pick([
      "__init__.py",
      "2*3*4",
      "alex@example.test",
      "A &amp; B",
      "snake_case",
      "**bold**",
      "*italic*",
      "`code`",
      "[a](/a_b)",
      "https://example.org/~alex",
    ]);
    const id = `word${serial++}z`;
    return pick([
      `${id} ${value}`,
      `${value} ${id}`,
      id,
      `**${id}**`,
      `\`${id}\``,
    ]);
  }
  function block() {
    const a = line();
    const b = line();
    return pick([
      a,
      `${a}\n${b}`,
      `${a}  \n${b}`,
      `${a}\\\n${b}`,
      `## ${a}`,
      `> ${a}\n> ${b}`,
      `> [!TIP]\n> ${a}`,
      `* ${a}\n* ${b}`,
      `3) ${a}\n4) ${b}`,
      `- ${a}\n  - ${b}`,
      `- [ ] ${a}\n- [X] ${b}`,
      `- ${a}\n\n- [ ] ${b}`,
      `- [ ] ${a}\n  ${b}\n- tail`,
      `- ${a}\n\n\n- [ ] ${b}`,
      `~~~js\n${a}\n${b}\n~~~`,
      `| name | value |\n|---|---|\n| ${a} | ${b} |`,
      `${a} ![shot](/shot.png) ${b}`,
      `${a}\n***\n${b}`,
      `    ${a}`,
    ]);
  }
  for (let i = 0; i < Number(process.env.DESCRIPTION_CASES ?? 320); i++) {
    const source = (
      Array.from({ length: pick([1, 2, 3, 4, 5]) }, block).join(
        pick(["\n\n", "\n\n\n", "\n  \n"]),
      ) + pick(["", "\n", "\n\n"])
    ).replaceAll("\n", pick(["\n", "\r\n"]));
    const doc = read(source);
    doc.check();
    const edits: { word: string; pos: number }[] = [];
    doc.descendants((node, pos) => {
      for (const match of node.text?.matchAll(/word\d+z/g) ?? [])
        edits.push({ word: match[0], pos: pos + match.index });
    });
    const { word, pos } = pick(edits);
    const offset = pick([1, 2, 3]);
    const length = pick([0, 1, 2]);
    const text = pick(length ? ["", "new", "Q"] : ["new", "Q", "more "]);
    const at = pos + offset;
    const edited = EditorState.create({ doc }).tr.insertText(
      text,
      at,
      at + length,
    ).doc;
    const expected = source.replace(
      word,
      word.slice(0, offset) + text + word.slice(offset + length),
    );
    const saved = descriptionBody(source, edited);
    expect(saved, source).toBe(expected);
    expect(read(saved).eq(edited), saved).toBe(true);
    expect(descriptionBody(saved, edited), source).toBe(saved);
  }
});
