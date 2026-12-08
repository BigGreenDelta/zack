import type { ComponentProps, ReactNode } from "react";
import type { ShortcutId } from "../keyboard/shortcuts";
import { cx } from "./cx";
import { Kbd } from "./Kbd";
import { useMetalRing } from "./Metal";

type Variant = "primary" | "secondary" | "ghost" | "danger";
type Size = "sm" | "md" | "lg";

const base =
  "press inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-control font-medium outline-none select-none transition-[background-color,color,box-shadow,filter] duration-150 ease-out focus-visible:ring-2 focus-visible:ring-chrome/70 focus-visible:ring-offset-2 focus-visible:ring-offset-bg disabled:pointer-events-none disabled:opacity-45";

const variants: Record<Variant, string> = {
  primary:
    "metal-fill-chrome text-[#0b0d11] shadow-[inset_0_1px_0_rgb(255_255_255/0.9),inset_0_-1px_0_rgb(0_0_0/0.18),0_1px_2px_rgb(0_0_0/0.5)] hover-fine:brightness-[1.06] active:brightness-95",
  secondary:
    "border border-line-strong bg-white/[0.03] text-text hover-fine:bg-white/[0.07] active:bg-white/[0.05]",
  ghost:
    "text-text-2 hover-fine:bg-white/[0.06] hover-fine:text-text active:bg-white/[0.04]",
  danger: "text-danger hover-fine:bg-danger/10 active:bg-danger/[0.07]",
};

const sizes: Record<Size, string> = {
  sm: "h-7 px-2.5 text-meta",
  md: "h-8 px-3 text-meta",
  lg: "h-10 px-4 text-body",
};

export type ButtonProps = ComponentProps<"button"> & {
  variant?: Variant;
  size?: Size;
  icon?: ReactNode;
  /** Renders the key caps of a registry shortcut inside the button. */
  shortcut?: ShortcutId;
  /** Primary only: request an animated chrome ring (subject to the budget). */
  animateMetal?: boolean;
  /** Icon-only button; `aria-label` is required then. */
  square?: boolean;
  /** Full width of the container. */
  wide?: boolean;
};

export function Button({
  variant = "secondary",
  size = "md",
  icon,
  shortcut,
  animateMetal = false,
  square = false,
  wide = false,
  className,
  children,
  type = "button",
  ref,
  ...props
}: ButtonProps) {
  const ring = useMetalRing({
    kind: "chrome",
    animate: variant === "primary" && animateMetal,
  });
  const primary = variant === "primary";
  return (
    <button
      ref={ref}
      type={type}
      className={cx(
        base,
        variants[variant],
        sizes[size],
        square && "aspect-square px-0",
        wide && "w-full",
        primary && ring.className,
        className,
      )}
      {...(primary ? ring.props : {})}
      {...props}
    >
      {icon}
      {children}
      {shortcut && (
        <Kbd
          shortcut={shortcut}
          className={cx(
            "-mr-1",
            variant === "primary" &&
              "[&_kbd]:border-black/15 [&_kbd]:bg-black/[0.06] [&_kbd]:text-[#2a2e35] [&_kbd]:shadow-none",
          )}
        />
      )}
    </button>
  );
}

export function ButtonLink({
  variant = "secondary",
  size = "md",
  className,
  ...props
}: ComponentProps<"a"> & { variant?: Variant; size?: Size }) {
  return (
    <a
      className={cx(base, variants[variant], sizes[size], className)}
      {...props}
    />
  );
}
