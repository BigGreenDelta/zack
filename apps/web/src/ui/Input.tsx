import { type ComponentProps, useLayoutEffect, useRef } from "react";
import { cx } from "./cx";

const field =
  "w-full rounded-control border border-line bg-raised px-3 text-body text-text outline-none transition-[border-color,box-shadow] duration-150 placeholder:text-text-3 hover-fine:border-line-strong focus:border-white/25 focus:ring-2 focus:ring-chrome/15 aria-[invalid=true]:border-danger/60 disabled:opacity-50";

export function Input({ className, ...props }: ComponentProps<"input">) {
  return <input className={cx(field, "h-10", className)} {...props} />;
}

/**
 * A textarea that grows with its content. `bare` drops the field chrome for
 * in-place editing (panel title and body).
 */
export function Textarea({
  className,
  bare = false,
  value,
  ref,
  ...props
}: ComponentProps<"textarea"> & { bare?: boolean }) {
  const own = useRef<HTMLTextAreaElement | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: resize whenever the text changes
  useLayoutEffect(() => {
    const element = own.current;
    if (!element) return;
    element.style.height = "auto";
    element.style.height = `${element.scrollHeight}px`;
  }, [value]);
  return (
    <textarea
      ref={(element) => {
        own.current = element;
        if (typeof ref === "function") ref(element);
        else if (ref) ref.current = element;
      }}
      rows={1}
      value={value}
      className={cx(
        "resize-none overflow-hidden",
        bare
          ? "w-full bg-transparent outline-none placeholder:text-text-3"
          : cx(field, "py-2"),
        className,
      )}
      {...props}
    />
  );
}

/** Inline error or hint under a field, announced to screen readers. */
export function FieldMessage({
  children,
  id,
}: {
  children?: string | null;
  id?: string;
}) {
  if (!children) return null;
  return (
    <p id={id} role="alert" className="mt-1 text-meta text-danger">
      {children}
    </p>
  );
}
