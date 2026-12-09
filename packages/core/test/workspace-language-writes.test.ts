import { eq } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  FakeExtractor,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";
import { receiveMeeting } from "../src/meetings/arrive.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let member: Actor;

const now = new Date("2026-12-09T10:00:00Z");
const ctx = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: "ui",
  now,
});

beforeAll(async () => {
  database = await createTestDb();
  const [first, second] = await database.db
    .insert(schema.user)
    .values([
      { id: "ws-owner", name: "Robin Albrecht", email: "robin@example.test" },
      { id: "ws-member", name: "Alex Berger", email: "alex@example.test" },
    ])
    .returning();
  owner = await provisionActor(database.db, first);
  member = await provisionActor(database.db, second);
  await callOp(ctx(owner), "area.set", { area: "meetings", enabled: true });
}, 30_000);

afterAll(async () => {
  await database?.close();
});

describe("shared workspace writes follow workspaceLanguage, not the actor's language", () => {
  it("writes byte-identical German in a de workspace even when both actors use English", async () => {
    await callOp(ctx(owner), "language.set", {
      language: "de",
      workspace: true,
    });
    await callOp(ctx(owner), "language.set", { language: "en" });
    await callOp(ctx(member), "language.set", { language: "en" });

    const created = await callOp(ctx(owner), "task.create", {
      title: "Shared check",
      assignee: member.handle,
    });
    await callOp(ctx(member), "task.stand", {
      id: created.num,
      goal: "Verify language",
      done: "Started",
      next: "Hand back",
      where: "PR #110",
      open: "Missing detail",
    });
    await callOp(ctx(member), "task.decline", {
      id: created.num,
      reason: "Needs context",
    });

    const [comment] = await database.db
      .select()
      .from(schema.comment)
      .where(eq(schema.comment.taskId, created.id));
    expect(comment.body).toBe("Zurückgegeben: Needs context");

    // Stored text is displayed as stored to an English viewer.
    const fetched = await callOp(ctx(owner), "task.get", { id: created.num });
    expect(fetched.comments[0]?.body).toBe("Zurückgegeben: Needs context");

    // Meeting source text stored in the shared workspace is byte-identical to origin/main in de.
    const jobs: Promise<void>[] = [];
    const arrived = await receiveMeeting(
      {
        db: database.db,
        now,
        extractor: new FakeExtractor({ tasks: [], timeline: [] }),
        background: (job) => jobs.push(job),
      },
      {
        provider: "slack",
        externalId: "ws-lang-de-1",
        title: "Weekly sync",
        startedAt: "2026-12-09T09:00:00Z",
        endedAt: "2026-12-09T09:30:00Z",
        participants: [
          { name: "Robin Albrecht", email: "robin@example.test" },
          { name: "Alex Berger", email: "alex@example.test" },
        ],
        documents: [
          { name: "n1", kind: "notes", text: "Punkt 1" },
          { name: "t1", kind: "transcript", text: "Hallo" },
        ],
        pending: 0,
      },
    );
    while (jobs.length) await jobs.shift();
    if (!arrived) throw new Error("meeting dropped");
    const [meetingRow] = await database.db
      .select()
      .from(schema.meeting)
      .where(eq(schema.meeting.id, arrived.id));
    const [sourceRow] = await database.db
      .select()
      .from(schema.source)
      .where(eq(schema.source.id, meetingRow.sourceId ?? ""));
    expect(sourceRow.text).toContain(
      "Teilnehmende: Robin Albrecht, Alex Berger",
    );
    expect(sourceRow.text).toContain("## Transkript\nHallo");
    expect(sourceRow.text).toContain("## Notizen\nPunkt 1");
  });

  it("writes English in an en workspace even when both actors use German", async () => {
    await callOp(ctx(owner), "language.set", {
      language: "en",
      workspace: true,
    });
    await callOp(ctx(owner), "language.set", { language: "de" });
    await callOp(ctx(member), "language.set", { language: "de" });

    const created = await callOp(ctx(owner), "task.create", {
      title: "English workspace check",
      assignee: member.handle,
    });
    await callOp(ctx(member), "task.stand", {
      id: created.num,
      goal: "Verify language",
      done: "Started",
      next: "Hand back",
      where: "PR #110",
      open: "Missing detail",
    });
    await callOp(ctx(member), "task.decline", {
      id: created.num,
      reason: "Needs context",
    });

    const [comment] = await database.db
      .select()
      .from(schema.comment)
      .where(eq(schema.comment.taskId, created.id));
    expect(comment.body).toBe("Handed back: Needs context");

    const jobs: Promise<void>[] = [];
    const arrived = await receiveMeeting(
      {
        db: database.db,
        now,
        extractor: new FakeExtractor({ tasks: [], timeline: [] }),
        background: (job) => jobs.push(job),
      },
      {
        provider: "slack",
        externalId: "ws-lang-en-1",
        title: "Weekly sync EN",
        startedAt: "2026-12-09T09:00:00Z",
        endedAt: "2026-12-09T09:30:00Z",
        participants: [
          { name: "Robin Albrecht", email: "robin@example.test" },
          { name: "Alex Berger", email: "alex@example.test" },
        ],
        documents: [
          { name: "n2", kind: "notes", text: "Point 1" },
          { name: "t2", kind: "transcript", text: "Hello" },
        ],
        pending: 0,
      },
    );
    while (jobs.length) await jobs.shift();
    if (!arrived) throw new Error("meeting dropped");
    const [meetingRow] = await database.db
      .select()
      .from(schema.meeting)
      .where(eq(schema.meeting.id, arrived.id));
    const [sourceRow] = await database.db
      .select()
      .from(schema.source)
      .where(eq(schema.source.id, meetingRow.sourceId ?? ""));
    expect(sourceRow.text).toContain(
      "Participants: Robin Albrecht, Alex Berger",
    );
    expect(sourceRow.text).toContain("## Transcript\nHello");
    expect(sourceRow.text).toContain("## Notes\nPoint 1");
  });
});
