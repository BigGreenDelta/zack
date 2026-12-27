import type { MouseEvent } from "react";

export function taskNumber(ref: string) {
  const num = Number(/^Z-(\d+)$/i.exec(ref)?.[1]);
  return num > 0 && num <= 2147483647 ? num : undefined;
}

/** A project number has meaning only with its prefix. Let task.get resolve aliases. */
export function taskAddress(ref: string) {
  const project = /^[A-Z][A-Z0-9]{1,9}-(\d{1,10})$/i.exec(ref);
  return project && Number(project[1]) > 0 && Number(project[1]) <= 2147483647
    ? ref.toUpperCase()
    : taskNumber(ref);
}

export function taskPageNumber(path: string) {
  return taskAddress(/^\/(?:alle|tasks|t)\/([^/]+)\/?$/.exec(path)?.[1] ?? "");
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
