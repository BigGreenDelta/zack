import { type ReactNode, useRef, useState } from "react";
import { cx } from "../ui/cx";

export type MatrixPoint = {
  id: string;
  label: string;
  sublabel?: string;
  /** X position on [minX, maxX] */
  x: number;
  /** Y position on [minY, maxY] */
  y: number;
  /** Visual hue/tone from the Glut im Glas palette */
  tone: "minze" | "strom" | "bernstein" | "glut" | "neutral";
  /** Extra luminous ring (e.g., backed by Einsatz evidence or riskiest assumption) */
  strong?: boolean;
  /** Optional small badge text inside or beside the point */
  badge?: string;
};

export type MatrixQuadrant = {
  topLeft: string;
  topRight: string;
  bottomLeft: string;
  bottomRight: string;
  highlight?: "topLeft" | "topRight";
};

const toneDot: Record<MatrixPoint["tone"], string> = {
  minze:
    "bg-minze/25 text-minze shadow-[inset_0_0_0_1.5px_var(--color-minze),0_0_16px_rgb(98_230_180/0.3)]",
  strom:
    "bg-strom/25 text-[#c8dcff] shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_16px_rgb(111_157_255/0.35)]",
  bernstein:
    "bg-bernstein/22 text-bernstein shadow-[inset_0_0_0_1.5px_var(--color-bernstein),0_0_14px_rgb(255_196_90/0.28)]",
  glut: "bg-glut/25 text-[#ffd2c6] shadow-[inset_0_0_0_1.5px_var(--color-glut),0_0_18px_rgb(255_111_74/0.4)]",
  neutral:
    "bg-fill-2 text-text-2 shadow-[inset_0_0_0_1px_var(--color-line-strong)]",
};

/**
 * Reusable interactive 2D scatter matrix.
 * Used for Ideas (Wert vs Aufwand, 1..5) and Assumptions (Wichtigkeit vs Unsicherheit, 1..2).
 * Drag a point to reposition it; click to open or select it.
 */
export function ScatterMatrix({
  points,
  xAxis,
  yAxis,
  minX = 1,
  maxX = 5,
  minY = 1,
  maxY = 5,
  quadrants,
  onMove,
  onSelect,
  legend,
  compact = false,
}: {
  points: MatrixPoint[];
  xAxis: { label: string; low: string; high: string };
  yAxis: { label: string; low: string; high: string };
  minX?: number;
  maxX?: number;
  minY?: number;
  maxY?: number;
  quadrants: MatrixQuadrant;
  onMove?: (id: string, x: number, y: number) => void;
  onSelect?: (id: string) => void;
  legend?: ReactNode;
  compact?: boolean;
}) {
  const boardRef = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState<{
    id: string;
    px: number;
    py: number;
    moved: boolean;
  } | null>(null);

  // Convert value in [min, max] to percentage [10, 90] so edge dots never clip.
  const toPctX = (val: number) =>
    maxX === minX ? 50 : 12 + ((val - minX) / (maxX - minX)) * 76;
  const toPctY = (val: number) =>
    maxY === minY ? 50 : 88 - ((val - minY) / (maxY - minY)) * 76;

  const fromClient = (clientX: number, clientY: number) => {
    const rect = boardRef.current?.getBoundingClientRect();
    if (!rect) return null;
    const rx = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const ry = Math.max(0, Math.min(1, (clientY - rect.top) / rect.height));
    // Invert the 12..88 padding
    const normX = Math.max(0, Math.min(1, (rx - 0.12) / 0.76));
    const normY = Math.max(0, Math.min(1, (0.88 - ry) / 0.76));
    const x = Math.round(minX + normX * (maxX - minX));
    const y = Math.round(minY + normY * (maxY - minY));
    return { x, y, px: rx * 100, py: ry * 100 };
  };

  // Group identical coordinates so multiple points at the same cell spread cleanly.
  const buckets = new Map<string, MatrixPoint[]>();
  for (const p of points) {
    const key = `${Math.round(p.x * 2)}:${Math.round(p.y * 2)}`;
    buckets.set(key, [...(buckets.get(key) ?? []), p]);
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex items-stretch gap-2.5 sm:gap-3">
        {/* Y-axis label */}
        <div className="flex w-5 shrink-0 flex-col items-center justify-between py-3 text-[11px] font-medium text-text-3 select-none">
          <span>{yAxis.high}</span>
          <span className="rotate-180 tracking-wide uppercase [writing-mode:vertical-rl]">
            {yAxis.label}
          </span>
          <span>{yAxis.low}</span>
        </div>

        {/* Plot canvas */}
        <div
          ref={boardRef}
          className={cx(
            "glass-tile relative w-full overflow-hidden rounded-[20px] select-none",
            compact ? "h-[280px] sm:h-[310px]" : "h-[360px] sm:h-[460px]",
          )}
        >
          {/* Quadrant highlights */}
          {quadrants.highlight === "topLeft" && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute top-0 left-0 h-1/2 w-1/2 bg-[radial-gradient(120%_120%_at_0%_0%,rgb(98_230_180/0.11),transparent_70%)]"
            />
          )}
          {quadrants.highlight === "topRight" && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute top-0 right-0 h-1/2 w-1/2 bg-[radial-gradient(120%_120%_at_100%_0%,rgb(255_111_74/0.14),transparent_70%)]"
            />
          )}

          {/* Crosshair hairlines */}
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 top-1/2 h-px bg-line-strong"
          />
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-y-0 left-1/2 w-px bg-line-strong"
          />

          {/* Subtle grid ticks for 5x5 */}
          {maxX - minX >= 4 && (
            <>
              {[25, 75].map((pct) => (
                <div
                  key={`gx-${pct}`}
                  aria-hidden="true"
                  style={{ left: `${pct}%` }}
                  className="pointer-events-none absolute inset-y-0 w-px bg-line/60"
                />
              ))}
              {[25, 75].map((pct) => (
                <div
                  key={`gy-${pct}`}
                  aria-hidden="true"
                  style={{ top: `${pct}%` }}
                  className="pointer-events-none absolute inset-x-0 h-px bg-line/60"
                />
              ))}
            </>
          )}

          {/* Quadrant corner labels */}
          <span className="pointer-events-none absolute top-3 left-3.5 text-[11.5px] font-medium text-text-3">
            {quadrants.topLeft}
          </span>
          <span className="pointer-events-none absolute top-3 right-3.5 text-right text-[11.5px] font-medium text-text-3">
            {quadrants.topRight}
          </span>
          <span className="pointer-events-none absolute bottom-3 left-3.5 text-[11.5px] font-medium text-text-3">
            {quadrants.bottomLeft}
          </span>
          <span className="pointer-events-none absolute right-3.5 bottom-3 text-right text-[11.5px] font-medium text-text-3">
            {quadrants.bottomRight}
          </span>

          {/* Points */}
          {points.map((point) => {
            const key = `${Math.round(point.x * 2)}:${Math.round(point.y * 2)}`;
            const siblings = buckets.get(key) ?? [point];
            const idx = siblings.findIndex((s) => s.id === point.id);
            const spread =
              siblings.length > 1
                ? {
                    dx:
                      (idx % 2 === 0 ? -1 : 1) * Math.ceil((idx + 1) / 2) * 2.4,
                    dy: (idx % 3 === 0 ? -1 : 1) * Math.floor(idx / 2) * 3.2,
                  }
                : { dx: 0, dy: 0 };
            const isDragging = dragging?.id === point.id;
            const left = isDragging
              ? dragging.px
              : Math.max(8, Math.min(92, toPctX(point.x) + spread.dx));
            const top = isDragging
              ? dragging.py
              : Math.max(10, Math.min(90, toPctY(point.y) + spread.dy));

            return (
              <button
                key={point.id}
                type="button"
                style={{ left: `${left}%`, top: `${top}%` }}
                title={
                  point.sublabel
                    ? `${point.label} — ${point.sublabel}`
                    : point.label
                }
                onPointerDown={(e) => {
                  if (!onMove) return;
                  e.currentTarget.setPointerCapture(e.pointerId);
                  setDragging({
                    id: point.id,
                    px: left,
                    py: top,
                    moved: false,
                  });
                }}
                onPointerMove={(e) => {
                  if (!dragging || dragging.id !== point.id || !onMove) return;
                  const pos = fromClient(e.clientX, e.clientY);
                  if (!pos) return;
                  setDragging({
                    id: point.id,
                    px: pos.px,
                    py: pos.py,
                    moved: true,
                  });
                }}
                onPointerUp={(e) => {
                  if (!dragging || dragging.id !== point.id) return;
                  const wasMoved = dragging.moved;
                  setDragging(null);
                  if (wasMoved && onMove) {
                    const pos = fromClient(e.clientX, e.clientY);
                    if (pos) onMove(point.id, pos.x, pos.y);
                  } else {
                    onSelect?.(point.id);
                  }
                }}
                onClick={() => {
                  if (!onMove) onSelect?.(point.id);
                }}
                className={cx(
                  "group absolute z-10 flex max-w-[165px] -translate-x-1/2 -translate-y-1/2 items-center gap-1.5 rounded-full px-2.5 py-1.5 text-left text-[12.5px] leading-none font-medium transition-[transform,filter,box-shadow] duration-150 outline-none focus-visible:outline-solid",
                  toneDot[point.tone],
                  onMove
                    ? "cursor-grab active:cursor-grabbing"
                    : "cursor-pointer",
                  point.strong && "ring-2 ring-white/25",
                  isDragging
                    ? "z-30 scale-110 brightness-125"
                    : "hover-fine:z-20 hover-fine:scale-105 hover-fine:brightness-115",
                )}
              >
                {point.badge && (
                  <span className="shrink-0 font-mono text-[11px] opacity-80">
                    {point.badge}
                  </span>
                )}
                <span className="truncate">{point.label}</span>
              </button>
            );
          })}
        </div>
      </div>

      {/* X-axis label */}
      <div className="flex items-center justify-between pl-8 text-[11.5px] font-medium text-text-3 select-none">
        <span>{xAxis.low}</span>
        <span className="tracking-wide uppercase">{xAxis.label}</span>
        <span>{xAxis.high}</span>
      </div>

      {legend && <div className="pl-0 sm:pl-8">{legend}</div>}
    </div>
  );
}
