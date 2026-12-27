import type { PlainKey, Translate } from "../i18n";
import {
  type Priority,
  type Side,
  type Status,
  type TaskCard,
  type Tier,
  taskId,
  type Weight,
} from "./model";
import type { FieldKind } from "./pickers";

/**
 * The words for a task's fields as message keys: `t(weightKey[task.weight])`.
 * `model.ts` still has the same words in German as plain strings for the
 * areas that are not converted yet; those move here when their area does.
 */
export function decisionLabel(
  t: Translate,
  decision: NonNullable<TaskCard["decision"]>,
) {
  if (decision.stage === "answered") return t("common.decisionAnswered");
  return decision.people.length
    ? t("common.decisionWaiting", {
        people: decision.people.map((handle) => `@${handle}`).join(", "),
      })
    : t("common.decisionOpen");
}

/** Why a task cannot move: its blocker, else the open tasks it waits for. */
export function blockerText(
  t: Translate,
  task: Pick<TaskCard, "blocker" | "blockedBy" | "blockedByKeys">,
) {
  if (task.blocker) return task.blocker;
  return task.blockedBy?.length
    ? t("webTasks.waitsFor", {
        tasks: (task.blockedByKeys ?? task.blockedBy.map(taskId)).join(", "),
      })
    : null;
}

export const statusKey: Record<Status, PlainKey> = {
  draft: "labels.statusDraft",
  backlog: "labels.statusBacklog",
  todo: "labels.statusTodo",
  doing: "labels.statusDoing",
  review: "labels.statusReview",
  done: "labels.statusDone",
  trash: "labels.statusTrash",
};
export const statusShortKey: Record<Status, PlainKey> = {
  ...statusKey,
  review: "webTasks.statusReviewShort",
};
export const weightKey: Record<Weight, PlainKey> = {
  big: "labels.weightBig",
  hard: "labels.weightHard",
  easy: "labels.weightEasy",
};
export const weightHintKey: Record<Weight, PlainKey> = {
  big: "labels.weightBigHint",
  hard: "labels.weightHardHint",
  easy: "labels.weightEasyHint",
};
export const weightFilterHintKey: Record<Weight, PlainKey> = {
  big: "webTasks.weightBigHintLegacy",
  hard: "labels.weightHardHint",
  easy: "labels.weightEasyHint",
};
export const priorityKey: Record<Priority, PlainKey> = {
  high: "labels.priorityHigh",
  mid: "labels.priorityMid",
  low: "labels.priorityLow",
};
export const sideKey: Record<Side, PlainKey> = {
  sales: "labels.sideSales",
  produkt: "labels.sideProduct",
};
export const tierKey: Record<Tier, PlainKey> = {
  firma: "labels.tierCompany",
  produkt: "labels.tierProducts",
  beratung: "labels.tierConsulting",
};
export const fieldKey: Record<FieldKind, PlainKey> = {
  assignee: "labels.fieldAssignee",
  project: "labels.fieldProject",
  side: "labels.fieldSide",
  weight: "labels.fieldWeight",
  priority: "labels.fieldPriority",
  plan: "labels.fieldPlan",
  due: "labels.fieldDue",
};
