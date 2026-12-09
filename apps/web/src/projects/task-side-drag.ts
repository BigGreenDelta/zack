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
  x: number;
  y: number;
  num: number;
};

const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
const animation = { duration: 150, easing: "ease-out" };

export function useTaskSideDrag(move: (num: number, side: Side) => boolean) {
  const scope = useRef<HTMLDivElement>(null);
  const moveRef = useRef(move);
  useLayoutEffect(() => {
    moveRef.current = move;
  }, [move]);
  const drag = useRef<DragRow | null>(null);
  const [preview, setPreview] = useState<Preview>();
  const landing = useRef<{ side?: Side; row: DragRow } | null>(null);
  const before = useRef(new Map<HTMLElement, DOMRect>());
  const reflows = useRef(new WeakMap<HTMLElement, Animation>());
  const settle = useRef<(() => void) | undefined>(undefined);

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
        settle.current?.();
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
          x: 0,
          y: 0,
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
          row.x = clientX - row.origin.clientX;
          row.y = clientY - row.origin.clientY;
          row.image.style.transform = `translate(${row.x}px, ${row.y}px)`;
        },
        onDrop: ({ location }) => {
          const row = drag.current;
          if (!row) return;
          drag.current = null;
          const side = location.current.dropTargets[0]?.data.side as
            | Side
            | undefined;
          snapshot();
          landing.current = { row, side };
          if (!side || !moveRef.current(row.num, side)) {
            landing.current.side = undefined;
            // Dropping before the pointer ever entered a target still has to settle.
            setPreview({
              num: row.num,
              height: row.rect.height,
              target: undefined,
            });
          }
        },
      }),
    ];
    return () => {
      for (const cleanup of cleanups) if (cleanup) cleanup();
      settle.current?.();
      const row = drag.current ?? landing.current?.row;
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
    const flight = landing.current;
    if (!flight) return;
    const { row, side } = flight;
    const target = side
      ? scope.current?.querySelector<HTMLElement>(
          `[data-project-side="${side}"] [data-task="${row.num}"]`,
        )
      : row.source;
    if (side && !target) return;
    landing.current = null;
    if (preview) setPreview(undefined);
    const finish = () => {
      if (target) target.style.opacity = "";
      row.source.style.opacity = "";
      row.image.remove();
      settle.current = undefined;
    };
    const to = target?.getBoundingClientRect();
    const viewport = scope.current?.closest("#main")?.getBoundingClientRect();
    if (
      !target ||
      !to ||
      reduced() ||
      !to.height ||
      (viewport && (to.bottom <= viewport.top || to.top >= viewport.bottom))
    ) {
      finish();
      return;
    }
    target.style.opacity = "0";
    const flightAnimation = row.image.animate(
      [
        { transform: `translate(${row.x}px, ${row.y}px)` },
        {
          transform: `translate(${to.left - row.rect.left}px, ${to.top - row.rect.top}px)`,
          width: `${to.width}px`,
        },
      ],
      animation,
    );
    settle.current = () => {
      flightAnimation.cancel();
      finish();
    };
    flightAnimation.onfinish = finish;
  });

  // A fast rejection may restore the source before the destination is ever painted.
  const abandonLanding = () => {
    if (!landing.current) return;
    landing.current.side = undefined;
    setPreview({
      num: landing.current.row.num,
      height: landing.current.row.rect.height,
      target: undefined,
    });
  };

  return {
    scope,
    bindRow,
    preview,
    sales,
    product,
    salesTab,
    productTab,
    snapshot,
    abandonLanding,
  };
}
