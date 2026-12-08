import { type ComponentProps, useLayoutEffect, useRef } from "react";
import { cx } from "./cx";

/** A sunken well; focus lights its edge in Strom, an error in Glut. */
export const field =
  "well w-full rounded-card px-3.5 text-body text-text outline-none transition-[box-shadow,background-color] duration-150 ease-out placeholder:text-text-3 focus:bg-[rgb(0_0_12/0.42)] focus:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(111_157_255/0.22),inset_0_2px_6px_rgb(0_0_10/0.35)] aria-[invalid=true]:shadow-[inset_0_0_0_1.5px_var(--color-glut),0_0_0_4px_rgb(255_111_74/0.18)] disabled:opacity-50";

export function Input({ className, ...props }: ComponentProps<"input">) {
  return <input className={cx(field, "h-11", className)} {...props} />;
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
          : cx(field, "py-2.5"),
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
    <p id={id} role="alert" className="mt-1.5 text-meta text-[#ffb7a3]">
      {children}
    </p>
  );
}
