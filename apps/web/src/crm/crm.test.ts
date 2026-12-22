import { describe, expect, it } from "vitest";
import { projectTabs } from "../shell/views";
import {
  type CrmContact,
  matchesSearch,
  parseEuros,
  pipelineOf,
  withQuery,
} from "./api";
import { crmCopy, parseDay } from "./ContactSheet";
import { sortContacts } from "./ProjectCrm";

const contact = (over: Partial<CrmContact>): CrmContact => ({
  id: crypto.randomUUID(),
  projectId: "p",
  name: "Ada",
  company: null,
  role: null,
  email: null,
  phone: null,
  stage: "lead",
  valueCents: null,
  nextStep: null,
  nextStepOn: null,
  nextStepTask: null,
  ownerId: null,
  notes: null,
  createdAt: "2026-12-01T10:00:00Z",
  updatedAt: "2026-12-01T10:00:00Z",
  archivedAt: null,
  owner: null,
  project: { slug: "p", name: "P", color: null },
  interactionCount: 0,
  meetingCount: 0,
  lastInteractionAt: null,
  lastInteractionTitle: null,
  ...over,
});

describe("crm api helpers", () => {
  it("keeps the literal path and drops empty params", () => {
    expect(withQuery("/api/v1/crm/contacts", { project: "zack" })).toBe(
      "/api/v1/crm/contacts?project=zack",
    );
    expect(
      withQuery("/api/v1/crm/contacts", {
        project: "a b",
        q: "",
        x: undefined,
      }),
    ).toBe("/api/v1/crm/contacts?project=a+b");
    expect(withQuery("/api/v1/crm/contact", {})).toBe("/api/v1/crm/contact");
  });

  it.each([
    ["", null],
    ["24.500", 2_450_000],
    ["24500", 2_450_000],
    ["1.200,50", 120_050],
    ["1,200.50", 120_050],
    ["1200.5", 120_050],
    ["12,5", 1_250],
    ["€ 3k", 300_000],
    ["abc", undefined],
    ["-5", undefined],
  ])("reads %j as cents", (text, cents) => {
    expect(parseEuros(text)).toBe(cents);
  });

  it("sums a pipeline like the server", () => {
    const pipeline = pipelineOf([
      contact({ stage: "lead", valueCents: 1000, meetingCount: 1 }),
      contact({ stage: "won", valueCents: 500 }),
      contact({ stage: "proposal" }),
    ]);
    expect(pipeline.byStage).toMatchObject({ lead: 1, won: 1, proposal: 1 });
    expect(pipeline.totalValueCents).toBe(1500);
    expect(pipeline.openCount).toBe(2);
    expect(pipeline.meetingCount).toBe(1);
  });

  it("searches name, company and next step by every word", () => {
    const row = contact({
      name: "Erika Muster",
      company: "Kanzlei Nord",
      nextStep: "Angebot schicken",
    });
    expect(matchesSearch(row, "kanzlei angebot")).toBe(true);
    expect(matchesSearch(row, "kanzlei süd")).toBe(false);
    expect(matchesSearch(row, "  ")).toBe(true);
  });
});

describe("crm view", () => {
  it("is one of three project tabs", () => {
    expect(projectTabs).toEqual(["aufgaben", "crm", "timeline"]);
  });

  it("orders open contacts by next date, closed ones last", () => {
    const sorted = sortContacts([
      contact({ name: "Won", stage: "won", nextStepOn: "2026-01-01" }),
      contact({ name: "Later", nextStepOn: "2027-02-01" }),
      contact({ name: "None" }),
      contact({ name: "Soon", nextStepOn: "2027-01-05" }),
      contact({ name: "Gone", archivedAt: "2026-12-01T00:00:00Z" }),
    ]);
    expect(sorted.map((c) => c.name)).toEqual([
      "Soon",
      "Later",
      "None",
      "Won",
      "Gone",
    ]);
  });

  it("reads a typed day offline", () => {
    const now = new Date("2026-12-21T10:00:00");
    expect(parseDay("", "de", now)).toBeNull();
    expect(parseDay("2027-01-15", "de", now)).toBe("2027-01-15");
    expect(parseDay("morgen", "de", now)).toBe("2026-12-22");
    expect(parseDay("tomorrow", "en", now)).toBe("2026-12-22");
    expect(parseDay("quatsch", "de", now)).toBeUndefined();
  });

  it("names every stage and kind in both languages", () => {
    for (const copy of Object.values(crmCopy)) {
      expect(Object.keys(copy.stages)).toHaveLength(6);
      expect(Object.keys(copy.kinds)).toHaveLength(4);
    }
    expect(Object.keys(crmCopy.de).sort()).toEqual(
      Object.keys(crmCopy.en).sort(),
    );
  });
});
