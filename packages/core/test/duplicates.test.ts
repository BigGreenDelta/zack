import { and, eq, inArray, sql } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import { waitingCards } from "../src/inbox-cards.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";
import { differentLabels, workThresholds } from "../src/similar.ts";

const start = new Date("2026-12-08T09:00:00Z");
let database: Awaited<ReturnType<typeof createTestDb>>;
let nela: Actor;
let jonas: Actor;
let takt: Actor;
const context = (actor: Actor, now = start): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now,
  tz: "Europe/Berlin",
});
const as = (actor: Actor) => (name: string, input: unknown) =>
  // biome-ignore lint/suspicious/noExplicitAny: the operation name picks the input type
  callOp(context(actor), name as any, input as any) as Promise<any>;

beforeAll(async () => {
  database = await createTestDb();
  const users = await database.db
    .insert(schema.user)
    .values([
      { id: "nela", name: "Nela Flock", email: "nela@example.test" },
      { id: "jonas", name: "Jonas Weber", email: "jonas@example.test" },
    ])
    .returning();
  nela = await provisionActor(database.db, users[0]);
  jonas = await provisionActor(database.db, users[1]);
  await as(nela)("agent.create", { handle: "takt", name: "Takt" });
  [takt] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "takt"));
  for (const name of ["Flockenwinkel", "Papierstern", "Nordlicht"])
    await as(nela)("project.create", { name, tier: "firma" });
}, 30_000);
afterAll(async () => {
  await database?.close();
});

/** What the duplicate checks compare: pg_trgm on lower-cased text. */
async function similarity(a: string, b: string) {
  const { rows } = await database.db.execute<{ score: number }>(
    sql`select similarity(lower(${a}), lower(${b})) as score`,
  );
  return Number(rows[0].score);
}

describe("trigram similarity", () => {
  it("separates reworded twins from other steps at 0.6", async () => {
    expect(
      await similarity(
        "Musterkarten-Fotos in Papierstern ablegen",
        "Fotos der Musterkarten im Papierstern ablegen",
      ),
    ).toBeCloseTo(0.822, 3);
    expect(await similarity("Jour fixe", "Jour-fixe")).toBe(1);
    const twins = [
      ["Exportdatum falsch formatiert", "Datum im Export falsch formatiert"],
      [
        "Rechnungsvorlage Flockenwinkel fertig machen",
        "Rechnungsvorlage für Flockenwinkel fertigstellen",
      ],
      [
        "Nordlicht anrufen wegen Zahlungsweise",
        "Nordlicht zur Zahlungsweise anrufen",
      ],
      ["Ticket-Format prüfen", "Ticket-Exportformat prüfen"],
    ];
    for (const [a, b] of twins)
      expect(await similarity(a, b), `${a} / ${b}`).toBeGreaterThanOrEqual(
        workThresholds.title,
      );
    const different = [
      [
        "Angebot für Flockenwinkel schreiben",
        "Rechnung an Flockenwinkel schicken",
      ],
      ["Angebot Flockenwinkel schicken", "Angebot Flockenwinkel nachfassen"],
      [
        "Termin mit Flockenwinkel vereinbaren",
        "Termin mit Flockenwinkel absagen",
      ],
      [
        "Musterkarten an Flockenwinkel verschicken",
        "Musterkarten für Flockenwinkel drucken",
      ],
    ];
    for (const [a, b] of different)
      expect(await similarity(a, b), `${a} / ${b}`).toBeLessThan(
        workThresholds.title,
      );
  });
});

describe("an agent looks before it creates a task", () => {
  it("reports a similar date without merging the tasks", async () => {
    const first = await as(nela)("task.create", {
      title: "Abnahmeprotokoll für Termin am 09.12.2026",
      project: "papierstern",
    });
    await expect(
      as(takt)("task.create", {
        title: "Abnahmeprotokoll für Termin am 9.12.2026",
        project: "papierstern",
        assignee: "nela",
        confirmed: true,
      }),
    ).resolves.toMatchObject({
      similar: [expect.objectContaining({ num: first.num })],
    });
    expect(differentLabels("Protokoll 03", "Protokoll 3")).toBe(false);
    expect(differentLabels("Protokoll 3", "Protokoll 4")).toBe(true);
  });

  it("does not let its own record stand in for the confirmed task its person asked for", async () => {
    const note = await as(takt)("task.create", {
      title: "Druckfreigabe für Papierstern einholen",
      project: "papierstern",
    });
    expect(note.status).toBe("draft");
    const asked = await as(takt)("task.create", {
      title: "Druckfreigabe für Papierstern einholen",
      project: "papierstern",
      assignee: "nela",
      confirmed: true,
    });
    expect(asked).toMatchObject({ status: "todo" });
    expect(asked.num).not.toBe(note.num);
    // Nor is its own record refused by a person's open task.
    const work = await as(nela)("task.create", {
      title: "Farbproben für Papierstern bestellen",
      project: "papierstern",
    });
    const own = await as(takt)("task.create", {
      title: "Farbproben für den Papierstern bestellen",
      project: "papierstern",
    });
    expect(own).toMatchObject({ status: "draft" });
    expect(own.num).not.toBe(work.num);
    // Similarity evidence stays within records.
    await expect(
      as(takt)("task.create", {
        title: "Farbproben fürs Papierstern bestellen",
        project: "papierstern",
      }),
    ).resolves.toMatchObject({
      similar: [expect.objectContaining({ num: own.num })],
    });
  });

  it("returns similar work with status and owner, and only reuses an exact twin", async () => {
    const existing = await as(nela)("task.create", {
      title: "Musterkarten-Fotos in Papierstern ablegen",
      project: "papierstern",
      assignee: "jonas",
    });
    const input = {
      title: "Fotos der Musterkarten im Papierstern ablegen",
      project: "papierstern",
      assignee: "nela",
      confirmed: true,
    };
    const created = await as(takt)("task.create", input);
    expect(created.num).not.toBe(existing.num);
    expect(created.similar).toContainEqual(
      expect.objectContaining({
        num: existing.num,
        title: existing.title,
        status: "todo",
        assignee: "jonas",
      }),
    );
    await expect(
      as(takt)("task.create", {
        ...input,
        title: `${input.title}!`,
        notDuplicateOf: [created.num],
      }),
    ).resolves.toMatchObject({
      duplicate: true,
      num: created.num,
    });
    const elsewhere = await as(takt)("task.create", {
      ...input,
      project: undefined,
      notDuplicateOf: [`Z-${existing.num}`],
    });
    expect(elsewhere.num).not.toBe(created.num);
    expect(elsewhere.similar).toContainEqual(
      expect.objectContaining({ num: existing.num }),
    );
  });

  it("files distinct commitments with the same meeting citation", async () => {
    const body =
      "Zusage aus dem Jour fixe Flockenwinkel am 2026-12-09 (Notizen von Nela).";
    const create = (title: string, assignee = "nela") =>
      as(takt)("task.create", {
        title,
        body,
        assignee,
        confirmed: true,
        project: "flockenwinkel",
      });
    await expect(
      create("Angebot an Flockenwinkel schicken (bis Freitag 11.12.)"),
    ).resolves.toHaveProperty("num");
    const call = await create("Nordlicht anrufen");
    await expect(create("CSV-Export bauen", "takt")).resolves.toHaveProperty(
      "num",
    );
    const followUp = await create("Nordlicht nochmal anrufen");
    expect(followUp.similar).toContainEqual(
      expect.objectContaining({ num: call.num }),
    );
  });

  it("separates commitments that cite the same meeting in different sentences", async () => {
    const create = (title: string, body: string) =>
      as(takt)("task.create", {
        title,
        body,
        assignee: "nela",
        confirmed: true,
        project: "nordlicht",
      });
    const offer = await create(
      "Angebot an Flockenwinkel schicken",
      "Zusage von Nela im Jour fixe 2026-12-09: Angebot bis Freitag an Flockenwinkel.",
    );
    const call = create(
      "Nordlicht anrufen",
      "Zusage von Nela im Jour fixe 2026-12-09 (Flockenwinkel). Anlass laut Notizen nicht festgehalten.",
    );
    await expect(call).resolves.not.toMatchObject({ num: offer.num });
    await expect(
      create(
        "CSV-Export für die Musterkarten bauen",
        "Im Jour fixe 2026-12-09 zugesagt: @takt baut den CSV-Export. Ansatz im Repo (export.ts, export.test.ts, musterkarten.json). Zusammenhang mit der DATEV-Format-Prüfung durch Jonas klären.",
      ),
    ).resolves.toHaveProperty("num");
  });

  it("separates the work from a shared multi-sentence block quote", async () => {
    const quote =
      "> We discussed the test harness. The fixture has three old sample rows. The synthetic rows are available until Friday.";
    const project = "nordlicht";
    const assignee = "nela";
    const offer = (title: string, work: string) =>
      as(takt)("task.create", {
        title,
        body: `${work}\n${quote}`,
        project,
        assignee,
        confirmed: true,
      });
    await expect(
      offer("Test CSV parsing", "Check quoting on import."),
    ).resolves.toHaveProperty("num");
    await expect(
      offer("Check PDF layout", "Verify page margins."),
    ).resolves.toHaveProperty("num");
  });

  it("returns evidence for a similar body", async () => {
    const existing = await as(nela)("task.create", {
      title: "PDF-Musterkarten",
      body: "Warum: Flockenwinkel will ab Januar nur noch PDF-Musterkarten.\nWas fehlt: Export der Karten als PDF.\nNächster Schritt: PDF-Vorlage bauen.\n> Quelle: Jour fixe vom 9. Dezember.",
      project: "flockenwinkel",
    });
    await expect(
      as(takt)("task.create", {
        title: "Umstellung auf PDF",
        body: "Warum: Ab Januar will Flockenwinkel die Musterkarten nur als PDF.\nWas fehlt: PDF-Export der Karten.\nNächster Schritt: Vorlage für PDF bauen.\n> Quelle: Jour fixe vom 9. Dezember.",
        project: "flockenwinkel",
        assignee: "nela",
        confirmed: true,
      }),
    ).resolves.toMatchObject({
      similar: expect.arrayContaining([
        expect.objectContaining({ num: existing.num }),
      ]),
    });
  });

  it("files two different tasks about the same customer", async () => {
    await as(nela)("task.create", {
      title: "Angebot für Flockenwinkel schreiben",
      body: "Warum: Flockenwinkel fragt nach Preisen für 500 Karten.\nWas fehlt: Staffelpreise.\nNächster Schritt: Angebot schicken.",
      project: "flockenwinkel",
    });
    const other = await as(takt)("task.create", {
      title: "Rechnung an Flockenwinkel schicken",
      body: "Warum: Die Novemberlieferung ist raus.\nWas fehlt: die Rechnung.\nNächster Schritt: Rechnung aus der Vorlage erstellen.",
      project: "flockenwinkel",
    });
    expect(other).not.toHaveProperty("similar");
    expect(other.status).toBe("draft");
  });

  it("never stops a person, who sees what looks similar", async () => {
    const mine = await as(jonas)("task.create", {
      title: "Fotos der Musterkarten in den Papierstern legen",
      project: "papierstern",
    });
    expect(mine.status).toBe("todo");
    expect(mine.similar).toContainEqual(
      expect.objectContaining({
        title: "Musterkarten-Fotos in Papierstern ablegen",
        status: "todo",
        assignee: "jonas",
        project: "papierstern",
      }),
    );
  });
});

describe("an agent looks before it records a timeline entry", () => {
  it("does not count the entry Zack writes when a task closes", async () => {
    const task = await as(nela)("task.create", {
      title: "Abnahme der Nordlicht-Website",
      project: "nordlicht",
    });
    await as(nela)("task.status", {
      id: task.num,
      status: "done",
      note: "Abgenommen im Termin.",
    });
    const meeting = await as(takt)("timeline.add", {
      project: "nordlicht",
      title: "Abnahme der Nordlicht-Website",
      kind: "meeting",
      body: "Kunde hat abgenommen; Rechnung geht am Freitag raus.",
    });
    expect(meeting).toMatchObject({ kind: "meeting" });
    expect(meeting).not.toHaveProperty("similar");
  });

  it("is refused the same event on the same project and day, not on another day", async () => {
    const first = await as(nela)("timeline.add", {
      project: "flockenwinkel",
      title: "Jour fixe",
      kind: "meeting",
      at: "2026-12-08T08:00:00Z",
    });
    await expect(
      as(takt)("timeline.add", {
        project: "flockenwinkel",
        title: "Jour-fixe",
        kind: "meeting",
        body: "Entschieden: Musterkarten ab Januar nur als PDF.",
      }),
    ).rejects.toMatchObject({
      code: "conflict",
      message:
        '"Jour fixe" (meeting, @nela) is already on the flockenwinkel timeline for 2026-12-08. Nothing added.',
      hint: `Put what is new into the task or page it concerns. If yours is a different event, add it again with notDuplicateOf: ["${first.id}"].`,
    });
    const nextWeek = await as(takt)("timeline.add", {
      project: "flockenwinkel",
      title: "Jour fixe",
      kind: "meeting",
      at: "2026-12-15T08:00:00Z",
    });
    expect(nextWeek.id).not.toBe(first.id);
    const elsewhere = await as(takt)("timeline.add", {
      project: "papierstern",
      title: "Jour fixe",
      kind: "meeting",
    });
    expect(elsewhere.id).not.toBe(first.id);
    const named = await as(takt)("timeline.add", {
      project: "flockenwinkel",
      title: "Jour fixe",
      kind: "meeting",
      notDuplicateOf: [first.id],
    });
    expect(named.id).not.toBe(first.id);
    // A person is never stopped and sees what is already there.
    const person = await as(jonas)("timeline.add", {
      project: "flockenwinkel",
      title: "Jour Fixe",
      kind: "note",
    });
    expect(person.similar.map(({ id }: { id: string }) => id)).toContain(
      first.id,
    );
  });

  it("finds timeline entries with search", async () => {
    await as(nela)("timeline.add", {
      project: "nordlicht",
      title: "Telefonat Zahlungsweise",
      body: "Nordlicht zahlt nur per Rechnung, nie per Lastschrift.",
      kind: "call",
    });
    const { timeline } = await as(takt)("search", { query: "Lastschrift" });
    expect(timeline).toEqual([
      expect.objectContaining({
        title: "Telefonat Zahlungsweise",
        kind: "call",
        project: "nordlicht",
      }),
    ]);
  });
});

describe("timeline entries in search", () => {
  it("finds an entry on no project and hides a dormant project's until asked", async () => {
    // Extraction files an entry on no project when the meeting names none.
    await database.db.insert(schema.timelineEntry).values({
      title: "Gespräch Bürogemeinschaft",
      body: "Die Bürogemeinschaft teilt sich künftig den Laminierer.",
      kind: "call",
      at: start.toISOString(),
      actorId: nela.id,
    });
    await as(nela)("project.create", { name: "Schlummerhaus", tier: "firma" });
    await as(nela)("timeline.add", {
      project: "schlummerhaus",
      title: "Notiz Laminierer",
      body: "Der Laminierer bleibt im Lager.",
      kind: "note",
    });
    await database.db
      .update(schema.project)
      .set({ dormantAt: start.toISOString() })
      .where(eq(schema.project.slug, "schlummerhaus"));
    const { timeline } = await as(takt)("search", { query: "Laminierer" });
    expect(timeline).toEqual([
      expect.objectContaining({
        title: "Gespräch Bürogemeinschaft",
        project: null,
      }),
    ]);
    const all = await as(takt)("search", {
      query: "Laminierer",
      includeArchived: true,
    });
    expect(
      all.timeline.map(({ title }: { title: string }) => title).sort(),
    ).toEqual(["Gespräch Bürogemeinschaft", "Notiz Laminierer"]);
  });
});

describe("what one agent may leave waiting for one person", () => {
  const items = [
    "Lieferantenliste aktualisieren",
    "Messestand für März reservieren",
    "Steuerberater wegen Umsatzsteuer kontaktieren",
    "Newsletter-Entwurf korrigieren",
    "Kaffeemaschine entkalken lassen",
    "Domainverlängerung bezahlen",
    "Druckerei nach Papiermustern fragen",
    "Urlaubsplanung Januar abstimmen",
    "Server-Backup testen",
    "Visitenkarten nachbestellen",
    "Praktikumsstelle ausschreiben",
    "Reisekosten November abrechnen",
    "Versandkartons bestellen",
    "Impressum prüfen",
    "Fotoshooting buchen",
    "Bankkonto Zugang erneuern",
    "Mietvertrag Lager kündigen",
    "Präsentation für Kickoff gestalten",
    "Kundenumfrage auswerten",
    "Lizenz für Schriftart kaufen",
    "Glasfaseranschluss beantragen",
    "Weihnachtsgrüße verschicken",
    "Archivordner digitalisieren",
    "Feuerlöscher warten lassen",
    "Social-Media-Kalender füllen",
  ];

  const draftLimit = 10;
  const setLimit = (person: Actor, agent: string, draftLimit: number | null) =>
    callOp({ ...context(person), via: "ui" }, "agent.profile", {
      agent,
      draftLimit,
    });

  it("reserves draft limits for the signed-in person and workspace owner", async () => {
    await as(jonas)("agent.create", { handle: "scribe" });
    const input = { agent: "scribe", draftLimit: 5 };
    await expect(as(jonas)("agent.profile", input)).rejects.toMatchObject({
      code: "forbidden",
    });
    await expect(setLimit(takt, "scribe", 1)).rejects.toMatchObject({
      code: "forbidden",
    });
    await expect(setLimit(jonas, takt.handle, 1)).rejects.toThrow();
    for (const invalid of [0, 1.5, 1001])
      await expect(setLimit(jonas, "scribe", invalid)).rejects.toThrow();
    await setLimit(jonas, "scribe", 1000);
    expect(
      await as(jonas)("agent.profile", { agent: "scribe", questions: "own" }),
    ).toMatchObject({ draftLimit: 1000 });
    expect(await setLimit(nela, "scribe", 1)).toMatchObject({
      questions: "own",
      draftLimit: 1,
    });
    expect(await setLimit(jonas, "scribe", null)).not.toHaveProperty(
      "draftLimit",
    );
  });

  it("defaults to unlimited unassigned drafts and applies a lower limit immediately", async () => {
    await as(nela)("agent.create", { handle: "collector" });
    const [collector] = await database.db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, "collector"));
    const create = (n: number) =>
      as(collector)("task.create", { title: `Finding ${n}`, assignee: null });
    for (let n = 1; n <= 11; n++)
      expect((await create(n)).status).toBe("draft");
    await setLimit(nela, "collector", 5);
    await expect(create(12)).rejects.toMatchObject({
      message:
        "@nela already has 11 open drafts from you, above your limit of 5 on the Agents page. Nothing created.",
    });
    await setLimit(nela, "collector", null);
    expect((await create(12)).status).toBe("draft");
  });

  it("leaves at most 10 drafts; the rest is refused with where it belongs, and confirmed work still lands", async () => {
    await setLimit(nela, takt.handle, draftLimit);
    const refused: { message: string; hint?: string }[] = [];
    const drafts: number[] = [];
    for (const title of items) {
      const result = await as(takt)("task.create", {
        title,
        assignee: "nela",
      }).catch((error) => {
        refused.push(error);
        return undefined;
      });
      if (result) drafts.push(result.num);
    }
    expect(drafts).toHaveLength(draftLimit);
    expect(refused).toHaveLength(items.length - draftLimit);
    for (const error of refused)
      expect(error).toMatchObject({
        code: "conflict",
        message:
          "@nela already has 10 open drafts from you, the limit set for you on the Agents page. Nothing created.",
        hint: "Put further items where they belong instead: what was decided into the meeting entry on the project timeline, facts into the page they concern, your own work into your own task. Or wait until @nela has looked at the drafts.",
      });
    const waiting = await database.db
      .select()
      .from(schema.task)
      .where(
        and(
          eq(schema.task.creatorId, takt.id),
          eq(schema.task.assigneeId, nela.id),
          eq(schema.task.status, "draft"),
        ),
      );
    expect(waiting).toHaveLength(draftLimit);

    // Work Nela asked for is no draft: it lands open in her list.
    const confirmed = [
      "Angebot an Papierstern bis Freitag schicken",
      "Nordlicht wegen Lastschrift zurückrufen",
      "Kalender für das erste Quartal blocken",
    ];
    for (const title of confirmed)
      await as(takt)("task.create", {
        title,
        assignee: "nela",
        confirmed: true,
      });
    const list = await as(nela)("task.list", { mine: true });
    for (const title of confirmed)
      expect(list).toContainEqual(
        expect.objectContaining({ title, status: "todo" }),
      );

    // Another person's pile is counted on its own, and a person is never limited.
    const forJonas = await as(takt)("task.create", {
      title: "Bürostühle für das Team vergleichen",
      assignee: "jonas",
    });
    expect(forJonas.status).toBe("draft");

    // Once Nela answers one, there is room for one more.
    await as(nela)("task.approve", { id: drafts[0] });
    const after = await as(takt)("task.create", {
      title: items[draftLimit],
      assignee: "nela",
    });
    expect(after.status).toBe("draft");
    await expect(
      as(takt)("task.create", {
        title: items[draftLimit + 1],
        assignee: "nela",
      }),
    ).rejects.toMatchObject({ code: "conflict" });
  });

  it("files ten of a 25-item import without a source and names the other fifteen", async () => {
    await as(jonas)("agent.create", { handle: "sammler", name: "Sammler" });
    await setLimit(jonas, "sammler", draftLimit);
    const [sammler] = await database.db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, "sammler"));
    // Jonas approves every task first, so each draft waits for him.
    await as(jonas)("agent.autonomy", { preset: "approval" });
    const tasks = Array.from({ length: 25 }, (_, i) => ({
      title: `Messepunkt ${i + 1} klären`,
    }));
    const filed = await as(sammler)("doc.import", { label: "Messe", tasks });
    await as(jonas)("agent.autonomy", { preset: "safe" });
    expect(filed.tasks).toHaveLength(draftLimit);
    expect(filed.stats.heldBackTasks).toBe(15);
    expect(filed.heldBack).toBe(
      `15 not filed as drafts: @jonas reached this agent's limit of ${draftLimit} open drafts on the Agents page. Not filed: ${tasks
        .slice(draftLimit)
        .map(({ title }) => title)
        .join("; ")}.`,
    );
  });

  it("files all 25 promises of a conversation on one card, and nothing of it twice", async () => {
    await as(jonas)("agent.create", { handle: "zuhoerer", name: "Zuhörer" });
    const [zuhoerer] = await database.db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, "zuhoerer"));
    const source = await as(zuhoerer)("source.ingest", {
      kind: "transcript",
      title: "Messeplanung lang",
      text: "Fünfundzwanzig Punkte für die Messe.",
      extract: "agent",
    });
    const tasks = Array.from({ length: 25 }, (_, i) => ({
      title: `Messezusage ${i + 1} halten`,
    }));
    const importAll = () =>
      as(zuhoerer)("doc.import", {
        label: "Messeplanung lang",
        sourceId: source.id,
        tasks,
      });
    const card = async () =>
      waitingCards(await callOp(context(jonas), "inbox.list", {})).filter(
        ({ rows }) => rows.some((row) => row.sourceId),
      );

    // The agent's own proposal under Notiert does not stand for the promise.
    await as(zuhoerer)("task.create", {
      title: "Messezusage 1 halten",
      assignee: "jonas",
    });
    const first = await importAll();
    expect(first.tasks).toHaveLength(25);
    expect(first).not.toHaveProperty("heldBack");
    const [one, ...others] = await card();
    expect(others).toEqual([]);
    expect(one.key).toBe(`burst:source:${source.id}`);
    expect(one.rows).toHaveLength(25);
    expect(one.rows[0]).toMatchObject({ sourceTitle: "Messeplanung lang" });

    // Jonas takes one, which is then on his own plan, and drops another.
    await expect(
      as(jonas)("task.approve", { id: first.tasks[0] }),
    ).resolves.toMatchObject({ status: "todo", assigneeId: jonas.id });
    await as(jonas)("task.reject", { id: first.tasks[1] });
    const again = await importAll();
    expect(again.tasks).toEqual([]);
    expect(again.alreadyThere).toHaveLength(25);
    expect((await card()).map(({ rows }) => rows.length)).toEqual([23]);

    // All answered: the same conversation read once more asks nothing again.
    for (const num of first.tasks.slice(2))
      await as(jonas)("task.reject", { id: num });
    expect(await card()).toEqual([]);
    expect((await importAll()).tasks).toEqual([]);
    expect(await card()).toEqual([]);

    // An import taken back was never filed: it can be sent again.
    const extra = () =>
      as(zuhoerer)("doc.import", {
        label: "Nachtrag",
        sourceId: source.id,
        tasks: [{ title: "Messestand abbauen" }],
      });
    const { importId } = await extra();
    const [event] = await database.db
      .select({ id: schema.event.id })
      .from(schema.event)
      .where(
        and(
          eq(schema.event.op, "doc.import"),
          eq(schema.event.entityId, importId),
        ),
      );
    await as(nela)("history.revert", { id: event.id });
    expect(await card()).toEqual([]);
    expect((await extra()).tasks).toHaveLength(1);
  });
});

describe("a workspace with many open tasks", () => {
  it("still compares a body with every open task when no project is named", async () => {
    const body =
      "Für die Hausmesse brauchen wir zwei Stehtische, eine Kabeltrommel und Namensschilder für alle Gäste.";
    const old = await as(nela)("task.create", {
      title: "Hausmesse ausstatten",
      body,
    });
    const filler = await database.db
      .insert(schema.task)
      .values(
        Array.from({ length: 600 }, (_, i) => ({
          title: `Füllaufgabe ${i}`,
          status: "todo" as const,
          creatorId: nela.id,
        })),
      )
      .returning({ id: schema.task.id });
    try {
      await expect(
        as(takt)("task.create", {
          title: "Ausstattung für die Gäste besorgen",
          body,
          assignee: "nela",
          confirmed: true,
        }),
      ).resolves.toMatchObject({
        similar: expect.arrayContaining([
          expect.objectContaining({ num: old.num }),
        ]),
      });
    } finally {
      await database.db.delete(schema.task).where(
        inArray(
          schema.task.id,
          filler.map(({ id }) => id),
        ),
      );
    }
  });
});
