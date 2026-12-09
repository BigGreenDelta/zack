import {
  draggable,
  dropTargetForElements,
  monitorForElements,
} from "@atlaskit/pragmatic-drag-and-drop/element/adapter";
import { disableNativeDragPreview } from "@atlaskit/pragmatic-drag-and-drop/element/disable-native-drag-preview";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { Side, TaskCard } from "../tasks/model";

type Preview = {
  num: number;
  height: number;
  target: Side | undefined;
};

type DragRow = {
  source: HTMLElement;
  image: HTMLElement;
  rect: DOMRect;
  origin: { clientX: number; clientY: number };
  num: number;
};

const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
const animation = { duration: 150, easing: "ease-out" };

export function useTaskSideDrag(move: (num: number, side: Side) => void) {
  const scope = useRef<HTMLDivElement>(null);
  const moveRef = useRef(move);
  useLayoutEffect(() => {
    moveRef.current = move;
  }, [move]);
  const drag = useRef<DragRow | null>(null);
  const [preview, setPreview] = useState<Preview>();
  const before = useRef(new Map<HTMLElement, DOMRect>());
  const reflows = useRef(new WeakMap<HTMLElement, Animation>());

  const snapshot = useCallback(() => {
    before.current.clear();
    if (reduced()) return;
    for (const row of scope.current?.querySelectorAll<HTMLElement>(
      "[data-task]",
    ) ?? [])
      before.current.set(row, row.getBoundingClientRect());
  }, []);

  const bindRow = (task: TaskCard, element: HTMLDivElement) =>
    draggable({
      element,
      canDrag: ({ input }) => {
        const handle = document
          .elementFromPoint(input.clientX, input.clientY)
          ?.closest("a, button, input");
        return !handle || handle.hasAttribute("data-row-open");
      },
      getInitialData: () => ({
        scope,
        num: task.num,
        side: task.side ?? "produkt",
      }),
      onGenerateDragPreview: ({ nativeSetDragImage, location }) => {
        const source = element.querySelector<HTMLElement>("[data-task]");
        if (!source) return;
        disableNativeDragPreview({ nativeSetDragImage });
        const rect = source.getBoundingClientRect();
        const image = source.cloneNode(true) as HTMLElement;
        image.removeAttribute("data-task");
        for (const child of image.querySelectorAll("[id]"))
          child.removeAttribute("id");
        image.inert = true;
        image.setAttribute("aria-hidden", "true");
        image.setAttribute("data-project-task-drag-image", "");
        image.classList.add("glass-sheet");
        Object.assign(image.style, {
          position: "fixed",
          pointerEvents: "none",
          zIndex: "45",
          left: `${rect.left}px`,
          top: `${rect.top}px`,
          width: `${rect.width}px`,
          height: `${rect.height}px`,
        });
        document.body.append(image);
        drag.current = {
          source,
          image,
          rect,
          num: task.num,
          origin: location.initial.input,
        };
        source.style.opacity = "0";
      },
      onDragStart: () => {
        if (drag.current)
          setPreview({
            num: task.num,
            height: drag.current.rect.height,
            target: undefined,
          });
      },
    });

  const sales = useRef<HTMLElement>(null);
  const product = useRef<HTMLElement>(null);
  const salesTab = useRef<HTMLButtonElement>(null);
  const productTab = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!scope.current) return;
    function target(element: HTMLElement | null, side: Side) {
      return (
        element &&
        dropTargetForElements({
          element,
          canDrop: ({ source }) =>
            source.data.scope === scope && source.data.side !== side,
          getData: () => ({ side }),
          getDropEffect: () => "move",
        })
      );
    }
    const cleanups = [
      target(sales.current, "sales"),
      target(product.current, "produkt"),
      target(salesTab.current, "sales"),
      target(productTab.current, "produkt"),
      monitorForElements({
        canMonitor: ({ source }) => source.data.scope === scope,
        onDropTargetChange: ({ location }) => {
          const row = drag.current;
          if (!row) return;
          const side = location.current.dropTargets[0]?.data.side as
            | Side
            | undefined;
          snapshot();
          setPreview({ num: row.num, height: row.rect.height, target: side });
        },
        onDrag: ({ location }) => {
          const row = drag.current;
          if (!row) return;
          const { clientX, clientY } = location.current.input;
          row.image.style.transform = `translate(${clientX - row.origin.clientX}px, ${clientY - row.origin.clientY}px)`;
        },
        onDrop: ({ location }) => {
          const row = drag.current;
          if (!row) return;
          drag.current = null;
          const side = location.current.dropTargets[0]?.data.side as
            | Side
            | undefined;
          snapshot();
          row.source.style.opacity = "";
          row.image.remove();
          setPreview(undefined);
          if (side) moveRef.current(row.num, side);
        },
      }),
    ];
    return () => {
      for (const cleanup of cleanups) if (cleanup) cleanup();
      const row = drag.current;
      if (row) {
        row.source.style.opacity = "";
        row.image.remove();
      }
    };
  }, [snapshot]);

  useLayoutEffect(() => {
    for (const [row, rect] of before.current) {
      if (!row.isConnected) continue;
      reflows.current.get(row)?.cancel();
      const to = row.getBoundingClientRect();
      if (rect.left !== to.left || rect.top !== to.top) {
        reflows.current.set(
          row,
          row.animate(
            [
              { translate: `${rect.left - to.left}px ${rect.top - to.top}px` },
              { translate: "0px 0px" },
            ],
            animation,
          ),
        );
      }
    }
    before.current.clear();
  });

  return { scope, bindRow, preview, sales, product, salesTab, productTab };
}
