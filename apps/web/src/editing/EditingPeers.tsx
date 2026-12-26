import type { Editor } from "@tiptap/core";
import {
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useSyncExternalStore,
} from "react";
import { useT } from "../i18n";
import { useActors } from "../shell/data";
import { Avatar, type AvatarActor } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { IconBlock } from "../ui/icons";
import { toast } from "../ui/Toast";
import { blockAt } from "./blocks";
import { connect, type Location, type Text } from "./connect";

import type { EditingKind } from "./presence";

type Props = {
  editor: Editor;
  kind: EditingKind;
  id: string;
  base: RefObject<Text>;
  onDraft?: () => void;
};

/** The zero-height origin sits in the header. Keep all badges outside the
 * editable DOM, including on a table or another block with a node view. */
export function EditingPeers({ editor, kind, id, base, onDraft }: Props) {
  const t = useT();
  const { byId } = useActors();
  const origin = useRef<HTMLDivElement>(null);
  const session = useRef<ReturnType<typeof connect> | null>(null);
  // ProseMirror updates its DOM synchronously. A deferred state update can
  // leave badges pointing at the previous document for a frame.
  const current = useRef<Location[]>([]);
  const subscribe = useCallback(
    (notify: () => void) => {
      const stream = connect(
        editor,
        kind,
        id,
        () => base.current,
        (next) => {
          current.current = next;
          notify();
        },
        () => toast(t("editing.locked")),
        onDraft,
      );
      session.current = stream;
      return () => {
        session.current = null;
        stream.close();
      };
    },
    [editor, kind, id, base, t, onDraft],
  );
  const snapshot = () => current.current;
  const people = useSyncExternalStore(subscribe, snapshot, snapshot);
  useEffect(() => {
    const frame = requestAnimationFrame(() => session.current?.saved());
    return () => cancelAnimationFrame(frame);
  });

  const groups = new Map<
    number | null,
    (Location & { actor: AvatarActor })[]
  >();
  const labels = new Map<string, string>();
  for (const person of people) {
    const actor = byId.get(person.id);
    if (!actor) continue;
    const group = groups.get(person.pos) ?? [];
    group.push({ ...person, actor });
    groups.set(person.pos, group);
    labels.set(
      person.id,
      t(person.typing ? "editing.typing" : "editing.here", {
        name: actor.name,
      }),
    );
  }

  useLayoutEffect(() => {
    const root = origin.current;
    if (!root || !people.length) return;
    const prose = editor.view.dom;
    // A panel puts the badges in the handle gutter. The hovered block
    // can stay the same while a peer arrives or leaves.
    const panel = kind === "doc" ? null : root.parentElement;
    const handles = people.map(({ pos }) => `--handle-${pos}`);
    for (const key of handles) panel?.style.setProperty(key, "hidden");
    const measure = () => {
      const box = root.getBoundingClientRect();
      let container = root.parentElement;
      while (container && getComputedStyle(container).overflowX === "visible")
        container = container.parentElement;
      const left = box.left - (container?.getBoundingClientRect().left ?? 0);
      const touch = matchMedia("(pointer: coarse)").matches;
      for (const badge of root.querySelectorAll<HTMLElement>("[data-block]")) {
        const pos = Number(badge.dataset.block);
        const node = blockAt(editor.state.doc, pos, kind)
          ? editor.view.nodeDOM(pos)
          : null;
        if (!(node instanceof HTMLElement)) {
          badge.style.cssText = panel
            ? "bottom: calc(100% + 10px)"
            : "top: 4px; left: 0";
          continue;
        }
        const rect = node.getBoundingClientRect();
        const line = parseFloat(getComputedStyle(node).lineHeight) || 26;
        const top = rect.top - box.top + Math.min(line, rect.height) / 2;
        // On a narrow desktop the left gutter belongs to the block handle.
        const side = touch
          ? "right: calc(100% + 3px)"
          : left >= 60 + badge.offsetWidth
            ? "right: calc(100% + 56px)"
            : "left: calc(100% + 3px)";
        badge.style.cssText = `top: ${top}px; transform: translateY(-50%); ${panel ? "" : side}`;
      }
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(prose);
    observer.observe(root);
    if (root.parentElement) observer.observe(root.parentElement);
    window.addEventListener("resize", measure);
    return () => {
      for (const key of handles) panel?.style.removeProperty(key);
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [editor, kind, people]);

  return (
    <div ref={origin} className="relative h-0">
      <span
        className="sr-only"
        role="status"
        aria-live="polite"
        aria-atomic="false"
      >
        {people.map(({ id, live }) =>
          live ? <span key={id}>{labels.get(id)} </span> : null,
        )}
      </span>
      <span className="sr-only">
        {people.map(({ id, live }) =>
          live ? null : <span key={id}>{labels.get(id)} </span>,
        )}
      </span>
      {[...groups].map(([pos, group]) => (
        <span
          key={pos ?? "header"}
          data-block={pos ?? -1}
          aria-hidden="true"
          title={group.map((p) => labels.get(p.id)).join("\n")}
          className={cx(
            "absolute z-[1] flex items-center select-none",
            pos !== null && "max-sm:flex-col",
          )}
        >
          {group.slice(0, 2).map((person, i) => (
            <span
              key={person.id}
              data-typing={person.typing}
              className={cx(
                "inline-flex rounded-full bg-bg ring-bg ring-2 max-sm:zoom-80",
                i > 0 && "-ml-1",
                i > 0 && pos !== null && "max-sm:ml-0 max-sm:-mt-1",
                person.typing && "ring-strom",
              )}
            >
              <Avatar
                actor={person.actor}
                size="xs"
                className="pointer-events-none"
              />
            </span>
          ))}
          {group.length > 2 && (
            <span className="relative rounded-full bg-bg px-1 text-[10px] text-text-2">
              +{group.length - 2}
            </span>
          )}
          {group.some((person) => person.locked) && (
            <span
              data-locked
              title={t("editing.locked")}
              className="absolute -right-1 -bottom-1 rounded-full bg-bg text-text-2 ring-1 ring-bg max-sm:right-0 max-sm:-bottom-1.5"
            >
              <IconBlock size={11} />
            </span>
          )}
        </span>
      ))}
    </div>
  );
}
