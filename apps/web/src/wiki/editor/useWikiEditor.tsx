import { useRouter } from "@tanstack/react-router";
import type { Editor } from "@tiptap/core";
import { FileHandler } from "@tiptap/extension-file-handler";
import { Placeholder } from "@tiptap/extensions";
import { ReactNodeViewRenderer, useEditor } from "@tiptap/react";
import { renderToReactElement } from "@tiptap/static-renderer/pm/react";
import { useMemo, useRef, useSyncExternalStore } from "react";
import { CodeBlockView } from "./CodeBlockView";
import { documentExtensions, parseMarkdown, WikiCodeBlock } from "./extensions";
import { SlashCommand } from "./SlashMenu";
import { insertFiles, pickFiles } from "./uploads";

/** False during SSR and the hydration render, true afterwards. */
export function useHydrated() {
  return useSyncExternalStore(
    () => () => {},
    () => true,
    () => false,
  );
}

export const proseClass = "wiki-prose";

/**
 * The document as static markup, for the server render and the first client
 * render; the editor replaces it with the same markup right after hydration.
 */
export function StaticDoc({ markdown }: { markdown: string }) {
  const content = useMemo(
    () =>
      renderToReactElement({
        extensions: documentExtensions(),
        content: parseMarkdown(markdown),
        options: {
          nodeMapping: {
            // The editor owns the checkbox; here it is only shown.
            taskItem: ({ node, children }) => (
              <li data-type="taskItem" data-checked={node.attrs.checked}>
                <label>
                  <input
                    type="checkbox"
                    checked={!!node.attrs.checked}
                    readOnly
                  />
                  <span />
                </label>
                <div>{children}</div>
              </li>
            ),
          },
        },
      }),
    [markdown],
  );
  return (
    <div className="tiptap ProseMirror wiki-prose" aria-busy="true">
      {content}
    </div>
  );
}

/**
 * The Tiptap editor of a wiki document: Markdown in, slash menu, Markdown
 * input rules, file drop and paste (uploaded through `/api/v1/files`),
 * ⌘/Ctrl+click follows links, Esc leaves the editor.
 */
export function useWikiEditor({
  markdown,
  onChange,
  onUploads,
  onLeaveTop,
}: {
  markdown: string;
  onChange: (editor: Editor) => void;
  onUploads: (delta: number) => void;
  /** ↑ in the first line: move focus to the title. */
  onLeaveTop: () => void;
}) {
  const hydrated = useHydrated();
  const router = useRouter();
  const callbacks = useRef({ onChange, onUploads, onLeaveTop, router });
  callbacks.current = { onChange, onUploads, onLeaveTop, router };

  return useEditor(
    {
      immediatelyRender: hydrated,
      shouldRerenderOnTransaction: false,
      content: markdown,
      contentType: "markdown",
      extensions: [
        ...documentExtensions(
          WikiCodeBlock.extend({
            addNodeView: () => ReactNodeViewRenderer(CodeBlockView),
          }),
        ),
        Placeholder.configure({
          placeholder: ({ editor }) =>
            editor.isEmpty ? "Schreib los, oder / für Blöcke" : "/ für Blöcke",
        }),
        FileHandler.configure({
          onDrop: (editor, files, pos) =>
            void insertFiles(editor, files, pos, (d) =>
              callbacks.current.onUploads(d),
            ),
          onPaste: (editor, files) =>
            void insertFiles(editor, files, undefined, (d) =>
              callbacks.current.onUploads(d),
            ),
        }),
        SlashCommand((editor) =>
          pickFiles(editor, (d) => callbacks.current.onUploads(d)),
        ),
      ],
      editorProps: {
        attributes: {
          class: "wiki-prose",
          "aria-label": "Dokument",
          "data-file-drop": "editor",
        },
        handleClick: (_view, _pos, event) => {
          if (!(event.metaKey || event.ctrlKey)) return false;
          const link = (event.target as HTMLElement).closest("a");
          const href = link?.getAttribute("href");
          if (!href) return false;
          event.preventDefault();
          if (href.startsWith("/") && !href.startsWith("/api/"))
            callbacks.current.router.history.push(href);
          else window.open(href, "_blank", "noopener,noreferrer");
          return true;
        },
        handleKeyDown: (view, event) => {
          if (event.key === "Escape") {
            (view.dom as HTMLElement).blur();
            return true;
          }
          if (event.key === "ArrowUp" && view.state.selection.empty) {
            const { $from } = view.state.selection;
            if ($from.index(0) === 0 && view.endOfTextblock("up")) {
              callbacks.current.onLeaveTop();
              return true;
            }
          }
          return false;
        },
      },
      onUpdate: ({ editor }) => callbacks.current.onChange(editor),
    },
    [],
  );
}
