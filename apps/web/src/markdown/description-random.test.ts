import { getSchema } from "@tiptap/core";
import { joinBackward } from "@tiptap/pm/commands";
import {
  liftListItem,
  sinkListItem,
  splitListItem,
} from "@tiptap/pm/schema-list";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import { documentExtensions } from "../wiki/editor/extensions";
import { descriptionBody } from "./description";
import { storedDocument } from "./document";

const schema = getSchema(documentExtensions());
const read = (text: string) => schema.nodeFromJSON(storedDocument(text));

function random() {
  let seed = Number(process.env.DESCRIPTION_SEED ?? 47);
  return <T>(values: T[]) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return values[Math.floor((seed * values.length) / 2 ** 32)];
  };
}

it("keeps every other byte and reads back the edited document on both saves", () => {
  const pick = random();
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

it("keeps untouched items across Enter, removal, Backspace and paste", () => {
  const pick = random();
  for (let i = 0; i < Number(process.env.DESCRIPTION_CASES ?? 320); i++) {
    const sign = pick(["*", "+", "-", "1.", "3)", "- [ ]", "* [ ]"]);
    const marker = (n: number) => (sign === "3)" ? `${3 + n})` : sign);
    const eol = pick(["\n", "\r\n"]);
    const item = (n: number) =>
      marker(n).replace("[ ]", pick(["[X]", "[ ]"])) +
      pick([" ", "  "]) +
      pick(["_keep_", "A &amp; B", "**bold**", "foo*.ts"]) +
      n;
    const lines = [
      item(0),
      `${marker(1)} Before`,
      `${marker(2)} Target`,
      item(3),
    ];
    const source = lines.join(eol);
    const doc = read(source);
    const list = doc.child(0);
    const at = doc.resolve(1).posAtIndex(2);
    const action = pick(["enter", "delete", "backspace", "paste"]);
    const pos = at + 2 + (action === "backspace" ? 0 : "Target".length);
    let state = EditorState.create({
      doc,
      selection: TextSelection.create(doc, pos),
    });
    if (action === "enter") {
      splitListItem(list.child(2).type)(state, (tr) => {
        state = state.apply(tr);
      });
      state = state.apply(state.tr.insertText("added"));
      lines.splice(3, 0, `${marker(3)} added`);
    } else if (action === "delete") {
      state = state.apply(state.tr.delete(at, at + list.child(2).nodeSize));
      lines.splice(2, 1);
    } else if (action === "backspace") {
      joinBackward(state, (tr) => {
        state = state.apply(tr);
      });
      expect(state.doc.child(0).childCount).toBe(3);
    } else {
      const pasted = read("**pasted** text");
      state = state.apply(
        state.tr.replaceSelection(pasted.slice(1, pasted.content.size - 1)),
      );
      lines[2] += "**pasted** text";
    }
    const saved = descriptionBody(source, state.doc);
    if (action === "backspace") {
      expect(saved.split(eol).at(0)).toBe(lines[0]);
      expect(saved.split(eol).at(-1)).toBe(lines[3]);
    } else expect(saved, `${action} ${source}`).toBe(lines.join(eol));
    expect(read(saved).eq(state.doc), `${action} ${saved}`).toBe(true);
    expect(descriptionBody(saved, state.doc), source).toBe(saved);
  }
});

it("retains source across list splits, joins, indents, outdents and kind changes", () => {
  const pick = random();
  for (let i = 0; i < Number(process.env.DESCRIPTION_CASES ?? 320); i++) {
    const action = pick([
      "split",
      "join",
      "indent",
      "outdent",
      "kind",
      "selection",
      "enter",
    ]);
    const nested =
      action === "outdent" || (action !== "split" && pick([true, false]));
    const eol = pick(["\n", "\r\n"]);
    const sign = pick(["*", "+", "-", "1.", "3)", "* [ ]", "- [ ]"]);
    const marker = (n: number) =>
      sign === "3)" ? `${3 + n})` : sign.replace("[ ]", pick(["[ ]", "[X]"]));
    const text = () => pick(["_limits_", "A &amp; B", "foo*.ts", "__bold__"]);
    const lines = [`Left ${text()}`, "Before", "Target", `Right ${text()}`].map(
      (value, n) =>
        (nested ? "    " : "") + marker(n) + pick([" ", "  "]) + value,
    );
    const source = (
      nested ? ["* _Root_", ...lines, "* End &amp; more"] : lines
    ).join(eol);
    const doc = read(source);
    let at = 0;
    doc.descendants((node, pos) => {
      if (node.text === "Target") at = pos;
    });
    const context = `${action} ${source}`;
    expect(at, context).toBeGreaterThan(0);
    let state = EditorState.create({
      doc,
      selection: TextSelection.create(doc, at + (action === "enter" ? 3 : 0)),
    });
    const item = state.selection.$from.node(-1).type;
    const list = state.selection.$from.node(-2);
    const start = state.selection.$from.before(-2);
    if (action === "kind") {
      const kind = pick(
        ["orderedList", "taskList", "bulletList"].filter(
          (name) => name !== list.type.name,
        ),
      );
      const child = schema.nodes[kind === "taskList" ? "taskItem" : "listItem"];
      const replacement = schema.nodes[kind].create(
        null,
        list.children.map((n) => child.create(null, n.content)),
      );
      state = state.apply(
        state.tr.replaceWith(start, start + list.nodeSize, replacement),
      );
    } else if (action === "selection") {
      state = state.apply(state.tr.delete(at - 7, at + 3));
    } else {
      if (action === "split") state = state.apply(state.tr.delete(at, at + 6));
      const command =
        action === "join"
          ? joinBackward
          : action === "indent"
            ? sinkListItem(item)
            : action === "enter"
              ? splitListItem(item)
              : liftListItem(item);
      expect(
        command(state, (tr) => {
          state = state.apply(tr);
        }),
        context,
      ).toBe(true);
    }
    state.doc.check();
    const saved = descriptionBody(source, state.doc);
    const output = saved.split(eol);
    for (const index of [0, 3]) {
      const line = output.find((line) =>
        line.includes(index ? "Right" : "Left"),
      );
      if (action === "kind")
        expect(line, context).toContain(
          lines[index].slice(lines[index].indexOf(index ? "Right" : "Left")),
        );
      else if (
        index &&
        sign === "3)" &&
        (action === "split" || action === "outdent")
      )
        expect(line, context).toBe(lines[index].replace("6)", "3)"));
      else expect(line, context).toBe(lines[index]);
    }
    if (nested) {
      expect(output[0], context).toBe("* _Root_");
      expect(output.at(-1), context).toBe("* End &amp; more");
    }
    // A blank between two lists can read back as a loose list.
    if (action === "split")
      expect(read(saved).textContent, context).toBe(state.doc.textContent);
    else expect(read(saved).eq(state.doc), `${context}\n${saved}`).toBe(true);
    expect(descriptionBody(saved, state.doc), context).toBe(saved);
  }
});
