import type { MouseEvent } from "react";

export function taskNumber(ref: string) {
  const num = Number(/^Z-(\d+)$/i.exec(ref)?.[1]);
  return num > 0 && num <= 2147483647 ? num : undefined;
}

export function plainClick(event: MouseEvent) {
  return (
    event.button === 0 &&
    !event.defaultPrevented &&
    !event.ctrlKey &&
    !event.metaKey &&
    !event.shiftKey &&
    !event.altKey
  );
}
