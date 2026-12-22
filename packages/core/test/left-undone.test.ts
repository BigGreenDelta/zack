/**
 * Notes, transcripts and decisions that used to stop somewhere without
 * anybody hearing: who hears now, once, and who must not.
 */
import { generateKeyPairSync } from "node:crypto";
import { and, eq, isNull } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { AiUnavailable, problemText } from "../src/ai/run.ts";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type ExtractionResult,
  type Extractor,
  FakeExtractor,
  type OpContext,
  registerGoogleApi,
  schema as s,
} from "../src/index.ts";
import {
  arriveIn,
  type MeetingEnv,
  receiveMeeting,
  systemWrite,
} from "../src/meetings/arrive.ts";
import { GoogleError } from "../src/meetings/google.ts";
import { syncGoogle } from "../src/meetings/sync-google.ts";
import { countWaitingInbox } from "../src/ops/collaboration.ts";
import { comesBy } from "./live-agent.ts";

process.env.BETTER_AUTH_SECRET = "test-secret-for-sealing-connections";
delete process.env.ANTHROPIC_API_KEY;

let database: Awaited<ReturnType<typeof createTestDb>>;
/** Toni owns the workspace and has a working agent; Mara has none; Lea does. */
let toni: Actor;
let mara: Actor;
let lea: Actor;
let takt: Actor;
let leas: Actor;
let now = new Date("2026-12-08T10:00:00Z");
const later = (minutes: number) => {
  now = new Date(+now + minutes * 60_000);
};
const jobs: Promise<void>[] = [];
async function drain() {
  while (jobs.length) await jobs.shift();
}
const as = (actor: Actor, extra: Partial<OpContext> = {}): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now,
  background: (job) => jobs.push(job),
  ...extra,
});
const failing = (error: Error): Extractor => ({
  extract: async () => {
    throw error;
  },
});
const tasksOf = (sourceId: string) =>
  database.db.select().from(s.task).where(eq(s.task.sourceId, sourceId));
const manual = async (agent: Actor) =>
  ((await callOp(as(agent), "prime", {})) as { manual?: string }).manual ?? "";
const pile = async (actor: Actor) => {
  const rows = await callOp(as(actor), "inbox.list", { includeAllKinds: true });
  const waiting = new Set(
    rows.filter((row) => row.role === "blocker").map((row) => row.card),
  );
  // The SQL that selects waiting rows says the same as the role on each row.
  expect(await countWaitingInbox(as(actor))).toBe(waiting.size);
  return rows;
};

beforeAll(async () => {
  database = await createTestDb();
  const { db } = database;
  await db
    .insert(s.workspaceArea)
    .values({ area: "meetings", enabled: true })
    .onConflictDoUpdate({
      target: s.workspaceArea.area,
      set: { enabled: true },
    });
  [toni, mara, lea] = await db
    .insert(s.actor)
    .values(
      ["toni", "mara", "lea"].map((handle, i) => ({
        kind: "human" as const,
        role: i ? ("member" as const) : ("owner" as const),
        name: handle,
        handle,
        inviteEmail: `${handle}@example.test`,
        createdAt: `2026-01-0${i + 1}T00:00:00Z`,
      })),
    )
    .returning();
  // Has a token nobody ever used: it would never see the work.
  const [alt] = await db
    .insert(s.actor)
    .values({ kind: "agent", name: "Alt", handle: "alt", ownerId: mara.id })
    .returning();
  await db.insert(s.apiToken).values({
    actorId: alt.id,
    name: "Unused",
    prefix: "unused",
    tokenHash: "unused",
    createdAt: now.toISOString(),
  });
  [takt, leas] = await db
    .insert(s.actor)
    .values([
      { kind: "agent", name: "Takt", handle: "takt", ownerId: toni.id },
      { kind: "agent", name: "Leas", handle: "leas", ownerId: lea.id },
    ])
    .returning();
  await comesBy(db, takt.id, now);
  await comesBy(db, leas.id, now);
  await db.insert(s.project).values([
    { slug: "ofen", name: "Ofen", tier: "firma" },
    { slug: "glas", name: "Glas", tier: "firma" },
  ]);
}, 30_000);
afterAll(async () => database?.close());

describe("work for whoever has an agent", () => {
  it("gives notes to file to the person's working agent, without one to the person", async () => {
    const intake = async (actor: Actor) => {
      const result = await callOp(as(actor), "source.ingest", {
        kind: "manual",
        title: "Notizen",
        text: "Der Ofen wird im Mai gemauert.",
        extract: "agent",
      });
      return callOp(as(actor), "task.get", {
        id: "intakeTask" in result ? (result.intakeTask ?? 0) : 0,
      });
    };
    expect((await intake(toni)).assignee).toBe("takt");
    const hers = await intake(mara);
    expect(hers.assignee).toBe("mara");
    // A person reads first what they can do with it.
    expect(hers.body).toMatch(/^(Connect an agent|Verbinde)/);
  });

  it("gives a fact check to the agent of the page's person", async () => {
    for (const [person, slug] of [
      [lea, "glasur"],
      [mara, "scherben"],
    ] as const) {
      await callOp(as(person), "doc.create", {
        slug,
        title: slug,
        kind: "entity",
        standMd: "Brennt bei 1240 Grad.",
      });
      await callOp(as(person), "doc.remember", {
        doc: slug,
        text: "Brennt bei 1200 Grad.",
        source: "Z-1",
      });
    }
    await callOp(as(toni, { memoryModel: null }), "doc.upkeep", {
      force: true,
    });
    await drain();
    const checks = await database.db
      .select({ title: s.task.title, assigneeId: s.task.assigneeId })
      .from(s.task)
      .where(eq(s.task.priority, "low"));
    const forPage = (slug: string) =>
      checks.find((task) => task.title.includes(slug))?.assigneeId;
    expect(forPage("glasur")).toBe(leas.id);
    expect(forPage("scherben")).toBe(mara.id);
  });
});

describe("an extraction that fails", () => {
  it("is handed over whatever the cause, wakes the agent, and the task goes when a retry works", async () => {
    const { id } = await callOp(
      as(toni, { extractor: failing(new Error("502 Bad Gateway")) }),
      "source.ingest",
      { kind: "transcript", title: "Weekly", text: "Mara mauert den Ofen." },
    );
    await drain();
    const [task] = await tasksOf(id);
    expect(task).toMatchObject({ assigneeId: takt.id, status: "todo" });
    const signals = await database.db
      .select()
      .from(s.agentSignal)
      .where(eq(s.agentSignal.taskId, task.id));
    expect(signals.map((signal) => [signal.agentId, signal.kind])).toEqual([
      [takt.id, "assignment"],
    ]);
    expect(await manual(takt)).toContain(`Z-${task.num}`);

    await callOp(
      as(toni, { extractor: new FakeExtractor({ tasks: [], timeline: [] }) }),
      "source.retry",
      { id },
    );
    await drain();
    expect((await tasksOf(id)).map((row) => row.status)).toEqual(["trash"]);
    expect(
      await database.db
        .select()
        .from(s.inboxItem)
        .where(
          and(eq(s.inboxItem.taskId, task.id), isNull(s.inboxItem.clearedAt)),
        ),
    ).toEqual([]);
  });

  it("is on the Today of a person without an agent at once, with what helps, until a retry works", async () => {
    const { id } = await callOp(
      as(mara, {
        extractor: failing(new AiUnavailable("outage", problemText.outage)),
        clock: () => now,
      }),
      "source.ingest",
      { kind: "transcript", title: "Ziegelei", text: "Montag." },
    );
    await drain();
    const [task] = await tasksOf(id);
    expect(task).toMatchObject({
      assigneeId: mara.id,
      status: "todo",
      plannedOn: "2026-12-08",
    });
    expect(task.title).toContain("Ziegelei");
    expect(task.body).toMatch(/choose Retry|wähle daneben/);
    expect((await pile(mara)).filter((row) => row.taskId)).toEqual([]);
    await callOp(
      as(mara, { extractor: new FakeExtractor({ tasks: [], timeline: [] }) }),
      "source.retry",
      { id },
    );
    await drain();
    expect((await tasksOf(id)).map((row) => row.status)).toEqual(["trash"]);
  });

  it("stays quiet about a voice note of a person without an agent: its own task says so", async () => {
    const [file] = await database.db
      .insert(s.file)
      .values({
        name: "memo.webm",
        mime: "audio/webm",
        size: 4,
        data: Buffer.from("memo"),
        createdBy: mara.id,
      })
      .returning();
    const before = await callOp(as(mara), "task.list", {});
    await callOp(
      as(mara, {
        transcriber: { transcribe: async () => "Ofen mauern." },
        extractor: failing(new Error("502 Bad Gateway")),
      }),
      "source.voice",
      { fileId: file.id },
    );
    await drain();
    expect((await callOp(as(mara), "task.list", {})).length).toBe(
      before.length + 1,
    );
  });
});

describe("a meeting no model could read", () => {
  const arrival = (owner: Actor, id: string) => ({
    provider: "slack" as const,
    externalId: id,
    title: `Gehaltsrunde ${id}`,
    startedAt: now.toISOString(),
    endedAt: now.toISOString(),
    participants: [{ name: owner.name, email: owner.inviteEmail ?? "" }],
    documents: [
      { name: id, kind: "transcript" as const, text: "Mara mauert den Ofen." },
    ],
    pending: 0,
  });
  const env = (extractor?: Extractor): MeetingEnv => ({
    db: database.db,
    now,
    extractor,
    background: (job) => jobs.push(job),
  });
  const receive = async (owner: Actor, id: string, extractor?: Extractor) => {
    const meeting = await receiveMeeting(env(extractor), arrival(owner, id));
    await drain();
    if (!meeting) throw new Error("dropped");
    return meeting;
  };
  const answer = (id: string, tasks: ExtractionResult["tasks"] = []) => ({
    id,
    decisions: [],
    open: [],
    tasks,
  });

  it("goes to the owner's agent without a card, and nobody else learns of it", async () => {
    const meeting = await receive(toni, "m1");
    expect((await pile(toni)).filter((row) => row.meetingId)).toEqual([]);
    const text = await manual(takt);
    expect(text).toContain(`"${meeting.title}" ${meeting.id}`);
    expect(text).toContain("zack meeting submit");
    const [signal] = await database.db
      .select()
      .from(s.agentSignal)
      .where(
        and(eq(s.agentSignal.agentId, takt.id), isNull(s.agentSignal.taskId)),
      );
    expect(signal.message).toContain(meeting.id);
    expect(signal.message).not.toContain("Gehaltsrunde");
    // Not in a colleague's or their agent's briefing, search, history or tasks.
    for (const other of [lea, leas])
      for (const seen of [
        await callOp(as(other), "prime", { since: "2026-01-01T00:00:00Z" }),
        await callOp(as(other), "search", { query: "Gehaltsrunde" }),
        await callOp(as(other), "history.list", { limit: 100 }),
        await callOp(as(other), "task.list", {}),
      ]) {
        expect(JSON.stringify(seen)).not.toContain("Gehaltsrunde");
        expect(JSON.stringify(seen)).not.toContain(meeting.id);
      }
    await callOp(as(takt), "meeting.submit", answer(meeting.id));
    expect(await manual(takt)).not.toContain(meeting.id);
  });

  it("asks an owner without an agent once, for what helps, until somebody has read it", async () => {
    const cards = async () => (await pile(mara)).filter((row) => row.meetingId);
    const { id } = await receive(mara, "m2");
    // No key: trying again is no use, an agent is.
    expect(await cards()).toMatchObject([
      { meetingId: id, role: "blocker", action: "connect-agent" },
    ]);
    const { sourceId } = await callOp(as(mara), "meeting.get", { id });
    await callOp(
      as(mara, {
        extractor: failing(new AiUnavailable("outage", problemText.outage)),
      }),
      "source.retry",
      { id: sourceId ?? "" },
    );
    // Being read right now: nothing to do.
    expect(await cards()).toEqual([]);
    await drain();
    expect(await cards()).toMatchObject([
      { meetingId: id, role: "blocker", action: "retry" },
    ]);
    // Her first agent finds it in its manual; its answer turns the card over.
    const [neu] = await database.db
      .insert(s.actor)
      .values({ kind: "agent", name: "Neu", handle: "neu", ownerId: mara.id })
      .returning();
    expect(await manual(neu)).toContain(id);
    await callOp(
      as(neu),
      "meeting.submit",
      answer(id, [{ title: "Ofen mauern", evidence: "Mara mauert den Ofen." }]),
    );
    expect(await cards()).toMatchObject([
      { meetingId: id, role: "blocker", action: null, meetingProposals: 1 },
    ]);
  });

  it("tells an app that does not know the card what is asked, and is put away for its owner only", async () => {
    const { id } = await receive(mara, "m4");
    const card = async () =>
      (await pile(mara)).filter((row) => row.meetingId === id);
    const [row] = await card();
    expect(row).toMatchObject({
      kind: "notice",
      card: `meeting:${id}`,
      meta: { meetingTitle: "Gehaltsrunde m4" },
    });
    expect(row.title).toMatch(/m4.*(Connect an agent|Verbinde einen Agent)/);
    await callOp(as(mara), "inbox.clear", { id: row.id, action: "seen" });
    expect(await card()).toEqual([]);
    for (const other of [toni, lea])
      expect(
        JSON.stringify(await callOp(as(other), "history.list", { limit: 100 })),
      ).not.toContain("Gehaltsrunde m4");
  });

  it("keeps the card's proposals when a later document cannot be read, and asks after them", async () => {
    const card = async () =>
      (await pile(mara)).filter((row) => row.meetingId === id);
    const { id } = await receive(
      mara,
      "m3",
      new FakeExtractor({
        tasks: [{ title: "Ton holen", evidence: "Mara mauert den Ofen." }],
        timeline: [],
      }),
    );
    const late = arrival(mara, "m3");
    late.documents.push({
      name: "m3-notes",
      kind: "transcript",
      text: "Nachtrag: im Mai.",
    });
    await receiveMeeting(env(), late);
    await drain();
    expect(await card()).toMatchObject([
      { meetingState: "agent", meetingProposals: 1, role: "blocker" },
    ]);
    const { proposals } = await callOp(as(mara), "meeting.get", { id });
    await callOp(as(mara), "meeting.discard", {
      id,
      proposals: proposals.map((row) => row.id),
    });
    expect(await card()).toMatchObject([
      { action: "connect-agent", meetingProposals: 0, role: "blocker" },
    ]);
  });
});

describe("Google Meet stops", () => {
  let error: Error | undefined;
  const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const connect = () =>
    callOp(as(toni), "meeting.connect", {
      provider: "google",
      admin: "toni@example.test",
      serviceAccountKey: JSON.stringify({
        type: "service_account",
        client_email: "zack@example.test",
        client_id: "1",
        private_key: privateKey
          .export({ type: "pkcs8", format: "pem" })
          .toString(),
      }),
    });
  const sync = () => syncGoogle({ db: database.db, now });
  const cards = async (actor = toni) =>
    (await pile(actor)).filter((row) => row.action === "reconnect");

  beforeAll(async () => {
    registerGoogleApi(
      () =>
        ({
          users: async () => {
            if (error) throw error;
            return [];
          },
        }) as unknown as ReturnType<
          NonNullable<Parameters<typeof registerGoogleApi>[0]>
        >,
    );
    await connect();
    await drain();
  });
  afterAll(() => registerGoogleApi(undefined));

  it("tells the person who can reconnect it once per outage, and takes the card back", async () => {
    error = new GoogleError(400, "invalid_grant");
    await sync();
    // One refusal can be a hiccup.
    expect(await cards()).toEqual([]);
    later(2);
    await sync();
    expect(await cards()).toMatchObject([{ kind: "notice", role: "blocker" }]);
    expect((await cards())[0].title).toContain("Google Meet");
    expect(await cards(mara)).toEqual([]);
    later(2);
    await sync();
    const [card, ...more] = await cards();
    expect(more).toEqual([]);
    // Put away, the same outage does not ask again.
    await callOp(as(toni), "inbox.clear", { id: card.id, action: "read" });
    later(2);
    await sync();
    expect(await cards()).toEqual([]);
    error = undefined;
    await sync();
    // A new outage is a new card; it goes by itself once Google works.
    error = new GoogleError(403, "PERMISSION_DENIED");
    await sync();
    later(2);
    await sync();
    expect(await cards()).toHaveLength(1);
    error = undefined;
    later(2);
    await sync();
    expect(await cards()).toEqual([]);
  });

  it("waits a day before it calls a passing failure one, and forgets it on a disconnect", async () => {
    error = new GoogleError(503, "UNAVAILABLE");
    await sync();
    later(23 * 60);
    await sync();
    expect(await cards()).toEqual([]);
    later(2 * 60);
    await sync();
    expect(await cards()).toHaveLength(1);
    // The AI's own notice stays a card of its own.
    const { noticeOwners } = await import("../src/ai/notice.ts");
    await noticeOwners(database.db, "Das Budget ist knapp.", now);
    expect((await cards())[0].title).not.toContain("Budget");
    await callOp(as(toni), "meeting.disconnect", { provider: "google" });
    expect(await cards()).toEqual([]);
  });

  it("asks whoever connected it last for the key when the stored one can no longer be read", async () => {
    error = undefined;
    await database.db.update(s.meetingConnection).set({ createdBy: mara.id });
    await connect();
    await drain();
    const [{ createdBy }] = await database.db
      .select()
      .from(s.meetingConnection);
    expect(createdBy).toBe(toni.id);
    const secret = process.env.BETTER_AUTH_SECRET;
    process.env.BETTER_AUTH_SECRET = "another-secret-after-a-rotation";
    try {
      await sync();
      later(2);
      await sync();
      expect(await cards()).toHaveLength(1);
    } finally {
      process.env.BETTER_AUTH_SECRET = secret;
    }
    later(2);
    await sync();
    expect(await cards()).toEqual([]);
  });
});

describe("notes an agent stored to file itself", () => {
  const store = async (title: string) =>
    (
      await callOp(as(takt), "source.ingest", {
        kind: "manual",
        title,
        text: "Der Ofen wird im Mai gemauert.",
        extract: "agent",
      })
    ).id;

  it("are in its next manual until they are filed or found empty", async () => {
    const cited = await store("Ofenplan");
    const empty = await store("Smalltalk");
    const text = await manual(takt);
    expect(text).toContain(`"Ofenplan" ${cited}`);
    expect(text).toContain(`"Smalltalk" ${empty}`);
    // Its own only.
    expect(await manual(leas)).not.toContain(cited);
    await callOp(as(takt), "doc.remember", {
      title: "Ofenbau",
      newPage: true,
      text: "Der Ofen wird im Mai gemauert.",
      source: `source ${cited}`,
    });
    expect(await manual(takt)).not.toContain(cited);
    // Nothing worth keeping is an answer too, for its own notes only.
    const close = (actor: Actor) =>
      callOp(as(actor), "doc.import", { label: "Smalltalk", sourceId: empty });
    await expect(close(leas)).rejects.toThrow(/Supply items/);
    const { importId } = await close(takt);
    expect(await manual(takt)).not.toContain(empty);
    expect(
      (await callOp(as(toni), "doc.import_list", {})).map((row) => row.id),
    ).not.toContain(importId);
  });

  it("are back when the import that filed them is taken back", async () => {
    const id = await store("Glasurliste");
    await callOp(as(takt), "doc.import", {
      label: "Glasurliste",
      sourceId: id,
      items: [
        {
          title: "Glasurliste",
          text: "Seladon ist leer.",
          source: `source:${id}`,
          confidence: 1,
        },
      ],
    });
    expect(await manual(takt)).not.toContain(id);
    const [batch] = await callOp(as(toni), "doc.import_list", {});
    await callOp(as(toni), "history.revert", { id: batch.eventId ?? "" });
    expect(await manual(takt)).toContain(id);
  });

  it("count as filed by a timeline entry where there is no wiki", async () => {
    await callOp(as(toni), "area.set", { area: "wiki", enabled: false });
    try {
      const id = await store("Ohne Wiki");
      const text = await manual(takt);
      expect(text).toContain(id);
      expect(text).not.toContain("zack doc ");
      await callOp(as(takt), "timeline.add", {
        project: "ofen",
        title: "Ofen besprochen",
        kind: "meeting",
      });
      expect(await manual(takt)).not.toContain(id);
    } finally {
      await callOp(as(toni), "area.set", { area: "wiki", enabled: true });
    }
  });
});

describe("done, and visible", () => {
  const decided = async (title: string, project?: string) => {
    const meeting = await systemWrite(
      { db: database.db, now, background: (job) => jobs.push(job) },
      "meeting.receive",
      (ctx) =>
        arriveIn(
          {
            ...ctx,
            extractor: new FakeExtractor({
              tasks: [],
              timeline: [],
              meeting: {
                project: project ?? null,
                decisions: [{ text: title, evidence: "Das machen wir so." }],
                open: [],
              },
            }),
          },
          {
            provider: "upload",
            externalId: title,
            title: "Vertrauliches Gespräch",
            startedAt: "2026-12-07T10:00:00Z",
            endedAt: "2026-12-07T11:00:00Z",
            participants: [],
            owner: toni.id,
            documents: [
              { name: title, kind: "transcript", text: "Das machen wir so." },
            ],
            pending: 0,
          },
          [{ name: "toni", actorId: toni.id }],
        ),
    );
    await drain();
    const id = meeting?.id ?? "";
    const { proposals } = await callOp(as(toni), "meeting.get", { id });
    const result = await callOp(as(toni), "meeting.accept", {
      id,
      proposals: proposals.map((row) => row.id),
    });
    return { shown: proposals[0].proposed, result };
  };
  const finds = async (query: string) =>
    JSON.stringify(await callOp(as(lea), "search", { query }));

  it("files an accepted decision on the project's timeline, without the meeting", async () => {
    const { shown, result } = await decided("Quarzsand statt Kies", "glas");
    expect(shown.ownerOnly).toBe(false);
    expect(result).not.toHaveProperty("note");
    const [entry] = await callOp(as(lea), "timeline.list", {
      project: "glas",
      kind: "decision",
    });
    expect(entry).toMatchObject({ title: "Quarzsand statt Kies", body: null });
    expect(entry.at).toContain("2026-12-07");
    const found = await finds("Quarzsand");
    expect(found).toContain("Quarzsand statt Kies");
    expect(found).not.toContain("Vertrauliches");
  });

  it("says that a decision without a project stays with the owner", async () => {
    const { shown, result } = await decided("Schamott aus Meissen");
    expect(shown.ownerOnly).toBe(true);
    expect(result).toMatchObject({
      accepted: [{ kind: "decision", ownerOnly: true }],
      note: expect.stringMatching(/stays with you|bleibt bei dir/),
    });
    expect(await finds("Schamott")).not.toContain("Meissen");
  });

  it("tells an agent that its fact is on another agent's draft", async () => {
    const { doc } = await callOp(as(leas), "doc.remember", {
      title: "Engobe",
      newPage: true,
      text: "Haftet auf feuchtem Ton.",
      source: "Z-1",
    });
    const fact = (text: string, extra = {}) =>
      callOp(as(takt), "doc.remember", { doc, text, source: "Z-2", ...extra });
    expect(await fact("Trocknet in zwei Tagen.")).toMatchObject({
      outcome: "draft",
      draft: true,
    });
    expect(await finds("Trocknet")).not.toContain("zwei Tagen");
    await callOp(as(lea), "doc.verify", { slug: doc });
    expect(await fact("Reißt bei Frost.")).toMatchObject({
      outcome: "verlauf",
    });
  });
});
