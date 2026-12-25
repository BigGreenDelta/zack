import { useRouter } from "@tanstack/react-router";
import {
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
  useEffect,
  useRef,
  useState,
} from "react";

/** A tree that was scrolled by hand this recently is left where it is (ms). */
const recent = 500;

type Span = { top: number; bottom: number };

/**
 * When the tree moves to the row of an opened page: once per opened page, as
 * soon as its row is there. Not if the row is in view, was clicked in the
 * tree itself, or a person has scrolled the tree since (or is about to stop).
 */
export function rowFinder() {
  let wanted: { slug: string; at: number } | undefined;
  let last: typeof wanted;
  let clicked: string | undefined;
  let byHand = Number.NEGATIVE_INFINITY;
  let own: number | undefined;
  return {
    wanted: () => wanted?.slug,
    opened(slug: string | undefined, at: number) {
      const here = slug !== undefined && clicked === slug;
      wanted = slug === undefined || here ? undefined : { slug, at };
      last = wanted;
      clicked = undefined;
    },
    /**
     * With a new page the router puts the tree back to where it was, which
     * may be after its row was found: then the row is looked for once more.
     */
    putBack(top: number, at: number) {
      own = top;
      if (last && at - last.at < 1000) wanted = last;
      last = undefined;
    },
    clicked(slug: string | undefined) {
      clicked = slug;
    },
    scrolled(top: number, at: number) {
      // The answer to our own move is not a person's.
      if (own !== undefined && Math.abs(top - own) < 2) return;
      own = undefined;
      byHand = at;
    },
    /** Where the tree scrolls to for this row, or undefined to stay. */
    found(
      row: Span,
      view: Span & { scrollTop: number; end: number },
      dragging: boolean,
    ) {
      const since = wanted?.at ?? 0;
      wanted = undefined;
      if (dragging || byHand > since - recent) return;
      if (row.top >= view.top && row.bottom <= view.bottom) return;
      const middle = (row.top + row.bottom) / 2 - (view.top + view.bottom) / 2;
      own = Math.round(
        Math.min(view.end, Math.max(0, view.scrollTop + middle)),
      );
      return own;
    },
  };
}

/** Brings the row of an opened page into view (`rowFinder` says when). */
export function useShowCurrent(
  treeRef: RefObject<HTMLElement | null>,
  current: string | undefined,
  { ready, dragging }: { ready: boolean; dragging: boolean },
) {
  const [finder] = useState(rowFinder);
  const router = useRouter();
  const find = () => {
    const slug = finder.wanted();
    const tree = treeRef.current;
    if (!ready || !slug || !tree?.clientHeight) return;
    const row = tree.querySelector(
      `[role="treeitem"][data-slug="${CSS.escape(slug)}"]`,
    );
    if (!row) return;
    const top = finder.found(
      row.getBoundingClientRect(),
      {
        top: tree.getBoundingClientRect().top,
        bottom: tree.getBoundingClientRect().bottom,
        scrollTop: tree.scrollTop,
        end: tree.scrollHeight - tree.clientHeight,
      },
      dragging,
    );
    if (top !== undefined) tree.scrollTop = top;
  };
  const latest = useRef(find);
  useEffect(() => finder.opened(current, performance.now()), [finder, current]);
  // After every render: the row comes with the list, its open parents or the
  // end of a search.
  useEffect(() => {
    latest.current = find;
    find();
  });
  useEffect(
    () =>
      router.subscribe("onRendered", () => {
        if (treeRef.current)
          finder.putBack(treeRef.current.scrollTop, performance.now());
        latest.current();
      }),
    [router, finder, treeRef],
  );
  return {
    /** The page that is open already was chosen again. */
    again: () => finder.opened(current, performance.now()),
    onScroll: () => {
      if (treeRef.current)
        finder.scrolled(treeRef.current.scrollTop, performance.now());
    },
    onClickCapture: (event: MouseEvent) => {
      const link = (event.target as Element).closest("a");
      const view = event.currentTarget.getBoundingClientRect();
      const row = link?.getBoundingClientRect();
      // Enter clicks too, on a row that may have been scrolled away.
      if (row && row.bottom > view.top && row.top < view.bottom)
        finder.clicked(
          decodeURIComponent(link?.pathname.split("/wiki/")[1] ?? ""),
        );
    },
  };
}

/**
 * ArrowDown and Enter in the search field: to the first result, or without a
 * search to the first page, which a long tree may not have drawn.
 */
export function leaveSearch(
  event: Pick<KeyboardEvent, "key" | "preventDefault">,
  result: Pick<HTMLElement, "click" | "focus"> | null | undefined,
  toFirstPage: (() => void) | undefined,
) {
  if (event.key !== "ArrowDown" && event.key !== "Enter") return;
  if (!result && !toFirstPage) return;
  event.preventDefault();
  if (toFirstPage) toFirstPage();
  else if (event.key === "Enter") result?.click();
  else result?.focus();
}
