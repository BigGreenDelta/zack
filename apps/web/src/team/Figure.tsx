import figures from "@zack/core/desk-figures";
import type { DeskState } from "@zack/core/desks";
import { memo } from "react";

/**
 * People and agents, drawn in the grid of the wordmark: one block per
 * character of `desk-figures.json`. The desktop app draws the same rows.
 */

/** Which token colours a character; the body of an agent is a lighter grey. */
const paint: Record<string, string> = {
  h: "var(--fig-h)",
  f: "var(--fig-f)",
  b: "var(--fig-b)",
  d: "var(--fig-d)",
  c: "var(--fig-c)",
  r: "var(--fig-r)",
};

type Kind = "human" | "agent";
type Part = { rows: readonly string[]; top: number; only?: string };

const Blocks = memo(function Blocks({
  rows,
  top,
  only,
  lit = false,
  agent = false,
}: Part & { lit?: boolean; agent?: boolean }) {
  // One path per colour instead of a hundred rects.
  const paths = new Map<string, string>();
  rows.forEach((row, line) => {
    [...row].forEach((block, column) => {
      if (block === "." || (only && !only.includes(block))) return;
      const color =
        block === "s"
          ? lit
            ? "var(--fig-s)"
            : "var(--fig-o)"
          : block === "b" && agent
            ? "var(--fig-m)"
            : (paint[block] ?? "currentColor");
      const x = column * 5;
      const y = (top + line) * 5;
      paths.set(
        color,
        `${paths.get(color) ?? ""}M${x + 0.8} ${y}h2.6q.8 0 .8 .8v2.6q0 .8-.8 .8h-2.6q-.8 0-.8-.8v-2.6q0-.8 .8-.8z`,
      );
    });
  });
  return [...paths].map(([color, d]) => (
    <path key={color} d={d} fill={color} />
  ));
});

function Drawing({
  children,
  className,
}: {
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 100 70"
      aria-hidden="true"
      className={className}
      data-figure
    >
      {children}
    </svg>
  );
}

const furniture = [...figures.back, ...figures.rest, ...figures.legs];

/** A desk with its chair and screen, and nobody at it. */
export function DeskFigure({
  lit,
  className,
}: {
  lit?: boolean;
  className?: string;
}) {
  return (
    <Drawing className={className}>
      <Blocks rows={furniture} top={5} only="dcs" lit={lit} />
    </Drawing>
  );
}

/** Two rows of hands, one after the other: typing. */
function Hands({ agent, only }: { agent: boolean; only?: string }) {
  return figures.type.map((rows, index) => (
    <g key={rows[1]} data-frame={index + 1}>
      <Blocks rows={rows} top={7} only={only} agent={agent} lit />
    </g>
  ));
}

/** Someone without their desk: at it, standing, or on the way. */
export function BodyFigure({
  kind,
  pose,
  className,
}: {
  kind: Kind;
  pose: "sit" | "type" | "stand" | "walk";
  className?: string;
}) {
  const agent = kind === "agent";
  const blocks = (rows: readonly string[], top: number) => (
    <Blocks rows={rows} top={top} only="b" agent={agent} />
  );
  return (
    <Drawing className={className}>
      <Blocks rows={figures.head[kind]} top={0} />
      {pose === "sit" || pose === "type" ? (
        <>
          {blocks(figures.back, 5)}
          {pose === "type" ? (
            <Hands agent={agent} only="b" />
          ) : (
            blocks(figures.rest, 7)
          )}
          {blocks(figures.legs, 9)}
        </>
      ) : (
        <>
          {blocks(figures.trunk, 5)}
          {pose === "stand"
            ? blocks(figures.stand, 10)
            : figures.step.map((rows, index) => (
                <g key={rows[1]} data-frame={index + 1}>
                  {blocks(rows, 10)}
                </g>
              ))}
        </>
      )}
    </Drawing>
  );
}

/** Everything at once, as the shelf shows it: who, at their desk, doing what. */
export function SeatFigure({
  kind,
  state,
  papers = 0,
  className,
}: {
  kind: Kind;
  state: DeskState | "free";
  /** Open cards as a pile of paper, mine only. */
  papers?: number;
  className?: string;
}) {
  if (state === "free")
    return (
      <Drawing className={className}>
        <Blocks rows={figures.free} top={0} />
      </Drawing>
    );
  const agent = kind === "agent";
  const busy = state === "works" || state === "hands";
  return (
    <Drawing className={className}>
      <Blocks rows={figures.head[kind]} top={0} />
      <Blocks rows={figures.back} top={5} agent={agent} lit={busy} />
      {busy ? (
        <Hands agent={agent} />
      ) : (
        <Blocks rows={figures.rest} top={7} agent={agent} />
      )}
      <Blocks rows={figures.legs} top={9} agent={agent} />
      {state === "asks" && <Blocks rows={figures.question} top={0} />}
      <Papers count={papers} />
    </Drawing>
  );
}

/** Up to five sheets; the one on top is lit. */
export function Papers({ count }: { count: number }) {
  const shown = Math.min(count, 5);
  return Array.from({ length: shown }, (_, index) => (
    <rect
      // biome-ignore lint/suspicious/noArrayIndexKey: sheets have no identity
      key={index}
      x="72"
      y={40 - index * 4.6}
      width="19"
      height="3.6"
      rx=".8"
      fill={index === shown - 1 ? "var(--fig-r)" : "var(--fig-f)"}
      stroke="var(--fig-h)"
      strokeWidth=".6"
    />
  ));
}

/** What one agent hands to the next. */
export function Parcel({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 30 20" aria-hidden="true" className={className}>
      <Blocks rows={figures.parcel} top={0} />
    </svg>
  );
}
