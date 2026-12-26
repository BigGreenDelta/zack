import { Editor } from "@tiptap/core";
import { Plugin, TextSelection } from "@tiptap/pm/state";
import { afterEach, expect, it, vi } from "vitest";
import { commentExtensions } from "../markdown/comment";
import { descriptionFormat } from "../markdown/description";
import { documentExtensions, parseMarkdown } from "../wiki/editor/extensions";
import { remoteTransaction } from "../wiki/editor/remote";
import { connect, type Location } from "./connect";

import type { EditingKind } from "./presence";

class Stream extends EventTarget {
  static OPEN = 1;
  static CLOSED = 2;
  static all: Stream[] = [];
  readyState = Stream.OPEN;
  onopen?: () => void;
  onerror?: () => void;
  onmessage?: (event: MessageEvent) => void;
  constructor() {
    super();
    Stream.all.push(this);
  }
  close() {
    this.readyState = Stream.CLOSED;
  }
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  Stream.all = [];
});

function page(bodyMd = "Top\n\nMiddle\n\nEnd", kind: EditingKind = "doc") {
  vi.useFakeTimers();
  const base = { updatedAt: "1", bodyMd };
  const parse = kind !== "doc" ? descriptionFormat.parse : parseMarkdown;
  const editor = new Editor({
    element: null,
    extensions: kind !== "doc" ? commentExtensions() : documentExtensions(),
    content: parse(base.bodyMd),
  });
  const tab = Object.assign(new EventTarget(), {
    hidden: false,
    hasFocus: (): boolean => false,
  });
  vi.stubGlobal("document", tab);
  vi.stubGlobal("window", new EventTarget());
  vi.stubGlobal("EventSource", Stream);
  let people: Location[] = [];
  const refused = vi.fn();
  const draft = vi.fn();
  const session = connect(
    editor,
    kind,
    "page",
    () => base,
    (p) => {
      people = p;
    },
    refused,
    draft,
  );
  function writer(version: string, index = 1, typing = 4000) {
    const data = JSON.stringify([
      { id: "a", anchor: { version, index }, typing },
    ]);
    Stream.all.at(-1)?.onmessage?.(new MessageEvent("message", { data }));
  }
  return {
    editor,
    parse,
    base,
    writer,
    session,
    tab,
    refused,
    draft,
    badge: () => people[0],
  };
}

it.each([
  ["doc", "publish"],
  ["doc", "discard"],
  ["task", "done"],
  ["task", "discard"],
  ["idea", "publish"],
  ["contact", "discard"],
  ["asset", "publish"],
  ["routine", "discard"],
] as const)(
  "%s keeps the first key locked through draft creation and %s",
  async (kind, action) => {
    const { editor, base, writer, badge, session, parse } = page(
      undefined,
      kind,
    );
    const published = base.bodyMd;
    const draft = published.replace("Middle", "Middle!");
    const pos = kind !== "doc" ? 7 : 5;
    const blocked = () => {
      expect(badge()).toMatchObject({ id: "a", pos, locked: true });
      const { doc, tr } = editor.state;
      editor.view.dispatch(tr.insertText("x", pos + 1));
      expect(editor.state.doc.eq(doc)).toBe(true);
    };
    const display = async (bodyMd: string, updatedAt: string) => {
      const next = editor.schema.nodeFromJSON(parse(bodyMd));
      const tr = remoteTransaction(editor.state, next, false);
      if (tr?.docChanged) editor.view.dispatch(tr);
      Object.assign(base, { bodyMd, updatedAt });
      await Promise.resolve();
      session.saved();
      blocked();
    };
    writer("1");
    blocked();
    writer("draft:one");
    blocked();
    await display(draft, "draft:one");
    vi.advanceTimersByTime(2100);
    blocked();
    const publish = action !== "discard";
    await display(publish ? draft : published, publish ? "2" : "1");
    writer(base.updatedAt);
    vi.advanceTimersByTime(2100);
    blocked();
    session.close();
  },
);

it.each(["task", "idea", "contact", "asset", "routine"] as const)(
  "protects the only line of an empty %s before its first save",
  async (kind) => {
    const { editor, writer, badge, base, session, parse } = page("", kind);
    writer("1", 0);
    expect(badge()).toMatchObject({ pos: 0, locked: true });
    editor.view.dispatch(editor.state.tr.insertText("x", 1));
    expect(editor.state.doc.textContent).toBe("");
    const next = editor.schema.nodeFromJSON(parse("W"));
    const tr = remoteTransaction(editor.state, next, false);
    if (!tr) throw new Error("First save deferred");
    editor.view.dispatch(tr);
    Object.assign(base, { bodyMd: "W", updatedAt: "draft:one" });
    await Promise.resolve();
    expect(badge()).toMatchObject({ pos: 0, locked: true });
    writer("draft:one", 0);
    expect(badge()).toMatchObject({ pos: 0, locked: true });
    session.close();
  },
);

it("locks a whole task list and tracks the next paragraph through a removal", async () => {
  const source = "* First\n* Remove\n* _Last_\n\nNotes";
  const { editor, base, writer, badge, session, parse } = page(source, "task");
  writer("1", 0);
  expect(badge()).toMatchObject({ pos: 0, locked: true });
  const { doc } = editor.state;
  const list = doc.child(0);
  for (const at of [3, list.nodeSize - 3])
    editor.view.dispatch(editor.state.tr.insertText("x", at));
  expect(editor.state.doc.eq(doc)).toBe(true);

  writer("1", 1);
  const item = 1 + list.child(0).nodeSize;
  editor.view.dispatch(
    editor.state.tr.delete(item, item + list.child(1).nodeSize),
  );
  const saved = descriptionFormat.write(source, editor.state.doc);
  expect(saved).toBe("* First\n* _Last_\n\nNotes");
  const incoming = `${saved} by a peer`;
  const next = editor.schema.nodeFromJSON(parse(incoming));
  const tr = remoteTransaction(editor.state, next, false);
  if (!tr) throw new Error("Peer edit deferred");
  editor.view.dispatch(tr);
  Object.assign(base, { bodyMd: incoming, updatedAt: "draft:two" });
  await Promise.resolve();
  const pos = next.content.size - next.child(next.childCount - 1).nodeSize;
  expect(badge()).toMatchObject({ pos, locked: true });
  writer("draft:two", 1);
  editor.view.dispatch(editor.state.tr.insertText("x", pos + 1));
  expect(editor.state.doc.eq(next)).toBe(true);
  session.close();
});

it("keeps the other writer locked when discard trims adjacent paragraphs", async () => {
  const { editor, base, writer, badge, session } = page(
    "Top draft\n\nMiddle draft\n\nEnd",
  );
  base.updatedAt = "draft:one";
  session.saved();
  writer("draft:one");
  expect(badge()).toMatchObject({ pos: 11, locked: true });
  const bodyMd = "Top\n\nMiddle\n\nEnd";
  const next = editor.schema.nodeFromJSON(parseMarkdown(bodyMd));
  const tr = remoteTransaction(editor.state, next, false);
  if (!tr) throw new Error("Discard deferred");
  editor.view.dispatch(tr);
  Object.assign(base, { bodyMd, updatedAt: "published" });
  await Promise.resolve();
  // The writer has not yet announced the return to the published row.
  expect(badge()).toMatchObject({ pos: 5, locked: true });
  editor.view.dispatch(editor.state.tr.insertText("x", 6));
  expect(editor.state.doc.eq(next)).toBe(true);
  session.close();
});

it("keeps the lock while a neighbouring list loses a trailing space", async () => {
  const { editor, writer, base, badge, session } = page("- Last\n\nNext");
  const list = editor.state.doc.firstChild;
  if (!list) throw new Error("Missing list");
  const tr = editor.state.tr.insertText(" ", list.nodeSize - 3);
  editor.view.dispatch(tr.setSelection(TextSelection.atEnd(tr.doc)));
  writer("1");
  expect(badge()).toMatchObject({ pos: list.nodeSize + 1, locked: true });
  const bodyMd = "- Last \n\nNext word";
  const next = editor.schema.nodeFromJSON(parseMarkdown(bodyMd));
  const change = remoteTransaction(editor.state, next, true, base.bodyMd);
  if (!change) throw new Error("Reader update deferred");
  editor.view.dispatch(change);
  Object.assign(base, { bodyMd, updatedAt: "draft:one" });
  await Promise.resolve();
  expect(badge()).toMatchObject({ pos: list.nodeSize, locked: true });
  editor.view.dispatch(editor.state.tr.insertText("x"));
  expect(editor.state.doc.eq(next)).toBe(true);
  session.close();
});

it("keeps the lock across both orders of autosave and maps edits above it", () => {
  const { editor, writer, base, session, badge } = page();
  const type = (pos: number) =>
    editor.view.dispatch(editor.state.tr.insertText("x", pos));
  writer("1");
  writer("2");
  expect(badge()).toMatchObject({ pos: 5, locked: true });
  type(1);
  expect(badge()).toMatchObject({ pos: 6, locked: true });
  type(7);
  expect(editor.state.doc.child(1).textContent).toBe("Middle");
  editor.view.dispatch(
    editor.state.tr.insertText("a", 7).setMeta("remoteText", true),
  );
  base.bodyMd = "Top\n\naMiddle\n\nEnd";
  base.updatedAt = "2";
  type(7);
  session.saved();
  expect(editor.state.doc.child(1).textContent).toBe("aMiddle");
  editor.view.dispatch(
    editor.state.tr.insertText("b", 7).setMeta("remoteText", true),
  );
  expect(badge()).toMatchObject({ pos: 6, locked: true });
  base.bodyMd = "Top\n\nbaMiddle\n\nEnd";
  base.updatedAt = "3";
  session.saved();
  expect(badge()).toMatchObject({ pos: 6, locked: true });
  writer("3");
  vi.advanceTimersByTime(2100);
  expect(badge()).toMatchObject({ pos: 6, locked: true });
  session.close();
});

it("keeps the lock on the same paragraph as blank lines shift during a version gap", () => {
  const { editor, writer, badge } = page();
  writer("1");
  writer("2");
  const blank = editor.schema.node("paragraph");
  editor.view.dispatch(editor.state.tr.insert(5, [blank, blank]));
  expect(badge()).toMatchObject({ pos: 9, locked: true });
  editor.view.dispatch(editor.state.tr.insertText("x", 10));
  expect(editor.state.doc.child(3).textContent).toBe("Middle");
  editor.view.dispatch(editor.state.tr.delete(5, 7));
  expect(badge()).toMatchObject({ pos: 7, locked: true });
  editor.view.dispatch(editor.state.tr.insertText("x", 16));
  expect(editor.state.doc.lastChild?.textContent).toBe("xEnd");
});

it("does not redirect blocked typing into the next paragraph when a blank disappears", async () => {
  const { editor, writer, base, badge } = page();
  const end = editor.state.doc.content.size;
  const tr = editor.state.tr.insert(end, editor.schema.node("paragraph"));
  editor.view.dispatch(tr.setSelection(TextSelection.create(tr.doc, 12)));
  writer("1");
  const next = editor.schema.nodeFromJSON(
    parseMarkdown("Top\n\nMiddle!\n\nEnd"),
  );
  editor.view.dispatch(
    editor.state.tr
      .delete(end, end + 2)
      .replaceWith(5, 13, next.child(1))
      .setMeta("remoteText", true),
  );
  base.bodyMd = "Top\n\nMiddle!\n\nEnd";
  base.updatedAt = "2";
  await Promise.resolve();
  writer("2");
  expect(badge()).toMatchObject({ pos: 5, locked: true });
  editor.view.dispatch(editor.state.tr.insertText("x"));
  expect(editor.state.doc.eq(next)).toBe(true);
});

it("keeps a reader locked when text and a blank change before the cursor packet", async () => {
  const { editor, writer, base, badge, session } = page(
    "Top\n\nMiddle\n\nEnd\n\n&nbsp;",
  );
  editor.view.dispatch(
    editor.state.tr.setSelection(TextSelection.create(editor.state.doc, 12)),
  );
  writer("1");
  const bodyMd = "Top\n\nMiddle!\n\nEnd";
  const next = editor.schema.nodeFromJSON(parseMarkdown(bodyMd));
  const tr = remoteTransaction(editor.state, next, true, base.bodyMd);
  if (!tr) throw new Error("Reader update deferred");
  editor.view.dispatch(tr);
  base.bodyMd = bodyMd;
  base.updatedAt = "2";
  await Promise.resolve();
  expect(badge()).toMatchObject({ pos: 5, locked: true });
  editor.view.dispatch(editor.state.tr.insertText("x"));
  expect(editor.state.doc.eq(next)).toBe(true);
  writer("2");
  expect(badge()).toMatchObject({ pos: 5, locked: true });
  session.close();
});

it("blocks edits in another cell as the first draft drops a trailing blank", async () => {
  const original = "Top\n\n| A | B |\n| --- | --- |\n| one | two |\n\nEnd";
  const { editor, writer, base, badge, session } = page(original);
  const { doc, tr } = editor.state;
  tr.insert(doc.content.size, editor.schema.node("paragraph"));
  doc.descendants((node, pos) => {
    if (node.text === "two") tr.setSelection(TextSelection.create(tr.doc, pos));
  });
  editor.view.dispatch(tr);
  writer("1");
  const bodyMd = original.replace("one", "one more");
  const next = editor.schema.nodeFromJSON(parseMarkdown(bodyMd));
  const change = remoteTransaction(editor.state, next, true, original);
  if (!change) throw new Error("Table update deferred");
  editor.view.dispatch(change);
  Object.assign(base, { bodyMd, updatedAt: "draft:one" });
  await Promise.resolve();
  expect(badge()).toMatchObject({ pos: 5, locked: true });
  expect(editor.state.selection.$head.parent.textContent).toBe("two");
  editor.view.dispatch(editor.state.tr.insertText("x"));
  expect(editor.state.doc.eq(next)).toBe(true);
  session.close();
});

it("drops a held lock and cursor when a discard shortens the document before an appended edit", async () => {
  const { editor, writer, tab, badge, base, session } = page();
  editor.registerPlugin(
    new Plugin({
      appendTransaction(transactions, _old, state) {
        if (transactions.some((tr) => tr.getMeta("discard")))
          return state.tr.insert(
            state.doc.content.size,
            editor.schema.node("paragraph"),
          );
      },
    }),
  );
  const view = editor.view;
  view.hasFocus = () => true;
  vi.spyOn(editor, "view", "get").mockReturnValue(view);
  tab.hasFocus = () => true;
  const send = vi.fn().mockResolvedValue({});
  vi.stubGlobal("fetch", send);
  const { tr, doc } = editor.state;
  editor.view.dispatch(tr.setSelection(TextSelection.create(doc, 14)));
  expect(JSON.parse(send.mock.calls[0][1].body).cursor.anchor.index).toBe(2);
  writer("1");
  writer("2");
  expect(badge()).toMatchObject({ pos: 5, locked: true });
  const short = editor.schema.nodeFromJSON(parseMarkdown("A"));
  editor.view.dispatch(
    editor.state.tr
      .replaceWith(0, doc.content.size, short.content)
      .setMeta("remoteText", true)
      .setMeta("discard", true),
  );
  Stream.all[0].onopen?.();
  expect(JSON.parse(send.mock.lastCall?.[1].body).cursor?.anchor).toBeNull();
  expect(editor.state.doc.childCount).toBe(2);
  expect(badge()).toMatchObject({ pos: null, locked: false });
  base.bodyMd = "A";
  base.updatedAt = "2";
  await Promise.resolve();
  writer("2", 199);
  expect(badge()).toMatchObject({ pos: null, locked: false });
  editor.view.dispatch(editor.state.tr.insertText("x", 1));
  expect(editor.state.doc.textContent).toBe("xA");
  session.close();
});

it("uses saved block numbers for the cursor and simultaneous typing grace", () => {
  const { editor, writer, badge, tab, session } = page();
  editor.view.dispatch(
    editor.state.tr.insert(5, editor.schema.node("paragraph")),
  );
  const view = editor.view;
  view.hasFocus = () => true;
  vi.spyOn(editor, "view", "get").mockReturnValue(view);
  tab.hasFocus = () => true;
  const send = vi.fn().mockResolvedValue({});
  vi.stubGlobal("fetch", send);
  const { tr, doc } = editor.state;
  editor.view.dispatch(tr.setSelection(TextSelection.create(doc, 8)));
  expect(JSON.parse(send.mock.calls[0][1].body).cursor.anchor.index).toBe(1);
  writer("1", 2);
  expect(badge()).toMatchObject({ pos: 15, locked: true });
  writer("1", 1);
  expect(badge()).toMatchObject({ pos: 7, locked: false });
  vi.advanceTimersByTime(1000);
  expect(badge().locked).toBe(true);
  session.close();
});

it("announces arrival and the first typing burst only once per visit", () => {
  const { writer, badge } = page();
  writer("1", 1, 0);
  expect(badge()).toMatchObject({ live: true, typing: false });
  writer("1");
  expect(badge()).toMatchObject({ live: true, typing: true });
  vi.advanceTimersByTime(4000);
  expect(badge()).toMatchObject({ live: false, typing: false });
  writer("1", 2);
  expect(badge()).toMatchObject({ live: false, typing: true });
  writer("1", 2, 0);
  expect(badge()).toMatchObject({ live: false, typing: false });
  Stream.all[0].onmessage?.(new MessageEvent("message", { data: "[]" }));
  expect(badge()).toBeUndefined();
  writer("1");
  expect(badge()).toMatchObject({ live: true, typing: true });
  writer("1", 1, 0);
  expect(badge()).toMatchObject({ live: false, typing: false });
});

it("never sends an empty anchor while a remote edit advances the baseline", async () => {
  const { editor, base, tab, session } = page();
  const view = editor.view;
  view.hasFocus = () => true;
  vi.spyOn(editor, "view", "get").mockReturnValue(view);
  tab.hasFocus = () => true;
  const anchors: unknown[] = [];
  vi.stubGlobal("fetch", async (_url: string, init: RequestInit) => {
    anchors.push(JSON.parse(String(init.body)).cursor?.anchor);
  });
  editor.view.dispatch(editor.state.tr.insertText("mine", 1));
  editor.view.dispatch(
    editor.state.tr.insertText("a", 10).setMeta("remoteText", true),
  );
  base.bodyMd = "Top\n\naMiddle\n\nEnd";
  base.updatedAt = "2";
  await Promise.resolve();
  session.saved();
  expect(anchors).toEqual([
    { index: 0, version: "1" },
    { index: 0, version: "2" },
  ]);
  session.close();
});

it("bounds a version gap even when more typing arrives", () => {
  const { writer, badge } = page();
  writer("1");
  writer("2");
  vi.advanceTimersByTime(1500);
  writer("3");
  expect(badge().locked).toBe(true);
  vi.advanceTimersByTime(500);
  expect(badge()).toMatchObject({ pos: null, locked: false });
});

it("forgets uncertain positions on moves, local drafts and replacements", () => {
  const { editor, writer, badge } = page();
  writer("1");
  writer("2", 0);
  expect(badge().pos).toBeNull();
  writer("1", 1, 0);
  editor.view.dispatch(editor.state.tr.insertText("draft", 6));
  writer("2");
  expect(badge().pos).toBeNull();
  writer("1", 0);
  writer("2", 0);
  const replacement = editor.schema.node(
    "paragraph",
    null,
    editor.schema.text("new"),
  );
  editor.view.dispatch(
    editor.state.tr.replaceWith(0, 5, replacement).setMeta("remoteText", true),
  );
  expect(badge().pos).toBeNull();
});

it("cancels checkbox activation only inside a locked list", () => {
  const { editor, writer, refused } = page("Top\n\n- [ ] One\n- [ ] Two");
  const target = { type: "checkbox", tagName: "INPUT" };
  const event = { target, preventDefault: vi.fn() } as unknown as PointerEvent;
  const view = {
    nodeDOM: (pos: number) => ({
      contains: (node: unknown) => pos === 5 && node === target,
    }),
  } as unknown as Editor["view"];
  function click() {
    for (const plugin of editor.state.plugins)
      plugin.props.handleDOMEvents?.click?.call(plugin, view, event);
  }
  writer("1", 0);
  click();
  expect(event.preventDefault).not.toHaveBeenCalled();
  expect(refused).not.toHaveBeenCalled();
  writer("1");
  click();
  expect(event.preventDefault).toHaveBeenCalledOnce();
  expect(refused).toHaveBeenCalledOnce();
  vi.advanceTimersByTime(4000);
  click();
  expect(event.preventDefault).toHaveBeenCalledOnce();
  expect(refused).toHaveBeenCalledOnce();
});

it("closes the editing stream while hidden and reopens once when visible", () => {
  const { tab, writer, badge, session, draft } = page();
  Stream.all[0].onopen?.();
  Stream.all[0].dispatchEvent(new Event("draft"));
  expect(draft).toHaveBeenCalledTimes(2);
  writer("1");
  function visibility(hidden: boolean) {
    tab.hidden = hidden;
    tab.dispatchEvent(new Event("visibilitychange"));
  }
  visibility(true);
  expect(Stream.all[0].readyState).toBe(Stream.CLOSED);
  expect(badge()).toBeUndefined();
  window.dispatchEvent(new Event("online"));
  expect(Stream.all).toHaveLength(1);
  visibility(false);
  visibility(false);
  expect(Stream.all).toHaveLength(2);
  Stream.all[1].onopen?.();
  Stream.all[1].dispatchEvent(new Event("draft"));
  expect(draft).toHaveBeenCalledTimes(4);
  writer("1");
  expect(badge().locked).toBe(true);
  session.close();
  visibility(false);
  expect(Stream.all).toHaveLength(2);
  expect(Stream.all[1].readyState).toBe(Stream.CLOSED);
});

it("backs off through a gateway outage and rate limit until the stream can reopen", async () => {
  page();
  vi.spyOn(Math, "random").mockReturnValue(0.5);
  const probe = vi
    .fn()
    .mockResolvedValueOnce({ status: 502 })
    .mockResolvedValueOnce({ status: 429 })
    .mockResolvedValue({ status: 204, ok: true });
  vi.stubGlobal("fetch", probe);
  const stream = Stream.all[0];
  stream.close();
  stream.onerror?.();
  await vi.advanceTimersByTimeAsync(1500);
  expect(probe).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(2999);
  expect(probe).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(1);
  expect(probe).toHaveBeenCalledTimes(2);
  expect(Stream.all).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(6000);
  expect(Stream.all).toHaveLength(2);
});

it.each([401, 403, 404])("stops reconnecting on %i", async (status) => {
  page();
  const probe = vi.fn().mockResolvedValue({ status });
  vi.stubGlobal("fetch", probe);
  Stream.all[0].close();
  Stream.all[0].onerror?.();
  await vi.advanceTimersByTimeAsync(60000);
  expect(probe).toHaveBeenCalledOnce();
  expect(Stream.all).toHaveLength(1);
});

it("stays quiet for typing within an existing link", () => {
  const { editor, writer, refused } = page("Top\n\n[Middle](/wiki/example)");
  writer("1");
  editor.view.dispatch(editor.state.tr.insertText("x", 7));
  expect(editor.state.doc.child(1).textContent).toBe("Middle");
  expect(refused).not.toHaveBeenCalled();
});

it("explains blocked images, file links and page links without toasting keystrokes", () => {
  const { editor, writer, refused } = page();
  writer("1");
  const { schema, state } = editor;
  const link = schema.mark("link", { href: "/wiki/example" });
  const image = schema.node("image", { src: "/api/v1/files/example" });
  editor.view.dispatch(state.tr.insertText("x", 7));
  expect(refused).not.toHaveBeenCalled();
  editor.view.dispatch(state.tr.insert(7, image));
  editor.view.dispatch(
    state.tr.insert(
      7,
      schema.node("paragraph", null, schema.text("file", [link])),
    ),
  );
  editor.view.dispatch(state.tr.insert(7, schema.text("Page", [link])));
  editor.view.dispatch(state.tr.addMark(7, 8, link));
  expect(refused).toHaveBeenCalledTimes(4);
  expect(editor.state.doc.eq(state.doc)).toBe(true);
  editor.view.dispatch(state.tr.insert(2, schema.text("Page", [link])));
  expect(refused).toHaveBeenCalledTimes(4);
  expect(editor.state.doc.textContent).toContain("Page");
});
