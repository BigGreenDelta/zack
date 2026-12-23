import { useMac } from "../keyboard/registry";
import { keyCaps, type ShortcutId } from "../keyboard/shortcuts";
import { cx } from "./cx";

const cap =
  "inline-flex h-5 min-w-5 items-center justify-center rounded-key px-[5px] leading-none text-text-2 glass:bg-fill-1 glass:font-sans glass:text-[12px] glass:font-semibold classic:bg-fill-2 classic:font-mono classic:text-[11px] classic:font-medium classic:shadow-[inset_0_1px_0_rgb(255_255_255/0.14),inset_0_-1px_0_rgb(0_0_0/0.3)]";

/**
 * One or more key caps. Pass `shortcut` to read the keys from the registry.
 * Hidden on touch screens, where there is no keyboard to press.
 */
export function Kbd({
  shortcut,
  keys,
  className,
  all = false,
}: {
  shortcut?: ShortcutId;
  keys?: string[];
  className?: string;
  /** Show every alternative binding (`J / ↓`), not just the first. */
  all?: boolean;
}) {
  const mac = useMac();
  const bindings = shortcut ? keyCaps(shortcut, mac) : [keys ?? []];
  const shown = all ? bindings : bindings.slice(0, 1);
  return (
    <span
      className={cx(
        "inline-flex items-center gap-1 select-none pointer-coarse:hidden",
        className,
      )}
    >
      {shown.map((presses, index) => (
        <span
          key={presses.join(" ")}
          className="inline-flex items-center gap-1"
        >
          {index > 0 && <span className="text-[11px] text-text-3">/</span>}
          {presses.map((press, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a sequence may repeat a key, and the list never reorders
            <kbd key={i} className={cap}>
              {press}
            </kbd>
          ))}
        </span>
      ))}
    </span>
  );
}
