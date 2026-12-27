import { type Editor, getSchema } from "@tiptap/core";
import { EditorState, TextSelection, type Transaction } from "@tiptap/pm/state";
import { afterEach, expect, it, vi } from "vitest";
import { documentExtensions, parseMarkdown } from "./extensions";
import { useSharedMarkdown } from "./useSharedMarkdown";

let unmount: (() => void) | undefined;

vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useCallback: (fn: unknown) => fn,
  useRef: (current: unknown) => ({ current }),
  useState: (value: unknown) => [
    typeof value === "function" ? value() : value,
    vi.fn(),
  ],
  useEffect: (run: () => (() => void) | undefined) => {
    unmount = run();
  },
}));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function usePage(
  write: Parameters<typeof useSharedMarkdown<string>>[0]["write"],
) {
  vi.stubGlobal(
    "document",
    Object.assign(new EventTarget(), { visibilityState: "hidden" }),
  );
  vi.stubGlobal("window", new EventTarget());
  const editor = editing("body").editor;
  return useSharedMarkdown<string>({
    editor,
    initial: "body",
    value: "body",
    text: String,
    version: String,
    write,
  }).save;
}

it("does not announce a save on hiding an untouched page", () => {
  const write = vi.fn(async () => null);
  usePage(write);
  document.dispatchEvent(new Event("visibilitychange"));
  expect(write).not.toHaveBeenCalled();
});

it.each(["retry", "stale"])(
  "waits longer between %s attempts",
  async (reason) => {
    vi.useFakeTimers();
    const times: number[] = [];
    const save = usePage(async () => {
      times.push(Date.now());
      if (times.length === 4) return { saved: "body" };
      return reason === "retry" ? "retry" : { stale: "body" };
    });
    const start = Date.now();
    const done = save();
    await vi.runAllTimersAsync();
    await done;
    expect(times.map((t) => t - start)).toEqual([0, 100, 300, 600]);
  },
);

it("retries against new text immediately but stops after five races", async () => {
  vi.useFakeTimers();
  const times: number[] = [];
  const save = usePage(async () => {
    times.push(Date.now());
    if (times.length > 5) return null;
    return { stale: `revision ${times.length}` };
  });
  const done = save();
  await vi.runAllTimersAsync();
  await done;
  expect(times).toHaveLength(5);
  expect(times.at(-1)).toBe(times[0]);
});

function editing(initial: string) {
  const schema = getSchema(documentExtensions());
  const doc = schema.nodeFromJSON(parseMarkdown(initial));
  let state = EditorState.create({
    doc,
    selection: TextSelection.atEnd(doc),
  });
  const handlers = new Map<string, () => void>();
  const dispatch = (tr: Transaction) => {
    state = state.apply(tr);
  };
  const editor = {
    schema,
    isFocused: true,
    get state() {
      return state;
    },
    view: { dispatch },
    on(name: string, fn: () => void) {
      handlers.set(name, fn);
      return this;
    },
  } as unknown as Editor;
  return {
    editor,
    dispatch,
    trigger: (name: string) => handlers.get(name)?.(),
  };
}

it.each([true, false])(
  "flushes an in-flight edit on forced close and reports only a failed final write (allowed: %s)",
  async (allowed) => {
    vi.stubGlobal("document", new EventTarget());
    vi.stubGlobal("window", new EventTarget());
    const { editor, dispatch } = editing("Start");
    const onUnsavedClose = vi.fn();
    const writes: string[] = [];
    const page = useSharedMarkdown<string>({
      editor,
      initial: "Start",
      value: "Start",
      text: String,
      version: String,
      onUnsavedClose,
      async write(base, body) {
        if (!body) return null;
        writes.push(body);
        if (!allowed && base === "Start saved") throw new Error("Edit ended");
        return { saved: body };
      },
    });
    dispatch(editor.state.tr.insertText(" saved"));
    page.schedule(editor);
    const first = page.save();
    dispatch(editor.state.tr.insertText(" final"));
    page.schedule(editor);
    if (!unmount) throw new Error("Missing cleanup");
    unmount();
    await first;
    expect(writes).toEqual(["Start saved", "Start saved final"]);
    if (allowed) expect(onUnsavedClose).not.toHaveBeenCalled();
    else
      expect(onUnsavedClose).toHaveBeenCalledWith(
        "Start saved",
        "Start saved final",
      );
  },
);

const initial = "Top\n\nMid\n\nEnd";

it("distinguishes saved blanks from local typing lines and notices a deletion alone", async () => {
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const original = "Top \n\n&nbsp;\n\nMid\n\n- last \n\nEnd\n\n&nbsp;";
  const { editor, dispatch } = editing(original);
  const page = useSharedMarkdown<string>({
    editor,
    initial: original,
    value: original,
    text: String,
    version: String,
    write: async (base, body) => ({ saved: body ?? base }),
  });
  const edit = (tr: Transaction) => {
    dispatch(tr);
    page.schedule(editor);
  };
  expect(page.pending()).toBeUndefined();
  const end = editor.state.doc.content.size;
  edit(editor.state.tr.delete(end - 2, end));
  const shorter = original.slice(0, -8);
  expect(page.pending()).toBe(shorter);
  await page.save();
  edit(editor.state.tr.split(12).split(14));
  expect(page.pending()).toBe(shorter.replace("Mid", "Mid\n\n&nbsp;"));
  edit(editor.state.tr.insertText("fern", 15));
  expect(page.pending()).toBe(shorter.replace("Mid", "Mid\n\nfern"));
  await page.save();
  edit(editor.state.tr.delete(6, 8));
  expect(page.pending()).toBe("Top \n\nMid\n\nfern\n\n- last \n\nEnd");
  await page.save();
});
function useWaitingPage(
  write: Parameters<typeof useSharedMarkdown<string>>[0]["write"],
  value = initial,
) {
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const { editor, dispatch, trigger } = editing(initial);
  if (value !== initial)
    dispatch(editor.state.tr.split(editor.state.selection.head));
  const page = useSharedMarkdown<string>({
    editor,
    initial,
    value,
    text: String,
    version: String,
    write,
  });
  async function edit(tr: Transaction) {
    dispatch(tr);
    page.schedule(editor);
    trigger("update");
    await Promise.resolve();
  }
  function move() {
    dispatch(
      editor.state.tr.setSelection(TextSelection.create(editor.state.doc, 1)),
    );
    trigger("selectionUpdate");
    return Promise.resolve();
  }
  return { page, editor, move, edit };
}

it("keeps a saved line on screen until the cursor moves, even after another publish", async () => {
  const published = initial.replace("End", "New");
  const write = vi.fn(async (_: string, body?: string) =>
    body ? { saved: body } : null,
  );
  const { page, editor, edit, move } = useWaitingPage(write, published);
  expect(page.base.current).toBe(initial);
  expect(page.currentMarkdown()).toBe(initial);
  expect(page.pending()).toBeUndefined();
  await edit(editor.state.tr.insertText("!", 4));
  expect(await page.settle()).toBe(true);
  const saved = published.replace("Top", "Top!");
  expect(write).toHaveBeenCalledExactlyOnceWith(published, saved);
  expect(page.currentMarkdown()).toBe(initial.replace("Top", "Top!"));
  const next = saved.replace("New", "Latest");
  page.reconcile(next, true);
  await move();
  expect(page.currentMarkdown()).toBe(next);
  expect(page.base.current).toBe(next);
  expect(page.pending()).toBeUndefined();
  expect(page.blocked.current).toBe(false);
});

it("saves both sides while a new paragraph is missing, then applies the next key there", async () => {
  const stale = initial.replace("Mid", "Other");
  const write = vi.fn(async (base: string, body?: string) =>
    base === initial ? { stale } : { saved: body ?? base },
  );
  const { page, editor, edit } = useWaitingPage(write);
  const end = editor.state.selection.head;
  await edit(editor.state.tr.split(end).insertText("!", 4));
  expect(await page.settle()).toBe(true);
  expect(write).toHaveBeenCalledTimes(2);
  expect(page.base.current).toBe(initial);
  expect(write.mock.calls[1]).toEqual([stale, "Top!\n\nOther\n\nEnd"]);
  expect(editor.state.selection.$head.parent.textContent).toBe("");
  await edit(editor.state.tr.insertText("typed"));
  expect(page.currentMarkdown()).toBe("Top!\n\nOther\n\nEnd\n\ntyped");
  expect(await page.settle()).toBe(true);
  expect(write).toHaveBeenCalledTimes(3);
  expect(page.base.current).toBe(page.currentMarkdown());
});

it("keeps explicit blank lines when typing releases a waiting edit", async () => {
  const incoming = initial.replace("Top", "Other");
  const write = vi.fn(async (base: string, body?: string) => ({
    saved: body ?? base,
  }));
  const { page, editor, edit } = useWaitingPage(write, incoming);
  for (let i = 0; i < 2; i++)
    await edit(editor.state.tr.split(editor.state.selection.head));
  expect(page.base.current).toBe(initial);
  await edit(editor.state.tr.insertText("m"));
  expect(page.base.current).toBe(incoming);
  await edit(editor.state.tr.insertText("int"));
  expect(await page.settle()).toBe(true);
  expect(write).toHaveBeenCalledExactlyOnceWith(
    incoming,
    `${incoming}\n\n&nbsp;\n\nmint`,
  );
  expect(page.pending()).toBeUndefined();
});

it("keeps the remote edit through a failed write and a merged response", async () => {
  const published = initial.replace("End", "New");
  let offline = true;
  const { page, editor, edit, move } = useWaitingPage(async (_, body) => {
    if (offline) throw new Error("offline");
    return { saved: (body ?? published).replace("Mid", "Another") };
  }, published);
  await edit(editor.state.tr.insertText("!", 4));
  expect(await page.settle()).toBe(false);
  offline = false;
  expect(await page.settle()).toBe(true);
  await move();
  expect(page.currentMarkdown()).toBe("Top!\n\nAnother\n\nNew");
  expect(page.pending()).toBeUndefined();
});

it("only asks once typing actually conflicts with the waiting change", async () => {
  const write = vi.fn(async () => null);
  const { page, editor, edit } = useWaitingPage(
    write,
    initial.replace("End", "New"),
  );
  expect(page.blocked.current).toBe(false);
  await edit(
    editor.state.tr.insertText("!", editor.state.doc.content.size - 3),
  );
  expect(page.blocked.current).toBe(true);
  expect(await page.settle()).toBe(false);
  expect(write).not.toHaveBeenCalled();
});

it("warns before closing with unsaved words during a conflict", async () => {
  const write = vi.fn(async () => null);
  const { page, editor, edit } = useWaitingPage(write);
  const close = () =>
    window.dispatchEvent(new Event("beforeunload", { cancelable: true }));
  expect(close()).toBe(true);
  await edit(editor.state.tr.insertText(" mine"));
  page.ask(`${initial} theirs`);
  expect(close()).toBe(false);
  expect(write).not.toHaveBeenCalled();
});

it("stops repeated races without turning reader updates into a clash", async () => {
  let n = 0;
  const { page, editor, edit } = useWaitingPage(async () => ({
    stale: initial.replace("End", `New${++n}`),
  }));
  await edit(editor.state.tr.insertText("!", 4));
  expect(await page.settle()).toBe(false);
  expect(n).toBe(5);
  expect(page.blocked.current).toBe(false);
  expect(page.base.current).toBe("Top\n\nMid\n\nNew5");
  expect(page.currentMarkdown()).toBe("Top!\n\nMid\n\nNew5");
});

it.each(["offline", "stale"])(
  "honours a queued save even when the active request ends %s",
  async (reason) => {
    let attempts = 0;
    const last = reason === "stale" ? 5 : 1;
    const pending = Promise.withResolvers<void>();
    const started = Promise.withResolvers<void>();
    const { page, editor, edit } = useWaitingPage(async (base, body) => {
      if (++attempts > last) return { saved: body ?? base };
      if (attempts === last) {
        started.resolve();
        await pending.promise;
        if (reason === "offline") throw new Error("offline");
      }
      return { stale: initial.replace("Mid", `Edit${attempts}`) };
    });
    await edit(editor.state.tr.insertText("!", 4));
    const saving = page.save();
    await started.promise;
    await edit(editor.state.tr.insertText("typed"));
    const queued = page.settle();
    pending.resolve();
    await saving;
    expect(await queued).toBe(true);
    expect(attempts).toBe(last + 1);
    expect(page.base.current).toBe(
      `Top!\n\n${reason === "offline" ? "Mid" : "Edit5"}\n\nEndtyped`,
    );
  },
);

it("finishes a guarded save after the page has destroyed its editor", async () => {
  const stale = initial.replace("Mid", "Other");
  const write = vi.fn(async (base: string, body?: string) =>
    base === initial ? { stale } : { saved: body ?? base },
  );
  const { page, editor, edit } = useWaitingPage(write);
  await edit(editor.state.tr.insertText("!", 4));
  Object.defineProperties(editor, {
    isDestroyed: { value: true },
    schema: { value: null },
  });
  expect(await page.settle()).toBe(true);
  expect(write).toHaveBeenCalledTimes(2);
  expect(write.mock.calls[1]).toEqual([stale, "Top!\n\nOther\n\nEnd"]);
  expect(page.base.current).toBe(initial);
});

it.each([
  ["paragraph", initial],
  ["last paragraph", "Top\n\nMid"],
  ["quote", "Top\n\n> Mid\n\nEnd"],
  ["last list item", "Top\n\n- First\n- Mid\n\nEnd"],
])("follows the writer after a saved space in a %s", async (_, original) => {
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const { editor, dispatch } = editing(original);
  const page = useSharedMarkdown<string>({
    editor,
    initial: original,
    value: original,
    text: String,
    version: String,
    write: async (base, body) => ({ saved: body ?? base }),
  });
  const { doc, tr } = editor.state;
  doc.descendants((node, pos) => {
    if (node.text === "Mid")
      tr.setSelection(TextSelection.create(doc, pos + node.nodeSize));
  });
  dispatch(tr.insertText(" word "));
  page.schedule(editor);
  expect(await page.settle()).toBe(true);
  expect(page.base.current).toContain("Mid word");
  const incoming = original.replace("Mid", "Mid word continues");
  page.reconcile(incoming, true);
  expect(page.base.current).toBe(incoming);
  expect(editor.state.selection.$head.parent.textContent).toBe(
    "Mid word continues",
  );
  const later = incoming.replace("continues", "continues again");
  page.reconcile(later, true);
  expect(page.base.current).toBe(later);
  expect(editor.state.selection.$head.parent.textContent).toBe(
    "Mid word continues again",
  );
  expect(page.pending()).toBeUndefined();
});

it("does not let a saved empty task turn into a bullet when the list is extended", async () => {
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const original = "- [ ] Mid";
  const { editor, dispatch, trigger } = editing(original);
  const write = vi.fn(async (_: string, body?: string) => ({
    saved: body ?? original,
  }));
  const page = useSharedMarkdown<string>({
    editor,
    initial: original,
    value: original,
    text: String,
    version: String,
    write,
  });
  dispatch(editor.state.tr.split(editor.state.selection.head, 2));
  page.schedule(editor);
  await page.save();
  const saved = page.base.current;
  expect(saved).toContain("- [ ] Mid\n- [ ]");
  page.reconcile(`- z\n${saved}`, true);
  expect(editor.state.selection.$head.node(-1).type.name).toBe("taskItem");
  dispatch(editor.state.tr.insertText("typed"));
  page.schedule(editor);
  trigger("update");
  await Promise.resolve();
  expect(await page.settle()).toBe(true);
  expect(page.base.current).toContain("- [ ] typed");
  expect(page.base.current).toContain("- z");
});

it("writes against the last applied source across consecutive saves", async () => {
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const { editor, dispatch } = editing("First");
  const sources = new Set<string>();
  const page = useSharedMarkdown<string>({
    editor,
    initial: "First",
    value: "First",
    text: String,
    version: String,
    format: {
      parse: parseMarkdown,
      write(source, doc) {
        sources.add(source);
        return doc.textContent;
      },
    },
    write: async (old, body) => ({ saved: body ?? old }),
  });
  for (const key of ["a", "b"]) {
    dispatch(editor.state.tr.insertText(key));
    page.schedule(editor);
    expect(await page.settle()).toBe(true);
  }
  expect(page.base.current).toBe("Firstab");
  expect([...sources]).toEqual(["First"]);
  page.reset("Replacement");
  expect(page.currentMarkdown()).toBe("Replacement");
  expect([...sources]).toEqual(["First", "Replacement"]);
});

it.each([
  ["Other\n\nEnd", "Other\n\nMine", false],
  ["Top\n\nOther", "Top\n\nMine", true],
  ["Top\n\nMine", undefined, false],
  ["Other\n\nMine", undefined, false],
] as const)(
  "restores against %j through the normal merge",
  async (server, expected, clash) => {
    vi.stubGlobal("document", new EventTarget());
    vi.stubGlobal("window", new EventTarget());
    const { editor } = editing(server);
    const write = vi.fn(async (base: string, body?: string) => ({
      saved: body ?? base,
    }));
    const page = useSharedMarkdown<string>({
      editor,
      initial: server,
      value: server,
      text: String,
      version: String,
      write,
      local: {
        key: "page:p",
        ready: true,
        error: null,
        store: () => ({
          close: vi.fn(),
          schedule: vi.fn(),
          flush: vi.fn(),
          failed: vi.fn(),
          restore: (apply) =>
            apply({ base: "Top\n\nEnd", mine: "Top\n\nMine" }),
        }),
      },
    });
    expect(page.pending()).toBe(expected);
    expect(page.blocked.current).toBe(clash);
    expect(write).not.toHaveBeenCalled();
    if (!clash && expected) {
      await page.save();
      expect(write).toHaveBeenCalledWith(server, expected);
      expect(page.pending()).toBeUndefined();
    }
  },
);

it("advances the local baseline without losing keys typed during a write", async () => {
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const { editor, dispatch } = editing("Start");
  let stored: unknown;
  const page = useSharedMarkdown<string>({
    editor,
    initial: "Start",
    value: "Start",
    text: String,
    version: String,
    write: async (base, body) => ({ saved: body ?? base }),
    local: {
      key: "task:t",
      ready: true,
      error: null,
      store: (_, current) => ({
        flush: () => {
          stored = current();
          return !!stored;
        },
        close: vi.fn(),
        schedule: vi.fn(),
        restore: vi.fn(),
        failed: vi.fn(),
      }),
    },
  });
  dispatch(editor.state.tr.insertText(" saved"));
  page.schedule(editor);
  const first = page.save();
  dispatch(editor.state.tr.insertText(" final"));
  page.schedule(editor);
  await first;
  expect(stored).toEqual({ base: "Start saved", mine: "Start saved final" });
  await page.save();
  expect(stored).toBeUndefined();
});

it("checkpoints a large page from the same Markdown as its save", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const initial = "a".repeat(20_000);
  const { editor, dispatch } = editing(initial);
  const flush = vi.fn();
  const schedule = vi.fn();
  const page = useSharedMarkdown<string>({
    editor,
    initial,
    value: initial,
    text: String,
    version: String,
    write: async (base, body) => ({ saved: body ?? base }),
    local: {
      key: "page:p",
      ready: true,
      error: null,
      store: () => ({
        flush,
        schedule,
        close: vi.fn(),
        restore: vi.fn(),
        failed: vi.fn(),
      }),
    },
  });
  dispatch(editor.state.tr.insertText("!"));
  page.schedule(editor);
  expect(schedule).toHaveBeenCalledWith(true);
  const first = page.save();
  expect(flush).toHaveBeenCalledWith({ base: initial, mine: `${initial}!` });
  dispatch(editor.state.tr.insertText("?"));
  page.schedule(editor);
  await first;
  expect(flush).toHaveBeenCalledTimes(1);
  await page.save();
  expect(flush).toHaveBeenLastCalledWith();
});
