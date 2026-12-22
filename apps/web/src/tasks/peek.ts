import { offersStatus, type TaskCard } from "./model";

/** Is the key press meant for a field or a control that owns Space? */
export function ownsSpace(target: EventTarget | null) {
  const element = target as Partial<HTMLElement> | null;
  return (
    !!element &&
    (!!element.isContentEditable ||
      (typeof element.matches === "function" && element.matches(spaceOwners)))
  );
}
const spaceOwners =
  "input, textarea, select, summary, button, [role='combobox'], [role='checkbox'], [role='switch'], [role='menuitem']";

/** Which quick actions the peek offers for a status (the same rules as the lists). */
export function peekActions(status: TaskCard["status"]) {
  return {
    done: offersStatus(status, "done"),
    // Like the row menu: only a backlog task moves to today (a started one would pause).
    today: status === "backlog",
    backlog: status !== "backlog" && offersStatus(status, "backlog"),
  };
}
