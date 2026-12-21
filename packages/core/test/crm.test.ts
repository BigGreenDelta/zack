import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import {
  archiveCrmContact,
  createCrmContact,
  getCrmContact,
  listCrmContacts,
  listProjectMeetingsForCrm,
  logCrmInteraction,
  updateCrmContact,
} from "../src/crm.ts";
import * as s from "../src/db/schema.ts";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import type { Actor, OpContext } from "../src/ops/define.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let leo: Actor, jp: Actor, disabled: Actor;
let projectId: string, otherId: string;
const ctx = (actor = leo): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now: new Date(),
  background: database.background,
});
const add = (name: string) =>
  createCrmContact(ctx(), { project: "sales", name });

beforeAll(async () => {
  database = await createTestDb();
  await enableTestAreas(database.db);
  [leo, jp, disabled] = await database.db
    .insert(s.actor)
    .values([
      { kind: "human", name: "Leo", handle: "leo" },
      { kind: "human", name: "JP", handle: "jp" },
      {
        kind: "human",
        name: "Disabled",
        handle: "disabled",
        disabledAt: new Date().toISOString(),
      },
    ])
    .returning();
  const projects = await database.db
    .insert(s.project)
    .values([
      { slug: "sales", name: "Sales", tier: "produkt" },
      { slug: "second", name: "Second", tier: "produkt" },
    ])
    .returning();
  [projectId, otherId] = projects.map((row) => row.id);
});
afterAll(() => database.close());

it("filters by project, literal text and stage, counts the filtered pipeline and controls archival", async () => {
  const contact = await createCrmContact(ctx(), {
    project: projectId,
    name: "  Mae  ",
    company: "100% Labs",
    owner: "@JP",
    valueCents: 200,
    notes: "token=abcdefgh123456",
  });
  expect(contact).toMatchObject({
    name: "Mae",
    notes: "[redacted]",
    owner: { handle: "jp", name: "JP" },
    project: { slug: "sales" },
    interactionCount: 0,
    lastInteractionTitle: null,
  });
  await createCrmContact(ctx(), { project: "second", name: "100% Labs" });
  const updated = await updateCrmContact(ctx(), contact.id, {
    owner: leo.id,
    stage: "won",
    nextStepOn: "2028-02-29",
  });
  expect(updated.owner?.handle).toBe("leo");
  const result = await listCrmContacts(ctx(), {
    project: "sales",
    stage: "won",
    q: "% labs",
  });
  expect(result.contacts.map((row) => row.id)).toEqual([contact.id]);
  expect(result.pipeline).toMatchObject({
    byStage: { won: 1, lead: 0 },
    totalValueCents: 200,
    openCount: 0,
  });
  await archiveCrmContact(ctx(), contact.id, true);
  expect(
    (await listCrmContacts(ctx(), { project: projectId })).contacts,
  ).toHaveLength(0);
  expect(
    (
      await listCrmContacts(ctx(), {
        project: projectId,
        includeArchived: true,
      })
    ).contacts,
  ).toHaveLength(1);
  expect(
    (await archiveCrmContact(ctx(), contact.id, false)).archivedAt,
  ).toBeNull();
});

it("rejects invalid data, inactive actors, insufficient access and project changes", async () => {
  for (const patch of [
    { name: " " },
    { valueCents: -1 },
    { valueCents: 1.5 },
    { valueCents: 2147483648 },
    { nextStepOn: "2026-02-29" },
    { notes: "x".repeat(8001) },
    { owner: disabled.id },
    { project: "missing" },
  ]) {
    await expect(
      createCrmContact(ctx(), { project: "sales", name: "Test", ...patch }),
    ).rejects.toThrow();
  }
  await expect(addWith(ctx(disabled))).rejects.toMatchObject({
    code: "forbidden",
  });
  await expect(
    addWith({ ...ctx(), currentScopes: async () => ["zack:read"] }),
  ).rejects.toMatchObject({ code: "forbidden" });
  const row = await add("Immutable");
  const patch = { project: "second", name: "Moved" };
  await expect(updateCrmContact(ctx(), row.id, patch)).rejects.toThrow();
  function addWith(who: OpContext) {
    return createCrmContact(who, { project: "sales", name: "Rejected" });
  }
});

it("creates a project task, keeps chronological history and advances only early stages", async () => {
  const { id: contactId } = await add("Follow up");
  const logged = await logCrmInteraction(ctx(), {
    contactId,
    title: "Review",
    summary: "password=abcdefghijk",
    occurredAt: "2026-12-01T10:00:00Z",
    createFollowUpTask: {
      title: "Send quote",
      dueOn: "2027-01-03",
      assignee: jp.id,
    },
  });
  expect(logged.task).toMatchObject({
    projectId,
    assigneeId: jp.id,
    dueOn: "2027-01-03",
  });
  await logCrmInteraction(ctx(), {
    contactId,
    kind: "call",
    title: "Earlier",
    occurredAt: "2026-10-10T10:00:00Z",
  });
  const detail = await getCrmContact(ctx(), contactId);
  expect(detail.contact).toMatchObject({
    stage: "meeting",
    interactionCount: 2,
    lastInteractionTitle: "Review",
  });
  expect(detail.interactions[0]).toMatchObject({
    title: "Review",
    summary: "[redacted]",
    taskNum: logged.task?.num,
    author: { handle: "leo", kind: "human" },
  });
  expect(
    (await listCrmContacts(ctx(), { q: "Follow up" })).pipeline.meetingCount,
  ).toBe(1);
  for (const stage of ["contacted", "won", "proposal", "lost"] as const) {
    await updateCrmContact(ctx(), contactId, { stage });
    await logCrmInteraction(ctx(), {
      contactId,
      title: "Review",
      advanceStage: stage !== "contacted",
    });
    expect((await getCrmContact(ctx(), contactId)).contact.stage).toBe(stage);
  }
});

it("rolls back the follow-up if the interaction fails", async () => {
  const { id: contactId } = await add("Rollback");
  await database.db.execute(
    "alter table crm_interaction add constraint reject_test check (title <> 'Rollback test')",
  );
  try {
    await expect(
      logCrmInteraction(ctx(), {
        contactId,
        title: "Rollback test",
        createFollowUpTask: { title: "Rolled back task" },
      }),
    ).rejects.toThrow();
    expect(
      await database.db
        .select()
        .from(s.task)
        .where(eq(s.task.title, "Rolled back task")),
    ).toHaveLength(0);
    expect((await getCrmContact(ctx(), contactId)).contact).toMatchObject({
      stage: "lead",
      interactionCount: 0,
    });
  } finally {
    await database.db.execute(
      "alter table crm_interaction drop constraint reject_test",
    );
  }
});

it("limits meeting links and metadata to live, visible meetings in this project", async () => {
  const { id: contactId } = await add("Private");
  const [own, shared, other, deleted] = await database.db
    .insert(s.meeting)
    .values(
      ["Private", "Shared", "Other", "Deleted"].map((title) => ({
        provider: "upload" as const,
        externalId: title,
        title,
        ownerId: leo.id,
        startedAt: new Date().toISOString(),
        sharedAt: title === "Shared" ? new Date().toISOString() : null,
        projectId: title === "Other" ? otherId : projectId,
        meta: title === "Deleted" ? { deletedAt: "today" } : {},
      })),
    )
    .returning();
  for (const [who, record] of [
    [jp, own],
    [leo, other],
    [leo, deleted],
  ] as const)
    await expect(
      logCrmInteraction(ctx(who), {
        contactId,
        title: "Meeting",
        meetingId: record.id,
      }),
    ).rejects.toMatchObject({ code: "not_found" });
  await logCrmInteraction(ctx(), {
    contactId,
    title: "Meeting",
    meetingId: own.id,
  });
  const mine = await getCrmContact(ctx(), contactId);
  expect(mine.interactions[0].meetingTitle).toBe(own.title);
  const theirs = await getCrmContact(ctx(jp), contactId);
  expect(theirs.interactions[0]).toMatchObject({
    meetingId: null,
    meetingTitle: null,
  });
  expect(theirs.meetings.map((m) => m.id)).toEqual([shared.id]);
  const view = await listProjectMeetingsForCrm(ctx(jp), "sales");
  expect(
    view.interactions.every(
      (row) => row.kind === "meeting" && row.projectId === projectId,
    ),
  ).toBe(true);
  expect(view.meetings).toEqual(theirs.meetings);
});
