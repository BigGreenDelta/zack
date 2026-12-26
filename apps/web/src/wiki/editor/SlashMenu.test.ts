import { getSchema } from "@tiptap/core";
import { EditorState, type Transaction } from "@tiptap/pm/state";
import type { EditorView } from "@tiptap/pm/view";
import { translator } from "@zack/i18n";
import { expect, it, vi } from "vitest";
import { documentExtensions } from "./extensions";
import { SlashCommand } from "./SlashMenu";

it("dismisses the slash menu before Escape can blur the text", () => {
  const slash = SlashCommand({ upload: vi.fn() }, translator("en"), () => "en");
  const plugins = slash.config.addProseMirrorPlugins?.call({
    editor: { isEditable: true, view: { composing: false } },
  } as never);
  const view = {
    state: EditorState.create({
      schema: getSchema(documentExtensions()),
      plugins,
    }),
    dispatch(tr: Transaction) {
      view.state = view.state.apply(tr);
    },
  };
  const menu = plugins?.[0];
  if (!menu) throw new Error("Missing slash plugin");
  const dismissMenu = () =>
    menu.props.handleDOMEvents?.keydown?.call(
      menu,
      view as EditorView,
      {
        key: "Escape",
        preventDefault: vi.fn(),
        stopPropagation: vi.fn(),
      } as unknown as KeyboardEvent,
    );
  view.dispatch(view.state.tr.insertText("/"));
  expect(dismissMenu()).toBe(true);
  expect(menu.getState(view.state).active).toBe(false);
  view.dispatch(view.state.tr.insertText("a"));
  expect(view.state.doc.textContent).toBe("/a");
  expect(dismissMenu()).toBe(false);
});
