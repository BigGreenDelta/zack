import { defaultRangeExtractor, useVirtualizer } from "@tanstack/react-virtual";
import {
  Fragment,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useMediaQuery } from "../ui/media";

/** Shorter lists are drawn whole. */
const short = 80;
const gap = 1;
// The server cannot run the effect, and says so for every list.
const useMeasure = typeof window === "undefined" ? () => {} : useLayoutEffect;

/**
 * The rows of a long list that are in view, with empty space in place of the
 * others. Lists above it in the same scroller may change their height.
 */
export function RowWindow<T>({
  rows,
  rowKey,
  render,
  scroller,
  height,
  keep,
  as: Space = "div",
}: {
  rows: T[];
  rowKey: (row: T) => string;
  render: (row: T, index: number) => ReactNode;
  /** Selector of the element around the list that scrolls. */
  scroller: string;
  /** Height of a row in pixels: with a mouse, and with a finger. */
  height: [fine: number, coarse: number];
  /** Rows that stay although out of view: focused, dragged, menu open. */
  keep: (string | null | undefined)[];
  as?: "div" | "li";
}) {
  const start = useRef<HTMLDivElement & HTMLLIElement>(null);
  const [offset, setOffset] = useState(0);
  const coarse = useMediaQuery("(pointer: coarse)");
  const size = height[coarse ? 1 : 0];
  const long = rows.length > short;
  const kept = long
    ? rows.flatMap((row, index) => (keep.includes(rowKey(row)) ? [index] : []))
    : [];
  const scrollElement = () => start.current?.closest(scroller) ?? null;
  const virtualizer = useVirtualizer({
    count: long ? rows.length : 0,
    getScrollElement: scrollElement,
    estimateSize: () => size,
    gap,
    overscan: 12,
    scrollMargin: offset,
    initialRect: { width: 0, height: 900 },
    rangeExtractor: (range) =>
      [...new Set([...defaultRangeExtractor(range), ...kept])].sort(
        (a, b) => a - b,
      ),
  });
  useMeasure(() => {
    const element = scrollElement();
    if (!long || !start.current || !element) return;
    // Rows replace empty space of the same height: nothing to make up for.
    (element as HTMLElement).style.overflowAnchor = "none";
    setOffset(
      Math.round(
        start.current.getBoundingClientRect().top -
          element.getBoundingClientRect().top +
          element.scrollTop,
      ),
    );
  });
  useMeasure(() => {
    virtualizer.measure();
  }, [size, virtualizer]);

  if (!long) return rows.map(render);
  const space = (count: number) =>
    // The flex gap comes on top of the space, as after a row.
    count > 0 && (
      <Space
        aria-hidden="true"
        className="shrink-0"
        style={{ height: count * (size + gap) - gap }}
      />
    );
  let next = 0;
  const shown = virtualizer.getVirtualItems().map(({ index }) => {
    const before = space(index - next);
    next = index + 1;
    return (
      <Fragment key={rowKey(rows[index])}>
        {before}
        {render(rows[index], index)}
      </Fragment>
    );
  });
  return (
    <>
      <Space ref={start} aria-hidden="true" className="-mb-px h-0 shrink-0" />
      {shown}
      {space(rows.length - next)}
    </>
  );
}
