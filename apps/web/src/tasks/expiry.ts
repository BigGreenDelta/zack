import { type PlainKey, useT } from "../i18n";
import { useMe } from "../shell/data";

/** Texts that announce an expiry, and what stands there where tasks never expire. */
const kept: Partial<Record<PlainKey, PlainKey>> = {
  "nav.backlogHint": "taskExpiry.backlogHint",
  "webRoutes.backlogEmptyHint": "taskExpiry.backlogEmptyHint",
};

/** `t` for a text that depends on whether tasks expire in this workspace. */
export function useExpiryText() {
  const t = useT();
  const never = useMe().tasksNeverExpire === true;
  return (key: PlainKey) => t((never && kept[key]) || key);
}
