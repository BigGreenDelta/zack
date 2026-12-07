import {
  NodeViewContent,
  type NodeViewProps,
  NodeViewWrapper,
  useEditorState,
} from "@tiptap/react";
import { useEffect, useRef, useState } from "react";
import { cx } from "../../ui/cx";
import { ArtifactFrame } from "./artifact";
import { blockKind } from "./extensions";
import { type MermaidResult, renderMermaid } from "./mermaid";

/** Text that stops changing for `delay` ms. */
function useSettled(value: string, delay: number) {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), delay);
    return () => clearTimeout(timer);
  }, [value, delay]);
  return settled;
}

/** True once the element has been near the viewport. */
function useSeen<T extends Element>() {
  const ref = useRef<T>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const element = ref.current;
    if (!element || seen) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) setSeen(true);
      },
      { rootMargin: "400px 0px" },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [seen]);
  return [ref, seen] as const;
}

function Mermaid({ source, onEdit }: { source: string; onEdit: () => void }) {
  const [ref, seen] = useSeen<HTMLButtonElement>();
  const settled = useSettled(source, 250);
  const [result, setResult] = useState<MermaidResult | null>(null);
  useEffect(() => {
    if (!seen) return;
    let live = true;
    void renderMermaid(settled).then((next) => {
      if (live) setResult(next);
    });
    return () => {
      live = false;
    };
  }, [seen, settled]);
  const failed = result && "error" in result;
  return (
    <button
      ref={ref}
      type="button"
      contentEditable={false}
      onClick={onEdit}
      aria-label="Diagramm bearbeiten"
      className="wiki-diagram flex min-h-24 w-full items-center justify-center overflow-x-auto px-4 py-5 outline-none"
    >
      {result && "svg" in result ? (
        // Mermaid renders with securityLevel "strict" (labels sanitized, no click handlers).
        <span
          className="contents"
          // biome-ignore lint/security/noDangerouslySetInnerHtml: sanitized Mermaid output
          dangerouslySetInnerHTML={{ __html: result.svg }}
        />
      ) : failed ? (
        <span className="w-full text-left font-mono text-[12px] leading-5 whitespace-pre-wrap text-danger">
          {result.error}
        </span>
      ) : (
        <span className="text-meta text-text-3">
          Diagramm wird gezeichnet …
        </span>
      )}
    </button>
  );
}

/**
 * Code blocks. ```mermaid renders as a diagram and ```html artifact as a
 * sandboxed frame; the source shows while the cursor is inside it, after a
 * click on the preview, or with the "Quelltext" toggle.
 */
export function CodeBlockView({ node, editor, getPos }: NodeViewProps) {
  const kind = blockKind(node.attrs.language);
  const [showSource, setShowSource] = useState(false);
  const inside = useEditorState({
    editor,
    selector: ({ editor: current }) => {
      if (kind === "code" || !current) return false;
      const pos = getPos();
      if (typeof pos !== "number") return false;
      const { from, to } = current.state.selection;
      return (
        from > pos && to < pos + (current.state.doc.nodeAt(pos)?.nodeSize ?? 0)
      );
    },
  });
  const source = node.textContent;
  const settled = useSettled(source, 400);

  if (kind === "code")
    return (
      <NodeViewWrapper as="pre" className="wiki-code">
        <NodeViewContent<"code"> as="code" />
      </NodeViewWrapper>
    );

  const editing = inside || showSource;
  const edit = () => {
    const pos = getPos();
    if (typeof pos === "number")
      editor
        .chain()
        .focus()
        .setTextSelection(pos + node.nodeSize - 1)
        .run();
  };

  return (
    <NodeViewWrapper
      className={cx("wiki-block", editing && "is-editing")}
      data-kind={kind}
    >
      <div
        contentEditable={false}
        className="flex h-8 items-center justify-between border-b border-line pr-1.5 pl-3 select-none"
      >
        <span className="text-eyebrow font-medium text-text-3 uppercase">
          {kind === "mermaid" ? "Diagramm" : "Artefakt"}
        </span>
        <button
          type="button"
          aria-pressed={editing}
          onClick={() => {
            if (inside) {
              setShowSource(false);
              editor.commands.blur();
            } else setShowSource(!showSource);
          }}
          className="press h-6 rounded-[6px] px-2 text-[12px] text-text-2 outline-none transition-colors duration-150 hover-fine:bg-white/[0.06] hover-fine:text-text focus-visible:ring-2 focus-visible:ring-chrome/50 aria-pressed:text-text"
        >
          Quelltext
        </button>
      </div>
      {kind === "mermaid" ? (
        <Mermaid source={source} onEdit={edit} />
      ) : (
        <div contentEditable={false}>
          <ArtifactFrame source={settled} title="HTML-Artefakt" />
        </div>
      )}
      <pre className={cx("wiki-code wiki-block-source", !editing && "hidden")}>
        <NodeViewContent<"code"> as="code" />
      </pre>
    </NodeViewWrapper>
  );
}
