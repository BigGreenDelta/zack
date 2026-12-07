import { Menu as Base } from "@base-ui/react/menu";
import { Popover as BasePopover } from "@base-ui/react/popover";
import type { ReactElement, ReactNode } from "react";
import type { ShortcutId } from "../keyboard/shortcuts";
import { cx } from "./cx";
import { Kbd } from "./Kbd";

/** Shared surface for menus, popovers and pickers. */
export const popupSurface =
  "origin-[var(--transform-origin)] rounded-card border border-line-strong bg-raised text-text shadow-float outline-none transition-[transform,opacity] duration-150 ease-[var(--ease-out)] data-[ending-style]:scale-[0.97] data-[ending-style]:opacity-0 data-[starting-style]:scale-[0.97] data-[starting-style]:opacity-0";

export type MenuEntry =
  | {
      label: string;
      icon?: ReactNode;
      shortcut?: ShortcutId;
      onSelect: () => void;
      tone?: "danger";
      disabled?: boolean;
    }
  | "separator";

/** A dropdown of actions. Every action shows its registry shortcut. */
export function Menu({
  trigger,
  items,
  align = "end",
  label,
}: {
  trigger: ReactElement;
  items: MenuEntry[];
  align?: "start" | "center" | "end";
  label?: string;
}) {
  return (
    <Base.Root>
      <Base.Trigger render={trigger} aria-label={label} />
      <Base.Portal>
        <Base.Positioner sideOffset={6} align={align} className="z-50">
          <Base.Popup className={cx(popupSurface, "min-w-52 p-1")}>
            {items.map((item, index) =>
              item === "separator" ? (
                <Base.Separator
                  // biome-ignore lint/suspicious/noArrayIndexKey: separators have no identity
                  key={`separator-${index}`}
                  className="mx-2 my-1 h-px bg-line"
                />
              ) : (
                <Base.Item
                  key={item.label}
                  disabled={item.disabled}
                  onClick={item.onSelect}
                  className={cx(
                    "flex h-8 items-center gap-2.5 rounded-control px-2.5 text-meta outline-none select-none data-[disabled]:opacity-40 data-[highlighted]:bg-white/[0.07]",
                    item.tone === "danger" ? "text-danger" : "text-text",
                  )}
                >
                  {item.icon && (
                    <span className="flex w-4 justify-center text-text-2">
                      {item.icon}
                    </span>
                  )}
                  <span className="flex-1 truncate">{item.label}</span>
                  {item.shortcut && <Kbd shortcut={item.shortcut} />}
                </Base.Item>
              ),
            )}
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}

/** An anchored popup for richer content, e.g. a picker. Controlled or not. */
export function Popover({
  trigger,
  children,
  open,
  onOpenChange,
  align = "start",
  side = "bottom",
  className,
}: {
  trigger: ReactElement;
  children: ReactNode;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  align?: "start" | "center" | "end";
  side?: "top" | "bottom" | "left" | "right";
  className?: string;
}) {
  return (
    <BasePopover.Root open={open} onOpenChange={onOpenChange}>
      <BasePopover.Trigger render={trigger} />
      <BasePopover.Portal>
        <BasePopover.Positioner
          sideOffset={6}
          align={align}
          side={side}
          className="z-50"
        >
          <BasePopover.Popup className={cx(popupSurface, className)}>
            {children}
          </BasePopover.Popup>
        </BasePopover.Positioner>
      </BasePopover.Portal>
    </BasePopover.Root>
  );
}
