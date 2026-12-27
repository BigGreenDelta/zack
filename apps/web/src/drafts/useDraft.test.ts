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
  useContext: () => undefined,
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

function setText(editor: Editor, text: string) {
  Object.assign(editor.state, { doc: { toJSON: () => parseMarkdown(text) } });
}

function editing(text: string) {
  apply.mockImplementation(setText);
  return {
    on() {
      return this;
    },
    state: {
      doc: { toJSON: () => parseMarkdown(text) },
      selection: { $head: { parent: { content: { size: 1 } } } },
    },
  } as unknown as Editor;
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
        editor,
      });
    };
    const draft = { text: "Mine", revision: "first", clash: true };
    query.data = { published: "Other", draft };
    const second = render();
    setText(editor, "Mine\n\nAddition");
    second.schedule(editor);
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
      editor,
      writeFields: async () => ({ saved: { ...initial, bodyMd: ticked } }),
    });
    setText(editor, after);
    shared.schedule(editor);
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
      editor,
    });
  };
  const draft = {
    text: "First earlier\n\nDraft",
    revision: "first",
    clash: true,
  };
  query.data = { published: "First\n\nPrevious", draft };
  const second = render();
  setText(editor, "First earlier later\n\nDraft");
  second.schedule(editor);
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
    editor,
    dirty: () => true,
    accept,
  });
  shared.draft.reconcile({ published: "Original", draft: null });
  expect(accept).toHaveBeenLastCalledWith(expect.anything(), true);
  expect(shared.currentMarkdown()).toBe("Original");
});

function waitingDraft(kind: "page" | "contact" = "page") {
  vi.useFakeTimers();
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("window", new EventTarget());
  const row = {
    bodyMd: "First",
    updatedAt: kind === "page" ? "2026-01-01" : "",
  };
  const editor = editing("First");
  const render = (value = row) => {
    refs.index = 0;
    return useDraft({
      target: { kind, id: kind },
      initial: row,
      value,
      editor,
    });
  };
  return { editor, render };
}

it.each(["publish", "discard"])(
  "anchors the first save and keeps typing across a remote %s",
  async (action) => {
    const { editor, render } = waitingDraft();
    const published = { bodyMd: "First", updatedAt: "2026-01-01" };
    query.data = { published: published.bodyMd, draft: null };
    const shared = render();
    setText(editor, "First!");
    shared.schedule(editor);
    expect(shared.anchors.current).toEqual(published);
    save.mockResolvedValueOnce({
      published: published.bodyMd,
      draft: { text: "First!", revision: "one" },
    });
    await shared.save();
    expect(shared.anchors.current).toEqual({
      bodyMd: "First!",
      updatedAt: expect.stringMatching(/^draft:one:/),
    });
    setText(editor, "First! more");
    shared.schedule(editor);
    const bodyMd = action === "publish" ? "First!" : "First";
    query.data = { published: bodyMd, draft: null };
    const next =
      action === "publish" ? { bodyMd, updatedAt: "2026-01-02" } : published;
    render(next);
    expect(shared.anchors.current).toEqual(next);
    expect(shared.pending()).toBe(`${bodyMd} more`);
    expect(shared.blocked.current).toBe(false);
  },
);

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
  setText(editor, "First earlier\n\nNext");
  shared.schedule(editor);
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
  apply.mockImplementationOnce(setText);
  shared.reset({ bodyMd: "First", updatedAt: "2026-01-01" });
  expect(shared.currentMarkdown()).toBe("First");
  expect(shared.draft.current()).toBeUndefined();
});

it.each(["before", "after"])(
  "keeps typing begun %s a discard while the line cannot be redrawn",
  async (when) => {
    const { editor, render } = waitingDraft();
    query.data = {
      published: "First",
      draft: { text: "First earlier", revision: "old" },
    };
    const shared = render();
    apply.mockReturnValue(null);
    const type = (suffix: string) => {
      setText(editor, `First earlier ${suffix}`);
      shared.schedule(editor);
    };
    if (when === "before") type("later");
    query.data = { published: "First", draft: null };
    render();
    if (when === "after") type("later");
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
  },
);

it("moves note anchors when a direct edit rebases the same draft revision", () => {
  const { render } = waitingDraft("contact");
  const revision = crypto.randomUUID();
  query.data = { published: "First", draft: { text: "First!", revision } };
  const first = render().anchors.current;
  query.data = {
    published: "New\n\nFirst",
    draft: { text: "New\n\nFirst!", revision },
  };
  const next = render().anchors.current;
  expect(next.bodyMd).toBe("New\n\nFirst!");
  expect(next.updatedAt).not.toBe(first.updatedAt);
  expect(next.updatedAt.length).toBeLessThanOrEqual(64);
  expect(next.updatedAt).not.toContain("First");
});
