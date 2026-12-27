import { describe, expect, it } from "vitest";
import {
  describe as describeEvent,
  type HistoryEvent,
} from "../history/describe";
import { translateError } from "../lib/errors";
import { parseAlleSearch, toTaskFilter } from "../views/filters";
import { choiceChanges, choiceRows, groupingChoices } from "./choices";
import { fieldText, type TaskField, valuesFor } from "./data";
import { usableFieldSearch } from "./filters";

const field = (
  name: string,
  kind: TaskField["kind"],
  choices: string[] | null = null,
): TaskField => ({
  id: name,
  project: "garden",
  name,
  kind,
  choices,
  archivedAt: null,
});
const fields = [
  field("Severity", "choice", ["Low", "High"]),
  field("Effort", "number"),
  field("Launch", "date"),
  field("Signed off", "checkbox"),
  field("Venue", "text"),
];

describe("custom field filters", () => {
  it("maps conditions and the order to task.list", () => {
    const search = parseAlleSearch({
      felder: { Severity: "High", Effort: { from: 2, to: "" }, Venue: null },
      feldsort: "Effort",
      absteigend: true,
    });
    expect(toTaskFilter(search)).toMatchObject({
      customFields: { Severity: "High", Effort: { from: 2 }, Venue: null },
      sortField: "Effort",
      descending: true,
    });
    expect(toTaskFilter({})).not.toHaveProperty("customFields");
  });

  it("drops what has the wrong shape", () => {
    expect(
      parseAlleSearch({
        felder: { A: [1], B: {}, C: "", ["x".repeat(61)]: "y" },
        absteigend: true,
      }),
    ).toEqual({});
    expect(parseAlleSearch({ felder: "no", feldsort: 2027 })).toEqual({
      feldsort: "2027",
    });
  });

  it("ignores fields, choices and kinds the project no longer has", () => {
    const search = {
      prio: "high" as const,
      felder: {
        Severity: "Critical",
        Effort: { from: "2027-01-01" },
        Launch: { from: "2027-01-01" },
        "Signed off": false,
        Gone: "x",
      },
      feldsort: "Gone",
      absteigend: true as const,
    };
    expect(usableFieldSearch(search, fields)).toEqual({
      prio: "high",
      felder: { Launch: { from: "2027-01-01" }, "Signed off": false },
    });
    expect(usableFieldSearch(search, undefined)).toEqual({ prio: "high" });
  });
});

describe("custom field values", () => {
  it("writes them in the person's language", () => {
    const text = (at: number, value: string | number | boolean) => [
      fieldText(fields[at], value, "en"),
      fieldText(fields[at], value, "de"),
    ];
    expect(text(1, 1200.5)).toEqual(["1,200.5", "1.200,5"]);
    expect(text(2, "2027-03-31")).toEqual(["31 Mar 2027", "31.03.2027"]);
    expect(text(3, true)).toEqual(["Signed off", "Signed off"]);
  });

  it("sends only set values of the chosen project", () => {
    expect(
      valuesFor(fields, {
        Severity: "High",
        Effort: 0,
        Venue: "",
        "Signed off": false,
        Elsewhere: "x",
      }),
    ).toEqual({ Severity: "High", Effort: 0 });
  });
});

describe("choice editor", () => {
  it("renames, removes and adds in one change", () => {
    const [low, high, top] = choiceRows(["Low", "High", "Top"]);
    expect(
      choiceChanges(
        ["Low", "High", "Top"],
        [{ ...top, name: "Critical " }, low, { id: 9, name: "New" }],
      ),
    ).toEqual({
      choices: ["Critical", "Low", "New"],
      distinct: true,
      removed: ["High"],
      changes: {
        renameChoices: { Top: "Critical" },
        choices: ["Critical", "Low", "New"],
      },
    });
    expect(choiceChanges(["Low", "High"], [low, high]).changes).toEqual({});
    expect(
      choiceChanges(["Low", "High"], [low, { ...high, name: "low" }]).distinct,
    ).toBe(false);
  });
});

describe("custom fields in the history", () => {
  const lookup = {
    task: () => undefined,
    project: () => undefined,
    actor: () => undefined,
    event: () => undefined,
  };
  const event = (op: string, entity: string, before: object, after: object) =>
    ({ op, entity, before, after }) as unknown as HistoryEvent;
  const values = (customFields: object, language: "en" | "de" = "en") =>
    describeEvent(
      event(
        "task.update",
        "task",
        { num: 4, customFields: {} },
        { num: 4, customFields },
      ),
      lookup,
      language,
    ).text;

  it("names the value of a task", () => {
    expect(values({ Severity: "High" })).toBe("set Severity of Z-4 to High");
    expect(values({ Effort: 2.5 }, "de")).toBe(
      "hat Effort von Z-4 auf 2,5 gesetzt",
    );
    expect(values({ Severity: null })).toBe("cleared Severity of Z-4");
    expect(values({ Severity: "High", Effort: 2 })).toBe(
      "changed fields of Z-4: Severity, Effort",
    );
  });

  it("names the field and its project", () => {
    const change = (op: string, from: string, to: string) =>
      describeEvent(
        event(
          op,
          "project",
          { slug: "garden", name: "Garden", taskField: { name: from } },
          { slug: "garden", name: "Garden", taskField: { name: to } },
        ),
        lookup,
        "en",
      );
    expect(change("field.add", "", "Effort")).toEqual({
      text: "added the field Effort to Garden",
      target: { to: "project", slug: "garden" },
    });
    expect(change("field.update", "Effort", "Size").text).toBe(
      "renamed the field Effort to Size in Garden",
    );
    expect(change("field.archive", "Size", "Size").text).toBe(
      "archived the field Size in Garden",
    );
  });
});

it("translates the refusals a person can meet", () => {
  const text = (message: string) =>
    translateError("conflict", message, undefined, "en");
  expect(text('The project already has a field "Effort".')).toBe(
    "This project already has a field “Effort”.",
  );
  expect(text("A project has at most 30 fields.")).toBe(
    "A project holds up to 30 fields. Archive one first.",
  );
  expect(
    text("2 tasks use a choice this removes (High): Z-1, Z-2 and more."),
  ).toBe("2 tasks use a choice you remove (High): Z-1, Z-2 …");
  expect(
    text(
      "After this undo, tasks would hold a value that is not a choice of Season (Cold): Z-1, Z-2 and more.",
    ),
  ).toBe(
    "Not undone: Season no longer has this choice (Cold): Z-1, Z-2 …. Add it again, or change these tasks first.",
  );
});

it("validates the first choices before creating a grouping field", () => {
  expect(groupingChoices("").problem).toBe("fields.choicesMissing");
  expect(groupingChoices(" , ").problem).toBe("fields.choicesMissing");
  expect(groupingChoices("A, a ").problem).toBe("fields.choicesDistinct");
  expect(groupingChoices("A, B ")).toEqual({
    choices: ["A", "B"],
    problem: null,
  });
});
