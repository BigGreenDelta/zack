import type { PlainKey } from "../i18n";

/** What the operations of the Telegram line refuse (lib/errors.ts). */
export const lineErrors: [RegExp, PlainKey][] = [
  [/^The Telegram bot of this workspace is not running/, "line.errorBot"],
  [/^Telegram is not connected/, "line.errorGone"],
  [/^This agent has never listened/, "line.errorListened"],
];
