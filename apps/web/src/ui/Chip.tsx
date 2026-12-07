import type { ComponentProps, ReactNode } from "react";
import { cx } from "./cx";

type Tone = "default" | "draft" | "gold" | "warn" | "danger" | "ok";

const tones: Record<Tone, string> = {
  default: "border-line-strong text-text-2",
  draft: "border-dashed border-text-3 text-text-2",
  gold: "metal-ring border-transparent text-gold",
  warn: "border-warn/35 text-warn",
  danger: "border-danger/40 text-danger",
  ok: "border-ok/35 text-ok",
};

const chip =
  "inline-flex h-6 max-w-full shrink-0 items-center gap-1.5 rounded-full border px-2.5 text-meta leading-none whitespace-nowrap";

/** A small status pill. Gold is reserved for "needs the owner". */
export function Chip({
  tone = "default",
  icon,
  className,
  children,
}: {
  tone?: Tone;
  icon?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  return (
    <span
      className={cx(chip, tones[tone], className)}
      data-metal={tone === "gold" ? "gold" : undefined}
    >
      {icon}
      <span className="truncate">{children}</span>
    </span>
  );
}

/**
 * An interactive chip for a field: shows the value, or the field name in a
 * quiet color when empty. Used in the task panel and the composer.
 */
export function FieldChip({
  label,
  value,
  icon,
  className,
  ref,
  ...props
}: Omit<ComponentProps<"button">, "value"> & {
  label: string;
  value?: ReactNode;
  icon?: ReactNode;
}) {
  const empty = value == null || value === false;
  return (
    <button
      ref={ref}
      type="button"
      aria-label={empty ? label : undefined}
      className={cx(
        chip,
        "press border-line-strong bg-white/[0.02] outline-none transition-[background-color,border-color,color] duration-150 hover-fine:border-white/25 hover-fine:bg-white/[0.06] focus-visible:border-chrome/70 focus-visible:ring-2 focus-visible:ring-chrome/25 data-[popup-open]:border-white/25 data-[popup-open]:bg-white/[0.07]",
        empty ? "text-text-3" : "text-text",
        className,
      )}
      {...props}
    >
      {icon && <span className="shrink-0 text-text-2">{icon}</span>}
      <span className="truncate">{empty ? label : value}</span>
    </button>
  );
}
