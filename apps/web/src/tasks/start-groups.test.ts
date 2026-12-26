import { t as translate } from "@zack/i18n";
import { describe, expect, it } from "vitest";
import type { Project, TaskCard } from "./model";
import { byProject, byState, type Fold, holdsUp } from "./start-groups";

const t = ((key: never, values: never) =>
  translate("en", key, values)) as Parameters<typeof byState>[5];
const task = (num: number, fields: Partial<TaskCard> = {}) =>
  ({ num, title: `Task ${num}`, status: "todo", ...fields }) as TaskCard;
const shape = (sections: ReturnType<typeof byState>) =>
  Object.fromEntries(
    sections
      .filter((section) => section.tasks.length || section.fold?.count)
      .map((section) => [section.id, section.tasks.map(({ num }) => num)]),
  );
const none = () => {};

describe("the start list", () => {
  const tasks = [
    task(1, { status: "doing" }),
    task(2),
    task(3, { status: "review" }),
    task(4, { status: "backlog" }),
    task(5, { status: "draft" }),
    task(6, { status: "doing", blocker: "No access yet." }),
    task(7, { blockedBy: [2] }),
    task(8, { status: "draft" }),
  ];

  it("puts what waits for you first, in the pile's order, and nowhere else", () => {
    const asked = new Map([
      [8, undefined],
      [6, "request"],
      [2, undefined],
    ]);
    expect(shape(byState(tasks, asked, [], new Set(), none, t))).toEqual({
      needs: [8, 6, 2],
      doing: [1],
      review: [3],
      waits: [7],
      // Folded: counted, not listed.
      backlog: [],
      drafts: [],
    });
  });

  it("shows a stopped task as waiting, not as being worked on", () => {
    const groups = shape(byState(tasks, new Map(), [], new Set(), none, t));
    expect(groups.doing).toEqual([1]);
    expect(groups.waits).toEqual([6, 7]);
  });

  it("opens a folded group and still counts it", () => {
    const toggled: Fold[] = [];
    const sections = byState(
      tasks,
      new Map(),
      [task(9, { status: "done" })],
      new Set<Fold>(["drafts"]),
      (fold) => toggled.push(fold),
      t,
    );
    const drafts = sections.find(({ id }) => id === "drafts");
    expect(drafts?.tasks.map(({ num }) => num)).toEqual([5, 8]);
    expect(drafts?.fold).toMatchObject({ count: 2, open: true });
    const done = sections.find(({ id }) => id === "done");
    expect(done).toMatchObject({ tasks: [], fold: { count: 1, open: false } });
    done?.fold?.toggle();
    expect(toggled).toEqual(["done"]);
  });

  it("groups by project without drafts and backlog", () => {
    const projects = [{ slug: "lamp", name: "Lamp" }] as Project[];
    expect(
      shape(
        byProject(
          [
            task(1, { project: "lamp" }),
            task(2),
            task(3, { project: "lamp", status: "draft" }),
          ],
          projects,
          t,
        ),
      ),
    ).toEqual({ "project-lamp": [1], "project-none": [2] });
  });

  it("counts whom a task holds up", () => {
    expect(holdsUp(tasks).get(2)).toBe(1);
    expect(holdsUp(tasks).get(1)).toBeUndefined();
  });
});

it("labels proposals separately from unpublished drafts", () => {
  const tasks = [1, 2, 3, 4].map((n) => task(n, { status: "draft" }));
  const groups = byState(tasks, new Map(), [], new Set(), none, t);
  expect(groups.find((group) => group.id === "drafts")).toMatchObject({
    label: "Proposed",
    fold: { count: 4 },
  });
  const actor = "telegram-assistant";
  expect(t("webTasks.draftBy", { actor })).toBe(
    "Proposed by telegram-assistant",
  );
  expect(translate("de", "webTasks.draftBy", { actor })).toBe(
    "Vorgeschlagen von telegram-assistant",
  );
  expect(translate("de", "desks.drafts")).toBe("Vorschläge");
  expect(t("labels.statusDraft")).toBe("Proposed");
  expect(t("labels.experimentDraft")).toBe("Draft");
});
