import type { Editor } from "@tiptap/core";
import { afterEach, expect, it, vi } from "vitest";
import { parseMarkdown } from "../wiki/editor/extensions";
import { useDraft } from "./useDraft";

const { query, save, refs, apply } = vi.hoisted(() => ({
  query: { data: {} },
  save: vi.fn(),
  apply: vi.fn(),
  refs: { index: 0, values: [] as { current: unknown }[] },
}));

vi.mock("../wiki/editor/useWikiEditor", () => ({
  applyMarkdown: apply,
}));
vi.mock("../lib/api", () => ({ op: save, opQuery: () => ({}) }));
vi.mock("@tanstack/react-query", () => ({
  useQuery: () => query,
  useQueryClient: () => ({
    getQueryData: () => query.data,
    cancelQueries: vi.fn(),
    setQueryData: vi.fn(),
  }),
}));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useCallback: (fn: unknown) => fn,
  useMemo: (fn: () => unknown) => fn(),
  useRef: (current: unknown) => (refs.values[refs.index++] ??= { current }),
  useState: (value: unknown) => [
    typeof value === "function" ? value() : value,
    vi.fn(),
  ],
  useEffect: (run: () => void) => run(),
  useLayoutEffect: (run: () => void) => run(),
}));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  apply.mockReset();
  refs.values = [];
});

function editing(text: string) {
  apply.mockImplementation((editor: Editor, value: string) =>
    Object.assign(editor.state, {
      doc: { toJSON: () => parseMarkdown(value) },
    }),
  );
  return {
    on() {
      return this;
    },
    state: {
      doc: { toJSON: () => parseMarkdown(text) },
      selection: { $head: { parent: { content: { size: 1 } } } },
    },
  };
}

it.each(["keep", "publish", "discard"])(
  "resumes a second editor's paused save after a remote %s",
  async (action) => {
    vi.useFakeTimers();
    vi.stubGlobal("document", new EventTarget());
    vi.stubGlobal("window", new EventTarget());
    const row = { bodyMd: "Other", updatedAt: "2026-01-01" };
    const editor = editing("Mine");
    const render = () => {
      refs.index = 0;
      return useDraft({
        target: { kind: "page", id: "page" },
        initial: row,
        value: row,
        editor: editor as Editor,
      });
    };
    const draft = { text: "Mine", revision: "first", clash: true };
    query.data = { published: "Other", draft };
    const second = render();
    editor.state.doc = { toJSON: () => parseMarkdown("Mine\n\nAddition") };
    second.schedule(editor as Editor);
    await vi.advanceTimersByTimeAsync(3000);
    expect(save).not.toHaveBeenCalled();
    const published = action === "publish" ? "Mine" : "Other";
    query.data = {
      published,
      draft:
        action === "keep" ? { ...draft, revision: "next", clash: false } : null,
    };
    save.mockResolvedValue({ published, draft: null });
    render();
    await vi.advanceTimersByTimeAsync(3000);
    expect(save).toHaveBeenCalledWith(
      "draft.save",
      expect.objectContaining({
        text: action === "discard" ? "Other\n\nAddition" : "Mine\n\nAddition",
        revision: action === "keep" ? "next" : null,
      }),
    );
  },
);

it.each([
  ["", true],
  ["Private\n\n", true],
  ["", false],
] as const)(
  "saves only outstanding changes after a tick (prefix %j, adjacent edit %s)",
  async (prefix, edit) => {
    vi.useFakeTimers();
    vi.stubGlobal("document", new EventTarget());
    vi.stubGlobal("window", new EventTarget());
    refs.index = 0;
    const published = `- [ ] Backup\n- [ ] Deploy${edit ? "" : "\n"}`;
    const ticked = published.replace("[ ]", "[x]");
    const initial = { bodyMd: published, updatedAt: "2026-01-01" };
    const before = prefix + published + (prefix ? "\n- [ ] Private task" : "");
    const after = (
      edit ? before.replace("Backup", "Backup\n- [ ] Next") : before
    )
      .replace("[ ]", "[x]")
      .replace("[ ] Private", "[x] Private");
    query.data = {
      published,
      draft: prefix ? { text: before, revision: "first" } : null,
    };
    const editor = editing(published);
    const shared = useDraft({
      target: { kind: "page", id: "page" },
      initial,
      value: initial,
      editor: editor as Editor,
      writeFields: async () => ({ saved: { ...initial, bodyMd: ticked } }),
    });
    editor.state.doc = { toJSON: () => parseMarkdown(after) };
    shared.schedule(editor as Editor);
    save.mockResolvedValue({ published: ticked, draft: { text: after } });
    await shared.save();
    expect(save).toHaveBeenCalledWith(
      "draft.save",
      expect.objectContaining({
        text: after,
        replaces: before.replace("[ ]", "[x]"),
      }),
    );
  },
);

it("saves an addition on the same line after a remote discard", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const published = "First\n\nPublication\n";
  const row = { bodyMd: published, updatedAt: "2026-01-01" };
  const editor = editing(published);
  const render = () => {
    refs.index = 0;
    return useDraft({
      target: { kind: "page", id: "page" },
      initial: row,
      value: row,
      editor: editor as Editor,
    });
  };
  const draft = {
    text: "First earlier\n\nDraft",
    revision: "first",
    clash: true,
  };
  query.data = { published: "First\n\nPrevious", draft };
  const second = render();
  editor.state.doc = {
    toJSON: () => parseMarkdown("First earlier later\n\nDraft"),
  };
  second.schedule(editor as Editor);
  await vi.advanceTimersByTimeAsync(3000);
  expect(save).not.toHaveBeenCalled();
  query.data = { published, draft: null };
  save.mockResolvedValue({ published, draft: null });
  render();
  await vi.advanceTimersByTimeAsync(3000);
  expect(save).toHaveBeenCalledWith(
    "draft.save",
    expect.objectContaining({
      text: expect.stringMatching(/^First later\n\nPublication\n?$/),
      revision: null,
    }),
  );
});

it("keeps a separately edited title when discarding the body", () => {
  vi.useFakeTimers();
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  refs.index = 0;
  const row = { bodyMd: "Original", updatedAt: "2026-01-01" };
  const editor = editing("Original");
  const accept = vi.fn();
  query.data = {
    published: "Original",
    draft: { revision: "first", text: "Draft", clash: true },
  };
  const shared = useDraft({
    target: { kind: "page", id: "page" },
    initial: row,
    value: row,
    editor: editor as Editor,
    dirty: () => true,
    accept,
  });
  shared.draft.reconcile({ published: "Original", draft: null });
  expect(accept).toHaveBeenLastCalledWith(expect.anything(), true);
  expect(shared.currentMarkdown()).toBe("Original");
});

function waitingDraft() {
  vi.useFakeTimers();
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const row = { bodyMd: "First", updatedAt: "2026-01-01" };
  const editor = editing("First");
  const render = () => {
    refs.index = 0;
    return useDraft({
      target: { kind: "page", id: "page" },
      initial: row,
      value: row,
      editor: editor as Editor,
    });
  };
  return { editor, render };
}

it("keeps the displayed revision for publication but guards saves with the waiting revision", async () => {
  const { editor, render } = waitingDraft();
  const displayed = { text: "First earlier", revision: "displayed" };
  query.data = { published: "First", draft: displayed };
  const shared = render();
  apply.mockReturnValue(null);
  query.data = {
    published: "First",
    draft: { text: "First other", revision: "waiting" },
  };
  render();
  expect(await shared.settle()).toBe(true);
  expect(shared.draft.current()?.draft?.revision).toBe("displayed");
  expect(shared.anchors.current.bodyMd).toBe(displayed.text);
  editor.state.doc = { toJSON: () => parseMarkdown("First earlier\n\nNext") };
  shared.schedule(editor as Editor);
  save.mockResolvedValue({
    published: "First",
    draft: { text: "First other\n\nNext", revision: "saved" },
  });
  await shared.save();
  expect(save).toHaveBeenCalledWith(
    "draft.save",
    expect.objectContaining({
      revision: "waiting",
      text: "First other\n\nNext",
    }),
  );
  expect(shared.draft.current()?.draft?.revision).toBe("displayed");
  apply.mockImplementationOnce((_: Editor, text: string) => {
    editor.state.doc = { toJSON: () => parseMarkdown(text) };
  });
  shared.reset({ bodyMd: "First", updatedAt: "2026-01-01" });
  expect(shared.currentMarkdown()).toBe("First");
  expect(shared.draft.current()).toBeUndefined();
});

it("keeps typing across a discarded line until it can be redrawn", async () => {
  const { editor, render } = waitingDraft();
  query.data = {
    published: "First",
    draft: { text: "First earlier", revision: "old" },
  };
  const shared = render();
  apply.mockReturnValue(null);
  const type = (suffix: string) => {
    editor.state.doc = {
      toJSON: () => parseMarkdown(`First earlier ${suffix}`),
    };
    shared.schedule(editor as Editor);
  };
  type("later");
  query.data = { published: "First", draft: null };
  render();
  save.mockImplementationOnce(async () => {
    type("later again");
    return {
      published: "First",
      draft: { text: "First later", revision: "new" },
    };
  });
  await shared.save();
  save.mockResolvedValue({
    published: "First",
    draft: { text: "First later again", revision: "last" },
  });
  expect(await shared.settle()).toBe(true);
  expect(save).toHaveBeenNthCalledWith(
    1,
    "draft.save",
    expect.objectContaining({ revision: null, text: "First later" }),
  );
  expect(save).toHaveBeenNthCalledWith(
    2,
    "draft.save",
    expect.objectContaining({ revision: "new", text: "First later again" }),
  );
  expect(shared.blocked.current).toBe(false);
});
