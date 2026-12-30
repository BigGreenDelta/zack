import { t } from "@zack/i18n";
import { expect, it, describe as suite } from "vitest";
import { describeTaskEvent } from "../tasks/panel/History";
import {
  describe as describeHistory,
  excerpt,
  fieldChange,
  type HistoryEvent,
  historyCredit,
  type Lookup,
  worthShowing,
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
  it("names a finished and a failed chore with its chat", () => {
    const chore = {
      job: "source.file" as const,
      failed: false,
      reason: null,
      tries: 1,
      title: "Kiln talk",
      pages: [],
      retryId: null,
    };
    const say = (failed: boolean) =>
      describeHistory(
        makeEvent({
          op: "chore.done",
          entity: "source",
          entityId: "s1",
          after: {},
          chore: { ...chore, failed },
        }),
        emptyLookup,
        "en",
      );
    expect(say(false).text).toBe("finished a background chore");
    expect(say(false).detail).toContain("Kiln talk");
    expect(say(false).target).toEqual({ to: "saved", id: "s1" });
    expect(say(true).text).toBe("tried a background chore");
  });

  it("links published drafts to the page or task", () => {
    const op = "draft.publish";
    expect(
      describeHistory(
        makeEvent({
          op,
          entity: "doc",
          after: { slug: "plan", title: "Plan" },
        }),
        emptyLookup,
        "en",
      ),
    ).toMatchObject({
      text: expect.stringContaining("published"),
      target: { to: "doc", slug: "plan" },
    });
    expect(
      describeHistory(
        makeEvent({ op, entity: "task", after: { num: 3 } }),
        emptyLookup,
        "en",
      ),
    ).toMatchObject({
      text: expect.stringContaining("published"),
      target: { to: "task", num: 3 },
    });
  });
  it("quotes the first non-empty line and truncates cleanly", () => {
    expect(excerpt("\n\n  Erste Zeile\nZweite Zeile", undefined, "de")).toBe(
      "„Erste Zeile“",
    );
    expect(excerpt("   ", undefined, "de")).toBeUndefined();
    const long = "A".repeat(120);
    const out = excerpt(long, 20, "de");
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
      "de",
    );
    const second = describeHistory(
      makeEvent({
        id: "e2",
        op: "evidence.add",
        entity: "evidence",
        after: {
          ideaId: "idea-1",
          strength: "einsatz",
          text: "Sieben Bühnen bringen ihre Lichtpläne mit.",
        },
      }),
      lookup,
      "de",
    );

    expect(first.text).toBe("hat einen Beleg (Meinung) zu I-4 festgehalten");
    expect(first.detail).toBe(
      "6,8 % · „Kunden brechen im dritten Schritt ab.“ · Onboarding vereinfachen",
    );
    expect(first.target).toEqual({ to: "idea", num: 4 });

    expect(second.text).toBe("hat einen Beleg (Einsatz) zu I-4 festgehalten");
    expect(second.detail).toBe(
      "„Sieben Bühnen bringen ihre Lichtpläne mit.“ · Onboarding vereinfachen",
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
    const desc = describeHistory(event, emptyLookup, "de");
    expect(desc.text).toContain("Z-12");
    expect(desc.text).toContain("11. Dezember 2026");
    expect(desc.text).toContain("eingeplant");

    const change = fieldChange(event, emptyLookup, "de");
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
      "de",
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
      "de",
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
      "de",
    );
    expect(blocker).toEqual({
      text: "hat blockiert",
      detail: "„Wartet auf Freigabe vom Steuerbüro“",
    });
  });
});

suite("key history", () => {
  const facts = (bundle: string) => ({
    names: ["SPEECH_KEY"],
    bundle,
    to: null,
    until: null,
    action: null,
    granted: [],
    revoked: [],
  });
  const lookup = (me: string): Lookup => ({
    ...emptyLookup,
    me,
    actor: (id) =>
      id === "toni"
        ? ({
            id: "toni",
            kind: "human",
            name: "Toni",
            handle: "toni",
          } as never)
        : undefined,
  });
  const created = (bundle: string) =>
    makeEvent({ op: "key.create", entity: "key_bundle", keys: facts(bundle) });

  it("calls a personal collection yours only when it is the viewer's", () => {
    expect(
      describeHistory(created("personal-jonas"), lookup("jonas"), "de").text,
    ).toBe("hat die Sammlung deine eigenen Schlüssel angelegt");
    expect(
      describeHistory(created("personal-toni"), lookup("jonas"), "de").text,
    ).toBe("hat die Sammlung die eigenen Schlüssel von Toni angelegt");
    // A project may be called personal-something; it is no one's own.
    expect(
      describeHistory(created("personal-abteilung"), lookup("jonas"), "de")
        .text,
    ).toBe("hat die Sammlung „personal-abteilung“ angelegt");
  });

  it("names each key with its collection", () => {
    const fetched = (names: string[], bundle: string) =>
      makeEvent({
        op: "key.fetch",
        entity: "key_access",
        keys: { ...facts(bundle), names },
      });
    expect(
      describeHistory(
        fetched(["orchard/DATABASE_URL", "orchard/STRIPE_KEY"], "orchard"),
        lookup("jonas"),
        "de",
      ).text,
    ).toBe("hat DATABASE_URL und STRIPE_KEY aus „orchard“ abgerufen");
    expect(
      describeHistory(
        fetched(["orchard/DATABASE_URL", "workshop/DATABASE_URL"], "orchard"),
        lookup("jonas"),
        "de",
      ).text,
    ).toBe(
      "hat DATABASE_URL aus „orchard“ und DATABASE_URL aus „workshop“ abgerufen",
    );
    expect(
      describeHistory(
        fetched(["personal/SPEECH_KEY"], "personal-toni"),
        lookup("jonas"),
        "de",
      ).text,
    ).toBe("hat SPEECH_KEY aus den eigenen Schlüsseln von Toni abgerufen");
    // Events from before collections name the key alone.
    expect(
      describeHistory(fetched(["SPEECH_KEY"], "staging"), lookup("jonas"), "de")
        .text,
    ).toBe("hat SPEECH_KEY abgerufen");
  });
});

suite("meetings in history", () => {
  it("names the task accepted from a meeting, never the meeting", () => {
    const accepted = describeHistory(
      makeEvent({
        op: "meeting.accept",
        entity: "task",
        after: { num: 12, title: "Angebot senden", status: "todo" },
      }),
      emptyLookup,
      "de",
    );
    expect(accepted.text).toBe("hat Z-12 aus einem Meeting angelegt");
    expect(accepted.detail).toBe("Angebot senden");
    expect(
      describeHistory(
        makeEvent({
          op: "meeting.file",
          entity: "meeting",
          after: { title: "Notizen", sharedAt: "2026-12-08T10:00:00Z" },
        }),
        emptyLookup,
        "de",
      ).text,
    ).toBe("hat ein Meeting mit dem Team geteilt");
  });

  it("describes events and field changes in English", () => {
    expect(excerpt("\n\n  First line\nSecond", 96, "en")).toBe("“First line”");
    const plan = makeEvent({
      op: "todo.plan",
      entity: "task",
      before: { num: 12, title: "Review tax", plannedOn: null },
      after: { num: 12, title: "Review tax", plannedOn: "2026-12-11" },
    });
    expect(describeHistory(plan, emptyLookup, "en").text).toBe(
      "scheduled Z-12 for 11 December 2026",
    );
    expect(fieldChange(plan, emptyLookup, "en")).toEqual({
      before: "No day",
      after: "11 December 2026",
      long: false,
    });
    expect(
      describeHistory(
        makeEvent({
          op: "area.set",
          entity: "workspace_area",
          after: { area: "time", enabled: true },
        }),
        emptyLookup,
        "en",
      ).text,
    ).toBe("turned on Time");
  });
});

it("marks an automatic hostname release as unverified in history", () => {
  const keys = {
    names: ["fern/KEY"],
    bundle: "fern",
    to: "actor-1",
    handle: "scout",
    machine: "fern-box",
    installation: false,
    until: "2026-12-08T10:05:00.000Z",
    action: null,
    granted: [],
    revoked: [],
  };
  expect(
    describeHistory(
      makeEvent({ op: "key.request", entity: "key_lease", keys }),
      emptyLookup,
      "en",
    ).detail,
  ).toContain("fern-box (agent-reported, unverified)");
  const named = {
    ...keys,
    machine: "Codex on maple",
    named: true,
    action: "extend",
    originId: "previous",
    installation: true,
  };
  expect(
    describeHistory(
      makeEvent({ op: "key.extend", entity: "key_lease", keys: named }),
      emptyLookup,
      "de",
    ).text,
  ).toContain(named.machine);
});

suite("history rows a person can use", () => {
  const event = (overrides: Partial<HistoryEvent>) =>
    makeEvent({ actorKind: "human", via: "ui", ...overrides });

  it("names what was added, changed or removed instead of 'something'", () => {
    const row = { name: "Töpferei Flockentakt" };
    const say = (before: object | null, after: object | null) =>
      describeHistory(
        event({
          op: "client.update",
          entity: "client",
          before: before as HistoryEvent["before"],
          after: after as HistoryEvent["after"],
        }),
        emptyLookup,
        "de",
      );
    expect(say(null, row)).toMatchObject({
      text: "hat einen Kunden angelegt",
      detail: "Töpferei Flockentakt",
    });
    expect(say(row, { ...row, note: "neu" }).text).toBe(
      "hat einen Kunden geändert",
    );
    expect(say(row, null).text).toBe("hat einen Kunden entfernt");
  });

  it("says which task's summary changed", () => {
    expect(
      describeHistory(
        event({
          op: "task.stand",
          entity: "task",
          before: { num: 12 },
          after: { num: 12, title: "Steuer prüfen" },
        }),
        emptyLookup,
        "en",
      ),
    ).toMatchObject({
      text: "updated the summary of Z-12",
      detail: "Steuer prüfen",
      target: { to: "task", num: 12 },
    });
  });

  it("leaves out bookkeeping and keeps what a person did", () => {
    const shown = (
      op: string,
      entity: HistoryEvent["entity"],
      before = false,
    ) =>
      worthShowing(
        event({ op, entity, before: before ? {} : null, after: {} }),
      );
    expect(shown("sweep", "inbox_item")).toBe(false);
    expect(shown("sweep", "time_runaway_alert")).toBe(false);
    expect(shown("source.ingest", "source", true)).toBe(false);
    expect(shown("sweep", "task", true)).toBe(true);
    expect(shown("source.ingest", "source")).toBe(true);
    expect(shown("inbox.clear", "inbox_item", true)).toBe(true);
    expect(shown("time.add", "time_entry")).toBe(true);
  });
});

it("names a listener only for delegated background suggestions", () => {
  const event = makeEvent({
    op: "doc.upkeep",
    via: "system",
    entity: "doc_suggestion",
    after: { authorId: "ai" },
  });
  expect(historyCredit(event, "en")).toBe("Zack AI with @scout");
  expect(historyCredit(event, "de")).toBe("Zack AI mit @scout");
  expect(historyCredit({ ...event, actorId: "ai" }, "en")).toBeUndefined();
  expect(historyCredit({ ...event, op: "doc.update" }, "en")).toBeUndefined();
});

it.each(["en", "de"] as const)(
  "describes the personal sign-in name verbatim in %s",
  (language) => {
    const event = makeEvent({
      entity: "agent_connection",
      op: "connection.update",
      before: { signInName: null },
      after: { signInName: "Codex on maple" },
    });
    expect(describeHistory(event, emptyLookup, language).text).toContain(
      "Codex on maple",
    );
  },
);

it.each(["en", "de", "ru"] as const)(
  "says in %s whether the expiry of tasks was turned off or on",
  (language) => {
    const said = (never: boolean) =>
      describeHistory(
        makeEvent({
          entity: "workspace_settings",
          op: "task.expiry",
          before: { tasksNeverExpire: !never },
          after: { tasksNeverExpire: never },
        }),
        emptyLookup,
        language,
      ).text;
    expect(said(true)).toBe(t(language, "taskExpiry.historyOff"));
    expect(said(false)).toBe(t(language, "taskExpiry.historyOn"));
  },
);
