import type { Editor } from "@tiptap/core";
import { afterEach, expect, it, vi } from "vitest";
import { parseMarkdown } from "../wiki/editor/extensions";
import { useDraft } from "./useDraft";

const { query, save, refs } = vi.hoisted(() => ({
  query: { data: {} },
  save: vi.fn(),
  refs: { index: 0, values: [] as { current: unknown }[] },
}));

vi.mock("../wiki/editor/useWikiEditor", () => ({
  applyMarkdown: (editor: Editor, text: string) =>
    Object.assign(editor.state, { doc: { toJSON: () => parseMarkdown(text) } }),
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
  refs.values = [];
});

it.each(["keep", "publish", "discard"])(
  "resumes a second editor's paused save after a remote %s",
  async (action) => {
    vi.useFakeTimers();
    vi.stubGlobal("document", new EventTarget());
    vi.stubGlobal("window", new EventTarget());
    const row = { bodyMd: "Other", updatedAt: "2026-01-01" };
    const editor = { state: { doc: { toJSON: () => parseMarkdown("Mine") } } };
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
    const editor = {
      state: { doc: { toJSON: () => parseMarkdown(published) } },
    };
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
  const editor = { state: { doc: { toJSON: () => parseMarkdown(published) } } };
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
  const editor = {
    state: { doc: { toJSON: () => parseMarkdown("Original") } },
  };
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
