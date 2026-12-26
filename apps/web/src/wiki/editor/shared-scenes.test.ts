import { type Editor, getSchema } from "@tiptap/core";
import { liftListItem, splitListItem } from "@tiptap/pm/schema-list";
import {
  EditorState,
  Selection,
  TextSelection,
  type Transaction,
} from "@tiptap/pm/state";
import { afterEach, expect, it, vi } from "vitest";
import { documentExtensions, parseMarkdown } from "./extensions";
import { useSharedMarkdown } from "./useSharedMarkdown";

// Rerender the real hook for each delivered row, retaining refs, timers
// and callbacks. Run changed effects and cancel obsolete deliveries.
type Effect = { deps: unknown[]; dispose?: () => void };
let hooks: unknown[];
let slot: number;
function remember(init: () => unknown) {
  const i = slot++;
  hooks[i] ??= init();
  return hooks[i];
}
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useRef: (current: unknown) => remember(() => ({ current })),
  useCallback: (fn: unknown) => remember(() => fn),
  useState: (value: unknown) =>
    remember(() => [typeof value === "function" ? value() : value, () => {}]),
  useEffect: (run: () => (() => void) | undefined, deps: unknown[]) => {
    const i = slot++;
    const old = hooks[i] as Effect | undefined;
    if (old && deps.every((d, j) => old.deps[j] === d)) return;
    old?.dispose?.();
    hooks[i] = { deps, dispose: run() };
  },
}));

const schema = getSchema(documentExtensions());
type Row = { v: number; text: string };
function Page(options: Parameters<typeof useSharedMarkdown<Row>>[0]) {
  return useSharedMarkdown(options);
}
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const starts: Record<string, string> = {
  para: "Aone\n\nAtwo\n\nMiddle\n\nBone\n\nBtwo",
  list: "Top\n\n- Aone\n- Atwo\n- middle\n- Bone\n- Btwo\n\nEnd",
  listend: "Top\n\n- Aone\n- Atwo\n\nMiddle\n\n- Bone\n- Btwo",
  task: "Top\n\n- [ ] Aone\n- [ ] Atwo\n- [ ] middle\n- [ ] Bone\n- [ ] Btwo",
  ordered: "1. Aone\n2. Atwo\n3. middle\n4. Bone\n5. Btwo\n\nEnd",
  star: "Top\n\n* Aone\n* Atwo\n* middle\n* Bone\n* Btwo\n\nEnd",
  loose: "Top\n\n- Aone\n\n- Atwo\n\n- middle\n\n- Bone\n\n- Btwo\n\nEnd",
  nested: "- p\n  - Aone\n  - Atwo\n- middle\n- q\n  - Bone\n  - Btwo\n\nEnd",
  callout: "> [!TIP]\n> Aone\n>\n> Atwo\n\nMiddle\n\n> Bone\n>\n> Btwo\n\nEnd",
  code: "```js\nAone\n```\n\nAtwo\n\nMiddle\n\nBone\n\n```js\nBtwo\n```",
  heading: "# Aone\n\nAtwo\n\nMiddle\n\n## Bone\n\nBtwo",
  details:
    "<details>\n<summary>S</summary>\n\nAone\n\nAtwo\n\n</details>\n\nMiddle\n\nBone\n\nBtwo",
  blanks:
    "Aone\n\n&nbsp;\n\nAtwo\n\n&nbsp;\n\n&nbsp;\n\nMiddle\n\nBone\n\n&nbsp;\n\nBtwo",
  setext:
    "Aone\n====\n\nAtwo  \nline\n\n***\n\nMiddle\n\n\n\nBone __b__\n\nBtwo\n",
};

async function scene(kind: string, id: number) {
  let seed = id * 7919 + 13;
  const random = (n: number) => {
    seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
    return (seed >>> 8) % n;
  };
  const lag = [30, 400, 2500][id % 3];
  let offline = id % 4 === 0;
  const initial = { v: 1, text: starts[kind] };
  let row = initial;
  const doc = schema.nodeFromJSON(parseMarkdown(row.text));
  let writes = 0,
    stale = 0,
    failures = 0;
  async function write(base: Row, text?: string) {
    if (text === undefined) return null;
    await sleep(random(lag + 1));
    if (offline && !random(7)) {
      failures++;
      throw new Error("offline");
    }
    const current = row;
    if (base.v !== current.v) {
      stale++;
      await sleep(random(lag + 1));
      return { stale: current };
    }
    const saved = { v: current.v + 1, text };
    row = saved;
    writes++;
    for (const c of clients)
      setTimeout(() => c.receive(saved), 5 + random(lag + 1));
    await sleep(random(lag + 1));
    return { saved };
  }

  function client(name: string) {
    const stateSlots: unknown[] = [];
    const handlers = new Map<string, () => void>();
    let state = EditorState.create({ doc });
    let focused = true;
    let latest = 0;
    function dispatch(tr: Transaction) {
      const old = state;
      state = state.apply(tr);
      if (!state.selection.eq(old.selection))
        handlers.get("selectionUpdate")?.();
      if (tr.docChanged && !tr.getMeta("preventUpdate")) {
        handlers.get("update")?.();
        page.schedule(editor);
      }
    }
    const editor = {
      schema,
      get state() {
        return state;
      },
      get isFocused() {
        return focused;
      },
      view: { dispatch },
      on(key: string, run: () => void) {
        handlers.set(key, run);
        return this;
      },
    } as unknown as Editor;
    function render(value: Row) {
      hooks = stateSlots;
      slot = 0;
      latest = value.v;
      return Page({
        editor,
        initial,
        value,
        text: (r) => r.text,
        version: (r) => String(r.v),
        older: (next, base) => next.v < base.v,
        write,
      });
    }
    const page = render(initial);
    function place(mark: RegExp, end = true) {
      const positions: number[] = [];
      state.doc.descendants((node, pos) => {
        if (node.isTextblock && mark.test(node.textContent))
          positions.push(
            pos + 1 + (end ? node.content.size : random(node.content.size + 1)),
          );
      });
      if (!positions.length) throw new Error(`Missing target ${mark}`);
      dispatch(
        state.tr.setSelection(
          TextSelection.create(state.doc, positions[random(positions.length)]),
        ),
      );
    }
    function enter() {
      const { $head: h } = state.selection;
      if (h.parent.type.spec.code) return dispatch(state.tr.insertText("\n"));
      if (h.depth > 1 && h.node(-1).type.name.endsWith("Item")) {
        const item = h.node(-1).type;
        const command = h.parent.content.size ? splitListItem : liftListItem;
        if (command(item)(state, dispatch)) return;
      }
      dispatch(
        state.tr.split(
          h.pos,
          1,
          h.parent.type.name === "heading"
            ? [{ type: schema.nodes.paragraph }]
            : undefined,
        ),
      );
    }

    const prefix = `${name.toLowerCase()}w`;
    const words = [`${name}one`, `${name}two`];
    const own = new RegExp(`${name}(?:one|two)|${prefix}\\d+x`, "g");
    async function type() {
      for (let k = 0; k < 14; k++) {
        if (page.blocked.current) return;
        const r = random(12);
        const h = state.selection.$head;
        if (r < 6) {
          const word = `${prefix + (words.length - 2)}x`;
          const preceding = state.doc.textBetween(0, h.pos, "\n").match(own);
          words.splice(preceding?.length ?? 0, 0, word);
          const space =
            h.parentOffset &&
            !/\s$/.test(h.parent.textBetween(0, h.parentOffset, "", "\n"))
              ? " "
              : "";
          for (const ch of space + word + (random(3) ? "" : " ")) {
            dispatch(state.tr.insertText(ch));
            if (!random(3)) await sleep(random(120));
            if (page.blocked.current) return;
          }
        } else if (r <= 8) {
          enter();
          if (r === 7) {
            await sleep(random(1500));
            enter();
          }
        } else if (r === 9) place(new RegExp(`^${name}(one|two)|${prefix}\\d`));
        else if (r === 10 && h.nodeBefore?.text?.endsWith(" "))
          dispatch(state.tr.delete(h.pos - 1, h.pos));
        await sleep(random(3) ? random(400) : random(2600));
      }
    }
    return {
      name,
      page,
      place,
      type,
      words,
      editor,
      receive(next: Row) {
        if (next.v > latest) render(next);
      },
      blur() {
        dispatch(state.tr.setSelection(Selection.atStart(state.doc)));
        focused = false;
        handlers.get("blur")?.();
      },
    };
  }
  const a = client("A"),
    b = client("B"),
    reader = client("reader");
  const clients = [a, b, reader];
  a.place(/^A(one|two)/);
  b.place(/^B(one|two)/);
  reader.place(random(2) ? /^A/ : /^B/, false);
  await Promise.all([a.type(), b.type()]);
  await sleep(4000);
  offline = false;
  for (const c of [a, b]) {
    await c.page.save();
    await sleep(500);
  }
  await sleep(4000);
  for (const c of clients) c.blur();
  await sleep(1500);
  const problems: string[] = [];
  const stored = schema.nodeFromJSON(parseMarkdown(row.text));
  const words = [
    ...(initial.text.startsWith("Top") ? ["Top"] : []),
    ...a.words,
    ...(initial.text.match(/[Mm]iddle/g) ?? []),
    ...b.words,
    ...(initial.text.endsWith("End") ? ["End"] : []),
  ];
  const check = (name: string, text: string) => {
    for (const word of words)
      if (text.split(word).length !== 2)
        problems.push(`${name} missing or doubled ${word}`);
    for (const line of text.split("\n"))
      if (
        /aw\d|A(one|two)/.test(line) &&
        /bw\d|B(one|two)|[Mm]iddle|End|Top/.test(line)
      )
        problems.push(`${name} mixed ${line}`);
    const positions = words.map((word) => text.indexOf(word));
    if (positions.some((p, i) => i > 0 && p < positions[i - 1]))
      problems.push(`${name} moved a word`);
  };
  check("storage", row.text);
  // A focused writer can still have a typing line or a space that
  // Markdown drops. Compare every visible line, including word order.
  const visible = (doc: EditorState["doc"]) =>
    doc
      .textBetween(0, doc.content.size, "\n", "\n")
      .replace(/ +$/gm, "")
      .replace(/\n+/g, "\n")
      .trim();
  if (!reader.editor.state.doc.eq(stored))
    problems.push("reader differs from storage");
  for (const c of clients) {
    if (!c.editor.state.doc.eq(stored)) {
      const markdown = c.page.currentMarkdown() ?? "";
      if (!schema.nodeFromJSON(parseMarkdown(markdown)).eq(stored))
        problems.push(`${c.name} stored form differs: ${markdown}`);
    }
    if (c.page.base.current.v !== row.v)
      problems.push(`${c.name} version ${c.page.base.current.v} != ${row.v}`);
    const shown = visible(c.editor.state.doc);
    check(c.name, shown);
    if (c.page.blocked.current) problems.push(`${c.name} conflict`);
    if (shown !== visible(stored))
      problems.push(`${c.name} behind ${JSON.stringify(shown)}`);
  }
  return {
    writes,
    stale,
    failures,
    words: a.words.length + b.words.length - 4,
    problems,
    db: row.text,
  };
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
// Run the longer stress check with MARKDOWN_SCENES=1000. The short
// sample includes the seeds for split lists, blanks and delayed saves.
const count = Number(process.env.MARKDOWN_SCENES);
const seeds =
  count > 0
    ? Array.from({ length: count }, (_, i) => i + 1)
    : [1, 5, 12, 30, 85, 119, 160, 219, 304, 441];
it.each(Object.keys(starts))(
  "converges after concurrent edits to separate blocks in %s",
  async (kind) => {
    vi.useFakeTimers();
    let writes = 0,
      stale = 0,
      words = 0,
      failures = 0;
    const errors: string[] = [];
    for (const id of seeds) {
      vi.stubGlobal("document", new EventTarget());
      vi.stubGlobal("window", new EventTarget());
      const work = scene(kind, id);
      await vi.runAllTimersAsync();
      const result = await work;
      writes += result.writes;
      stale += result.stale;
      words += result.words;
      failures += result.failures;
      if (result.problems.length) {
        errors.push(`${kind} seed ${id}: ${JSON.stringify(result)}`);
      }
    }
    if (count)
      console.log(
        "TOTAL",
        kind,
        JSON.stringify({
          scenes: seeds.length,
          bad: errors.length,
          writes,
          stale,
          failures,
          words,
        }),
      );
    expect(errors).toEqual([]);
  },
  count ? 900000 : 20000,
);
