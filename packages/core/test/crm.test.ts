import { eq, inArray } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import {
  archiveCrmContact,
  createCrmContact,
  getCrmContact,
  listCrmContacts,
  logCrmInteraction,
  updateCrmContact,
} from "../src/crm.ts";
import * as s from "../src/db/schema.ts";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import type { Actor, OpContext } from "../src/ops/define.ts";
import { callOp } from "../src/ops/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let leo: Actor, jp: Actor, disabled: Actor, agent: Actor;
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
  [agent] = await database.db
    .insert(s.actor)
    .values({ kind: "agent", name: "Bot", handle: "bot", ownerId: leo.id })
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
  const [author] = await database.db
    .insert(s.actor)
    .values({ kind: "agent", name: "Zack AI", handle: "zack-ai" })
    .returning();
  for (const patch of [
    { name: " " },
    { valueCents: -1 },
    { valueCents: 1.5 },
    { valueCents: 2147483648 },
    { nextStepOn: "2026-02-29" },
    { notes: "x".repeat(8001) },
    { owner: disabled.id },
    { owner: author.id },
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
});

it.each(["move", "delete"] as const)(
  "plans and applies %s for a CRM-only project",
  async (content) => {
    const slug = `crm-${content}`;
    await database.db
      .insert(s.project)
      .values({ slug, name: slug, tier: "produkt" });
    const contact = await createCrmContact(ctx(), {
      project: slug,
      name: "Client",
    });
    const { interaction } = await logCrmInteraction(ctx(), {
      contactId: contact.id,
      title: "Intake",
    });
    const records = expect.arrayContaining([
      { kind: "crm_contact", count: 1, examples: [contact.id] },
      { kind: "crm_interaction", count: 1, examples: [interaction.id] },
    ]);
    await expect(
      callOp(ctx(), "project.delete", { slug, dryRun: true }),
    ).rejects.toMatchObject({
      code: "conflict",
      details: { blockers: records },
    });
    const input = {
      slug,
      content,
      target: content === "move" ? "second" : undefined,
    };
    const effect = content === "move" ? "moved" : "deleted";
    const preview = await callOp(ctx(), "project.delete", {
      ...input,
      dryRun: true,
    });
    expect(preview[effect]).toEqual(records);
    expect(preview.irreversible).toContainEqual(
      expect.stringContaining("CRM contacts and interactions"),
    );
    expect((await getCrmContact(ctx(), contact.id)).contact.project.slug).toBe(
      slug,
    );
    const applied = await callOp(ctx(), "project.delete", input);
    expect(applied[effect]).toEqual(preview[effect]);
    if (content === "move") {
      expect(await getCrmContact(ctx(), contact.id)).toMatchObject({
        contact: { id: contact.id, projectId: otherId },
        interactions: [
          { id: interaction.id, contactId: contact.id, projectId: otherId },
        ],
      });
    } else {
      await expect(getCrmContact(ctx(), contact.id)).rejects.toMatchObject({
        code: "not_found",
      });
      expect(
        await database.db.query.crmInteraction.findFirst({
          where: eq(s.crmInteraction.id, interaction.id),
        }),
      ).toBeUndefined();
    }
  },
);

it("checks archive access again after the write lock", async () => {
  const { id } = await add("Access");
  for (const grant of [
    { scopes: ["zack:work"] },
    { scopes: ["zack:admin"], currentScopes: async () => ["zack:work"] },
  ]) {
    await expect(
      archiveCrmContact({ ...ctx(), ...grant }, id, true),
    ).rejects.toMatchObject({ code: "forbidden" });
  }
  expect((await getCrmContact(ctx(), id)).contact.archivedAt).toBeNull();
});

it("rejects interaction times outside four-digit positive UTC years", async () => {
  const { id: contactId } = await add("UTC");
  for (const occurredAt of [
    "0000-01-01T00:00:00Z",
    "0001-01-01T00:00:00+01:00",
    "9999-12-31T23:59:59-01:00",
  ]) {
    await expect(
      logCrmInteraction(ctx(), {
        contactId,
        occurredAt,
        title: "Out of range",
      }),
    ).rejects.toMatchObject({ code: "validation" });
  }
  expect((await getCrmContact(ctx(), contactId)).interactions).toEqual([]);
});

/** Every task made with these words, in the order they were made. */
const tasks = (...titles: string[]) =>
  database.db
    .select()
    .from(s.task)
    .where(inArray(s.task.title, titles))
    .orderBy(s.task.num);

it("keeps the next step as one task of the owner's, until it is done", async () => {
  const { id } = await createCrmContact(ctx(), {
    project: "sales",
    name: "Step",
    owner: "jp",
  });
  let contact = await updateCrmContact(ctx(), id, {
    nextStep: "Draft the offer",
    nextStepOn: "2099-03-02",
  });
  const [made] = await tasks("Draft the offer");
  expect(made).toMatchObject({
    projectId,
    assigneeId: jp.id,
    status: "todo",
    dueOn: "2099-03-02",
    plannedOn: "2099-03-02",
  });
  expect(contact).toMatchObject({
    nextStep: "Draft the offer",
    nextStepOn: "2099-03-02",
    nextStepTask: made.num,
  });

  // The step and its day change that task, from either side.
  await updateCrmContact(ctx(), id, { nextStep: "Send the offer" });
  contact = await updateCrmContact(ctx(), id, { nextStepOn: "2099-03-09" });
  expect(contact).toMatchObject({
    nextStep: "Send the offer",
    nextStepTask: made.num,
  });
  expect(await tasks("Draft the offer", "Send the offer")).toMatchObject([
    { num: made.num, dueOn: "2099-03-09", plannedOn: "2099-03-09" },
  ]);
  await callOp(ctx(), "task.update", { id: made.num, title: "Mail the offer" });
  expect(
    (await listCrmContacts(ctx(), { q: "mail the offer" })).contacts,
  ).toMatchObject([{ id, nextStep: "Mail the offer" }]);
  expect(await callOp(ctx(), "task.get", { id: made.num })).toMatchObject({
    contact: { id, name: "Step", project: "sales" },
  });

  await callOp(ctx(), "task.status", { id: made.num, status: "done" });
  expect((await getCrmContact(ctx(), id)).contact).toMatchObject({
    nextStep: null,
    nextStepOn: null,
    nextStepTask: null,
  });
  // Another field leaves the finished step alone.
  await updateCrmContact(ctx(), id, { stage: "proposal" });
  expect(await tasks("Mail the offer")).toMatchObject([{ status: "done" }]);
});

it("clears a step without leaving its task open", async () => {
  const { id, nextStepTask } = await createCrmContact(ctx(), {
    project: "sales",
    name: "Cleared",
    nextStep: "Ask for the logo",
  });
  expect(nextStepTask).toBeTruthy();
  // Nobody owns the contact: the step is for whoever typed it.
  expect(await tasks("Ask for the logo")).toMatchObject([
    { assigneeId: leo.id, dueOn: null },
  ]);
  expect(await updateCrmContact(ctx(), id, { nextStep: null })).toMatchObject({
    nextStep: null,
    nextStepTask: null,
  });
  expect(await tasks("Ask for the logo")).toMatchObject([{ status: "trash" }]);

  // An app that saves each field when it is left may send the day first.
  await updateCrmContact(ctx(), id, { nextStepOn: "2099-05-01" });
  await updateCrmContact(ctx(), id, { nextStep: "Ask again" });
  expect(await tasks("Ask again")).toMatchObject([{ dueOn: "2099-05-01" }]);

  await archiveCrmContact(ctx(), id, true);
  await expect(
    updateCrmContact(ctx(), id, { nextStep: "Too late" }),
  ).rejects.toMatchObject({ code: "validation" });
});

it("replaces the step when something was logged, also from an older app", async () => {
  const { id: contactId } = await createCrmContact(ctx(), {
    project: "sales",
    name: "Replaced",
    nextStep: "Prepare the demo",
    nextStepOn: "2099-01-05",
  });
  const logged = await logCrmInteraction(ctx(), {
    contactId,
    title: "Demo",
    nextStep: "Send the quote",
  });
  expect(await tasks("Prepare the demo", "Send the quote")).toMatchObject([
    { status: "trash" },
    { status: "todo", num: logged.task?.num, dueOn: null },
  ]);
  // An older app's follow-up is a task of its own: the step stays.
  const extra = await logCrmInteraction(ctx(), {
    contactId,
    title: "Call",
    createFollowUpTask: { title: "Sign the quote" },
    nextStepOn: "2099-02-02",
  });
  expect(extra.task?.num).not.toBe(logged.task?.num);
  expect(await tasks("Sign the quote")).toMatchObject([
    { dueOn: "2099-02-02" },
  ]);
  // The same words as the step are the step.
  const same = await logCrmInteraction(ctx(), {
    contactId,
    title: "Mail",
    createFollowUpTask: { title: "Send the quote", dueOn: "2099-02-01" },
  });
  expect(same.task?.num).toBe(logged.task?.num);
  const detail = await getCrmContact(ctx(), contactId);
  expect(detail.contact).toMatchObject({
    nextStep: "Send the quote",
    nextStepOn: "2099-02-01",
    nextStepTask: logged.task?.num,
  });
  // Without a step the entry leaves it alone.
  await logCrmInteraction(ctx(), { contactId, title: "Chat" });
  expect((await getCrmContact(ctx(), contactId)).contact.nextStepTask).toBe(
    logged.task?.num,
  );
});

it("shows a step from before as text and makes it a task once somebody saves it", async () => {
  for (const patch of [
    { nextStep: "Old step" },
    { nextStepOn: "2099-07-02" },
  ]) {
    const { id } = await add("Before");
    await database.db
      .update(s.crmContact)
      .set({ nextStep: "Old step", nextStepOn: "2099-07-01" })
      .where(eq(s.crmContact.id, id));
    expect(
      await updateCrmContact(ctx(), id, { stage: "contacted" }),
    ).toMatchObject({
      nextStep: "Old step",
      nextStepOn: "2099-07-01",
      nextStepTask: null,
    });
    expect(await updateCrmContact(ctx(), id, patch)).toMatchObject({
      nextStep: "Old step",
      nextStepOn: patch.nextStepOn ?? "2099-07-01",
      nextStepTask: expect.any(Number),
    });
  }
  expect(await tasks("Old step")).toHaveLength(2);
});

it("lets an agent set a step and never lets it replace a person's", async () => {
  const bot = { ...ctx(agent), scopes: ["zack:read", "zack:work"] };
  const other = await callOp(ctx(), "task.create", {
    title: "Call back",
    project: "sales",
  });
  // An open task of the same name is not the step. The same words for two
  // contacts are two steps on its person's list: a draft would
  // lapse unseen and take the step with it.
  for (const name of ["First", "Second"])
    await createCrmContact(bot, {
      project: "sales",
      name,
      nextStep: "Call back",
    });
  const steps = (await tasks("Call back")).filter((t) => t.num !== other.num);
  expect(steps).toMatchObject([
    { status: "todo", assigneeId: leo.id },
    { status: "todo", assigneeId: leo.id },
  ]);
  // For a colleague it stays a draft, which the agent may still reword.
  const { id, nextStepTask } = await createCrmContact(bot, {
    project: "sales",
    name: "Third",
    owner: "jp",
    nextStep: "Ask jp",
  });
  await updateCrmContact(bot, id, { nextStepOn: "2099-04-01" });
  await logCrmInteraction(bot, {
    contactId: id,
    title: "Called",
    nextStep: "Send the papers",
  });
  expect(await tasks("Send the papers")).toMatchObject([
    { num: nextStepTask, status: "draft", dueOn: null },
  ]);

  await callOp(ctx(jp), "task.approve", { id: Number(nextStepTask) });
  const before = await getCrmContact(ctx(), id);
  for (const refused of [
    updateCrmContact(bot, id, { stage: "won", nextStep: "Something else" }),
    updateCrmContact(bot, id, { stage: "won", nextStep: null }),
    logCrmInteraction(bot, {
      contactId: id,
      title: "Talked",
      nextStep: "Something else",
    }),
  ])
    await expect(refused).rejects.toMatchObject({
      code: "forbidden",
      message: expect.stringContaining(`Z-${nextStepTask}`),
    });
  expect(await getCrmContact(ctx(), id)).toEqual(before);
  expect(await tasks("Something else")).toEqual([]);
});
