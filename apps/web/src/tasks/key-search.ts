import { type NumberedTask, taskId } from "./model";
import { taskAddress } from "./task-link";

/** Reuse a search across spellings of the same key. Keep aliases intact for the server. */
export function taskSearchText(text: string) {
  return taskAddress(text) ? text.toUpperCase() : text;
}

export function exactTaskHit(hit: NumberedTask, query: string) {
  const number = /^(?:z-)?(\d{1,10})$/i.exec(query)?.[1];
  return number
    ? Number(number) === hit.num
    : taskId(hit) === taskSearchText(query);
}
