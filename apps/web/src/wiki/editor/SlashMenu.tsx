import { type Editor, Extension, type Range } from "@tiptap/core";
import { ReactRenderer } from "@tiptap/react";
import Suggestion, {
  type SuggestionKeyDownProps,
  type SuggestionProps,
} from "@tiptap/suggestion";
import {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import { cx } from "../../ui/cx";
import { popupSurface } from "../../ui/Menu";
import { ARTIFACT, MERMAID } from "./extensions";

export type SlashItem = {
  title: string;
  glyph: string;
  /** The Markdown shortcut that does the same, shown as a hint. */
  hint?: string;
  keywords: string[];
  run: (editor: Editor, range: Range) => void;
};

const mermaidTemplate = "graph TD\n  A[Idee] --> B[Entwurf]\n  B --> C[Fertig]";
const artifactTemplate =
  '<div style="padding:12px;border-radius:12px;background:#161a22">\n  Hallo aus dem Artefakt\n</div>';

/** The blocks the slash menu offers. `upload` opens the file picker. */
export function slashItems(upload: (editor: Editor) => void): SlashItem[] {
  const block = (editor: Editor, range: Range) =>
    editor.chain().focus().deleteRange(range);
  return [
    {
      title: "Text",
      glyph: "¶",
      keywords: ["absatz", "paragraph"],
      run: (e, r) => block(e, r).setParagraph().run(),
    },
    ...([1, 2, 3] as const).map((level) => ({
      title: `Überschrift ${level}`,
      glyph: `H${level}`,
      hint: `${"#".repeat(level)}`,
      keywords: ["heading", "titel", `h${level}`],
      run: (e: Editor, r: Range) => block(e, r).setHeading({ level }).run(),
    })),
    {
      title: "Liste",
      glyph: "•",
      hint: "-",
      keywords: ["bullet", "aufzählung", "punkte"],
      run: (e, r) => block(e, r).toggleBulletList().run(),
    },
    {
      title: "Nummerierte Liste",
      glyph: "1.",
      hint: "1.",
      keywords: ["ordered", "zahlen"],
      run: (e, r) => block(e, r).toggleOrderedList().run(),
    },
    {
      title: "Checkliste",
      glyph: "☐",
      hint: "[ ]",
      keywords: ["todo", "aufgaben", "task", "checkbox"],
      run: (e, r) => block(e, r).toggleTaskList().run(),
    },
    {
      title: "Tabelle",
      glyph: "⊞",
      keywords: ["table", "spalten"],
      run: (e, r) =>
        block(e, r)
          .insertTable({ rows: 3, cols: 3, withHeaderRow: true })
          .run(),
    },
    {
      title: "Code",
      glyph: "{}",
      hint: "```",
      keywords: ["codeblock", "snippet"],
      run: (e, r) => block(e, r).setCodeBlock().run(),
    },
    {
      title: "Zitat",
      glyph: "❝",
      hint: ">",
      keywords: ["quote", "blockquote"],
      run: (e, r) => block(e, r).setBlockquote().run(),
    },
    {
      title: "Trennlinie",
      glyph: "—",
      hint: "---",
      keywords: ["hr", "linie", "divider"],
      run: (e, r) => block(e, r).setHorizontalRule().run(),
    },
    {
      title: "Bild oder Datei",
      glyph: "↑",
      keywords: ["image", "upload", "anhang", "foto"],
      run: (e, r) => {
        block(e, r).run();
        upload(e);
      },
    },
    {
      title: "Mermaid-Diagramm",
      glyph: "◇",
      keywords: ["diagramm", "flowchart", "graph", "mermaid"],
      run: (e, r) =>
        block(e, r)
          .insertContent({
            type: "codeBlock",
            attrs: { language: MERMAID },
            content: [{ type: "text", text: mermaidTemplate }],
          })
          .run(),
    },
    {
      title: "HTML-Artefakt",
      glyph: "</>",
      keywords: ["html", "artefakt", "artifact", "widget"],
      run: (e, r) =>
        block(e, r)
          .insertContent({
            type: "codeBlock",
            attrs: { language: ARTIFACT },
            content: [{ type: "text", text: artifactTemplate }],
          })
          .run(),
    },
  ];
}

export function filterItems(items: SlashItem[], query: string) {
  const q = query.trim().toLowerCase();
  if (!q) return items;
  return items.filter(
    (item) =>
      item.title.toLowerCase().includes(q) ||
      item.keywords.some((keyword) => keyword.startsWith(q)),
  );
}

type MenuHandle = { onKeyDown: (props: SuggestionKeyDownProps) => boolean };

const SlashMenu = forwardRef<MenuHandle, SuggestionProps<SlashItem>>(
  function SlashMenu({ items, command }, ref) {
    const [selected, setSelected] = useState(0);
    const list = useRef<HTMLDivElement>(null);
    // biome-ignore lint/correctness/useExhaustiveDependencies: a new result list starts at the top
    useEffect(() => setSelected(0), [items]);
    useEffect(() => {
      list.current
        ?.querySelector(`[data-index="${selected}"]`)
        ?.scrollIntoView({ block: "nearest" });
    }, [selected]);
    useImperativeHandle(ref, () => ({
      onKeyDown: ({ event }) => {
        if (!items.length) return false;
        if (event.key === "ArrowDown") {
          setSelected((selected + 1) % items.length);
          return true;
        }
        if (event.key === "ArrowUp") {
          setSelected((selected + items.length - 1) % items.length);
          return true;
        }
        if (event.key === "Enter" || event.key === "Tab") {
          const item = items[selected];
          if (item) command(item);
          return true;
        }
        return false;
      },
    }));
    if (!items.length) return null;
    return (
      <div
        ref={list}
        role="listbox"
        aria-label="Blöcke"
        className={cx(popupSurface, "z-50 max-h-80 w-64 overflow-y-auto p-1")}
      >
        {items.map((item, index) => (
          <button
            key={item.title}
            type="button"
            role="option"
            aria-selected={index === selected}
            data-index={index}
            onMouseEnter={() => setSelected(index)}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => command(item)}
            className="flex h-10 w-full items-center gap-2.5 rounded-[10px] px-2 text-left text-[14px] font-medium text-text outline-none aria-selected:bg-fill-3 pointer-coarse:h-11"
          >
            <span
              aria-hidden="true"
              className="flex h-6 w-7 shrink-0 items-center justify-center rounded-key bg-fill-2 font-mono text-[11px] font-normal text-text-2"
            >
              {item.glyph}
            </span>
            <span className="min-w-0 flex-1 truncate">{item.title}</span>
            {item.hint && (
              <span className="font-mono text-[11px] text-text-3 pointer-coarse:hidden">
                {item.hint}
              </span>
            )}
          </button>
        ))}
      </div>
    );
  },
);

/** `/` at the start of a word opens the block menu (not inside code). */
export function SlashCommand(upload: (editor: Editor) => void) {
  const items = slashItems(upload);
  return Extension.create({
    name: "slashCommand",
    addProseMirrorPlugins() {
      return [
        Suggestion<SlashItem>({
          editor: this.editor,
          char: "/",
          allowedPrefixes: [" ", "\u00a0"],
          allow: ({ state }) => !state.selection.$from.parent.type.spec.code,
          items: ({ query }) => filterItems(items, query),
          command: ({ editor, range, props }) => props.run(editor, range),
          render: () => {
            let component:
              | ReactRenderer<MenuHandle, SuggestionProps<SlashItem>>
              | undefined;
            let unmount: (() => void) | undefined;
            return {
              onStart: (props) => {
                component = new ReactRenderer(SlashMenu, {
                  props,
                  editor: props.editor,
                });
                unmount = props.mount(component.element as HTMLElement);
              },
              onUpdate: (props) => component?.updateProps(props),
              onKeyDown: (props) => {
                if (props.event.key === "Escape") return false;
                return component?.ref?.onKeyDown(props) ?? false;
              },
              onExit: () => {
                unmount?.();
                component?.destroy();
              },
            };
          },
        }),
      ];
    },
  });
}
