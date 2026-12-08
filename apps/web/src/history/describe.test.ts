import { expect, it, describe as suite } from "vitest";
import { describeTaskEvent } from "../tasks/panel/History";
import {
  describe as describeHistory,
  excerpt,
  fieldChange,
  type HistoryEvent,
  type Lookup,
} from "./describe";

const emptyLookup: Lookup = {
  task: () => undefined,
  project: () => undefined,
  actor: () => undefined,
  idea: () => undefined,
  event: () => undefined,
};

function makeEvent(overrides: Partial<HistoryEvent>): HistoryEvent {
  return {
    id: "evt-1",
    at: "2026-12-08T10:00:00.000Z",
    actorId: "actor-1",
    actor: "scout",
    actorName: "Scout",
    actorRemovedAt: null,
    actorKind: "agent",
    op: "evidence.add",
    entity: "evidence",
    entityId: "ev-1",
    via: "mcp",
    summary: "",
    before: null,
    after: null,
    revertsId: null,
    reverted: false,
    ...overrides,
  };
}

suite("history describe", () => {
  it("quotes the first non-empty line and truncates cleanly", () => {
    expect(excerpt("\n\n  Erste Zeile\nZweite Zeile")).toBe("„Erste Zeile“");
    expect(excerpt("   ")).toBeUndefined();
    const long = "A".repeat(120);
    const out = excerpt(long, 20);
    expect(out).toBe(`„${"A".repeat(19)}…“`);
  });

  it("distinguishes agent evidence entries with subject, number and quoted line", () => {
    const lookup: Lookup = {
      ...emptyLookup,
      idea: (id) =>
        id === "idea-1"
          ? { num: 4, title: "Onboarding vereinfachen" }
          : undefined,
    };
    const first = describeHistory(
      makeEvent({
        id: "e1",
        op: "evidence.add",
        entity: "evidence",
        after: {
          ideaId: "idea-1",
          strength: "meinung",
          value: "6,8 %",
          text: "Kunden brechen im dritten Schritt ab.\nZweite Zeile.",
        },
      }),
      lookup,
    );
    const second = describeHistory(
      makeEvent({
        id: "e2",
        op: "evidence.add",
        entity: "evidence",
        after: {
          ideaId: "idea-1",
          strength: "einsatz",
          text: "Drei Praxen zahlen vorab für die Testphase.",
        },
      }),
      lookup,
    );

    expect(first.text).toBe("hat einen Beleg (Meinung) zu I-4 festgehalten");
    expect(first.detail).toBe(
      "6,8 % · „Kunden brechen im dritten Schritt ab.“ · Onboarding vereinfachen",
    );
    expect(first.target).toEqual({ to: "idea", num: 4 });

    expect(second.text).toBe("hat einen Beleg (Einsatz) zu I-4 festgehalten");
    expect(second.detail).toBe(
      "„Drei Praxen zahlen vorab für die Testphase.“ · Onboarding vereinfachen",
    );
    expect(first.detail).not.toBe(second.detail);
  });

  it("describes todo.plan and builds a before/after field change", () => {
    const event = makeEvent({
      op: "todo.plan",
      entity: "task",
      before: { num: 12, title: "Steuer prüfen", plannedOn: null },
      after: { num: 12, title: "Steuer prüfen", plannedOn: "2026-12-11" },
    });
    const desc = describeHistory(event, emptyLookup);
    expect(desc.text).toContain("Z-12");
    expect(desc.text).toContain("11. Dezember 2026");
    expect(desc.text).toContain("eingeplant");

    const change = fieldChange(event, emptyLookup);
    expect(change).toEqual({
      before: "Kein Tag",
      after: "11. Dezember 2026",
      long: false,
    });
  });

  it("quotes comments, blockers, and run evidence in task panel history", () => {
    const comment = describeTaskEvent(
      makeEvent({
        op: "comment.add",
        entity: "comment",
        after: { body: "Bitte erst nach dem Release.\nDetails folgen." },
      }),
      new Map(),
    );
    expect(comment).toEqual({
      text: "hat kommentiert",
      detail: "„Bitte erst nach dem Release.“",
    });

    const run = describeTaskEvent(
      makeEvent({
        op: "run.finish",
        entity: "agent_run",
        after: { evidence: "42 Tests grün, Migration geprüft" },
      }),
      new Map(),
    );
    expect(run).toEqual({
      text: "hat die Arbeit beendet",
      detail: "„42 Tests grün, Migration geprüft“",
    });

    const blocker = describeTaskEvent(
      makeEvent({
        op: "task.block",
        entity: "task",
        after: { blocker: "Wartet auf Freigabe vom Steuerbüro" },
      }),
      new Map(),
    );
    expect(blocker).toEqual({
      text: "hat blockiert",
      detail: "„Wartet auf Freigabe vom Steuerbüro“",
    });
  });
});
